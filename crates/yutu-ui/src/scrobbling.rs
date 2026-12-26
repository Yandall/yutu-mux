//! yutu-ui scrobbling: Last.fm and ListenBrainz.
//!
//! Rules:
//! - Listening is counted per load on Tick (`scrobble_tick`), with the
//!   same gate as the YouTube Music play report: only while audio plays
//!   (heard, not paused, not loading, no seek drag), so seeks never add
//!   time. New loads reset it (`reset_scrobble`), so every play path
//!   (click, Next, auto-advance, autoplay, repeat, albums) counts.
//! - "Now playing" goes out once per load when audio is first heard.
//! - The scrobble goes out once per load when `yutu_core::should_scrobble`
//!   passes (half the song or 4 minutes, songs over 30 s), stamped with
//!   the time the song started.
//! - Last.fm needs the app's API key and shared secret (typed in
//!   Settings) plus a session key, which "Connect Last.fm" fetches:
//!   `auth.getToken`, the approval page in the browser, then
//!   `auth.getSession` polled every few seconds until approved or
//!   `CONNECT_TIMEOUT` passes. Changing the API key drops the session.
//! - Submits never log secrets; failures reach the status line and log,
//!   now-playing failures only the log.

#[allow(unused_imports)]
use super::*;
use yutu_core::{LibraryStore, Track};

/// How long "Connect Last.fm" waits for the browser approval.
pub(crate) const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
/// Pause between `auth.getSession` polls while waiting.
pub(crate) const CONNECT_POLL: std::time::Duration = std::time::Duration::from_secs(3);

/// "Connect Last.fm" progress.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum LastfmConnect {
    #[default]
    Idle,
    /// Asking Last.fm for a token.
    Starting,
    /// The approval page is open; polling for the session.
    Waiting {
        token: String,
        since: std::time::Instant,
        next_poll: std::time::Instant,
        polling: bool,
    },
}

impl AppState {
    /// New load: listening, now playing and the scrobble start over.
    pub(crate) fn reset_scrobble(&mut self) {
        self.scrobble_listened = 0.0;
        self.scrobble_started_at = None;
        self.scrobble_sent = false;
        self.now_playing_sent = false;
    }

    /// True when Last.fm has everything a submit needs.
    pub(crate) fn lastfm_ready(&self) -> bool {
        !(self.scrobble_fm_key.trim().is_empty()
            || self.scrobble_fm_secret.trim().is_empty()
            || self.scrobble_fm_sk.trim().is_empty())
    }

    /// True when ListenBrainz has a token.
    pub(crate) fn listenbrainz_ready(&self) -> bool {
        !self.scrobble_lb_token.trim().is_empty()
    }

    /// Tick: count `dt` of real playback, announce the song once heard
    /// and scrobble it once due.
    pub(crate) fn scrobble_tick(&mut self, dt: f64) -> iced::Task<Message> {
        if self.scrobble_sent
            || self.paused
            || !self.heard_audio
            || self.loading_track.is_some()
            || self.seek_drag.is_some()
        {
            return iced::Task::none();
        }
        let Some(track) = self.queue.current().cloned() else {
            return iced::Task::none();
        };
        let started_at = *self
            .scrobble_started_at
            .get_or_insert_with(|| now_unix() - dt.round() as i64);
        self.scrobble_listened += dt;
        let mut tasks = Vec::new();
        if self.scrobble_enabled && !self.now_playing_sent {
            self.now_playing_sent = true;
            tasks.push(self.now_playing_task(&track));
        }
        let length = self.audio_duration();
        if yutu_core::should_scrobble(length, self.scrobble_listened) {
            // Due once per load, whether or not it is sent.
            self.scrobble_sent = true;
            if self.scrobble_enabled {
                tasks.push(self.scrobble_task(&track, started_at, length));
            }
        }
        iced::Task::batch(tasks)
    }

    /// The play as the scrobble services see it.
    #[cfg(feature = "submit")]
    fn scrobble_for(track: &Track, started_at: i64, length: f64) -> yutu_core::Scrobble {
        let length = if length > 0.0 {
            length.round() as u32
        } else {
            track.duration_secs
        };
        yutu_core::Scrobble::new(
            &track.artist,
            &track.title,
            started_at,
            track.album.as_deref(),
        )
        .with_duration(length)
    }

