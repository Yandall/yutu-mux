//! yutu-ui menu_actions: instant album and artist menus.
//!
//! Rules:
//! - Every entry shows the moment its menu opens; none appears later
//!   when a fetch lands.
//! - An entry pressed before its data is known (album tracklist or
//!   browse id, artist songs or page) waits for that fetch in
//!   `pending_menu`, then runs exactly once: a settle never waits
//!   again, so a failed fetch ends in a status line, not a loop.
//! - Ready entries dispatch the same messages the old gated entries
//!   sent, so every playback contract holds unchanged.

use super::*;

impl AppState {
    /// Run an album menu entry, waiting for its data when allowed.
    pub(crate) fn album_menu_action(
        &mut self,
        route: String,
        action: AlbumMenuAction,
        may_wait: bool,
    ) -> iced::Task<Message> {
        // Playlist adds come from the Add to playlist dialog, which
        // stays open (multi-add, like songs).
        if !matches!(action, AlbumMenuAction::AddToPlaylist(_)) {
            self.close_menu();
        }
        self.show_suggest = false;
        let seed = self
            .album_display_tracks(&route)
            .first()
            .map(|t| t.id.clone());
        let ready = match (&action, seed) {
            (AlbumMenuAction::CopyLink, _) => self.album_share_link(&route).map(Message::CopyLink),
            (_, None) => None,
            (AlbumMenuAction::Play, Some(seed)) => Some(Message::PlayAlbumAt {
                album_id: route.clone(),
                index: 0,
                track_id: seed,
            }),
            (AlbumMenuAction::Shuffle, Some(_)) => Some(Message::PlayAlbumShuffled(route.clone())),
            (AlbumMenuAction::Queue, Some(_)) => Some(Message::QueueAlbum(route.clone())),
            (AlbumMenuAction::Radio, Some(seed)) => Some(Message::StartRadio(seed)),
            (AlbumMenuAction::AddToPlaylist(pl), Some(_)) => Some(Message::AddAlbumToPlaylist {
                playlist_id: pl.clone(),
                album_id: route.clone(),
            }),
        };
        if let Some(msg) = ready {
            return self.update(msg);
        }
        if may_wait {
            let tasks = self.album_fetch_tasks(&route);
            if self.album_list_pending(&route) {
                if action != AlbumMenuAction::CopyLink {
                    let plays = matches!(
                        action,
                        AlbumMenuAction::Play | AlbumMenuAction::Shuffle | AlbumMenuAction::Radio
                    );
                    self.begin_pending(PendingKind::Album, &route, plays);
                    self.status = self.language.loading_album_songs();
                }
                self.pending_menu = Some(PendingMenu::Album { route, action });
                self.publish_mpris();
                return iced::Task::batch(tasks);
            }
        }
        self.status = if action == AlbumMenuAction::CopyLink {
            Self::failure_status(self.language.fail_album_lookup(), "no album link")
        } else {
            let title = self.resolve_album_title(&route);
            self.language
                .nothing_to_queue(&self.language.album_queue_label(&title))
        };
        self.publish_mpris();
        iced::Task::none()
    }

    /// Run the waiting album entry once the fetch for `key` (album
    /// route or browse id) has settled. Copy link only needs the
    /// browse id, so it runs as soon as the resolve lands.
    pub(crate) fn settle_pending_album_menu(&mut self, key: &str) -> Option<iced::Task<Message>> {
        let Some(PendingMenu::Album { route, action }) = &self.pending_menu else {
            return None;
        };
        let ours = route == key || self.album_browse_id(route).as_deref() == Some(key);
        let ready = match action {
            AlbumMenuAction::CopyLink => {
                self.album_share_link(route).is_some() || !self.album_list_pending(route)
            }
            _ => !self.album_list_pending(route),
        };
        if !ours || !ready {
            return None;
        }
        let Some(PendingMenu::Album { route, action }) = self.pending_menu.take() else {
            return None;
        };
        self.finish_pending(PendingKind::Album, &route, true);
        Some(self.album_menu_action(route, action, false))
    }

    /// Run an artist menu entry, waiting for its data when allowed.
    pub(crate) fn artist_menu_action(
        &mut self,
        id: String,
        action: ArtistMenuAction,
        may_wait: bool,
    ) -> iced::Task<Message> {
        self.close_menu();
        self.show_suggest = false;
        let name = self
            .artist_hit(&id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| self.resolve_artist_name(&id));
        let channel = self.artist_channel_id(&id);
        let tracks = match self.artist_display_tracks(&id) {
            v if v.is_empty() => self.artist_display_tracks(&name),
            v => v,
        };
        let ready = match action {
            ArtistMenuAction::Shuffle => {
                (!tracks.is_empty()).then(|| Message::PlayArtistShuffled(name.clone()))
            }
            ArtistMenuAction::Radio => tracks.first().map(|t| Message::StartRadio(t.id.clone())),
            ArtistMenuAction::Recs => channel
                .as_ref()
                .filter(|c| {
                    self.artist_pages
                        .get(c.as_str())
                        .is_some_and(|p| p.actions.recs.is_some())
                })
                .map(|c| Message::ToggleArtistRecs(c.clone())),
        };
        if let Some(msg) = ready {
            return self.update(msg);
        }
        #[cfg(feature = "innertube")]
        if may_wait {
            if let Some(c) = channel {
                let (tasks, waiting): (Vec<iced::Task<Message>>, bool) = match action {
                    ArtistMenuAction::Recs => {
                        let t: Vec<_> = self.artist_page_fetch(&c).into_iter().collect();
                        (t, self.artist_page_loading.as_deref() == Some(c.as_str()))
                    }
                    _ => {
                        let t: Vec<_> = self.artist_top_fetch(&c).into_iter().collect();
                        (t, self.artist_loading.as_deref() == Some(c.as_str()))
                    }
                };
                if waiting {
                    self.pending_menu = Some(PendingMenu::Artist { id: c, action });
                    return iced::Task::batch(tasks);
                }
            }
        }
        #[cfg(not(feature = "innertube"))]
        let _ = (may_wait, channel);
        self.status = if action == ArtistMenuAction::Recs {
            Self::failure_status(self.language.fail_hide_artist(&name), "not offered")
        } else {
            self.language
                .nothing_to_queue(&self.language.artist_queue_label(&name))
        };
        self.publish_mpris();
        iced::Task::none()
    }

    /// Run the waiting artist entry once the fetch it needs for
    /// `channel` (top songs, or the page for Don't recommend) settled.
    pub(crate) fn settle_pending_artist_menu(
        &mut self,
        channel: &str,
    ) -> Option<iced::Task<Message>> {
        let Some(PendingMenu::Artist { id, action }) = &self.pending_menu else {
            return None;
        };
        let loading = match action {
            ArtistMenuAction::Recs => &self.artist_page_loading,
            _ => &self.artist_loading,
        };
        if id != channel || loading.as_deref() == Some(channel) {
            return None;
        }
        let Some(PendingMenu::Artist { id, action }) = self.pending_menu.take() else {
            return None;
        };
        Some(self.artist_menu_action(id, action, false))
    }
}
