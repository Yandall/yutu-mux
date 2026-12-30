//! yutu-ui discord_presence: the switch for Discord Rich Presence.
//!
//! One switch (`discord_presence` pref, off by default): the
//! Scrobbling settings toggle and `ctl discord` dispatch
//! `Message::SetDiscordPresence`. The card itself (song, artist, cover,
//! progress) is pushed by `yutu_desktop::discord`, which reads the same
//! shared player state MPRIS does; the UI only flips its flag.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use yutu_core::LibraryStore;

/// Pref key of the switch.
pub(crate) const DISCORD_PREF: &str = "discord_presence";

impl AppState {
    /// `Message::SetDiscordPresence`: flip the switch, persist it and
    /// tell the presence thread.
    pub(crate) fn set_discord_presence(&mut self, on: bool) {
        self.discord_presence = on;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(DISCORD_PREF, if on { "1" } else { "0" });
        }
        yutu_desktop::discord::set_enabled(on);
    }

    /// Connections section row: the switch plus what it does.
    pub(crate) fn discord_presence_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text, toggler};
        column![
            toggler(self.discord_presence)
                .label(self.language.discord_presence_label())
                .on_toggle(Message::SetDiscordPresence)
                .text_size(13)
                .style(red_toggle),
            text(self.language.discord_presence_hint())
                .size(12)
                .color(tk().text_muted),
        ]
        .spacing(4)
        .into()
    }
}
