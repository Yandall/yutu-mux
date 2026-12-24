//! Cast to network speakers (Google Cast + DLNA, `yutu-cast`).
//!
//! The player bar's cast button opens a device picker ("This computer"
//! first, then every speaker found on the LAN). Picking a speaker
//! connects off the UI thread, then swaps [`AudioOut`] for the cast
//! sink and reloads the current song there at the same position and
//! play/pause state; the local backend is parked and comes back on
//! "This computer" or when the device drops. Queue, autoplay, MPRIS,
//! lyrics and the mini player keep working unchanged: they only ever
//! talk to `AudioOut`.

#[allow(unused_imports)]
use super::*;
use std::sync::Arc;
use yutu_cast::{CastDevice, CastSink, DeviceKind};

/// How long one LAN scan listens (mDNS + SSDP in parallel).
pub(crate) const CAST_SCAN: std::time::Duration = std::time::Duration::from_secs(4);

/// Picker + session state (all of it in-memory: casting never
/// persists across restarts).
#[derive(Default)]
pub(crate) struct CastUi {
    /// Device picker dialog open.
    pub(crate) open: bool,
    pub(crate) scanning: bool,
    /// Bumped per scan so a stale scan never overwrites a newer one.
    pub(crate) scan_gen: u64,
    /// Devices from the last scan (sorted by name).
    pub(crate) devices: Vec<CastDevice>,
    /// Device id being connected to.
    pub(crate) connecting: Option<String>,
    /// The connected device (mirrors the `AudioOut::Cast` sink).
    pub(crate) active: Option<CastDevice>,
    /// Local backend parked while casting.
    pub(crate) parked: Option<AudioOut>,
    /// Local volume before casting adopted the speaker's level.
    pub(crate) local_volume: Option<f32>,
    /// Last failure shown in the picker (connect errors).
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum CastMsg {
    /// Open the picker (starts a scan).
    Open,
    Close,
    Scan,
    Scanned(u64, Vec<CastDevice>),
    /// Connect to a device id from the last scan.
    Connect(String),
    Connected(String, Result<Arc<CastSink>, String>),
    /// Back to this computer.
    Stop,
}

/// Alert surface for the experimental notice (accent family, low
/// alpha, so white text keeps its contrast on the dark card).
fn experimental_notice(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(iced::Color {
            a: 0.10,
            ..tk().accent
        })),
        border: iced::Border {
            color: iced::Color {
                a: 0.45,
                ..tk().accent
            },
            width: 1.0,
            radius: card_r(8.0).into(),
        },
        text_color: Some(tk().text),
        ..Default::default()
    }
}

/// Picker subtitle for a device ("Google Nest Mini · Google Cast").
fn device_detail(d: &CastDevice) -> String {
    let kind = match d.kind {
        DeviceKind::GoogleCast => "Google Cast",
        DeviceKind::Dlna => "DLNA",
    };
    match d.model.as_deref().filter(|m| !m.is_empty() && *m != d.name) {
        Some(model) => format!("{model} · {kind}"),
        None => kind.to_string(),
    }
}

impl AppState {
    fn cast_scan_task(&mut self) -> iced::Task<Message> {
        self.cast.scan_gen += 1;
        self.cast.scanning = true;
        let gen = self.cast.scan_gen;
        iced::Task::perform(
            blocking(move || yutu_cast::discover(CAST_SCAN)),
            move |found| Message::Cast(CastMsg::Scanned(gen, found.unwrap_or_default())),
        )
    }

