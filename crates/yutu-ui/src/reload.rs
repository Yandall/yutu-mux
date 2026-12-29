//! yutu-ui reload: the header's reload button (`ctl nav reload`) fetches
//! the page on screen again, and a fresh sign-in reloads the home feed.
//!
//! Rules:
//! - Reload stays on the page: same route, no history entry, the
//!   scroll offset kept (`go` with the current route records nothing).
//! - Server pages drop their cached answer for this route only and
//!   fetch again through the page's own open path (in-flight fetches
//!   are left to land).
//! - Explore pages refetch and replace their cached page.
//! - Home refetches the feed (selected chip kept) and re-ranks the
//!   local shelves; Search reruns the typed query past the cache;
//!   History re-reads the account history; a synced library playlist
//!   (or Favorites) runs a sync. Device-only pages just repaint.
//! - Loading shows the page's skeleton. Pages whose cache the reload
//!   drops (artist, album, remote playlist, shelf grids) show theirs
//!   by the usual pending rules; pages that keep their content (Home,
//!   Search, History, a syncing playlist) mark `reloading` and swap it
//!   for the skeleton until their fetch settles. Tick clears the mark
//!   once nothing is in flight or the page changed.
//! - While the page on screen loads (`page_fetching`: first open or a
//!   reload) the reload button shows the spinner instead of its icon.
//! - Sign-in: the window closing is not enough (the session is saved
//!   only once the first import stage lands), so the feed reloads at
//!   that point; a feed fetched in between was the signed-out one.

#[allow(unused_imports)]
use super::*;

impl AppState {
    /// Fetch the page on screen again (header reload button).
    pub(crate) fn reload_page(&mut self) -> iced::Task<Message> {
        self.close_menu();
        self.show_suggest = false;
        self.reloading = Some(self.route.clone());
        match self.route.clone() {
            Route::Home => {
                self.refresh_home_shelves();
                let feed = self.home_feed_reload();
                iced::Task::batch([feed, self.ensure_visible_tasks()])
            }
            Route::Discovery => self.ensure_visible_tasks(),
            Route::Explore(target) => self.explore_fetch(target),
            Route::Search => {
                #[cfg(feature = "innertube")]
                {
                    let key = search_cache_key(self.search_query.trim());
                    self.search_cache.remove(&key);
                }
                self.update(Message::SearchStay)
            }
            Route::History => {
                #[allow(unused_mut)]
                let mut tasks = vec![self.ensure_visible_tasks()];
                #[cfg(feature = "innertube")]
                {
                    self.server_history_tried = None;
                    tasks.push(self.server_history_tick(std::time::Instant::now()));
                }
                iced::Task::batch(tasks)
            }
            Route::Library => self.library_reload(),
            Route::Artist(id) => {
                if let Some(channel) = self.artist_channel_id(&id) {
                    self.forget_artist(&channel);
                }
                self.open_artist(id)
            }
            Route::ArtistSongs(id) => {
                if let Some(channel) = self.artist_channel_id(&id) {
                    self.artist_full.remove(&channel);
                }
                self.update(Message::OpenArtistSongs(id))
            }
            Route::ArtistShelf { channel, shelf } => {
                if let Some(key) = self
                    .artist_shelf(&channel, shelf)
                    .and_then(|s| match &s.more {
                        Some(yutu_core::ShelfMore::Grid { browse_id, params }) => {
                            Some(Self::artist_grid_key(browse_id, params))
                        }
                        _ => None,
                    })
                {
                    self.artist_grids.remove(&key);
                }
                self.open_artist_shelf_more(channel, shelf)
            }
            Route::Album(id) => {
                if let Some(browse) = self.album_browse_id(&id) {
                    Self::forget_detail(&mut self.album_live, &mut self.album_live_order, &browse);
                }
                self.open_album(id)
            }
            Route::RemotePlaylist(id) => {
                Self::forget_detail(
                    &mut self.remote_playlist_live,
                    &mut self.remote_playlist_live_order,
                    &id,
                );
                self.open_search_playlist(id)
            }
            Route::PlaylistDetail(id) => {
                #[cfg(feature = "innertube")]
                {
                    let synced = matches!(
                        self.playlist_sync_state(&id),
                        None | Some(crate::playlist_sync::PlaylistSyncState::Synced)
                    );
                    if synced && Self::has_session() {
                        return self.start_sync(false);
                    }
                }
                let _ = id;
                self.ensure_visible_tasks()
            }
            Route::Lyrics(id) => self.update(Message::OpenLyrics(id)),
        }
    }

