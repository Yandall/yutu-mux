//! Recognize song: the search bar's listen button names the song that
//! is playing (on this computer, or near the microphone) and finds it
//! on YouTube Music.
//!
//! The work is elsewhere: recording in `yutu_player::capture`, the
//! fingerprint, the ask schedule and Shazam's answer in
//! `yutu_core::recognize`, the YouTube Music lookup in
//! `song_match::resolve_foreign` (songs first, like link imports). This
//! module runs them as one task and shows the dialog. Our own playback
//! pauses while listening (it would drown what we want to hear) and
//! resumes after.

#[allow(unused_imports)]
use super::*;
use crate::row_button::row_button;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use yutu_core::recognize::{Answer, AskError, Heard, Session};
use yutu_core::{LibraryStore, Track};
use yutu_player::capture::{self, CaptureError, CaptureEvent, CaptureSource};

/// Meter bars in the dialog.
const METER_BARS: usize = 24;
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
    /// The service named it; `track` is the YouTube Music match.
    Found {
        heard: Heard,
        track: Option<Box<Track>>,
    },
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
    /// The service named it; looking it up on YouTube Music.
    LookingUp(Heard),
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
}

impl RecognizeUi {
    pub(crate) fn listening(&self) -> bool {
        matches!(self.phase, Phase::Listening | Phase::LookingUp(_))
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
    Progress {
        gen: u64,
        secs: f32,
        level: f32,
    },
    Heard {
        gen: u64,
        heard: Heard,
    },
    Finished {
        gen: u64,
        outcome: Outcome,
    },
    /// Search YouTube Music for what was heard (closes the dialog).
    SearchHeard,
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
                    return Outcome::Found { heard, track: None };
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

/// The YouTube Music song for what the service named (songs first, a
/// video when no song release matches; `None` under the match bar).
async fn look_up(heard: Heard) -> Option<Track> {
    let row = yutu_core::playlist_sources::ForeignTrack {
        title: heard.title,
        artist: heard.artist,
        album: heard.album,
        duration_secs: 0,
    };
    let auth = AppState::session_search_auth();
    let (found, _) = yutu_core::song_match::resolve_foreign(vec![row], &auth, |_, _| {}).await;
    found.into_iter().next()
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
        let work = iced::Task::perform(
            async move {
                let outcome = listen(source, stop, gen, tx.clone()).await;
                // The name first (the dialog shows it while the YouTube
                // Music search runs), then the match.
                match outcome {
                    Outcome::Found { heard, .. } => {
                        let _ = tx.send(RecognizeMsg::Heard {
                            gen,
                            heard: heard.clone(),
                        });
                        let track = look_up(heard.clone()).await.map(Box::new);
                        Outcome::Found { heard, track }
                    }
                    other => other,
                }
            },
            move |outcome| Message::Recognize(RecognizeMsg::Finished { gen, outcome }),
        );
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
            RecognizeMsg::Heard { gen, heard } => {
                if gen == self.recognize.gen && self.recognize.phase == Phase::Listening {
                    self.recognize.stop = None;
                    self.recognize.phase = Phase::LookingUp(heard);
                    self.recognize_resume();
                }
            }
            RecognizeMsg::Finished { gen, outcome } => {
                if gen != self.recognize.gen || !self.recognize.listening() {
                    return iced::Task::none();
                }
                self.recognize.stop = None;
                self.recognize_resume();
                if let Outcome::Failed(p) = &outcome {
                    yutu_core::app_log::info("recognize", format_args!("no song: {p:?}"));
                }
                let mut tasks = Vec::new();
                let outcome = match outcome {
                    Outcome::Found {
                        heard,
                        track: Some(t),
                    } => {
                        let t = self
                            .register_tracks(vec![*t])
                            .into_iter()
                            .next()
                            .expect("one track in, one out");
                        tasks.extend(self.artwork_tasks(std::slice::from_ref(&t)));
                        Outcome::Found {
                            heard,
                            track: Some(Box::new(t)),
                        }
                    }
                    other => other,
                };
                self.recognize.phase = if outcome == Outcome::Cancelled {
                    Phase::Idle
                } else {
                    Phase::Done(outcome)
                };
                return iced::Task::batch(tasks);
            }
            RecognizeMsg::SearchHeard => {
                let heard = match &self.recognize.phase {
                    Phase::Done(Outcome::Found { heard, .. }) | Phase::LookingUp(heard) => {
                        heard.clone()
                    }
                    _ => return iced::Task::none(),
                };
                self.recognize_halt();
                self.recognize.open = false;
                return iced::Task::batch([
                    iced::Task::done(Message::SearchChanged(heard_query(&heard))),
                    iced::Task::done(Message::SearchStay),
                ]);
            }
        }
        iced::Task::none()
    }

