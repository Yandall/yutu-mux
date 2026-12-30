//! Recognize song: the search bar's listen button names the song that
//! is playing (on this computer, or near the microphone) and searches
//! YouTube Music for it right away.
//!
//! The work is elsewhere: recording in `yutu_player::capture`, the
//! fingerprint, the ask schedule and Shazam's answer in
//! `yutu_core::recognize`. This module runs them as one task and shows
//! the dialog while listening. Our own playback
//! pauses while listening (it would drown what we want to hear) and
//! resumes after.

#[allow(unused_imports)]
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use yutu_core::recognize::{Answer, AskError, Heard, Session};
use yutu_core::{LibraryStore, Track};
use yutu_player::capture::{self, CaptureError, CaptureEvent, CaptureSource};

/// Meter bars in the dialog (they share its full width).
const METER_BARS: usize = 48;
/// Progress messages at most this often.
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(80);

/// Why a run gave no song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No recorder for this source on this system.
    Unsupported,
    NoDevice,
    /// The recording stayed silent.
    NothingHeard,
    Offline,
    /// The service asked to wait this many seconds.
    RateLimited(u64),
    /// The recorder died mid-run.
    RecorderFailed,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The service named it (the dialog closes into a search).
    Found(Heard),
    NoMatch,
    Failed(Problem),
    /// Stopped by the user (nothing to show).
    Cancelled,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Listening,
    /// A run that gave no song (found songs close into a search).
    Done(Outcome),
}

#[derive(Default)]
pub(crate) struct RecognizeUi {
    pub(crate) open: bool,
    pub(crate) source: CaptureSource,
    pub(crate) phase: Phase,
    /// Bumped per run: a stale run's messages are dropped.
    pub(crate) gen: u64,
    stop: Option<Arc<AtomicBool>>,
    pub(crate) secs: f32,
    /// Recent meter levels, oldest first.
    pub(crate) levels: std::collections::VecDeque<f32>,
    /// We paused playback to listen (resumed when the run ends).
    pub(crate) paused_playback: bool,
    /// What the last run found (`ctl recognize show`).
    pub(crate) last_heard: Option<Heard>,
    /// Cursor over the search bar's listen button (its hover look).
    pub(crate) button_hovered: bool,
    /// The search a found song opened, and the song: its results put
    /// the matching song on top (`pin_heard`).
    pub(crate) pin: Option<(String, Heard)>,
}

impl RecognizeUi {
    pub(crate) fn listening(&self) -> bool {
        self.phase == Phase::Listening
    }
}

#[derive(Debug, Clone)]
pub enum RecognizeMsg {
    /// Open the dialog and start listening.
    Open,
    Close,
    /// Listen (again) with the current source.
    Start,
    /// Stop listening (the dialog stays).
    Stop,
    SetSource(CaptureSource),
    /// Cursor entered/left the search bar's listen button.
    ButtonHover(bool),
    Progress {
        gen: u64,
        secs: f32,
        level: f32,
    },
    Finished {
        gen: u64,
        outcome: Outcome,
    },
}

fn problem_of(e: CaptureError) -> Problem {
    match e {
        CaptureError::Unsupported(_) => Problem::Unsupported,
        CaptureError::NoDevice => Problem::NoDevice,
        CaptureError::Failed(_) => Problem::RecorderFailed,
    }
}

/// Search text for what the service named.
fn heard_query(h: &Heard) -> String {
    format!(
        "{} {}",
        yutu_core::song_match::primary_artist(&h.artist),
        h.title
    )
    .trim()
    .to_string()
}

/// Puts the song the service named on top of its search: the best
/// scored song row (the songs-only half first, then the mixed rows),
/// else a video, becomes the top result and leads the Songs tab. The
/// server ranks a plain `artist title` query by popularity, so an
/// artist's hit can outrank the very song asked for. A weak match
/// leaves the results as the server sent them. True when pinned.
pub(crate) fn pin_heard(heard: &Heard, bundle: &mut crate::search::SearchBundle) -> bool {
    use yutu_core::playlist_sources::ForeignTrack;
    use yutu_core::song_match::best_foreign_match;
    use yutu_core::{TopHit, TopKind};
    let row = ForeignTrack {
        title: heard.title.clone(),
        artist: heard.artist.clone(),
        album: heard.album.clone(),
        duration_secs: 0,
    };
    let Some(hit) = best_foreign_match(&row, &bundle.filtered.tracks, false)
        .or_else(|| best_foreign_match(&row, &bundle.all.tracks, false))
        .or_else(|| best_foreign_match(&row, &bundle.all.tracks, true))
        .cloned()
    else {
        return false;
    };
    let lead = |tracks: &mut Vec<Track>| {
        tracks.retain(|t| t.id != hit.id);
        tracks.insert(0, hit.clone());
    };
    if !hit.is_video {
        lead(&mut bundle.filtered.tracks);
    }
    lead(&mut bundle.all.tracks);
    bundle.all.top = Some(TopHit {
        kind: if hit.is_video {
            TopKind::Video
        } else {
            TopKind::Song
        },
        id: hit.id.clone(),
        title: hit.title.clone(),
        artist: hit.artist.clone(),
        thumbnail_url: hit
            .thumbnail_large_url
            .clone()
            .or_else(|| hit.thumbnail_url.clone()),
        plays: hit.plays.clone(),
    });
    true
}

