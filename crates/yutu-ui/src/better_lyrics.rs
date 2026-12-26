//! yutu-ui Better Lyrics full catalog: the switch for
//! `yutu_core::better_lyrics_api`.
//!
//! Rules:
//! - One switch (`better_lyrics_full` pref, on by default): the Settings
//!   toggle and `ctl lyrics full-catalog` dispatch
//!   `Message::SetBetterLyricsFull`.
//! - Nothing is ever shown or asked: the browser check runs hidden in
//!   the `yutu-mux-login` helper and, when it cannot pass alone, the
//!   open catalog answers (no status line, no prompt).
//! - The check starts at launch (`better_lyrics_boot_task`), so the
//!   first song usually finds a session; the session lives in
//!   `<data>/better-lyrics-session` (`0600`), and switching off deletes it.

#[allow(unused_imports)]
use super::*;

/// Where the API session is kept between launches.
#[cfg(feature = "lyrics")]
pub(crate) fn better_lyrics_session_path() -> std::path::PathBuf {
    std::path::PathBuf::from(storage::data_dir()).join("better-lyrics-session")
}

impl AppState {
    /// Hand the switch and the helper to core.
    #[cfg(feature = "lyrics")]
    fn configure_better_lyrics(&self) {
        yutu_core::better_lyrics_api::configure(
            self.better_lyrics_full,
            self.sign_in_helper.clone(),
            Some(better_lyrics_session_path()),
        );
    }

    /// Launch: configure core and start the check in the background.
    pub(crate) fn better_lyrics_boot_task(&self) -> iced::Task<Message> {
        #[cfg(feature = "lyrics")]
        {
            let (on, helper) = (self.better_lyrics_full, self.sign_in_helper.clone());
            iced::Task::future(async move {
                yutu_core::better_lyrics_api::configure(
                    on,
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

    /// `Message::SetBetterLyricsFull`: flip, persist, reconfigure.
    pub(crate) fn set_better_lyrics_full(&mut self, on: bool) -> iced::Task<Message> {
        if self.better_lyrics_full == on {
            return iced::Task::none();
        }
        self.better_lyrics_full = on;
        if let Ok(store) = yutu_core::LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("better_lyrics_full", if on { "1" } else { "0" });
        }
        #[cfg(feature = "lyrics")]
        {
            self.configure_better_lyrics();
            if on {
                return iced::Task::future(async { yutu_core::better_lyrics_api::prewarm() })
                    .discard();
            }
        }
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

    /// Settings row: the switch plus an info tooltip.
    pub(crate) fn better_lyrics_settings(&self) -> iced::Element<'_, Message> {
        #[cfg(feature = "lyrics")]
        {
            use iced::widget::{container, row, text, toggler, tooltip};
            let info = tooltip(
                btn_icon("info", 14.0, tk().text_muted),
                container(
                    text(self.language.better_lyrics_full_tooltip())
                        .size(12)
                        .color(tk().text),
                )
                .style(floating_panel_bg)
                .padding([8, 10])
                .max_width(280),
                tooltip::Position::Top,
            )
            .gap(6);
            row![
                toggler(self.better_lyrics_full)
                    .label(self.language.better_lyrics_full())
                    .on_toggle(Message::SetBetterLyricsFull)
                    .style(red_toggle),
                info,
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .into()
        }
        #[cfg(not(feature = "lyrics"))]
        iced::widget::Space::new().into()
    }
}
