//! yutu-ui Better Lyrics full catalog: hands the sign-in helper to
//! `yutu_core::better_lyrics_api`.
//!
//! Rules:
//! - Always on, no switch: the automatic lyrics pick
//!   (`lyrics_display_entry`) wants the richest answer, and the full
//!   catalog carries word-by-word timing for many more songs.
//! - Nothing is ever shown or asked: the browser check runs hidden in
//!   the `yutu-mux-login` helper and, when it cannot pass alone, the
//!   open catalog answers (no status line, no prompt).
//! - The check starts at launch (`better_lyrics_boot_task`), so the
//!   first song usually finds a session; the session lives in
//!   `<data>/better-lyrics-session` (`0600`).

#[allow(unused_imports)]
use super::*;

/// Where the API session is kept between launches.
#[cfg(feature = "lyrics")]
pub(crate) fn better_lyrics_session_path() -> std::path::PathBuf {
    std::path::PathBuf::from(storage::data_dir()).join("better-lyrics-session")
}

impl AppState {
    /// Launch: configure core and start the check in the background.
    pub(crate) fn better_lyrics_boot_task(&self) -> iced::Task<Message> {
        #[cfg(feature = "lyrics")]
        {
            let helper = self.sign_in_helper.clone();
            iced::Task::future(async move {
                yutu_core::better_lyrics_api::configure(
                    true,
                    helper,
                    Some(better_lyrics_session_path()),
                );
                yutu_core::better_lyrics_api::prewarm();
            })
            .discard()
        }
        #[cfg(not(feature = "lyrics"))]
        iced::Task::none()
    }

    /// `ctl state` value: off, ready, checking, waiting or no-helper.
    pub(crate) fn better_lyrics_full_state(&self) -> &'static str {
        #[cfg(feature = "lyrics")]
        {
            use yutu_core::better_lyrics_api::{status, ApiStatus};
            match status() {
                ApiStatus::Off => "off",
                ApiStatus::NoHelper => "no-helper",
                ApiStatus::Ready => "ready",
                ApiStatus::Checking => "checking",
                ApiStatus::Waiting => "waiting",
            }
        }
        #[cfg(not(feature = "lyrics"))]
        "off"
    }
}