/// Listens until the service names the song, the time is up or `stop`
/// is set; progress goes to `tx`.
async fn listen(
    source: CaptureSource,
    stop: Arc<AtomicBool>,
    gen: u64,
    tx: tokio::sync::mpsc::UnboundedSender<RecognizeMsg>,
) -> Outcome {
    let started = blocking(move || capture::start(source)).await;
    let mut cap = match started {
        Some(Ok(c)) => c,
        Some(Err(e)) => {
            yutu_core::app_log::warn("recognize", format_args!("recorder: {e}"));
            return Outcome::Failed(problem_of(e));
        }
        None => return Outcome::Failed(Problem::RecorderFailed),
    };
    run_session(&mut cap, &stop, gen, &tx, |sig| async move {
        yutu_core::recognize::ask(&sig).await
    })
    .await
}

/// The listening loop over any capture and asker (tests feed both).
async fn run_session<F, Fut>(
    cap: &mut capture::Capture,
    stop: &AtomicBool,
    gen: u64,
    tx: &tokio::sync::mpsc::UnboundedSender<RecognizeMsg>,
    ask: F,
) -> Outcome
where
    F: Fn(yutu_core::recognize::Signature) -> Fut,
    Fut: std::future::Future<Output = Result<(Answer, std::time::Duration), AskError>>,
{
    let mut session = Session::new(cap.rate());
    let mut last_progress: Option<std::time::Instant> = None;
    let mut offline = false;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Outcome::Cancelled;
        }
        let event =
            match tokio::time::timeout(std::time::Duration::from_millis(300), cap.next()).await {
                Err(_) => continue,
                Ok(e) => e,
            };
        let samples = match event {
            Some(CaptureEvent::Audio(s)) => s,
            Some(CaptureEvent::Ended(e)) => {
                yutu_core::app_log::warn("recognize", format_args!("recorder stopped: {e}"));
                return Outcome::Failed(problem_of(e));
            }
            None => return Outcome::Failed(Problem::RecorderFailed),
        };
        if let Some(sig) = session.feed(&samples) {
            match ask(sig).await {
                Ok((Answer::Found(heard), _)) => {
                    if stop.load(Ordering::SeqCst) {
                        return Outcome::Cancelled;
                    }
                    return Outcome::Found(heard);
                }
                Ok((Answer::NoMatch, retry)) => {
                    offline = false;
                    session.defer(retry);
                }
                Err(AskError::RateLimited(wait)) => {
                    return Outcome::Failed(Problem::RateLimited(wait.as_secs().max(1)));
                }
                Err(AskError::Network(e)) => {
                    yutu_core::app_log::warn("recognize", format_args!("ask: {e}"));
                    offline = true;
                }
                Err(AskError::Unexpected(e)) => {
                    yutu_core::app_log::warn("recognize", format_args!("ask: {e}"));
                }
            }
        }
        if last_progress.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) {
            last_progress = Some(std::time::Instant::now());
            let _ = tx.send(RecognizeMsg::Progress {
                gen,
                secs: session.secs(),
                level: session.level(),
            });
        }
        if session.finished() {
            return if !session.heard_sound() {
                Outcome::Failed(Problem::NothingHeard)
            } else if offline {
                Outcome::Failed(Problem::Offline)
            } else {
                Outcome::NoMatch
            };
        }
    }
}

