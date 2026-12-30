//! yutu-ui play_report: tell YouTube Music what is played here, so the
//! account's history, recommendations and recap include it.
//!
//! Rules:
//! - One switch (`report_plays` pref, on by default): the Sync
//!   section toggle and `ctl report-plays` dispatch
//!   `Message::SetReportPlays`. Signed-in sessions only.
//! - Listening is counted per load on Tick (`report_listened`): only
//!   while audio plays (heard, not paused, not loading, no seek drag),
//!   so seeks never add time. New loads reset it.
//! - Once `yutu_core::should_report` passes, one report goes out for
//!   that load (`report_sent`), for YouTube ids only (local files stay
//!   local). Casting counts like local playback.
//! - With queue sync on, the play is reported from the account's queue
//!   (`cloud_queue.rs`).
//! - Best-effort: results only reach the log, never the status line.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use yutu_core::LibraryStore;

impl AppState {
    /// New load: the listening count starts over.
    pub(crate) fn reset_play_report(&mut self) {
        self.report_listened = 0.0;
        self.report_sent = false;
        #[cfg(feature = "innertube")]
        self.cloud_new_load();
    }

    /// Tick: add `dt` of real playback and fire the report once due.
    pub(crate) fn play_report_tick(&mut self, dt: f64) -> iced::Task<Message> {
        if self.report_sent
            || self.paused
            || !self.heard_audio
            || self.loading_track.is_some()
            || self.seek_drag.is_some()
        {
            return iced::Task::none();
        }
        self.report_listened += dt;
        let Some(track) = self.queue.current().cloned() else {
            return iced::Task::none();
        };
        if !yutu_core::should_report(self.report_listened, self.audio_duration()) {
            return iced::Task::none();
        }
        // Due once per load, whether or not it is sent: turning the
        // switch on mid-song never reports a song from its middle twice.
        self.report_sent = true;
        if !self.report_plays || !yutu_core::is_video_id(&track.id) {
            return iced::Task::none();
        }
        self.report_task(track.id, self.report_listened, self.audio_duration())
    }

    #[cfg(feature = "innertube")]
    fn report_task(&mut self, id: String, heard: f64, length: f64) -> iced::Task<Message> {
        if !(self.logged_in || self.cookie_logged_in) {
            return iced::Task::none();
        }
        if self.queue_syncs() {
            return self.cloud_play_task(id, length);
        }
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                let result = yutu_core::report_play(&id, &auth, heard, length).await;
                (id, result)
            },
            |(id, result)| Message::PlayReported { id, result },
        )
    }

    #[cfg(not(feature = "innertube"))]
    fn report_task(&mut self, _id: String, _heard: f64, _length: f64) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// `Message::PlayReported`: log only (a lost report is not worth
    /// a status line, and it is never retried).
    pub(crate) fn on_play_reported(&mut self, id: &str, result: Result<(), String>) {
        match result {
            Ok(()) => yutu_core::app_log::info(
                "yutu-report",
                format_args!("reported play of {id} to YouTube Music"),
            ),
            Err(e) => yutu_core::app_log::warn(
                "yutu-report",
                format!("could not report play of {id}: {e}"),
            ),
        }
    }

    /// `Message::SetReportPlays`: flip the switch and persist it.
    pub(crate) fn set_report_plays(&mut self, on: bool) {
        self.report_plays = on;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("report_plays", if on { "1" } else { "0" });
        }
    }

    /// Sync section row: the switch plus what it does.
    #[cfg(feature = "innertube")]
    pub(crate) fn report_plays_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text, toggler};
        column![
            toggler(self.report_plays)
                .label(self.language.report_plays_label())
                .on_toggle(Message::SetReportPlays)
                .text_size(13)
                .style(red_toggle),
            text(self.language.report_plays_hint())
                .size(12)
                .color(tk().text_muted),
        ]
        .spacing(4)
        .into()
    }
}