    /// The found song, when the dialog shows one.
    pub(crate) fn recognized_track(&self) -> Option<&Track> {
        match &self.recognize.phase {
            Phase::Done(Outcome::Found { track: Some(t), .. }) => Some(&**t),
            _ => None,
        }
    }

    /// Search bar listen button: accent glyph while a run is live.
    pub(crate) fn recognize_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, text, tooltip};
        let color = if self.recognize.listening() {
            tk().accent
        } else {
            tk().text
        };
        tooltip(
            button(btn_icon("audio-lines", 14.0, color))
                .style(icon_hover)
                .on_press(Message::Recognize(RecognizeMsg::Open))
                .padding(6),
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
        let color = if active { tk().on_accent } else { tk().text };
        button(
            row![
                btn_icon(glyph, 14.0, color),
                btn_text(label, 12).color(color)
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(if active { accent_button } else { ghost_button })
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
                    .width(iced::Length::Fixed(5.0))
                    .height(iced::Length::Fixed(h))
                    .into()
            });
        container(
            row(bars)
                .spacing(4)
                .align_y(iced::alignment::Vertical::Center),
        )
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

    /// The found song: art and title both play it (the app-wide row
    /// rule), right-click opens the song menu.
    fn recognize_song_row<'a>(&'a self, t: &'a Track) -> iced::Element<'a, Message> {
        use iced::widget::{container, mouse_area, row};
        use iced::Fill;
        let hover_id = track_hover_key("recognize", &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        mouse_area(
            container(
                row![
                    self.art_play_button(t, hovered, Message::PlayNow(t.id.clone())),
                    row_button(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t)
                    ))
                    .style(row_click)
                    .on_press(Message::PlayNow(t.id.clone()))
                    .padding(3)
                    .width(Fill),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(TRACK_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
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
        let sources = row![
            self.recognize_source_tab(CaptureSource::System),
            self.recognize_source_tab(CaptureSource::Microphone),
        ]
        .spacing(8);
        let muted = |s: String| text(s).size(12).color(tk().text_muted);
        let again = |label: String, primary: bool| {
            button(btn_text(label, 12))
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
                    text(self.language.recognize_listening(r.secs as u64)).size(14),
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
                    button(btn_text(self.language.recognize_stop(), 12))
                        .style(ghost_button)
                        .on_press(Message::Recognize(RecognizeMsg::Stop))
                        .padding([12, 16])
                        .height(iced::Length::Fixed(PILL_H)),
                )
                .into()
            }
            Phase::LookingUp(h) => row![
                Self::spinner_frame(self.spin_frame, 16.0, tk().text_muted),
                column![
                    text(h.title.clone()).size(14),
                    muted(self.language.recognize_looking_up(&h.artist)),
                ]
                .spacing(2),
            ]
            .spacing(10)
            .align_y(iced::alignment::Vertical::Center)
            .into(),
            Phase::Done(Outcome::Found {
                track: Some(t),
                heard,
            }) => column![
                self.recognize_song_row(t),
                muted(
                    self.language
                        .recognize_heard_as(&heard.title, &heard.artist)
                ),
                row![
                    again(self.language.recognize_listen_again(), false),
                    button(btn_text(self.language.recognize_search(), 12))
                        .style(ghost_button)
                        .on_press(Message::Recognize(RecognizeMsg::SearchHeard))
                        .padding([12, 16])
                        .height(iced::Length::Fixed(PILL_H)),
                ]
                .spacing(8),
            ]
            .spacing(10)
            .into(),
            Phase::Done(Outcome::Found { track: None, heard }) => column![
                row![
                    self.art_thumb(None, ROW_ART),
                    column![
                        text(heard.title.clone()).size(14),
                        muted(heard.artist.clone()),
                    ]
                    .spacing(2),
                ]
                .spacing(10)
                .align_y(iced::alignment::Vertical::Center),
                muted(self.language.recognize_not_on_ytm()),
                row![
                    button(btn_text(self.language.recognize_search(), 12))
                        .style(accent_button)
                        .on_press(Message::Recognize(RecognizeMsg::SearchHeard))
                        .padding([12, 16])
                        .height(iced::Length::Fixed(PILL_H)),
                    again(self.language.recognize_listen_again(), false),
                ]
                .spacing(8),
            ]
            .spacing(10)
            .into(),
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
            Phase::Done(Outcome::Cancelled) => again(self.language.recognize_listen(), true).into(),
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
            .spacing(14),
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
        let (phase, extra) = match &r.phase {
            Phase::Idle => ("idle", serde_json::Value::Null),
            Phase::Listening => ("listening", serde_json::json!({ "secs": r.secs })),
            Phase::LookingUp(h) => ("looking-up", heard_json(h)),
            Phase::Done(Outcome::Found { heard, track }) => (
                "found",
                serde_json::json!({
                    "heard": heard_json(heard),
                    "track": track.as_ref().map(|t| serde_json::json!({
                        "id": t.id, "title": t.title, "artist": t.artist,
                    })),
                }),
            ),
            Phase::Done(Outcome::NoMatch) => ("no-match", serde_json::Value::Null),
            Phase::Done(Outcome::Failed(p)) => ("failed", serde_json::json!(format!("{p:?}"))),
            Phase::Done(Outcome::Cancelled) => ("idle", serde_json::Value::Null),
        };
        serde_json::json!({
            "open": r.open,
            "source": r.source.as_str(),
            "phase": phase,
            "detail": extra,
        })
    }
}

fn heard_json(h: &Heard) -> serde_json::Value {
    serde_json::json!({ "title": h.title, "artist": h.artist, "album": h.album })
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

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            title: "Bohemian Rhapsody".into(),
            artist: "Queen".into(),
            album: None,
            album_id: None,
            duration_secs: 355,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        }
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
        assert_eq!(
            outcome,
            Outcome::Found {
                heard: heard(),
                track: None
            }
        );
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
    /// `recognizes_a_known_clip_live`) goes through the real schedule,
    /// Shazam and the YouTube Music lookup.
    #[test]
    #[ignore]
    fn recognizes_a_clip_and_finds_it_on_youtube_music_live() {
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
        let Outcome::Found { heard, .. } = outcome else {
            panic!("{outcome:?}");
        };
        let track = rt.block_on(look_up(heard.clone()));
        eprintln!("{heard:?} -> {track:?}");
        let track = track.expect("a YouTube Music match");
        assert!(!track.is_video, "a song, not a video: {track:?}");
    }

    #[test]
    fn a_found_song_shows_and_plays_from_the_dialog() {
        let mut s = state();
        s.recognize.open = true;
        s.recognize.gen = 3;
        s.recognize.phase = Phase::Listening;
        let _ = s.update(Message::Recognize(RecognizeMsg::Heard {
            gen: 3,
            heard: heard(),
        }));
        assert!(matches!(s.recognize.phase, Phase::LookingUp(_)));
        let _ = s.update(Message::Recognize(RecognizeMsg::Finished {
            gen: 3,
            outcome: Outcome::Found {
                heard: heard(),
                track: Some(Box::new(track("bohemian"))),
            },
        }));
        assert_eq!(
            s.recognized_track().map(|t| t.id.as_str()),
            Some("bohemian")
        );
        assert!(s.recognize_dialog().is_some());
        // Registered, so the row's click plays it like any search row.
        assert!(s.find_track("bohemian").is_some());
        let _ = s.update(Message::PlayNow("bohemian".into()));
        assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("bohemian"));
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
    fn search_instead_runs_a_search_for_what_was_heard() {
        let mut s = state();
        s.recognize.open = true;
        s.recognize.phase = Phase::Done(Outcome::Found {
            heard: heard(),
            track: None,
        });
        let _ = s.update(Message::Recognize(RecognizeMsg::SearchHeard));
        assert!(!s.recognize.open);
        assert_eq!(heard_query(&heard()), "Queen Bohemian Rhapsody");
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
            Phase::LookingUp(heard()),
            Phase::Done(Outcome::NoMatch),
            Phase::Done(Outcome::Failed(Problem::Unsupported)),
            Phase::Done(Outcome::Failed(Problem::RateLimited(20))),
            Phase::Done(Outcome::Found {
                heard: heard(),
                track: None,
            }),
        ] {
            s.recognize.phase = phase;
            assert!(s.recognize_dialog().is_some());
            assert!(s.control_recognize()["phase"].is_string());
        }
        assert!(s.language.recognize_rate_limited(20).contains("20"));
    }
}
