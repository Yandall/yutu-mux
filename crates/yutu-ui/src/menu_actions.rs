//! yutu-ui menu_actions: instant album, artist and playlist menus.
//!
//! Rules:
//! - Every entry shows the moment its menu opens; none appears later
//!   when a fetch lands.
//! - An entry pressed before its data is known (album tracklist or
//!   browse id, artist songs or page, public playlist songs) waits for that fetch in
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
        if action == AlbumMenuAction::Download && seed.is_some() {
            let tracks = self.album_display_tracks(&route);
            // The library may hold part of the album only: the whole
            // tracklist first, what is known when it cannot be read.
            if self.album_live_tracks(&route).is_some() {
                return self.download_album(&route, &tracks);
            }
        }
        let ready = match (&action, seed) {
            (AlbumMenuAction::CopyLink, _) => self.album_share_link(&route).map(Message::CopyLink),
            (_, None) | (AlbumMenuAction::Download, _) => None,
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
        if action == AlbumMenuAction::Download {
            let tracks = self.album_display_tracks(&route);
            if !tracks.is_empty() {
                return self.download_album(&route, &tracks);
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

    /// Songs of any playlist, own (in its shown order) or public
    /// (fetched order; empty until its tracklist is known).
    pub(crate) fn playlist_source_tracks(&self, id: &str) -> Vec<yutu_core::Track> {
        match self.find_playlist(id) {
            Some(p) => self.playlist_ordered_tracks(&p),
            None => self.remote_playlist_tracks(id),
        }
    }

    /// Title of any playlist, own or public (the id when unknown).
    pub(crate) fn playlist_source_title(&self, id: &str) -> String {
        match self.find_playlist(id) {
            Some(p) => p.title,
            None => self.search_playlist_label(id),
        }
    }

    /// Run a playlist menu entry (Play next, Add to queue, Add to
    /// playlist), waiting for a public list's songs when allowed.
    pub(crate) fn playlist_menu_action(
        &mut self,
        id: String,
        action: PlaylistMenuAction,
        may_wait: bool,
    ) -> iced::Task<Message> {
        // Playlist adds come from the Add to playlist dialog, which
        // stays open (multi-add).
        if !matches!(action, PlaylistMenuAction::AddToPlaylist(_)) {
            self.close_menu();
        }
        self.show_suggest = false;
        // Every song in it already is a download.
        if action == PlaylistMenuAction::Download && id == Self::DOWNLOADED_ID {
            return iced::Task::none();
        }
        let title = self.playlist_source_title(&id);
        let label = self.language.playlist_queue_label(&title);
        let tracks = self.playlist_source_tracks(&id);
        if !tracks.is_empty() {
            return match action {
                PlaylistMenuAction::Next => self.insert_tracks_next(tracks, &label),
                PlaylistMenuAction::Queue => self.append_tracks(tracks, &label),
                PlaylistMenuAction::Download => self.download_playlist(&id, title, &tracks),
                PlaylistMenuAction::AddToPlaylist(pl) => {
                    self.add_tracks_to_playlist(&pl, &title, tracks)
                }
            };
        }
        #[cfg(feature = "innertube")]
        if may_wait && self.find_playlist(&id).is_none() {
            self.begin_pending(PendingKind::Playlist, &id, false);
            self.status = self.language.loading_playlist(&title);
            let task = self.remote_playlist_fetch(&id);
            self.pending_menu = Some(PendingMenu::Playlist { id, action });
            self.publish_mpris();
            return task;
        }
        #[cfg(not(feature = "innertube"))]
        let _ = may_wait;
        self.status = self.language.nothing_to_queue(&label);
        self.publish_mpris();
        iced::Task::none()
    }

    /// Fetch a public playlist's tracklist unless it is known or on its
    /// way (`RemotePlaylistLoaded` stores it like a page open).
    #[cfg(feature = "innertube")]
    pub(crate) fn remote_playlist_fetch(&mut self, id: &str) -> iced::Task<Message> {
        if self.remote_playlist_live.contains_key(id)
            || self.remote_playlist_loading.as_deref() == Some(id)
        {
            return iced::Task::none();
        }
        // Never steal another page's loading mark (its skeleton).
        if self.remote_playlist_loading.is_none() {
            self.remote_playlist_loading = Some(id.to_string());
        }
        Self::remote_playlist_task(id.to_string())
    }

    /// Run the waiting playlist entry once the tracklist fetch for
    /// `id` settled (landed or failed): runs once, never waits again.
    pub(crate) fn settle_pending_playlist_menu(&mut self, id: &str) -> Option<iced::Task<Message>> {
        let Some(PendingMenu::Playlist { id: want, .. }) = &self.pending_menu else {
            return None;
        };
        if want != id {
            return None;
        }
        let Some(PendingMenu::Playlist { id, action }) = self.pending_menu.take() else {
            return None;
        };
        let ok = !self.playlist_source_tracks(&id).is_empty();
        self.finish_pending(PendingKind::Playlist, &id, ok);
        Some(self.playlist_menu_action(id, action, false))
    }
}