impl AppState {
    fn recognize_start(&mut self) -> iced::Task<Message> {
        if let Some(stop) = self.recognize.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        self.recognize.gen += 1;
        let gen = self.recognize.gen;
        self.recognize.phase = Phase::Listening;
        self.recognize.secs = 0.0;
        self.recognize.levels.clear();
        // Our own song would drown what we want to hear.
        if !self.paused && self.queue.current().is_some() {
            if let Some(a) = &self.audio {
                a.pause();
                self.paused = true;
                self.recognize.paused_playback = true;
                self.publish_mpris();
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.recognize.stop = Some(stop.clone());
        let source = self.recognize.source;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<RecognizeMsg>();
        let work = iced::Task::perform(listen(source, stop, gen, tx), move |outcome| {
            Message::Recognize(RecognizeMsg::Finished { gen, outcome })
        });
        // Ends when the run drops its sender.
        let forward = iced::Task::stream(futures::stream::poll_fn(move |cx| rx.poll_recv(cx)))
            .map(Message::Recognize);
        iced::Task::batch([work, forward])
    }

    /// Ends a run: stops the recorder and gives playback back.
    fn recognize_halt(&mut self) {
        if let Some(stop) = self.recognize.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if self.recognize.listening() {
            self.recognize.phase = Phase::Idle;
        }
        self.recognize_resume();
    }

    fn recognize_resume(&mut self) {
        if !std::mem::take(&mut self.recognize.paused_playback) || !self.paused {
            return;
        }
        if let Some(a) = &self.audio {
            a.resume();
            self.paused = false;
            self.paused_seek = false;
            self.publish_mpris();
        }
    }

    pub(crate) fn update_recognize(&mut self, msg: RecognizeMsg) -> iced::Task<Message> {
        match msg {
            RecognizeMsg::Open => {
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.close_menu();
                self.show_suggest = false;
                self.recognize.open = true;
                self.recognize.button_hovered = false;
                self.clear_hovers();
                if !self.recognize.listening() {
                    return self.recognize_start();
                }
            }
            RecognizeMsg::Close => {
                self.recognize_halt();
                self.recognize.open = false;
            }
            RecognizeMsg::Start => {
                if !self.recognize.listening() {
                    return self.recognize_start();
                }
            }
            RecognizeMsg::Stop => self.recognize_halt(),
            RecognizeMsg::ButtonHover(on) => self.recognize.button_hovered = on,
            RecognizeMsg::SetSource(source) => {
                if self.recognize.source != source {
                    self.recognize.source = source;
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ = store.set_pref("recognize_source", source.as_str());
                    }
                    // Listening to the old source: start over on the new one.
                    if matches!(self.recognize.phase, Phase::Listening) {
                        return self.recognize_start();
                    }
                }
            }
            RecognizeMsg::Progress { gen, secs, level } => {
                if gen == self.recognize.gen && self.recognize.phase == Phase::Listening {
                    self.recognize.secs = secs;
                    self.recognize.levels.push_back(level);
                    while self.recognize.levels.len() > METER_BARS {
                        self.recognize.levels.pop_front();
                    }
                }
            }
            RecognizeMsg::Finished { gen, outcome } => {
                if gen != self.recognize.gen || !self.recognize.listening() {
                    return iced::Task::none();
                }
                self.recognize.stop = None;
                self.recognize_resume();
                match outcome {
                    // Found: straight into the search, the dialog closes.
                    Outcome::Found(heard) => {
                        self.recognize.phase = Phase::Idle;
                        self.recognize.open = false;
                        let query = heard_query(&heard);
                        self.recognize.pin = Some((query.clone(), heard.clone()));
                        self.recognize.last_heard = Some(heard);
                        return iced::Task::batch([
                            iced::Task::done(Message::SearchChanged(query)),
                            iced::Task::done(Message::SearchStay),
                        ]);
                    }
                    Outcome::Cancelled => self.recognize.phase = Phase::Idle,
                    other => {
                        if let Outcome::Failed(p) = &other {
                            yutu_core::app_log::info("recognize", format_args!("no song: {p:?}"));
                        }
                        self.recognize.phase = Phase::Done(other);
                    }
                }
            }
        }
        iced::Task::none()
    }

    /// A found song's search: its song goes on top (see `pin_heard`).
    pub(crate) fn pin_recognized(&self, query: &str, bundle: &mut crate::search::SearchBundle) {
        if let Some((q, heard)) = &self.recognize.pin {
            if q.trim() == query.trim() && pin_heard(heard, bundle) {
                yutu_core::app_log::info("recognize", "pinned the song in its search");
            }
        }
    }

    /// Search bar listen button: accent glyph while a run is live.
    /// Fires on mouse-down, not on release like a button: the press
    /// unfocuses the search field, the pill starts collapsing at once
    /// and would slide the icon out from under the cursor before the
    /// release (the click was lost while the search was focused). Same
    /// round hover look as `icon_hover`.
    pub(crate) fn recognize_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, text, tooltip};
        let color = if self.recognize.listening() {
            tk().accent
        } else {
            tk().text
        };
        let hovered = self.recognize.button_hovered;
        let face = container(btn_icon("audio-lines", 14.0, color))
            .padding(6)
            .style(move |theme| {
                let b = icon_hover(
                    theme,
                    if hovered {
                        iced::widget::button::Status::Hovered
                    } else {
                        iced::widget::button::Status::Active
                    },
                );
                iced::widget::container::Style {
                    background: b.background,
                    border: b.border,
                    ..Default::default()
                }
            });
        tooltip(
            mouse_area(face)
                .on_press(Message::Recognize(RecognizeMsg::Open))
                .on_enter(Message::Recognize(RecognizeMsg::ButtonHover(true)))
                .on_exit(Message::Recognize(RecognizeMsg::ButtonHover(false)))
                .interaction(iced::mouse::Interaction::Pointer),
            text(self.language.recognize_song()).size(12),
            tooltip::Position::Bottom,
        )
        .gap(8)
        .into()
    }

    fn recognize_source_tab(&self, source: CaptureSource) -> iced::Element<'_, Message> {
        use iced::widget::{button, row};
        let active = self.recognize.source == source;
        let (glyph, label) = match source {
            CaptureSource::System => ("laptop", self.language.recognize_this_computer()),
            CaptureSource::Microphone => ("mic", self.language.recognize_microphone()),
        };
        let color = if active { tk().window } else { tk().text };
        button(
            row![
                btn_icon(glyph, 14.0, color),
                btn_text(label, 12).color(color)
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(seg_button(active))
        .on_press_maybe((!active).then_some(Message::Recognize(RecognizeMsg::SetSource(source))))
        .padding([8, 14])
        .into()
    }

    /// Live level meter: one bar per recent progress step.
    fn recognize_meter(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, row, Space};
        const H: f32 = 56.0;
        let pad = METER_BARS.saturating_sub(self.recognize.levels.len());
        let bars = std::iter::repeat_n(0.0, pad)
            .chain(self.recognize.levels.iter().copied())
            .map(|l| {
                let h = (4.0 + l * (H - 4.0)).round();
                container(Space::new())
                    .style(meter_bar)
                    .width(iced::Length::FillPortion(1))
                    .height(iced::Length::Fixed(h))
                    .into()
            });
        container(
            row(bars)
                .spacing(3)
                .width(iced::Length::Fill)
                .align_y(iced::alignment::Vertical::Center),
        )
        .width(iced::Length::Fill)
        .height(iced::Length::Fixed(H))
        .align_y(iced::alignment::Vertical::Center)
        .into()
    }

    fn recognize_problem_text(&self, p: &Problem) -> String {
        match p {
            Problem::Unsupported => match self.recognize.source {
                CaptureSource::System => self.language.recognize_unsupported_system(),
                CaptureSource::Microphone => self.language.recognize_unsupported_mic(),
            },
            Problem::NoDevice => self.language.recognize_no_device(),
            Problem::NothingHeard => match self.recognize.source {
                CaptureSource::System => self.language.recognize_nothing_playing(),
                CaptureSource::Microphone => self.language.recognize_nothing_heard(),
            },
            Problem::Offline => self.language.recognize_offline(),
            Problem::RateLimited(secs) => self.language.recognize_rate_limited(*secs),
            Problem::RecorderFailed => self.language.recognize_recorder_failed(),
        }
    }

    /// The dialog (None while closed).
    pub(crate) fn recognize_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, column, container, row, text};
        use iced::Fill;
        if !self.recognize.open {
            return None;
        }
        let r = &self.recognize;
        let header = row![
            text(self.language.recognize_song()).size(18).width(Fill),
            button(btn_icon("x", 16.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::Recognize(RecognizeMsg::Close))
                .padding(6),
        ]
        .align_y(iced::alignment::Vertical::Center);
        let sources = container(
            row![
                self.recognize_source_tab(CaptureSource::System),
                self.recognize_source_tab(CaptureSource::Microphone),
            ]
            .spacing(2),
        )
        .style(seg_group)
        .padding(4);
        let muted = |s: String| text(s).size(12).color(tk().text_muted);
        let again = |label: String, primary: bool| {
            button(pill_label(label))
                .style(if primary { accent_button } else { ghost_button })
                .on_press(Message::Recognize(RecognizeMsg::Start))
                .padding([12, 16])
                .height(iced::Length::Fixed(PILL_H))
        };
        let body: iced::Element<'_, Message> = match &r.phase {
            Phase::Idle => column![
                muted(
                    self.language
                        .recognize_hint(r.source == CaptureSource::Microphone)
                ),
                again(self.language.recognize_listen(), true),
            ]
            .spacing(12)
            .into(),
            Phase::Listening => {
                let mut col = column![
                    self.recognize_meter(),
                    text(self.language.recognize_listening()).size(14),
                    muted(
                        self.language
                            .recognize_hint(r.source == CaptureSource::Microphone)
                    ),
                ]
                .spacing(8);
                if r.paused_playback {
                    col = col.push(muted(self.language.recognize_paused_note()));
                }
                col.push(
                    button(pill_label(self.language.recognize_stop()))
                        .style(ghost_button)
                        .on_press(Message::Recognize(RecognizeMsg::Stop))
                        .padding([12, 16])
                        .height(iced::Length::Fixed(PILL_H)),
                )
                .into()
            }
            Phase::Done(Outcome::NoMatch) => column![
                text(self.language.recognize_no_match()).size(14),
                muted(self.language.recognize_no_match_hint()),
                again(self.language.recognize_listen_again(), true),
            ]
            .spacing(8)
            .into(),
            Phase::Done(Outcome::Failed(p)) => column![
                text(self.recognize_problem_text(p))
                    .size(13)
                    .color(tk().text),
                again(self.language.recognize_listen_again(), true),
            ]
            .spacing(10)
            .into(),
            // Found closes into a search; Cancelled lands on Idle.
            Phase::Done(Outcome::Found(_) | Outcome::Cancelled) => {
                again(self.language.recognize_listen(), true).into()
            }
        };
        let card: iced::Element<'_, Message> = container(
            column![
                header,
                sources,
                body,
                text(self.language.recognize_privacy())
                    .size(11)
                    .color(tk().text_muted),
            ]
            .spacing(16),
        )
        .style(card_bg)
        .padding(16)
        .width(iced::Length::Fixed(400.0))
        .into();
        Some(self.modal_frame(card, Message::Recognize(RecognizeMsg::Close)))
    }

    /// `ctl recognize` snapshot.
    pub(crate) fn control_recognize(&self) -> serde_json::Value {
        let r = &self.recognize;
        let (phase, detail) = match &r.phase {
            Phase::Idle | Phase::Done(Outcome::Found(_) | Outcome::Cancelled) => {
                ("idle", serde_json::Value::Null)
            }
            Phase::Listening => ("listening", serde_json::json!({ "secs": r.secs })),
            Phase::Done(Outcome::NoMatch) => ("no-match", serde_json::Value::Null),
            Phase::Done(Outcome::Failed(p)) => ("failed", serde_json::json!(format!("{p:?}"))),
        };
        serde_json::json!({
            "open": r.open,
            "source": r.source.as_str(),
            "phase": phase,
            "detail": detail,
            "last_heard": r.last_heard.as_ref().map(|h| serde_json::json!({
                "title": h.title, "artist": h.artist, "album": h.album,
            })),
        })
    }
}