    /// True while the output is a network speaker.
    pub(crate) fn casting(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.cast().is_some())
    }

    pub(crate) fn update_cast(&mut self, msg: CastMsg) -> iced::Task<Message> {
        match msg {
            CastMsg::Open => {
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.cast.open = true;
                self.cast.error = None;
                self.clear_hovers();
                if !self.cast.scanning {
                    return self.cast_scan_task();
                }
            }
            CastMsg::Close => self.cast.open = false,
            CastMsg::Scan => {
                if !self.cast.scanning {
                    return self.cast_scan_task();
                }
            }
            CastMsg::Scanned(gen, found) => {
                if gen == self.cast.scan_gen {
                    self.cast.scanning = false;
                    // Keep the active device listed even when it missed
                    // this scan (busy speakers answer late).
                    let mut found = found;
                    if let Some(active) = &self.cast.active {
                        if !found.iter().any(|d| d.id == active.id) {
                            found.insert(0, active.clone());
                        }
                    }
                    self.cast.devices = found;
                }
            }
            CastMsg::Connect(id) => {
                if self.cast.active.as_ref().is_some_and(|d| d.id == id) {
                    self.cast.open = false;
                    return iced::Task::none();
                }
                let Some(device) = self.cast.devices.iter().find(|d| d.id == id).cloned() else {
                    return iced::Task::none();
                };
                self.cast.connecting = Some(id.clone());
                self.cast.error = None;
                return iced::Task::perform(
                    blocking(move || CastSink::connect(&device).map(Arc::new)),
                    move |r| {
                        Message::Cast(CastMsg::Connected(
                            id.clone(),
                            r.unwrap_or_else(|| Err("connection task failed".into())),
                        ))
                    },
                );
            }
            CastMsg::Connected(id, result) => {
                if self.cast.connecting.as_deref() != Some(id.as_str()) {
                    // Superseded (another device picked, or cancelled):
                    // dropping the sink closes it.
                    return iced::Task::none();
                }
                self.cast.connecting = None;
                let name = self
                    .cast
                    .devices
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                match result {
                    Ok(sink) => {
                        self.cast.open = false;
                        return self.start_casting(sink);
                    }
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "yutu-cast",
                            format_args!("connect to {name} failed: {e}"),
                        );
                        let label = self.language.cast_connect_failed(&name);
                        self.cast.error = Some(label.clone());
                        self.status = Self::failure_status(label, &e);
                    }
                }
            }
            CastMsg::Stop => {
                self.cast.open = false;
                self.cast.connecting = None;
                return self.stop_casting(true);
            }
        }
        iced::Task::none()
    }

    /// Swap the output to `sink` and move the current song there.
    fn start_casting(&mut self, sink: Arc<CastSink>) -> iced::Task<Message> {
        let device = sink.device().clone();
        if self.cast.local_volume.is_none() {
            self.cast.local_volume = Some(self.volume);
        }
        // The slider now drives the speaker: start from its own level
        // (never blast or mute it with this computer's setting). Set
        // before the swap, which applies the slider to the new output.
        if let Some(v) = sink.device_volume() {
            self.volume = v;
        }
        let previous = self.swap_output(AudioOut::Cast(sink));
        // Switching speaker to speaker: the old session closes (drop);
        // the parked local backend stays parked.
        match previous {
            Some(out) if out.cast().is_none() => self.cast.parked = Some(out),
            _ => {}
        }
        self.status = self.language.cast_playing_on(&device.name);
        self.cast.active = Some(device);
        self.reload_on_output()
    }

    /// Back to this computer. `keep_playing`: the user chose it (the
    /// song continues here); a lost device lands paused instead, so a
    /// speaker switching off never blasts the laptop.
    pub(crate) fn stop_casting(&mut self, keep_playing: bool) -> iced::Task<Message> {
        if !self.casting() {
            return iced::Task::none();
        }
        let local = self.cast.parked.take().or_else(AudioOut::try_new);
        self.cast.active = None;
        if let Some(v) = self.cast.local_volume.take() {
            self.volume = v;
        }
        // The old sink drops here (closes the device's player).
        match local {
            Some(out) => {
                let _ = self.swap_output(out);
            }
            None => {
                if let Some(a) = self.audio.take() {
                    a.stop();
                }
            }
        }
        if !keep_playing && !self.paused {
            self.paused = true;
        }
        self.reload_on_output()
    }

    /// Replace the output, silencing the old one. Returns it.
    fn swap_output(&mut self, next: AudioOut) -> Option<AudioOut> {
        if let Some(a) = &self.audio {
            a.stop();
        }
        let previous = self.audio.replace(next);
        self.apply_volume();
        previous
    }

    /// Load the current song on the (new) output at the shown position,
    /// keeping play/pause. Nothing queued: nothing to load.
    fn reload_on_output(&mut self) -> iced::Task<Message> {
        if self.queue.current().is_none() {
            self.publish_mpris();
            return iced::Task::none();
        }
        let pos = self.seek_drag.map(f64::from).unwrap_or(self.position_secs);
        let was_paused = self.paused;
        // The autoload path buffers the song paused at the saved
        // position without logging a play (this is the same play).
        let task = self.autoload_current_task();
        self.position_secs = pos;
        self.pending_resume = (pos > 1.0).then_some(pos);
        if !was_paused {
            self.autoload = false;
            self.paused = false;
        }
        self.publish_mpris();
        task
    }

    /// Quitting while casting: stop the speaker's player first (brief,
    /// bounded wait so the exit never hangs on a dead device).
    pub(crate) fn close_cast_for_exit(&self) {
        if let Some(sink) = self.audio.as_ref().and_then(|a| a.cast()) {
            sink.close(std::time::Duration::from_millis(400));
        }
    }

    /// Tick hook: a device that dropped hands playback back to this
    /// computer (paused); device-side failures surface once.
    pub(crate) fn cast_tick(&mut self) -> iced::Task<Message> {
        let Some(sink) = self.audio.as_ref().and_then(|a| a.cast()).cloned() else {
            return iced::Task::none();
        };
        let name = sink.device().name.clone();
        if !sink.is_connected() {
            let detail = sink.take_error().unwrap_or_default();
            let task = self.stop_casting(false);
            self.status = Self::failure_status(self.language.cast_lost(&name), detail);
            return task;
        }
        if let Some(e) = sink.take_error() {
            yutu_core::app_log::warn("yutu-cast", format_args!("{name}: {e}"));
            self.status = Self::failure_status(self.language.cast_play_failed(&name), e);
        }
        iced::Task::none()
    }

    /// Player bar cast button: hollow glyph locally, accent while
    /// casting (the active state).
    pub(crate) fn cast_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, text, tooltip};
        let btn = if self.casting() {
            button(ctrl_box(btn_icon("cast", 14.0, tk().on_accent))).style(accent_button)
        } else {
            button(ctrl_box(btn_icon("cast", 14.0, tk().text_muted))).style(icon_hover)
        };
        let tip = match &self.cast.active {
            Some(d) => self.language.cast_playing_on(&d.name),
            None => self.language.cast_to_device(),
        };
        tooltip(
            btn.on_press(Message::Cast(CastMsg::Open)).padding(7),
            text(tip).size(12),
            tooltip::Position::Top,
        )
        .gap(8)
        .into()
    }

    fn cast_row<'a>(
        &self,
        glyph: &'static str,
        name: String,
        detail: String,
        active: bool,
        on_press: Option<Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text, text::Wrapping};
        use iced::Fill;
        let color = if active { tk().accent } else { tk().text };
        let mut labels = column![text(name)
            .size(14)
            .color(color)
            .wrapping(Wrapping::WordOrGlyph)]
        .spacing(2)
        .width(Fill);
        if !detail.is_empty() {
            labels = labels.push(text(detail).size(11).color(tk().text_muted));
        }
        // "loader" is the live spinner (a connect in flight), never
        // the static glyph.
        let lead = if glyph == "loader" {
            Self::spinner_frame(self.spin_frame, 18.0, tk().text_muted)
        } else {
            icon(glyph, 18.0, color)
        };
        let body = row![lead, labels]
            .spacing(12)
            .align_y(iced::alignment::Vertical::Center);
        let mut b = row_button::row_button(body)
            .style(hover_row)
            .padding([8, 10])
            .width(Fill);
        if let Some(m) = on_press {
            b = b.on_press(m);
        }
        b.into()
    }

    /// Device picker dialog (None while closed).
    pub(crate) fn cast_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, column, container, row, scrollable, text};
        if !self.cast.open {
            return None;
        }
        let casting = self.casting();
        let mut list = column![self.cast_row(
            "laptop",
            self.language.cast_this_computer(),
            String::new(),
            !casting,
            casting.then_some(Message::Cast(CastMsg::Stop)),
        )]
        .spacing(2);
        for d in &self.cast.devices {
            let active = self.cast.active.as_ref().is_some_and(|a| a.id == d.id);
            let connecting = self.cast.connecting.as_deref() == Some(d.id.as_str());
            let detail = if connecting {
                self.language.cast_connecting()
            } else {
                device_detail(d)
            };
            let glyph = match d.kind {
                DeviceKind::GoogleCast => "cast",
                DeviceKind::Dlna => "speaker",
            };
            list = list.push(self.cast_row(
                if connecting { "loader" } else { glyph },
                d.name.clone(),
                detail,
                active,
                (!connecting).then(|| Message::Cast(CastMsg::Connect(d.id.clone()))),
            ));
        }
        let footer: iced::Element<'_, Message> = if self.cast.scanning {
            row![
                Self::spinner_frame(self.spin_frame, 14.0, tk().text_muted),
                text(self.language.cast_searching())
                    .size(12)
                    .color(tk().text_muted),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .into()
        } else {
            let mut col = column![].spacing(8);
            if self.cast.devices.is_empty() {
                col = col.push(
                    text(self.language.cast_none_found())
                        .size(12)
                        .color(tk().text_muted),
                );
            }
            col.push(
                button(btn_text(self.language.cast_search_again(), 12))
                    .style(ghost_button)
                    .on_press(Message::Cast(CastMsg::Scan))
                    .padding([10, 14]),
            )
            .into()
        };
        // Experimental notice: faint accent tint + hairline edge so it
        // reads as an alert without shouting over the device list.
        let notice: iced::Element<'_, Message> = container(
            row![
                icon("info", 16.0, tk().accent),
                text(self.language.cast_experimental())
                    .size(12)
                    .width(iced::Length::Fill),
            ]
            .spacing(10)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(experimental_notice)
        .padding([8, 12])
        .width(iced::Length::Fill)
        .into();
        let mut card = column![
            text(self.language.cast_to_device()).size(16),
            notice,
            text(self.language.cast_hint())
                .size(12)
                .color(tk().text_muted),
            scrollable(list).height(iced::Length::Shrink),
        ]
        .spacing(10);
        if let Some(e) = &self.cast.error {
            card = card.push(text(e.clone()).size(12).color(tk().accent));
        }
        if casting {
            card = card.push(
                text(self.language.cast_eq_note())
                    .size(11)
                    .color(tk().text_muted),
            );
        }
        let card: iced::Element<'_, Message> = container(card.push(footer))
            .style(card_bg)
            .padding(16)
            .width(iced::Length::Fixed(380.0))
            .max_height(520.0)
            .into();
        Some(self.modal_frame(card, Message::Cast(CastMsg::Close)))
    }

    /// `ctl cast` snapshot: devices from the last scan and the session.
    pub(crate) fn control_cast(&self) -> serde_json::Value {
        serde_json::json!({
            "active": self.cast.active.as_ref().map(|d| d.name.clone()),
            "scanning": self.cast.scanning,
            "connecting": self.cast.connecting,
            "devices": self.cast.devices.iter().map(|d| serde_json::json!({
                "id": d.id,
                "name": d.name,
                "model": d.model,
                "kind": match d.kind { DeviceKind::GoogleCast => "googlecast", DeviceKind::Dlna => "dlna" },
            })).collect::<Vec<_>>(),
        })
    }

    /// `ctl cast <name|id|index>`: the device the words name.
    pub(crate) fn cast_find(&self, query: &str) -> Option<String> {
        let q = query.trim();
        if let Ok(i) = q.parse::<usize>() {
            return self.cast.devices.get(i).map(|d| d.id.clone());
        }
        let lower = q.to_lowercase();
        self.cast
            .devices
            .iter()
            .find(|d| d.id == q || d.name.to_lowercase() == lower)
            .or_else(|| {
                self.cast
                    .devices
                    .iter()
                    .find(|d| d.name.to_lowercase().contains(&lower))
            })
            .map(|d| d.id.clone())
    }
}

