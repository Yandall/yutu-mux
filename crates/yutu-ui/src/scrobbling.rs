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
//! - Likes and dislikes become ListenBrainz love (1) and hate (-1);
//!   removing either clears it (0). Sent only when the user likes or
//!   dislikes, and when a liked or disliked song starts playing (once per
//!   song and score per session): never a bulk backfill. The song is
//!   named by the `recording_msid` its now-playing reply returned, else
//!   matched by artist and title; no match is skipped (logged).
//! - The user token lives in the keychain and is never logged; scrobble
//!   failures reach the status line and log, now-playing and love/hate
//!   failures only the log.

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
        let track_id = track.id.clone();
        iced::Task::perform(
            async move { yutu_core::submit_listenbrainz_playing_now(&payload, &token).await },
            move |result| Message::ListenBrainzNowPlaying {
                track_id: track_id.clone(),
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

    /// ListenBrainz score for a song: love a like, hate a dislike.
    pub(crate) fn lb_score(&self, id: &str) -> i8 {
        if self.liked.contains(id) {
            1
        } else if self.disliked.contains(id) {
            -1
        } else {
            0
        }
    }

    /// Like / Dislike: send the song's new score.
    pub(crate) fn lb_feedback_on_action(&mut self, id: &str) -> iced::Task<Message> {
        let score = self.lb_score(id);
        self.lb_feedback_task(id, score)
    }

    /// `Message::ListenBrainzNowPlaying`: keep the msid, then send the
    /// song's love/hate if it has one not sent yet this session.
    pub(crate) fn on_lb_now_playing(
        &mut self,
        track_id: String,
        result: Result<Option<String>, String>,
    ) -> iced::Task<Message> {
        match result {
            Ok(msid) => {
                if let Some(msid) = msid {
                    // Session cache, bounded for very long sessions.
                    if self.lb_msids.len() >= 500 {
                        self.lb_msids.clear();
                    }
                    self.lb_msids.insert(track_id.clone(), msid);
                }
                let score = self.lb_score(&track_id);
                if score == 0 {
                    return iced::Task::none();
                }
                self.lb_feedback_task(&track_id, score)
            }
            Err(e) => {
                yutu_core::app_log::warn("yutu-scrobble", format!("ListenBrainz now playing: {e}"));
                iced::Task::none()
            }
        }
    }

    /// One love/hate/clear, skipped when scrobbling is off, the token is
    /// missing, this score already went out this session, or the song
    /// can be named neither by msid nor by artist and title.
    fn lb_feedback_task(&mut self, id: &str, score: i8) -> iced::Task<Message> {
        if !(self.scrobble_enabled && self.listenbrainz_ready()) {
            return iced::Task::none();
        }
        if self.lb_feedback.get(id) == Some(&score) {
            return iced::Task::none();
        }
        let msid = self.lb_msids.get(id).cloned();
        let track = self.find_track(id);
        let named = track
            .as_ref()
            .is_some_and(|t| !t.artist.trim().is_empty() && !t.title.trim().is_empty());
        if msid.is_none() && !named {
            return iced::Task::none();
        }
        self.lb_feedback.insert(id.to_owned(), score);
        self.lb_submit_feedback(id.to_owned(), msid, track, score)
    }

    #[cfg(feature = "submit")]
    fn lb_submit_feedback(
        &self,
        track_id: String,
        msid: Option<String>,
        track: Option<Track>,
        score: i8,
    ) -> iced::Task<Message> {
        let token = self.scrobble_lb_token.clone();
        let (artist, title, album) = track
            .map(|t| (t.artist, t.title, t.album))
            .unwrap_or_default();
        iced::Task::perform(
            async move {
                yutu_core::submit_listenbrainz_feedback(
                    msid,
                    &artist,
                    &title,
                    album.as_deref(),
                    score,
                    &token,
                )
                .await
            },
            move |result| Message::ListenBrainzFeedback {
                track_id: track_id.clone(),
                score,
                result,
            },
        )
    }

    #[cfg(not(feature = "submit"))]
    fn lb_submit_feedback(
        &self,
        _track_id: String,
        _msid: Option<String>,
        _track: Option<Track>,
        _score: i8,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// `Message::ListenBrainzFeedback`: log only. A failure forgets the
    /// send, so the next play of the song retries; no match stays put
    /// (retrying would only repeat the lookup).
    pub(crate) fn on_lb_feedback(
        &mut self,
        track_id: &str,
        score: i8,
        result: Result<bool, String>,
    ) {
        match result {
            Ok(true) => {}
            Ok(false) => yutu_core::app_log::info(
                "yutu-scrobble",
                format_args!("ListenBrainz knows no recording for {track_id}; love/hate skipped"),
            ),
            Err(e) => {
                yutu_core::app_log::warn("yutu-scrobble", format!("ListenBrainz love/hate: {e}"));
                if self.lb_feedback.get(track_id) == Some(&score) {
                    self.lb_feedback.remove(track_id);
                }
            }
        }
    }
}