    /// A reload started on this page is still in flight (Home feed,
    /// search, account history, library sync): the page shows its
    /// skeleton instead of the content being replaced.
    pub(crate) fn page_reloading(&self) -> bool {
        if self.reloading.as_ref() != Some(&self.route) {
            return false;
        }
        match &self.route {
            Route::Home => self.home_feed.loading,
            Route::Explore(target) => self.explore.is_loading(target),
            Route::Search => self.searching,
            Route::Library => self.library_page.loading,
            #[cfg(feature = "innertube")]
            Route::History => self.server_history_busy,
            #[cfg(feature = "innertube")]
            Route::PlaylistDetail(_) => self.sync_active,
            _ => false,
        }
    }

    /// The page on screen is loading its own data (first open or a
    /// reload): the header reload button turns into the spinner. A
    /// library sync counts only when a reload started it.
    pub(crate) fn page_fetching(&self) -> bool {
        match &self.route {
            Route::Home => self.home_feed.loading,
            Route::Search => self.searching,
            #[cfg(feature = "innertube")]
            Route::History => self.server_history_busy,
            Route::Discovery => false,
            Route::Library => self.library_page.loading,
            Route::Explore(target) => self.explore.is_loading(target),
            Route::Artist(id) => {
                self.artist_channel_id(id).is_some_and(|c| {
                    [
                        &self.artist_loading,
                        &self.artist_page_loading,
                        &self.artist_full_loading,
                    ]
                    .iter()
                    .any(|l| l.as_deref() == Some(c.as_str()))
                }) || self.artist_resolving.as_deref() == Some(id.as_str())
            }
            Route::ArtistSongs(id) => {
                self.artist_songs_fetching(id) || self.artist_list_pending(id)
            }
            Route::ArtistShelf { .. } => {
                self.artist_grid_loading.is_some()
                    && self.artist_shelf_grid_key() == self.artist_grid_loading
            }
            Route::Album(id) => {
                self.album_list_pending(id)
                    || self
                        .album_browse_id(id)
                        .is_some_and(|b| self.album_loading.as_deref() == Some(b.as_str()))
            }
            Route::RemotePlaylist(id) => self.remote_playlist_loading.as_deref() == Some(id),
            Route::PlaylistDetail(_) => self.page_reloading(),
            Route::Lyrics(id) => self.lyrics_fetch_pending(id),
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }

    /// Tick: forget a reload that settled or whose page was left (a
    /// later background fetch on the page must not show the skeleton).
    pub(crate) fn settle_reload(&mut self) {
        if self.reloading.is_some() && !self.page_reloading() {
            self.reloading = None;
        }
    }

    /// Drop every cached server answer for one artist channel (top
    /// songs, shelves, full list), so the page's open path refetches.
    fn forget_artist(&mut self, channel: &str) {
        Self::forget_detail(&mut self.artist_top, &mut self.artist_top_order, channel);
        self.artist_pages.remove(channel);
        self.artist_pages_order.retain(|k| k != channel);
        self.artist_full.remove(channel);
    }

    /// Remove one key from a capped detail cache and its FIFO order.
    fn forget_detail(
        map: &mut std::collections::HashMap<String, Vec<String>>,
        order: &mut Vec<String>,
        key: &str,
    ) {
        map.remove(key);
        order.retain(|k| k != key);
    }

    /// A fresh sign-in just saved its session: the feed on screen (or
    /// one fetched since the window closed) is the signed-out one, so
    /// fetch it again now on Home, or on the next visit elsewhere.
    /// Explore pages are dropped (Tick refetches the one on screen).
    #[cfg(feature = "innertube")]
    pub(crate) fn home_feed_after_sign_in(&mut self) -> iced::Task<Message> {
        self.explore.clear();
        if self.route == Route::Home {
            return self.home_feed_reload();
        }
        // Orphan any in-flight answer and mark the feed due.
        self.home_feed.gen += 1;
        self.home_feed.loading = false;
        self.home_feed.fetched_at = None;
        self.home_feed.failed_at = None;
        iced::Task::none()
    }
}