/// Run blocking work on its own thread and await it (None if it
/// panicked). Discovery and connects use blocking sockets and a
/// blocking HTTP client, which must stay off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use yutu_core::Track;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn state() -> AppState {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("yutu-cast-test-{}-{n}.db", std::process::id()));
        let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
        s.language = Language::English;
        // Settle the startup update probe (it turns the same spinner).
        s.update_checking = false;
        // Tests never touch a real sound card.
        s.audio = None;
        s.queue.push(Track {
            id: "song1".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: Some("Album".into()),
            album_id: None,
            duration_secs: 200,
            thumbnail_url: None,
            thumbnail_large_url: Some("https://i.ytimg.com/vi/x/hq.jpg".into()),
            plays: None,
            is_video: false,
            explicit: false,
        });
        s
    }

    /// Connect `s` to a fake speaker through the real message path.
    fn connect(s: &mut AppState, volume: Option<f32>) -> yutu_cast::fake::FakeDevice {
        let (sink, fake) = yutu_cast::fake::sink("Kitchen", volume);
        let id = sink.device().id.clone();
        s.cast.devices = vec![sink.device().clone()];
        s.cast.open = true;
        s.cast.connecting = Some(id.clone());
        let _ = s.update(Message::Cast(CastMsg::Connected(id, Ok(Arc::new(sink)))));
        fake
    }

    fn wait_for(mut f: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !f() {
            assert!(std::time::Instant::now() < deadline, "timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn casting_moves_the_song_at_its_position_and_adopts_speaker_volume() {
        let mut s = state();
        s.paused = false;
        s.position_secs = 42.0;
        s.volume = 0.9;
        let _fake = connect(&mut s, Some(0.25));
        assert!(s.casting());
        assert!(!s.cast.open, "the picker closes on connect");
        assert_eq!(
            s.cast.active.as_ref().map(|d| d.name.as_str()),
            Some("Kitchen")
        );
        // The slider now shows the speaker's level, never pushes ours.
        assert_eq!(s.volume, 0.25);
        assert_eq!(s.cast.local_volume, Some(0.9));
        // The song reloads on the speaker, playing, at the same spot.
        assert_eq!(s.loading_track.as_deref(), Some("song1"));
        assert_eq!(s.pending_resume, Some(42.0));
        assert_eq!(s.position_secs, 42.0);
        assert!(!s.paused);
        assert!(!s.autoload, "a playing song keeps playing on the speaker");
        assert!(!s.eq_note().is_empty(), "EQ says it is off while casting");
    }

    #[test]
    fn casting_while_paused_stays_paused() {
        let mut s = state();
        s.paused = true;
        s.position_secs = 10.0;
        let fake = connect(&mut s, None);
        assert!(s.paused);
        assert!(s.autoload, "lands paused like a startup autoload");
        // The resolved URL lands: the device gets the song with meta
        // and never starts playing.
        let _ = s.update(Message::UrlResolved {
            track_id: "song1".into(),
            result: Ok("https://rr1.googlevideo.com/videoplayback?mime=audio%2Fmp4".into()),
        });
        wait_for(|| !fake.loads().is_empty());
        let (url, meta) = fake.loads()[0].clone();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert_eq!(meta.title, "Song");
        assert_eq!(meta.album.as_deref(), Some("Album"));
        assert_eq!(
            meta.art_url.as_deref(),
            Some("https://i.ytimg.com/vi/x/hq.jpg")
        );
        assert_eq!(meta.duration_secs, Some(200.0));
        assert!(fake.paused());
        assert!(s.paused);
    }

    #[test]
    fn song_finishing_on_the_speaker_advances_the_queue() {
        let mut s = state();
        s.queue.push(Track {
            id: "song2".into(),
            title: "Next".into(),
            artist: "Artist".into(),
            album: None,
            album_id: None,
            duration_secs: 180,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        });
        s.paused = false;
        s.position_secs = 0.0;
        let fake = connect(&mut s, None);
        let _ = s.update(Message::UrlResolved {
            track_id: "song1".into(),
            result: Ok("https://rr1.googlevideo.com/videoplayback?mime=audio%2Fmp4".into()),
        });
        wait_for(|| !fake.loads().is_empty());
        std::thread::sleep(std::time::Duration::from_millis(30));
        let _ = s.update(Message::Tick(std::time::Instant::now()));
        assert!(s.heard_audio, "speaker playback counts as heard");
        assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("song1"));
        fake.finish();
        let _ = s.update(Message::Tick(std::time::Instant::now()));
        assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("song2"));
        assert_eq!(s.loading_track.as_deref(), Some("song2"));
    }

    #[test]
    fn slider_drives_the_speaker_volume() {
        let mut s = state();
        let fake = connect(&mut s, Some(0.3));
        let _ = s.update(Message::SetVolume(0.55));
        wait_for(|| fake.volume() == Some(0.55));
    }

    #[test]
    fn lost_speaker_returns_here_paused_with_local_volume() {
        let mut s = state();
        s.paused = false;
        s.volume = 0.8;
        let fake = connect(&mut s, Some(0.2));
        fake.drop_connection();
        let _ = s.cast_tick();
        assert!(!s.casting());
        assert!(s.cast.active.is_none());
        assert!(s.paused, "a vanished speaker never blasts this computer");
        assert_eq!(s.volume, 0.8);
        assert!(s.language.is_failure_line(&s.status), "{}", s.status);
    }

    #[test]
    fn this_computer_takes_playback_back_and_keeps_playing() {
        let mut s = state();
        s.paused = false;
        s.volume = 0.7;
        let _fake = connect(&mut s, Some(0.2));
        let _ = s.update(Message::Cast(CastMsg::Stop));
        assert!(!s.casting());
        assert!(!s.paused);
        assert_eq!(s.volume, 0.7);
        assert_eq!(s.loading_track.as_deref(), Some("song1"));
    }

    #[test]
    fn stale_or_failed_connects_change_nothing() {
        let mut s = state();
        let (sink, _fake) = yutu_cast::fake::sink("Den", None);
        // Not the device being connected (user picked another): dropped.
        let _ = s.update(Message::Cast(CastMsg::Connected(
            "cast:Den".into(),
            Ok(Arc::new(sink)),
        )));
        assert!(!s.casting());
        s.cast.open = true;
        s.cast.connecting = Some("cast:Den".into());
        let _ = s.update(Message::Cast(CastMsg::Connected(
            "cast:Den".into(),
            Err("refused".into()),
        )));
        assert!(!s.casting());
        assert!(s.cast.open, "the picker stays open to show the error");
        assert!(s.cast.error.is_some());
        assert!(s.language.is_failure_line(&s.status), "{}", s.status);
    }

    #[test]
    fn picker_spinner_turns_while_scanning_or_connecting() {
        let mut s = state();
        s.cast.open = true;
        s.cast.scanning = true;
        assert!(s.animating(), "the scan spinner needs ticks");
        let f0 = s.spin_frame;
        let _ = s.update(Message::Animate);
        assert_eq!(s.spin_frame, f0 + 1);
        s.cast.scanning = false;
        s.cast.connecting = Some("cast:Kitchen".into());
        assert!(s.cast_spinning());
        // Closed picker: nothing shows the spinner, no ticks for it.
        s.cast.open = false;
        assert!(!s.cast_spinning());
    }

    #[test]
    fn picker_is_a_modal_and_esc_closes_it() {
        let mut s = state();
        assert!(s.language.cast_experimental().contains("experimental"));
        s.cast.open = true;
        assert!(s.modal_open());
        assert!(s.cast_dialog().is_some());
        let _ = s.update(Message::CloseContext);
        assert!(!s.cast.open);
        assert!(s.cast_dialog().is_none());
    }

    #[test]
    fn ctl_finds_speakers_by_index_name_or_fragment() {
        let mut s = state();
        let (a, _fa) = yutu_cast::fake::sink("Kitchen", None);
        let (b, _fb) = yutu_cast::fake::sink("Living Room", None);
        s.cast.devices = vec![a.device().clone(), b.device().clone()];
        assert_eq!(s.cast_find("1").as_deref(), Some("cast:Living Room"));
        assert_eq!(s.cast_find("kitchen").as_deref(), Some("cast:Kitchen"));
        assert_eq!(s.cast_find("living").as_deref(), Some("cast:Living Room"));
        assert_eq!(s.cast_find("garage"), None);
        assert_eq!(s.control_cast()["devices"][1]["kind"], "googlecast");
    }
}