    #[cfg(feature = "submit")]
    fn now_playing_task(&self, track: &Track) -> iced::Task<Message> {
        let play = Self::scrobble_for(track, 0, self.audio_duration());
        if play.artist.is_empty() || play.track.is_empty() {
            return iced::Task::none();
        }
        let mut tasks = Vec::new();
        if self.listenbrainz_ready() {
            let payload = yutu_core::build_playing_now_payload(
                &play.artist,
                &play.track,
                play.album.as_deref(),
            );
            let token = self.scrobble_lb_token.clone();
            tasks.push(iced::Task::perform(
                async move { yutu_core::submit_listenbrainz_listen(&payload, &token).await },
                |result| Message::NowPlayingSubmitted {
                    target: "ListenBrainz".into(),
                    result,
                },
            ));
        }
        if self.lastfm_ready() {
            let params = yutu_core::build_now_playing_params(
                &play,
                &self.scrobble_fm_key,
                &self.scrobble_fm_sk,
                &self.scrobble_fm_secret,
            );
            tasks.push(iced::Task::perform(
                async move { yutu_core::submit_lastfm_now_playing(&params).await },
                |result| Message::NowPlayingSubmitted {
                    target: "Last.fm".into(),
                    result,
                },
            ));
        }
        iced::Task::batch(tasks)
    }

    #[cfg(not(feature = "submit"))]
    fn now_playing_task(&self, _track: &Track) -> iced::Task<Message> {
        iced::Task::none()
    }

    #[cfg(feature = "submit")]
    fn scrobble_task(&self, track: &Track, started_at: i64, length: f64) -> iced::Task<Message> {
        let play = Self::scrobble_for(track, started_at, length);
        if play.artist.is_empty() || play.track.is_empty() {
            return iced::Task::none();
        }
        let mut tasks = Vec::new();
        if self.listenbrainz_ready() {
            let payload = yutu_core::build_listen_payload(
                &play.artist,
                &play.track,
                play.album.as_deref(),
                started_at,
            );
            let token = self.scrobble_lb_token.clone();
            tasks.push(iced::Task::perform(
                async move { yutu_core::submit_listenbrainz_listen(&payload, &token).await },
                |result| Message::ScrobbleSubmitted {
                    target: "ListenBrainz".into(),
                    result,
                },
            ));
        }
        if self.lastfm_ready() {
            let params = yutu_core::build_scrobble_params(
                &play,
                &self.scrobble_fm_key,
                &self.scrobble_fm_sk,
                &self.scrobble_fm_secret,
            );
            tasks.push(iced::Task::perform(
                async move { yutu_core::submit_lastfm_scrobble(&params).await },
                |result| Message::ScrobbleSubmitted {
                    target: "Last.fm".into(),
                    result,
                },
            ));
        }
        iced::Task::batch(tasks)
    }

    #[cfg(not(feature = "submit"))]
    fn scrobble_task(&self, _track: &Track, _started_at: i64, _length: f64) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// `Message::NowPlayingSubmitted`: log only.
    pub(crate) fn on_now_playing_submitted(&mut self, target: &str, result: Result<(), String>) {
        if let Err(e) = result {
            yutu_core::app_log::warn("yutu-scrobble", format!("{target} now playing: {e}"));
        }
    }

    /// `Message::LastfmConnect`: ask for a token (needs the API key and
    /// shared secret).
    pub(crate) fn lastfm_connect(&mut self) -> iced::Task<Message> {
        if self.scrobble_fm_key.trim().is_empty() || self.scrobble_fm_secret.trim().is_empty() {
            self.status = self.language.lastfm_needs_keys();
            return iced::Task::none();
        }
        if self.lastfm_connect != LastfmConnect::Idle {
            return iced::Task::none();
        }
        self.lastfm_connect = LastfmConnect::Starting;
        self.lastfm_token_task()
    }

    #[cfg(feature = "submit")]
    fn lastfm_token_task(&self) -> iced::Task<Message> {
        let key = self.scrobble_fm_key.clone();
        let secret = self.scrobble_fm_secret.clone();
        iced::Task::perform(
            async move { yutu_core::lastfm_get_token(&key, &secret).await },
            Message::LastfmTokenReady,
        )
    }

    #[cfg(not(feature = "submit"))]
    fn lastfm_token_task(&self) -> iced::Task<Message> {
        iced::Task::done(Message::LastfmTokenReady(Err(
            "built without the submit feature".into(),
        )))
    }

