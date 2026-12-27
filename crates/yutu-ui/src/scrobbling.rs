//! yutu-ui scrobbling: ListenBrainz.
//!
//! Rules:
//! - Listening is counted per load on Tick (`scrobble_tick`), with the
//!   same gate as the YouTube Music play report: only while audio plays
//!   (heard, not paused, not loading, no seek drag), so seeks never add
//!   time. New loads reset it (`reset_scrobble`), so every play path
//!   (click, Next, auto-advance, autoplay, repeat, albums) counts.
//! - "Now playing" goes out once per load when audio is first heard.
//! - The listen goes out once per load when `yutu_core::should_scrobble`
//!   passes (half the song or 4 minutes, songs over 30 s), stamped with
//!   the time the song started.
//! - The user token lives in the keychain and is never logged; failures
//!   reach the status line and log, now-playing failures only the log.

#[allow(unused_imports)]
use super::*;
use yutu_core::Track;

impl AppState {
    /// New load: listening, now playing and the scrobble start over.
    pub(crate) fn reset_scrobble(&mut self) {
        self.scrobble_listened = 0.0;
        self.scrobble_started_at = None;
        self.scrobble_sent = false;
        self.now_playing_sent = false;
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
        if yutu_core::should_scrobble(self.audio_duration(), self.scrobble_listened) {
            // Due once per load, whether or not it is sent.
            self.scrobble_sent = true;
            if self.scrobble_enabled {
                tasks.push(self.scrobble_task(&track, started_at));
            }
        }
        iced::Task::batch(tasks)
    }

    /// Something worth sending: a token and a named song.
    #[cfg(feature = "submit")]
    fn can_submit(&self, track: &Track) -> bool {
        self.listenbrainz_ready()
            && !yutu_core::clean_artist(&track.artist).is_empty()
            && !track.title.trim().is_empty()
    }

    #[cfg(feature = "submit")]
    fn now_playing_task(&self, track: &Track) -> iced::Task<Message> {
        if !self.can_submit(track) {
            return iced::Task::none();
        }
        let payload = yutu_core::build_playing_now_payload(
            &track.artist,
            &track.title,
            track.album.as_deref(),
        );
        let token = self.scrobble_lb_token.clone();
        iced::Task::perform(
            async move { yutu_core::submit_listenbrainz_listen(&payload, &token).await },
            |result| Message::NowPlayingSubmitted {
                target: "ListenBrainz".into(),
                result,
            },
        )
    }

    #[cfg(not(feature = "submit"))]
    fn now_playing_task(&self, _track: &Track) -> iced::Task<Message> {
        iced::Task::none()
    }

    #[cfg(feature = "submit")]
    fn scrobble_task(&self, track: &Track, started_at: i64) -> iced::Task<Message> {
        if !self.can_submit(track) {
            return iced::Task::none();
        }
        let payload = yutu_core::build_listen_payload(
            &track.artist,
            &track.title,
            track.album.as_deref(),
            started_at,
        );
        let token = self.scrobble_lb_token.clone();
        iced::Task::perform(
            async move { yutu_core::submit_listenbrainz_listen(&payload, &token).await },
            |result| Message::ScrobbleSubmitted {
                target: "ListenBrainz".into(),
                result,
            },
        )
    }

    #[cfg(not(feature = "submit"))]
    fn scrobble_task(&self, _track: &Track, _started_at: i64) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// `Message::NowPlayingSubmitted`: log only.
    pub(crate) fn on_now_playing_submitted(&mut self, target: &str, result: Result<(), String>) {
        if let Err(e) = result {
            yutu_core::app_log::warn("yutu-scrobble", format!("{target} now playing: {e}"));
        }
    }
}