/// Meter bar: accent, rounded.
fn meter_bar(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().accent)),
        border: iced::Border {
            radius: 3.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Run blocking work on its own thread and await it (None if it
/// panicked): opening a recorder can block briefly.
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
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn state() -> AppState {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("yutu-recognize-test-{}-{n}.db", std::process::id()));
        let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
        s.language = Language::English;
        s.update_checking = false;
        s.audio = None;
        s
    }

    fn heard() -> Heard {
        Heard {
            title: "Bohemian Rhapsody".into(),
            artist: "Queen".into(),
            album: Some("A Night At The Opera".into()),
            cover_url: None,
        }
    }

    /// A capture that plays `secs` of `make(i)` samples at 16 kHz.
    fn fake_capture(secs: f32, make: fn(usize) -> f32) -> capture::Capture {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let n = (secs * 16_000.0) as usize;
        for start in (0..n).step_by(320) {
            let chunk: Vec<f32> = (start..(start + 320).min(n)).map(make).collect();
            let _ = tx.send(CaptureEvent::Audio(chunk));
        }
        capture::Capture::from_channel(16_000, rx)
    }

    fn music(i: usize) -> f32 {
        let t = i as f32 / 16_000.0;
        let beat = if (t * 4.0).fract() < 0.5 { 1.0 } else { 0.3 };
        beat * 0.2 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
    }

    #[test]
    fn the_first_answer_ends_the_run() {
        let mut cap = fake_capture(16.0, music);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let asks = std::cell::Cell::new(0);
        let stop = AtomicBool::new(false);
        let outcome = rt().block_on(run_session(&mut cap, &stop, 1, &tx, |_| {
            asks.set(asks.get() + 1);
            let n = asks.get();
            async move {
                Ok(if n < 2 {
                    (Answer::NoMatch, Duration::from_secs(1))
                } else {
                    (Answer::Found(heard()), Duration::ZERO)
                })
            }
        }));
        assert_eq!(asks.get(), 2);
        assert_eq!(outcome, Outcome::Found(heard()));
    }

    #[test]
    fn silence_reads_as_nothing_playing_and_never_asks() {
        let mut cap = fake_capture(16.0, |_| 0.0);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let stop = AtomicBool::new(false);
        let outcome = rt().block_on(run_session(&mut cap, &stop, 1, &tx, |_| async {
            panic!("asked about silence")
        }));
        assert_eq!(outcome, Outcome::Failed(Problem::NothingHeard));
    }

    #[test]
    fn no_answer_in_time_is_no_match_and_offline_says_so() {
        let mut cap = fake_capture(16.0, music);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let stop = AtomicBool::new(false);
        let outcome = rt().block_on(run_session(&mut cap, &stop, 7, &tx, |_| async {
            Ok((Answer::NoMatch, Duration::ZERO))
        }));
        assert_eq!(outcome, Outcome::NoMatch);
        // The meter got progress along the way, tagged with the run.
        let mut progress = 0;
        while let Ok(m) = rx.try_recv() {
            assert!(matches!(m, RecognizeMsg::Progress { gen: 7, .. }));
            progress += 1;
        }
        assert!(progress > 10, "{progress}");

        let mut cap = fake_capture(16.0, music);
        let outcome = rt().block_on(run_session(&mut cap, &stop, 1, &tx, |_| async {
            Err(AskError::Network("down".into()))
        }));
        assert_eq!(outcome, Outcome::Failed(Problem::Offline));
    }

    #[test]
    fn rate_limits_and_stops_end_the_run() {
        let mut cap = fake_capture(16.0, music);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let stop = AtomicBool::new(false);
        let outcome = rt().block_on(run_session(&mut cap, &stop, 1, &tx, |_| async {
            Err(AskError::RateLimited(Duration::from_secs(30)))
        }));
        assert_eq!(outcome, Outcome::Failed(Problem::RateLimited(30)));
        let mut cap = fake_capture(16.0, music);
        stop.store(true, Ordering::SeqCst);
        let outcome = rt().block_on(run_session(&mut cap, &stop, 1, &tx, |_| async {
            panic!("asked after stop")
        }));
        assert_eq!(outcome, Outcome::Cancelled);
    }

    /// Live, end to end without the recorder: `YUTU_TEST_RECOGNIZE_FILE`
    /// (raw 16 kHz mono s16le of a known song, see yutu-core's
    /// `recognizes_a_known_clip_live`) goes through the real schedule
    /// and Shazam.
    #[test]
    #[ignore]
    fn recognizes_a_clip_through_the_run_live() {
        let path = std::env::var("YUTU_TEST_RECOGNIZE_FILE").expect("YUTU_TEST_RECOGNIZE_FILE");
        let raw = std::fs::read(path).unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        for chunk in raw.chunks(640) {
            let samples = chunk
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
                .collect();
            let _ = tx.send(CaptureEvent::Audio(samples));
        }
        drop(tx);
        let mut cap = capture::Capture::from_channel(16_000, rx);
        let (ptx, _prx) = tokio::sync::mpsc::unbounded_channel();
        let stop = AtomicBool::new(false);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let outcome = rt.block_on(run_session(&mut cap, &stop, 1, &ptx, |sig| async move {
            yutu_core::recognize::ask(&sig).await
        }));
        let Outcome::Found(heard) = outcome else {
            panic!("{outcome:?}");
        };
        eprintln!("{heard:?} -> search `{}`", heard_query(&heard));
    }

    #[test]
    fn a_found_song_closes_the_dialog_into_its_search() {
        let mut s = state();
        s.recognize.open = true;
        s.recognize.gen = 3;
        s.recognize.phase = Phase::Listening;
        let _ = s.update(Message::Recognize(RecognizeMsg::Finished {
            gen: 3,
            outcome: Outcome::Found(heard()),
        }));
        assert!(!s.recognize.open, "the dialog closes at once");
        assert_eq!(s.recognize.phase, Phase::Idle);
        assert!(!s.modal_open());
        assert_eq!(s.recognize.last_heard, Some(heard()));
        assert_eq!(heard_query(&heard()), "Queen Bohemian Rhapsody");
        assert_eq!(
            s.control_recognize()["last_heard"]["title"],
            "Bohemian Rhapsody"
        );
    }

    #[test]
    fn the_listen_button_opens_on_mouse_down() {
        // A focused search collapses on the mouse-down that unfocuses it,
        // sliding the button away before the release: the press itself
        // must open the dialog.
        let s = state();
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(26.0, 26.0),
            s.recognize_button(),
        );
        sim.point_at(iced::Point::new(13.0, 13.0));
        let press =
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
        let _ = sim.simulate([press]);
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::Recognize(RecognizeMsg::Open))),
            "mouse-down did not open: {msgs:?}"
        );
    }

    fn heard_ill_nino() -> Heard {
        Heard {
            title: "How Can I Live".into(),
            artist: "Ill Niño".into(),
            album: Some("Revolution Revolución".into()),
            cover_url: None,
        }
    }

    fn video(id: &str, title: &str, channel: &str) -> Track {
        Track {
            is_video: true,
            ..crate::app_tests::mk_track(id, title, channel)
        }
    }

    /// The search the screenshot showed: the artist's hit on top, the
    /// song asked for further down.
    fn ill_nino_bundle() -> crate::search::SearchBundle {
        use crate::app_tests::mk_track;
        use yutu_core::{SearchAll, SearchResults, TopHit, TopKind};
        let top = video("v-wca", "What Comes Around", "Ill Niño");
        let all_tracks = vec![
            top.clone(),
            mk_track("s-wca", "What Comes Around", "Ill Nino"),
            video(
                "v-sub",
                "How Can I Live - Ill Niño | Subtitulada en Es",
                "El Panita Triste",
            ),
            mk_track("s-gsu", "God Save Us (Live)", "Ill Niño"),
        ];
        crate::search::SearchBundle {
            all: SearchAll {
                top: Some(TopHit {
                    kind: TopKind::Video,
                    id: top.id.clone(),
                    title: top.title.clone(),
                    artist: top.artist.clone(),
                    thumbnail_url: None,
                    plays: None,
                }),
                tracks: all_tracks,
                ..SearchAll::default()
            },
            filtered: SearchResults {
                tracks: vec![
                    mk_track("s-wca", "What Comes Around", "Ill Nino"),
                    mk_track("s-gsu", "God Save Us (Live)", "Ill Niño"),
                    mk_track("s-hcil", "How Can I Live", "Ill Niño"),
                ],
                ..SearchResults::default()
            },
        }
    }

    #[test]
    fn the_found_song_tops_its_search() {
        let mut b = ill_nino_bundle();
        assert!(pin_heard(&heard_ill_nino(), &mut b));
        let top = b.all.top.as_ref().unwrap();
        assert_eq!(
            (top.id.as_str(), top.kind),
            ("s-hcil", yutu_core::TopKind::Song)
        );
        assert_eq!(b.filtered.tracks[0].id, "s-hcil");
        assert_eq!(b.filtered.tracks.len(), 3);
        assert_eq!(b.all.tracks[0].id, "s-hcil");
        let hero = crate::search::top_hero(&b.all);
        assert!(matches!(hero, Some(crate::search::SearchHit::Song(t)) if t.id == "s-hcil"));
    }

    #[test]
    fn a_found_song_with_no_good_match_keeps_the_server_order() {
        let mut b = ill_nino_bundle();
        b.filtered.tracks.retain(|t| t.id != "s-hcil");
        let before = b.clone();
        let heard = Heard {
            title: "Unknown Song".into(),
            ..heard_ill_nino()
        };
        assert!(!pin_heard(&heard, &mut b));
        assert_eq!((b.all, b.filtered), (before.all, before.filtered));
    }

    #[test]
    fn a_video_stands_in_when_the_song_has_no_song_row() {
        let mut b = ill_nino_bundle();
        b.filtered.tracks.retain(|t| t.id != "s-hcil");
        b.all.tracks.push(video(
            "v-hcil",
            "Ill Niño - How Can I Live (Official Video)",
            "IllNinoVEVO",
        ));
        assert!(pin_heard(&heard_ill_nino(), &mut b));
        let top = b.all.top.as_ref().unwrap();
        assert_eq!(
            (top.id.as_str(), top.kind),
            ("v-hcil", yutu_core::TopKind::Video)
        );
        // Videos stay off the Songs tab.
        assert!(b.filtered.tracks.iter().all(|t| !t.is_video));
    }

    #[test]
    fn only_the_found_songs_own_search_is_pinned() {
        let mut s = state();
        let _ = s.update(Message::Recognize(RecognizeMsg::Open));
        let gen = s.recognize.gen;
        let _ = s.update(Message::Recognize(RecognizeMsg::Finished {
            gen,
            outcome: Outcome::Found(heard_ill_nino()),
        }));
        let mut other = ill_nino_bundle();
        s.pin_recognized("ill nino", &mut other);
        assert_eq!(other.all.top.as_ref().unwrap().id, "v-wca");
        let mut own = ill_nino_bundle();
        s.pin_recognized("Ill Niño How Can I Live", &mut own);
        assert_eq!(own.all.top.as_ref().unwrap().id, "s-hcil");
    }

    /// Live: a real search for what the service named puts the song on
    /// top (`YUTU_TEST_RECOGNIZE_ARTIST` / `_TITLE`, default the case
    /// where the artist's hit outranked the song).
    #[test]
    #[ignore = "network"]
    fn the_found_song_tops_a_live_search_live() {
        let heard = Heard {
            title: std::env::var("YUTU_TEST_RECOGNIZE_TITLE")
                .unwrap_or_else(|_| "How Can I Live".into()),
            artist: std::env::var("YUTU_TEST_RECOGNIZE_ARTIST")
                .unwrap_or_else(|_| "Ill Niño".into()),
            album: None,
            cover_url: None,
        };
        let query = heard_query(&heard);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut bundle = *rt
            .block_on(crate::search::live_search(&query))
            .expect("search");
        let server_top = bundle.all.top.clone();
        assert!(pin_heard(&heard, &mut bundle), "no match for {query}");
        let top = bundle.all.top.unwrap();
        eprintln!(
            "server top {server_top:?}\npinned {} {} {}",
            top.id, top.title, top.artist
        );
        assert!(top
            .title
            .to_lowercase()
            .contains(&heard.title.to_lowercase()));
    }

    #[test]
    fn stale_runs_change_nothing() {
        let mut s = state();
        s.recognize.open = true;
        s.recognize.gen = 5;
        s.recognize.phase = Phase::Listening;
        let _ = s.update(Message::Recognize(RecognizeMsg::Finished {
            gen: 4,
            outcome: Outcome::NoMatch,
        }));
        assert_eq!(s.recognize.phase, Phase::Listening);
        let _ = s.update(Message::Recognize(RecognizeMsg::Progress {
            gen: 4,
            secs: 9.0,
            level: 1.0,
        }));
        assert_eq!(s.recognize.secs, 0.0);
        let _ = s.update(Message::Recognize(RecognizeMsg::Progress {
            gen: 5,
            secs: 2.0,
            level: 0.5,
        }));
        assert_eq!(s.recognize.secs, 2.0);
        assert_eq!(s.recognize.levels.len(), 1);
    }

    #[test]
    fn closing_stops_listening_and_resumes_our_playback() {
        let mut s = state();
        s.recognize.open = true;
        s.recognize.phase = Phase::Listening;
        let stop = Arc::new(AtomicBool::new(false));
        s.recognize.stop = Some(stop.clone());
        let _ = s.update(Message::CloseContext);
        assert!(!s.recognize.open, "Esc closes the dialog");
        assert!(stop.load(Ordering::SeqCst), "the recorder is told to stop");
        assert_eq!(s.recognize.phase, Phase::Idle);
        assert!(!s.modal_open());
    }

    #[test]
    fn source_pick_is_saved_and_dialog_text_covers_every_phase() {
        let mut s = state();
        s.recognize.open = true;
        let _ = s.update(Message::Recognize(RecognizeMsg::SetSource(
            CaptureSource::Microphone,
        )));
        assert_eq!(s.recognize.source, CaptureSource::Microphone);
        let store = LibraryStore::open(&s.library_path).unwrap();
        assert_eq!(
            store.get_pref("recognize_source").unwrap().as_deref(),
            Some("mic")
        );
        for phase in [
            Phase::Idle,
            Phase::Listening,
            Phase::Done(Outcome::NoMatch),
            Phase::Done(Outcome::Failed(Problem::Unsupported)),
            Phase::Done(Outcome::Failed(Problem::RateLimited(20))),
        ] {
            s.recognize.phase = phase;
            assert!(s.recognize_dialog().is_some());
            assert!(s.control_recognize()["phase"].is_string());
        }
        assert!(s.language.recognize_rate_limited(20).contains("20"));
    }
}