    /// `Message::LastfmTokenReady`: open the approval page and start
    /// polling, or report the failure.
    pub(crate) fn on_lastfm_token(
        &mut self,
        result: Result<String, String>,
    ) -> iced::Task<Message> {
        if self.lastfm_connect != LastfmConnect::Starting {
            return iced::Task::none();
        }
        match result {
            Ok(token) => {
                let url = yutu_core::lastfm_auth_url(&self.scrobble_fm_key, &token);
                let now = std::time::Instant::now();
                self.lastfm_connect = LastfmConnect::Waiting {
                    token,
                    since: now,
                    next_poll: now + CONNECT_POLL,
                    polling: false,
                };
                iced::Task::done(Message::OpenUrl(url))
            }
            Err(e) => {
                self.lastfm_connect_failed(e);
                iced::Task::none()
            }
        }
    }

    fn lastfm_connect_failed(&mut self, e: String) {
        self.lastfm_connect = LastfmConnect::Idle;
        yutu_core::app_log::warn("yutu-scrobble", format!("Last.fm connect: {e}"));
        self.status = self.failure_line(self.language.fail_lastfm_connect(), e);
    }

    /// Tick: poll for the session while the approval page is open.
    pub(crate) fn lastfm_connect_tick(&mut self, now: std::time::Instant) -> iced::Task<Message> {
        let LastfmConnect::Waiting {
            token,
            since,
            next_poll,
            polling,
        } = &mut self.lastfm_connect
        else {
            return iced::Task::none();
        };
        if *polling || now < *next_poll {
            return iced::Task::none();
        }
        if now.duration_since(*since) >= CONNECT_TIMEOUT {
            self.lastfm_connect_failed("approval timed out".into());
            return iced::Task::none();
        }
        *polling = true;
        let token = token.clone();
        self.lastfm_session_task(token)
    }

    #[cfg(feature = "submit")]
    fn lastfm_session_task(&self, token: String) -> iced::Task<Message> {
        let key = self.scrobble_fm_key.clone();
        let secret = self.scrobble_fm_secret.clone();
        iced::Task::perform(
            async move {
                let result = yutu_core::lastfm_get_session(&key, &secret, &token).await;
                (token, result)
            },
            |(token, result)| Message::LastfmSessionPolled { token, result },
        )
    }

    #[cfg(not(feature = "submit"))]
    fn lastfm_session_task(&self, _token: String) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// `Message::LastfmSessionPolled`: keep the session, keep waiting,
    /// or give up.
    pub(crate) fn on_lastfm_session(
        &mut self,
        token: &str,
        result: Result<Option<yutu_core::LastfmSession>, String>,
    ) {
        let LastfmConnect::Waiting {
            token: waiting,
            next_poll,
            polling,
            ..
        } = &mut self.lastfm_connect
        else {
            return;
        };
        if waiting != token {
            return;
        }
        match result {
            Ok(None) => {
                *polling = false;
                *next_poll = std::time::Instant::now() + CONNECT_POLL;
            }
            Ok(Some(session)) => {
                self.lastfm_connect = LastfmConnect::Idle;
                self.scrobble_fm_sk = session.key;
                self.set_scrobble_user(session.name);
                self.persist_scrobble_secrets();
                self.status = self.language.lastfm_connected(&self.scrobble_user);
            }
            Err(e) => self.lastfm_connect_failed(e),
        }
    }

    /// `Message::LastfmDisconnect`: forget the session key and username.
    pub(crate) fn lastfm_disconnect(&mut self) {
        self.lastfm_connect = LastfmConnect::Idle;
        if self.scrobble_fm_sk.is_empty() && self.scrobble_user.is_empty() {
            return;
        }
        self.scrobble_fm_sk.clear();
        self.set_scrobble_user(String::new());
        self.persist_scrobble_secrets();
    }

    /// The connected Last.fm username (a pref, so it survives restarts).
    pub(crate) fn set_scrobble_user(&mut self, user: String) {
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("scrobble_user", &user);
        }
        self.scrobble_user = user;
    }

    /// `Message::ScrobbleFmKeyChanged`: a session belongs to one API key,
    /// so a different key drops it.
    pub(crate) fn set_lastfm_key(&mut self, key: String) {
        if key.trim() != self.scrobble_fm_key.trim() && !self.scrobble_fm_sk.is_empty() {
            self.scrobble_fm_sk.clear();
            self.set_scrobble_user(String::new());
        }
        if key.trim() != self.scrobble_fm_key.trim() {
            self.lastfm_connect = LastfmConnect::Idle;
        }
        self.scrobble_fm_key = key;
    }
}
