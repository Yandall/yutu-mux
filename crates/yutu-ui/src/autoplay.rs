//! Autoplay switch (queue panel header, `ctl autoplay`, `autoplay`
//! pref, on by default).
//!
//! Rules:
//! - On: whatever the queue plays from (a song, playlist, album,
//!   artist, mix or a restored queue), the Autoplay list fills with
//!   the YouTube Music mix of the queue's last song. Once the list is
//!   used up (the last song of the whole queue plays), the mix of that
//!   song refills it, so playback never runs dry.
//! - One request per seed (`autoplay_for`): a mix that brings nothing
//!   new or fails is not asked again until the queue's end moves.
//! - Off: the Autoplay list empties and nothing new is fetched; the
//!   queue stops at its real end.
//! - Songs move both ways: an autoplay song joins the queue by drag,
//!   Add to queue or Play next; a queued song (never the one playing)
//!   moves to autoplay by drag or the menu's Move to autoplay (top of
//!   the list), only while the switch is on.

use super::*;

use yutu_core::LibraryStore;

impl AppState {
    /// `Message::SetAutoplay`: flip the switch and persist it. Turning
    /// it off drops the tail (and any answer still in flight); turning
    /// it on lets [`Self::autoplay_sync`] fetch one right away.
    pub(crate) fn set_autoplay(&mut self, on: bool) {
        self.autoplay_enabled = on;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("autoplay", if on { "1" } else { "0" });
        }
        if !on {
            self.autoplay.clear();
            self.autoplay_for = None;
            self.hovered_auto = None;
            self.publish_mpris();
        }
    }

    /// Move queue row `i` into the autoplay list at `at` (clamped; an
    /// autoplay copy of the same song is dropped first). Refused for
    /// the song playing, out-of-range rows and with the switch off.
    pub(crate) fn move_queue_to_autoplay(&mut self, i: usize, at: usize) -> bool {
        if !self.autoplay_enabled || self.queue.position() == Some(i) {
            return false;
        }
        let Some(t) = self.queue.items().get(i).cloned() else {
            return false;
        };
        self.queue.remove_at(i);
        let at = at.min(self.autoplay.len());
        let before = self.autoplay[..at].iter().filter(|a| a.id == t.id).count();
        self.autoplay.retain(|a| a.id != t.id);
        self.autoplay.insert(at - before, t);
        self.publish_mpris();
        true
    }

    /// Seed the next tail fetch should use: the queue's last song, when
    /// the switch is on, the tail is empty, no mix is loading and that
    /// song has not been asked about yet. Pure, so tests read it.
    #[cfg_attr(not(feature = "innertube"), allow(dead_code))]
    pub(crate) fn autoplay_seed(&self) -> Option<String> {
        if !self.autoplay_enabled
            || !self.autoplay.is_empty()
            || self.mix_loading()
            || self.connection.offline
        {
            return None;
        }
        let last = self.queue.items().last()?;
        (self.autoplay_for.as_deref() != Some(last.id.as_str())).then(|| last.id.clone())
    }

    /// Runs after every update: starts the tail fetch
    /// [`Self::autoplay_seed`] asks for.
    #[cfg(feature = "innertube")]
    pub(crate) fn autoplay_sync(&mut self) -> Option<iced::Task<Message>> {
        let seed = self.autoplay_seed()?;
        self.autoplay_for = Some(seed.clone());
        Some(Self::autoplay_task(seed))
    }

    /// Offline builds have no mixes to fetch.
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn autoplay_sync(&mut self) -> Option<iced::Task<Message>> {
        None
    }

    /// Queue panel header switch (offline builds fetch no tail, so
    /// they show none).
    pub(crate) fn autoplay_toggle(&self) -> iced::Element<'_, Message> {
        use iced::widget::toggler;
        if cfg!(not(feature = "innertube")) {
            return iced::widget::Space::new().into();
        }
        toggler(self.autoplay_enabled)
            .label(self.language.autoplay())
            .text_size(12)
            .size(16)
            .on_toggle(Message::SetAutoplay)
            .style(red_toggle)
            .into()
    }
}
