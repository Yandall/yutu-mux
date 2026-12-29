//! yutu-ui queue_artwork: queue ops, artwork pipeline, home shelves and text (split from lib.rs, no behavior change).

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use pointing_slider::pointing_slider;
#[allow(unused_imports)]
use row_button::row_button;
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use yutu_core::{
    forgotten_favorites, history_section, should_scrobble, weekly_mix, Album, Artist, HistoryEntry,
    HistorySection, LibraryStore, LyricsProvider, LyricsResult, Playlist, PlaylistHit,
    QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

impl AppState {
    pub(crate) fn queue_many(
        &mut self,
        tracks: Vec<Track>,
        label: impl Into<String>,
    ) -> iced::Task<Message> {
        self.queue_many_at(tracks, label, 0)
    }

    /// [`Self::queue_many`] that starts playback at `start` (an index
    /// into `tracks`, clamped): the whole list is queued, the songs
    /// before `start` sit behind the current one as history.
    pub(crate) fn queue_many_at(
        &mut self,
        tracks: Vec<Track>,
        label: impl Into<String>,
        start: usize,
    ) -> iced::Task<Message> {
        let label = label.into();
        // Hidden explicit songs never ride along.
        let (tracks, start) = self.drop_hidden(tracks, start);
        let n = tracks.len();
        if n == 0 {
            self.status = self.language.nothing_to_queue(&label);
            return iced::Task::none();
        }
        // A bulk queue (radio/play-all) absorbs matching autoplay ids so
        // the two lists never show the same song twice.
        let incoming: std::collections::HashSet<&str> =
            tracks.iter().map(|t| t.id.as_str()).collect();
        self.autoplay.retain(|t| !incoming.contains(t.id.as_str()));
        let first_new = self.queue.len();
        // Warm art for the incoming head (thumbs, 12 tracks under the
        // task cap); the rest paints as the ahead-window reaches them
        // on advance. Deduped, so repeats cost nothing.
        let start = start.min(n - 1);
        let art_tasks = self.artwork_tasks(&tracks[start..]);
        // Resolve in memory first, persist once: per-track SQLite traffic
        // (open + fsync each) freezes the GUI on long playlists.
        let resolved: Vec<Track> = tracks
            .iter()
            .map(|t| self.resolve_for_play_mem(t))
            .collect();
        self.cache_tracks(&resolved);
        for rt in resolved {
            self.queue.push(rt);
        }
        self.queue.jump_to(first_new + start);
        // Playback jumps into this list: it is the new "Playing from".
        self.playing_from = Some(label.clone());
        self.playing_from_playlist = false;
        self.status = self.language.queued_tracks(&label, n);
        self.apply_volume();
        let mut tasks = art_tasks;
        tasks.push(self.fetch_current_task());
        iced::Task::batch(tasks)
    }

    /// Append-only bulk add (Add to queue on collections): never
    /// hijacks playback, absorbs matching autoplay ids, and starts
    /// playing only when the queue was empty.
    pub(crate) fn append_tracks(&mut self, tracks: Vec<Track>, label: &str) -> iced::Task<Message> {
        // Hidden explicit songs stay out of bulk adds.
        let tracks: Vec<Track> = tracks
            .into_iter()
            .filter(|t| !self.hides_track(t))
            .collect();
        let n = tracks.len();
        if n == 0 {
            self.status = self.language.nothing_to_queue(label);
            return iced::Task::none();
        }
        let was_empty = self.queue.is_empty();
        let incoming: std::collections::HashSet<&str> =
            tracks.iter().map(|t| t.id.as_str()).collect();
        self.autoplay.retain(|t| !incoming.contains(t.id.as_str()));
        let resolved: Vec<Track> = tracks
            .iter()
            .map(|t| self.resolve_for_play_mem(t))
            .collect();
        self.cache_tracks(&resolved);
        for rt in resolved {
            self.queue.push(rt);
        }
        self.status = self.language.queued_tracks(label, n);
        self.publish_mpris();
        if was_empty {
            // An add into an empty queue starts this list: label it.
            self.playing_from = Some(label.to_string());
            self.playing_from_playlist = false;
            self.queue.jump_to(0);
            self.apply_volume();
            return self.play_current_task();
        }
        iced::Task::none()
    }

    /// Bulk Play next: every song goes right after the one playing, in
    /// list order (an empty queue just starts the list, like an add).
    /// Songs already queued move up instead of doubling, like the song
    /// menu's Play next.
    pub(crate) fn insert_tracks_next(
        &mut self,
        tracks: Vec<Track>,
        label: &str,
    ) -> iced::Task<Message> {
        if self.queue.is_empty() {
            return self.append_tracks(tracks, label);
        }
        let mut seen = std::collections::HashSet::new();
        let tracks: Vec<Track> = tracks
            .into_iter()
            .filter(|t| !self.hides_track(t) && seen.insert(t.id.clone()))
            .collect();
        let n = tracks.len();
        if n == 0 {
            self.status = self.language.nothing_to_queue(label);
            return iced::Task::none();
        }
        self.cancel_drag();
        let incoming: std::collections::HashSet<&str> =
            tracks.iter().map(|t| t.id.as_str()).collect();
        self.autoplay.retain(|t| !incoming.contains(t.id.as_str()));
        let resolved: Vec<Track> = tracks
            .iter()
            .map(|t| self.resolve_for_play_mem(t))
            .collect();
        self.cache_tracks(&resolved);
        // Last first: each insert lands right after the live song.
        for rt in resolved.into_iter().rev() {
            self.queue.insert_next(rt);
        }
        self.status = self.language.queued_tracks(label, n);
        self.publish_mpris();
        iced::Task::none()
    }

    /// Play-all for the current detail view (artist/album/playlist/
    /// radio/discovery/search). With `shuffle`, the fresh queue plays in
    /// fully shuffled order (random first track, always reshuffled).
    pub(crate) fn play_all_tracks(&mut self, shuffle: bool) -> iced::Task<Message> {
        let playlist = matches!(
            self.route,
            Route::PlaylistDetail(_) | Route::RemotePlaylist(_)
        );
        let (tracks, label) = match &self.route {
            Route::Artist(id) | Route::ArtistSongs(id) => {
                let name = self.resolve_artist_name(id);
                (
                    self.artist_display_tracks(id),
                    self.language.artist_queue_label(&name),
                )
            }
            Route::Album(id) => {
                let title = self.resolve_album_title(id);
                (
                    self.album_display_tracks(id),
                    self.language.album_queue_label(&title),
                )
            }
            Route::PlaylistDetail(id) => match self.find_playlist(id) {
                Some(p) => (
                    self.playlist_ordered_tracks(&p),
                    self.language.playlist_queue_label(&p.title),
                ),
                None => (Vec::new(), self.language.playlist_not_found_plain()),
            },
            Route::RemotePlaylist(id) => (
                self.remote_playlist_tracks(id),
                self.language
                    .playlist_queue_label(&self.search_playlist_label(id)),
            ),
            Route::Discovery => (
                self.weekly_mix_tracks(),
                self.language.weekly_mix().to_string(),
            ),
            _ => (
                self.results.tracks.clone(),
                self.language.search_results_label().to_string(),
            ),
        };
        if tracks.is_empty() {
            self.status = self.language.nothing_to_queue(&label);
            return iced::Task::none();
        }
        // Fresh context (like PlayNow): the old queue and tail go away,
        // then the list plays (shuffled first when asked, so the first
        // fetch already targets the random head).
        if playlist {
            self.play_fresh_playlist(tracks, &label, shuffle)
        } else {
            self.play_fresh(tracks, &label, shuffle)
        }
    }

    /// Shuffle-play a known track list (search hero actions): same fresh
    /// context as play-all, always shuffled, honest empty status.
    pub(crate) fn shuffle_tracks(
        &mut self,
        tracks: Vec<Track>,
        label: impl Into<String>,
    ) -> iced::Task<Message> {
        let label = label.into();
        if tracks.is_empty() {
            self.status = self.language.nothing_to_play_yet(&label);
            return iced::Task::none();
        }
        self.play_fresh(tracks, &label, true)
    }

    pub(crate) fn play_index(&mut self, i: usize) -> iced::Task<Message> {
        match self.results.tracks.get(i).cloned() {
            Some(t) => self.enqueue(t),
            None => {
                self.status = self.language.no_track_at(i);
                iced::Task::none()
            }
        }
    }

    pub(crate) fn enqueue_track_task(&mut self, id: &str) -> iced::Task<Message> {
        match self.find_track(id) {
            Some(t) => self.enqueue(t),
            None => self.unknown_track_task(id),
        }
    }

    /// Fetch missing artwork for freshly seen tracks (cap: 12 per payload,
    /// deduped by URL, never refetched once attempted). Row raster only:
    /// rows render it, and hero cards warm their own 544px key on
    /// demand, so warming both here would download every cover twice.
    pub(crate) fn artwork_tasks(&mut self, tracks: &[Track]) -> Vec<iced::Task<Message>> {
        let mut seen = std::collections::HashSet::new();
        let urls: Vec<String> = tracks
            .iter()
            .filter_map(|t| t.thumbnail_url.as_deref())
            .map(Self::row_art_url)
            .filter(|u| seen.insert(u.clone()))
            .collect();
        self.artwork_tasks_for_urls(&urls)
    }

    /// Prune the on-disk art cache (day-old covers swept, survivors
    /// LRU-capped by size), at most every interval: keeps browsing
    /// history from growing the cache without bound or pinning it
    /// past the TTL.
    pub(crate) fn maybe_prune_artwork(&mut self) {
        let now = std::time::Instant::now();
        if self
            .art_pruned_at
            .is_some_and(|at| now.duration_since(at).as_secs() < ART_PRUNE_MIN_SECS)
        {
            return;
        }
        self.art_pruned_at = Some(now);
        prune_artwork_dir_in(&artwork_dir(), ART_CACHE_MAX_BYTES);
    }

    /// Same fetch for any URL list (album covers, artist photos).
    /// Skips memory, in-flight, on-disk, and cooldown-failed URLs.
    pub(crate) fn artwork_tasks_for_urls(&mut self, urls: &[String]) -> Vec<iced::Task<Message>> {
        let mut tasks = Vec::new();
        for url in urls {
            if self.art_mem(url).is_none()
                && !self.artwork_loading.contains(url)
                && tasks.len() < 12
                && !artwork_file_exists(url)
                && !Self::cooled(&self.artwork_failed, url)
            {
                self.artwork_loading.insert(url.clone());
                let url_owned = url.clone();
                let url_for_msg = url_owned.clone();
                tasks.push(iced::Task::perform(
                    async move { yutu_player::fetch_bytes(&url_owned).await },
                    move |result| Message::ArtworkReady {
                        url: url_for_msg.clone(),
                        result: result.map_err(|e| e.to_string()),
                    },
                ));
            }
        }
        tasks
    }

    /// Fresh in-memory handle for `url`, if any: entries older than
    /// the TTL read as missing (stale handles linger until the count
    /// cap clears them, but nothing renders them).
    pub(crate) fn art_mem(&self, url: &str) -> Option<iced::widget::image::Handle> {
        self.artwork
            .get(url)
            .filter(|(_, at)| art_age_fresh(at.elapsed()))
            .map(|(handle, _)| handle.clone())
    }

    /// Cover/photo art by URL at any size (albums, artists).
    /// Memory first, then the on-disk art cache (`Handle::from_path`
    /// stays cached by iced, so repeated rows decode once).
    pub(crate) fn art_handle(&self, url: &str) -> Option<iced::widget::image::Handle> {
        if let Some(handle) = self.art_mem(url) {
            return Some(handle);
        }
        artwork_path_for(url).map(iced::widget::image::Handle::from_path)
    }

    /// Lazy image component (the only image renderer: every art site
    /// delegates here). Cache order is memory, then disk, then the
    /// fixed placeholder box (identical dimensions either way, so rows
    /// never jump when art lands). Fetching is visibility-driven and
    /// never triggered here: scroll position decides what is on
    /// screen (iced has no intersection observer), and sweeps fetch
    /// exactly that window plus overscan.
    /// Favorites' cover and glow, rendered from the saved gradient the
    /// first time anything shows them, then kept (`None` only when the
    /// library could not be opened at launch).
    pub(crate) fn favorites_cover(&self) -> Option<&crate::favorites_cover::FavoritesCover> {
        let spec = self.favorites_spec?;
        Some(
            self.favorites_cover
                .get_or_init(|| crate::favorites_cover::FavoritesCover::build(spec, ART_BLUR_PX)),
        )
    }

    /// Favorites' generated cover at `size` (same box as `lazy_image`;
    /// the placeholder only shows when there is no saved gradient).
    pub(crate) fn favorites_art(&self, size: f32) -> iced::Element<'_, Message> {
        use iced::widget::{container, image};
        match self.favorites_cover() {
            Some(cover) => container(
                image(cover.image.clone())
                    .width(size)
                    .height(size)
                    .border_radius(tk().shape.art),
            )
            .style(art_bg)
            .padding(0)
            .width(iced::Length::Fixed(size))
            .height(iced::Length::Fixed(size))
            .into(),
            None => self.lazy_image(None, size),
        }
    }

    pub(crate) fn lazy_image(&self, url: Option<&str>, size: f32) -> iced::Element<'_, Message> {
        use iced::widget::{container, image};
        match url.and_then(|u| self.art_handle(u)) {
            Some(handle) => container(
                image(handle.clone())
                    .width(size)
                    .height(size)
                    .border_radius(tk().shape.art),
            )
            .style(art_bg)
            .padding(0)
            .width(iced::Length::Fixed(size))
            .height(iced::Length::Fixed(size))
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .into(),
            None => container(icon("music", size * 0.4, tk().text_muted))
                .style(art_bg)
                .padding(0)
                .width(iced::Length::Fixed(size))
                .height(iced::Length::Fixed(size))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
        }
    }

    /// Fetch art for what the viewport covers right now (plus
    /// overscan), on one scrollable. Scroll storms collapse: same
    /// bucket + minimum gap skips, and the fetch itself dedupes
    /// memory/in-flight/disk/cooldown. Forced sweeps (new data, nav)
    /// skip the gates but keep the fetch dedup.
    pub(crate) fn sweep_visible_art(
        &mut self,
        key: &'static str,
        force: bool,
    ) -> iced::Task<Message> {
        // Backpressure: completions chain the remainder, so a deep
        // backlog pauses instead of piling concurrent fetches.
        if self.artwork_loading.len() >= ART_INFLIGHT_CAP {
            return iced::Task::none();
        }
        let y = self.scroll_offsets.get(key).copied().unwrap_or(0.0);
        let bucket = (y / ART_BUCKET_PX) as i64;
        let now = std::time::Instant::now();
        if !force
            && self.art_buckets.get(key) == Some(&bucket)
            && self
                .art_sweep_at
                .get(key)
                .is_some_and(|at| now.duration_since(*at).as_millis() < ART_SWEEP_MIN_MS)
        {
            return iced::Task::none();
        }
        self.art_buckets.insert(key, bucket);
        self.art_sweep_at.insert(key, now);
        let urls = self.visible_art_urls(key);
        if urls.is_empty() {
            return iced::Task::none();
        }
        iced::Task::batch(self.artwork_tasks_for_urls(&urls))
    }

    /// Viewport height estimate (window minus header, player and
    /// padding). Overscan absorbs the slack, so this never needs to
    /// be exact.
    pub(crate) fn viewport_h(&self) -> f32 {
        self.window
            .map(|s| (s.height - 240.0).max(400.0))
            .unwrap_or(600.0)
    }

    /// Card columns for wrapping grids at the current center width.
    pub(crate) fn grid_cols(&self) -> usize {
        let avail = self.content_width();
        ((avail / (HOME_CARD_W + 10.0)) as usize).max(1)
    }

    /// Art URLs currently in the viewport window (plus overscan) for a
    /// scrollable key, deduped in display order and capped.
    pub(crate) fn visible_art_urls(&self, key: &str) -> Vec<String> {
        let y = self.scroll_offsets.get(key).copied().unwrap_or(0.0);
        let top = (y - ART_OVERSCAN_PX).max(0.0);
        let bottom = y + self.viewport_h() + ART_OVERSCAN_PX;
        let mut seen = std::collections::HashSet::new();
        let mut urls = Vec::new();
        for (url, yy) in self.art_slots(key) {
            if urls.len() >= ART_SWEEP_CAP {
                break;
            }
            // Loaded or in-flight art never takes a sweep slot: pages
            // with many cards in view (artist shelves) would otherwise
            // fill the cap with done art and starve the cards below.
            if self.art_mem(&url).is_some() || self.artwork_loading.contains(&url) {
                continue;
            }
            if yy >= top && yy <= bottom && seen.insert(url.clone()) {
                urls.push(url);
            }
        }
        urls
    }

    /// Home "Jump back in" picks (single source for the grid view and
    /// the art visibility slots): recent history, else liked tracks.
    pub(crate) fn home_pick_tracks(&self) -> Vec<Track> {
        let mut seen = std::collections::HashSet::new();
        let mut recent: Vec<Track> = Vec::new();
        for id in self.history.iter().rev() {
            if recent.len() >= 8 {
                break;
            }
            if seen.insert(id.clone()) {
                if let Some(t) = self.find_track(id).filter(|t| !self.hides_track(t)) {
                    recent.push(t);
                }
            }
        }
        // Liked tracks fill an empty history so the grid is alive
        // (add order, deterministic even past 8).
        if recent.is_empty() {
            recent = self
                .favorite_tracks()
                .into_iter()
                .filter(|t| !self.hides_track(t))
                .take(8)
                .collect();
        }
        recent
    }

    /// Play counts per track id from the timestamped log (newest
    /// first). Drives the Home shelves; History stays in charge of
    /// the raw log itself.
    pub(crate) fn play_counts(&self) -> std::collections::HashMap<&str, usize> {
        let mut counts = std::collections::HashMap::new();
        for e in &self.history_full {
            *counts.entry(e.track_id.as_str()).or_insert(0) += 1;
        }
        counts
    }

    /// Quick picks: the heavy-rotation head (most plays first,
    /// ties broken by recency), skipping disliked tracks. Falls back
    /// to the Jump-back-in order when nothing has played yet.
    pub(crate) fn quick_pick_tracks(&self, n: usize) -> Vec<Track> {
        let counts = self.play_counts();
        if counts.is_empty() {
            return self.home_pick_tracks().into_iter().take(n).collect();
        }
        let mut ranked: Vec<(&str, usize, usize)> = Vec::new();
        let mut first_seen: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::new();
        // Newest occurrence wins ties (history_full is newest-first,
        // so the first insert per id is its most recent play).
        for (i, e) in self.history_full.iter().enumerate() {
            first_seen.entry(e.track_id.as_str()).or_insert(i);
        }
        for (id, c) in &counts {
            if self.disliked.contains(*id) {
                continue;
            }
            let recency = first_seen.get(id).copied().unwrap_or(usize::MAX);
            ranked.push((*id, *c, recency));
        }
        // Most plays first; a muted track never outranks a heard one,
        // and newer first-plays win ties (deterministic).
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
        ranked
            .into_iter()
            .filter_map(|(id, _, _)| self.find_track(id))
            .filter(|t| !self.hides_track(t))
            .take(n)
            .collect()
    }

    /// Most-played artist name, if anything has played (drives the
    /// "More from" shelf; ties break toward the most recent play).
    pub(crate) fn top_artist(&self) -> Option<String> {
        // (plays, most-recent log index): newest-first log, so the
        // smallest index is the most recent play.
        let mut by_artist: std::collections::HashMap<String, (usize, usize)> =
            std::collections::HashMap::new();
        for (i, e) in self.history_full.iter().enumerate() {
            if let Some(t) = self.find_track(&e.track_id) {
                let slot = by_artist.entry(t.artist.clone()).or_insert((0, usize::MAX));
                slot.0 += 1;
                slot.1 = slot.1.min(i);
            }
        }
        by_artist
            .into_iter()
            .max_by(|a, b| {
                let (ap, ar) = a.1;
                let (bp, br) = b.1;
                ap.cmp(&bp).then_with(|| br.cmp(&ar))
            })
            .map(|(a, _)| a)
    }

    /// Catalog tracks by one artist, most-played first (ties keep
    /// catalog order, so the shelf is deterministic).
    pub(crate) fn more_from_artist(&self, artist: &str, n: usize) -> Vec<Track> {
        let counts = self.play_counts();
        // Title order first (stable sort keeps it among equal counts).
        let mut tracks: Vec<(&Track, usize)> = self
            .catalog
            .values()
            .filter(|t| t.artist == artist && !self.hides_track(t))
            .map(|t| (t, counts.get(t.id.as_str()).copied().unwrap_or(0)))
            .collect();
        tracks.sort_by(|a, b| a.0.title.cmp(&b.0.title));
        tracks.sort_by_key(|a| std::cmp::Reverse(a.1));
        tracks.into_iter().take(n).map(|(t, _)| t.clone()).collect()
    }

    /// Recommended albums: catalog tracks grouped by (album, artist),
    /// scored by summed plays, most-played group first. Only groups
    /// with artwork render as cards (the art is the draw).
    pub(crate) fn recommended_albums(&self, n: usize) -> Vec<AlbumGroup> {
        // Borrowed grouping: only the n kept groups clone their tracks
        // (this ran per frame once and cloned the whole catalog).
        let counts = self.play_counts();
        let mut groups: std::collections::HashMap<(&str, &str), Vec<&Track>> =
            std::collections::HashMap::new();
        for t in self.catalog.values() {
            let Some(album) = t.album.as_deref() else {
                continue;
            };
            if t.thumbnail_url.is_none() && t.thumbnail_large_url.is_none() {
                continue;
            }
            groups
                .entry((album, t.artist.as_str()))
                .or_default()
                .push(t);
        }
        let mut scored: Vec<(&str, &str, usize, Vec<&Track>)> = groups
            .into_iter()
            .map(|((album, artist), mut tracks)| {
                let plays: usize = tracks
                    .iter()
                    .map(|t| counts.get(t.id.as_str()).copied().unwrap_or(0))
                    .sum();
                tracks.sort_by(|a, b| a.id.cmp(&b.id));
                (album, artist, plays, tracks)
            })
            .collect();
        // Most-played group first; bigger groups then titles break
        // ties so the shelf order never shuffles between frames.
        scored.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| b.3.len().cmp(&a.3.len()))
                .then_with(|| a.0.cmp(b.0))
        });
        scored
            .into_iter()
            .take(n)
            .map(|(album, artist, plays, tracks)| AlbumGroup {
                title: album.to_string(),
                artist: artist.to_string(),
                plays,
                tracks: tracks.into_iter().cloned().collect(),
            })
            .collect()
    }

    /// Home album card action (menu Play / Shuffle / Add to queue).
    /// The card is built from cached songs, which may be one song of
    /// a 13-track album, so the real tracklist is fetched first and
    /// the action runs once it lands (see [`Self::settle_pending_album`]).
    pub(crate) fn home_album_action(
        &mut self,
        album: String,
        artist: String,
        intent: AlbumIntent,
    ) -> iced::Task<Message> {
        self.close_menu();
        self.show_suggest = false;
        // No card songs left: the card is gone, never fetch for air.
        if self.home_album_tracks(&album, &artist).is_empty() {
            self.status = self.language.album_not_cached(&album);
            return iced::Task::none();
        }
        let route = Self::album_route(&album, &artist);
        if self.album_live_tracks(&route).is_none() {
            let tasks = self.album_fetch_tasks(&route);
            if self.album_list_pending(&route) {
                self.begin_pending(PendingKind::Album, &route, intent != AlbumIntent::Queue);
                self.pending_album = Some(PendingAlbum {
                    route,
                    album,
                    artist,
                    intent,
                });
                self.status = self.language.loading_album_songs();
                self.publish_mpris();
                return iced::Task::batch(tasks);
            }
        }
        self.run_home_album(album, artist, intent)
    }

    /// Run a home album action on the best list known: the live
    /// tracklist (`track_no` order), else the cached card songs.
    pub(crate) fn run_home_album(
        &mut self,
        album: String,
        artist: String,
        intent: AlbumIntent,
    ) -> iced::Task<Message> {
        let route = Self::album_route(&album, &artist);
        let tracks = self
            .album_live_tracks(&route)
            .unwrap_or_else(|| self.home_album_tracks(&album, &artist));
        if tracks.is_empty() {
            self.status = self.language.album_not_cached(&album);
            return iced::Task::none();
        }
        let label = self.language.album_queue_label(&album);
        match intent {
            AlbumIntent::Play | AlbumIntent::Shuffle => {
                self.cancel_drag();
                self.play_fresh(tracks, &label, intent == AlbumIntent::Shuffle)
            }
            AlbumIntent::Queue => self.append_tracks(tracks, &label),
        }
    }

    /// Run the deferred home album action once its fetch for `key`
    /// (album route or browse id) is over, landed or failed.
    pub(crate) fn settle_pending_album(&mut self, key: &str) -> Option<iced::Task<Message>> {
        let p = self.pending_album.as_ref()?;
        let ours = p.route == key || self.album_browse_id(&p.route).as_deref() == Some(key);
        if !ours || self.album_list_pending(&p.route) {
            return None;
        }
        let p = self.pending_album.take()?;
        self.finish_pending(PendingKind::Album, &p.route, true);
        Some(self.run_home_album(p.album, p.artist, p.intent))
    }

    /// Tracks for one recommended-album group, in card order (id
    /// order, same as the shelf). Shared by the card play action and
    /// the card right-click menu so both queue the same list.
    pub(crate) fn home_album_tracks(&self, album: &str, artist: &str) -> Vec<Track> {
        self.recommended_albums(usize::MAX)
            .into_iter()
            .find(|g| g.title == album && g.artist == artist)
            .map(|g| g.tracks)
            .unwrap_or_default()
    }

    /// Recompute the memoized Home/Discovery shelves (quick picks,
    /// albums, more-from, weekly mix, forgotten). Ranking scans the
    /// whole catalog plus a history query, so views read the cache
    /// instead of paying that on every frame. Called on navigation
    /// and on Tick while the shelves are visible.
    /// Cheap fingerprint of the shelf inputs (sizes and newest
    /// entries): changes whenever a play, like, dislike, playlist
    /// edit, catalog growth, or language switch could move a shelf.
    pub(crate) fn home_shelves_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.catalog.len().hash(&mut h);
        self.liked.len().hash(&mut h);
        self.liked_order.last().hash(&mut h);
        self.disliked.len().hash(&mut h);
        self.history.len().hash(&mut h);
        self.history.last().hash(&mut h);
        self.history_full.len().hash(&mut h);
        self.history_full
            .last()
            .map(|e| (&e.track_id, e.played_at_unix))
            .hash(&mut h);
        self.user_playlists.len().hash(&mut h);
        self.user_playlists
            .iter()
            .map(|p| p.tracks.len())
            .sum::<usize>()
            .hash(&mut h);
        format!("{:?}", self.language).hash(&mut h);
        h.finish()
    }

    /// Tick-cadence refresh: re-rank only when the inputs changed, or
    /// after [`HOME_SHELVES_MAX_AGE`] as a safety net for in-place
    /// catalog edits the fingerprint cannot see. Every-tick ranking
    /// opened SQLite three times per tick on the GUI thread, which
    /// stalled typing (and waited on any concurrent writer's lock).
    pub(crate) fn refresh_home_shelves_if_stale(&mut self, now: std::time::Instant) {
        const HOME_SHELVES_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(10);
        let key = self.home_shelves_fingerprint();
        let fresh = self
            .home_shelves_key
            .is_some_and(|(k, at)| k == key && now.duration_since(at) < HOME_SHELVES_MAX_AGE);
        if !fresh {
            self.refresh_home_shelves();
        }
    }

    pub(crate) fn refresh_home_shelves(&mut self) {
        self.home_shelves_key = Some((self.home_shelves_fingerprint(), std::time::Instant::now()));
        let more_artist = self.top_artist();
        let more = more_artist
            .as_deref()
            .map(|a| self.more_from_artist(a, 8))
            .unwrap_or_default();
        self.home_shelves = HomeShelves {
            quick: self.quick_pick_tracks(8),
            albums: self.recommended_albums(10),
            more_artist,
            more,
            weekly: self.weekly_mix_tracks(),
            forgotten: self.forgotten_tracks(),
        };
    }

    /// User playlists for the Home library strip, in creation order,
    /// capped: every card renders a 544px hero, so an unbounded strip
    /// would pin one big texture per playlist.
    pub(crate) fn home_strip_playlists(&self) -> Vec<&Playlist> {
        const STRIP_CAP: usize = 12;
        self.user_playlists
            .iter()
            .filter(|p| !p.tracks.is_empty())
            .take(STRIP_CAP)
            .collect()
    }

    /// Uniform rows of tracks as art slots (`pitch` includes spacing
    /// and dividers): one entry per track (the row raster rows render;
    /// heroes warm on demand via [`large_art_task`]).
    pub(crate) fn track_row_slots(tracks: &[Track], y0: f32, pitch: f32) -> Vec<(String, f32)> {
        tracks
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                t.thumbnail_url
                    .as_deref()
                    .map(|u| (Self::row_art_url(u), y0 + i as f32 * pitch))
            })
            .collect()
    }

    /// Estimated text block height (line height ~1.35): mixed-page
    /// header math only, overscan absorbs the slack.
    pub(crate) fn text_h(size: f32) -> f32 {
        size * 1.35
    }

    /// Art slots for a scrollable key: (url, y-top) in display order.
    /// Uniform lists use exact pitches; mixed pages stack fixed header
    /// estimates (all heroes/cards/rows are fixed-size) under the same
    /// overscan, so estimate error only prefetches neighbors. Sources
    /// mirror the view builders exactly (same vecs, same order).
    pub(crate) fn art_slots(&self, key: &str) -> Vec<(String, f32)> {
        match key {
            "queue" => {
                let mut slots =
                    Self::track_row_slots(self.queue.items(), 0.0, QUEUE_ROW_H + DIVIDER_PX);
                let n = self.queue.len();
                let upcoming_h = if n > 0 {
                    n as f32 * (QUEUE_ROW_H + DIVIDER_PX) - DIVIDER_PX
                } else {
                    0.0
                };
                let auto_y0 = upcoming_h + 2.0 + Self::text_h(13.0) + 2.0;
                slots.extend(Self::track_row_slots(&self.autoplay, auto_y0, TRACK_ROW_H));
                slots
            }
            "body" => self.body_art_slots(),
            crate::np_tabs::NP_TAB_SCROLL => self.np_tab_art_slots(),
            // Library playlist list: one first-song thumb per row
            // (40px art + 2x8 padding, 2px spacing).
            "sidebar" => {
                // Empty playlists keep their row (placeholder art), so
                // positions follow the row index, not the art count.
                const PITCH: f32 = 58.0;
                let mut slots = Vec::new();
                for (i, pl) in self.playlist_heads().into_iter().enumerate() {
                    // Every mosaic tile sits on the same row.
                    let covers = self.mosaic_tracks(pl.tracks);
                    let y = i as f32 * PITCH;
                    slots.extend(Self::track_row_slots(&covers, y, 0.0));
                }
                slots
            }
            // Horizontal strip + dialogs need no sweeps (warmed on open).
            _ => Vec::new(),
        }
    }

    /// Art slots for the center body scrollable, per route. Header
    /// heights are fixed-size estimates (see constants above); rows
    /// and grids are exact.
    pub(crate) fn body_art_slots(&self) -> Vec<(String, f32)> {
        const CHIPS_H: f32 = 34.0;
        const SECTION_H: f32 = 32.0;
        match &self.route {
            Route::Home if self.home_feed_showing() => self.home_feed_art_slots(BODY_PAD),
            Route::Explore(target) => self.explore_art_slots(target, BODY_PAD),
            Route::Home => {
                // Vertical page scrolls under the "body" key (the "home"
                // key belongs to the horizontal strip, which needs no
                // sweep: its cards warm on nav).
                let mut y = BODY_PAD + Self::text_h(24.0) + 12.0;
                let mut slots = Vec::new();
                // Picks grid (same order as the view): the cards render
                // the hero key (`thumb_hero`), so only it is warmed.
                // New shelves above: quick-pick + more-from rows use
                // exact pitches; both card strips warm on nav (same
                // 544px key), so the y-flow just steps past them.
                let quick = &self.home_shelves.quick;
                if !quick.is_empty() {
                    y += Self::text_h(19.0) + 10.0;
                    for (k, pair) in quick.chunks(2).enumerate() {
                        for t in pair {
                            if let Some(url) = t.thumbnail_url.as_deref().map(Self::row_art_url) {
                                slots.push((url, y + k as f32 * ROW_PITCH));
                            }
                        }
                    }
                    y += quick.len().div_ceil(2) as f32 * ROW_PITCH + 12.0;
                }
                let lib_shown = self.user_playlists.iter().any(|p| !p.tracks.is_empty());
                if lib_shown {
                    y += Self::text_h(19.0) + 10.0 + HOME_CARD_H + HOME_STRIP_GAP + 12.0;
                }
                let albums = &self.home_shelves.albums;
                if !albums.is_empty() {
                    y += Self::text_h(19.0) + 10.0 + HOME_CARD_H + HOME_STRIP_GAP + 12.0;
                }
                let more = &self.home_shelves.more;
                if !more.is_empty() {
                    y += Self::text_h(19.0) + 10.0;
                    slots.extend(Self::track_row_slots(more, y, ROW_PITCH));
                    y += more.len() as f32 * ROW_PITCH + 12.0;
                }
                y += Self::text_h(19.0) + 12.0;
                y += Self::text_h(19.0) + 12.0;
                let picks = self.home_pick_tracks();
                let cols = self.grid_cols();
                for (i, t) in picks.iter().enumerate() {
                    let gy = y + (i / cols) as f32 * GRID_PITCH;
                    if let Some(url) = Self::hero_art_url(t) {
                        slots.push((url, gy));
                    }
                }
                slots
            }
            Route::Search => {
                let mut slots = Vec::new();
                let y0 = BODY_PAD + CHIPS_H + SEARCH_CHIPS_GAP;
                match self.search_filter {
                    SearchFilter::All => slots.extend(self.search_all_art_slots(y0)),
                    SearchFilter::Songs => {
                        slots.extend(Self::track_row_slots(&self.results.tracks, y0, ROW_PITCH))
                    }
                    SearchFilter::Albums => {
                        slots.extend(
                            self.grid_art_slots(
                                y0,
                                self.results
                                    .albums
                                    .iter()
                                    .filter_map(|a| self.album_cover(a))
                                    .collect(),
                            ),
                        );
                    }
                    SearchFilter::Artists => {
                        slots.extend(
                            self.grid_art_slots(
                                y0,
                                self.results
                                    .artists
                                    .iter()
                                    .filter_map(|a| {
                                        a.thumbnail_url
                                            .as_deref()
                                            .map(|u| yutu_core::hires_thumb_url(u, 544))
                                    })
                                    .collect(),
                            ),
                        );
                    }
                    SearchFilter::Playlists | SearchFilter::FeaturedPlaylists => {
                        // Playlist rows (same order as the view).
                        let list = if self.search_filter == SearchFilter::Playlists {
                            &self.results.playlists
                        } else {
                            &self.results.featured_playlists
                        };
                        for (i, p) in list.iter().enumerate() {
                            let y = y0 + i as f32 * ROW_PITCH;
                            if let Some(url) = Self::playlist_row_art(p) {
                                slots.push((url, y));
                            }
                        }
                    }
                    SearchFilter::Videos => {
                        let shown: Vec<Track> = self
                            .results
                            .videos
                            .iter()
                            .filter(|t| !self.hides_track(t))
                            .cloned()
                            .collect();
                        slots.extend(Self::track_row_slots(&shown, y0, ROW_PITCH));
                    }
                }
                slots
            }
            Route::PlaylistDetail(id) => {
                // Cover header (art beside or above the title block,
                // search pill inside it), a spacer, then rows.
                let header_h = if self.hero_stacked() {
                    HERO_STACKED_ART + 12.0 + 140.0
                } else {
                    PLAYLIST_COVER_PX
                };
                // Sort bar (own lists) is a 36px select; Favorites keeps
                // an 8px spacer in its place.
                let bar_h = if Some(id.as_str()) == Some(Self::FAVORITES_ID) {
                    8.0
                } else {
                    36.0
                };
                let y0 = BODY_PAD + header_h + 10.0 + bar_h + 10.0;
                match self.find_playlist(id) {
                    None => Vec::new(),
                    Some(p) => {
                        let ordered = self.playlist_ordered_tracks(&p);
                        let tracks: Vec<Track> = ordered
                            .iter()
                            .map(|t| self.find_track(&t.id).unwrap_or_else(|| t.clone()))
                            .collect();
                        Self::track_row_slots(&tracks, y0, ROW_PITCH)
                    }
                }
            }
            Route::Artist(id) => {
                let name = self.resolve_artist_name(id);
                let mut slots = Vec::new();
                // Header banner (top of page).
                if let Some(url) = self.artist_banner_url(id) {
                    slots.push((url, BODY_PAD));
                }
                let popular: Vec<Track> =
                    self.artist_display_tracks(id).into_iter().take(5).collect();
                // Banner, then the action pills row, then Popular.
                let pop_y0 = BODY_PAD + self.artist_banner_h() + 12.0 + PILL_H + 12.0 + SECTION_H;
                slots.extend(Self::track_row_slots(&popular, pop_y0, ROW_PITCH));
                let below_y0 = pop_y0 + popular.len() as f32 * ROW_PITCH + 12.0;
                let shelf_slots = self.artist_shelf_art_slots(id, below_y0);
                if !shelf_slots.is_empty() {
                    slots.extend(shelf_slots);
                    return slots;
                }
                let grid_y0 = below_y0 + SECTION_H;
                slots.extend(
                    self.grid_art_slots(
                        grid_y0,
                        self.artist_albums(&name)
                            .into_iter()
                            .take(5)
                            .filter_map(|a| self.album_cover(&a))
                            .collect(),
                    ),
                );
                slots
            }
            Route::ArtistShelf { channel, shelf } => {
                let y0 = BODY_PAD + Self::text_h(13.0) + 10.0 + Self::text_h(28.0) + 10.0;
                self.grid_art_slots(
                    y0,
                    self.artist_shelf_cards(channel, *shelf)
                        .into_iter()
                        .filter_map(|i| i.thumbnail_url)
                        .map(|u| yutu_core::hires_thumb_url(&u, 544))
                        .collect(),
                )
            }
            Route::ArtistSongs(id) => {
                let rows = self.artist_display_tracks(id);
                Self::track_row_slots(&rows, BODY_PAD + 160.0 + 12.0, ROW_PITCH)
            }
            // Album rows carry no art (the header owns the cover,
            // warmed on open and on tracklist arrival).
            Route::Album(_) => Vec::new(),
            Route::RemotePlaylist(id) => {
                let rows = self.remote_playlist_tracks(id);
                Self::track_row_slots(&rows, BODY_PAD + 180.0 + 12.0, ROW_PITCH)
            }
            Route::Discovery => {
                let weekly = &self.home_shelves.weekly;
                let forgotten = &self.home_shelves.forgotten;
                let mut slots = Self::track_row_slots(
                    weekly,
                    BODY_PAD + Self::text_h(22.0) + 10.0 + 32.0 + 10.0,
                    ROW_PITCH,
                );
                let fy0 = BODY_PAD
                    + Self::text_h(22.0)
                    + 10.0
                    + 32.0
                    + 10.0
                    + weekly.len() as f32 * ROW_PITCH
                    + 10.0
                    + 32.0
                    + 10.0;
                slots.extend(Self::track_row_slots(forgotten, fy0, ROW_PITCH));
                slots
            }
            Route::History => {
                // Mirrors `history_view`: title + count + filter input,
                // then one section column per month (header + uniform
                // rows). Overscan absorbs the input-height estimate.
                const FILTER_H: f32 = 42.0;
                let mut y = BODY_PAD
                    + Self::text_h(22.0)
                    + 10.0
                    + Self::text_h(12.0)
                    + 10.0
                    + FILTER_H
                    + 10.0;
                let mut slots = Vec::new();
                let (groups, _) = self.history_groups(now_unix(), self.history_limit);
                for (_, rows) in &groups {
                    y += Self::text_h(19.0) + 6.0;
                    slots.extend(Self::track_row_slots(rows, y, ROW_PITCH));
                    y += rows.len() as f32 * ROW_PITCH + 10.0;
                }
                slots
            }
            _ => Vec::new(),
        }
    }

    /// The top result card's art key (the 544px one for every kind).
    pub(crate) fn search_hero_url(&self, hero: &SearchHit) -> Option<String> {
        match hero {
            SearchHit::Song(t) => Self::hero_art_url(t),
            SearchHit::Album(a) => self.album_cover(a),
            SearchHit::Artist(a) => a
                .thumbnail_url
                .as_deref()
                .map(|u| yutu_core::hires_thumb_url(u, 544)),
            SearchHit::Playlist(p) => p
                .thumbnail_url
                .as_deref()
                .map(|u| yutu_core::hires_thumb_url(u, 544)),
        }
    }

    /// Art slots for the search All tab, from `y0` (under the chips):
    /// the same [`all_plan`] the view renders, at the same geometry
    /// (tall card beside the side rows when wide, else the compact
    /// card above them; sections stacked under fixed heading rows).
    pub(crate) fn search_all_art_slots(&self, y0: f32) -> Vec<(String, f32)> {
        /// Compact top result card (96px art + 14px padding each side).
        const HERO_H: f32 = 124.0;
        let plan = all_plan(&self.all_results, |t| self.hides_track(t));
        let wide = self.search_split();
        let head = SEARCH_HEAD_H + SEARCH_HEAD_GAP;
        let mut slots = Vec::new();
        let mut y = y0;
        let row_url = |t: &Track| t.thumbnail_url.as_deref().map(Self::row_art_url);
        if let Some(hero) = &plan.hero {
            let hero_url = self.search_hero_url(hero);
            if wide && !plan.side.is_empty() {
                if let Some(url) = hero_url {
                    slots.push((url, y + head + 20.0));
                }
                for (i, t) in plan.side.iter().enumerate() {
                    if let Some(url) = row_url(t) {
                        slots.push((url, y + head + i as f32 * ROW_PITCH));
                    }
                }
                y += head + SEARCH_TOP_H + SEARCH_SECTION_GAP;
            } else {
                if let Some(url) = hero_url {
                    slots.push((url, y + 14.0));
                }
                y += HERO_H + SEARCH_SECTION_GAP;
                if !plan.side.is_empty() {
                    y += head;
                    for (i, t) in plan.side.iter().enumerate() {
                        if let Some(url) = row_url(t) {
                            slots.push((url, y + i as f32 * ROW_PITCH));
                        }
                    }
                    y += plan.side.len() as f32 * ROW_PITCH + SEARCH_SECTION_GAP;
                }
            }
        }
        let cols = if wide { 2 } else { 1 };
        let cards = self.grid_cols();
        for section in &plan.sections {
            y += head;
            let body_h = match section {
                AllSection::Songs(v) | AllSection::Videos(v) => {
                    for (i, t) in v.iter().enumerate() {
                        if let Some(url) = row_url(t) {
                            slots.push((url, y + (i / cols) as f32 * ROW_PITCH));
                        }
                    }
                    v.len().div_ceil(cols) as f32 * ROW_PITCH
                }
                // Narrow: compact rows with the row raster.
                AllSection::Albums(v) if !wide => {
                    for (i, a) in v.iter().enumerate() {
                        if let Some(url) = self.album_row_cover(a) {
                            slots.push((url, y + i as f32 * ROW_PITCH));
                        }
                    }
                    v.len() as f32 * ROW_PITCH
                }
                AllSection::Artists(v) if !wide => {
                    for (i, a) in v.iter().enumerate() {
                        if let Some(url) = a.thumbnail_url.as_deref().map(Self::row_art_url) {
                            slots.push((url, y + i as f32 * ROW_PITCH));
                        }
                    }
                    v.len() as f32 * ROW_PITCH
                }
                AllSection::Playlists(v) if !wide => {
                    for (i, p) in v.iter().enumerate() {
                        if let Some(url) = Self::playlist_row_art(p) {
                            slots.push((url, y + i as f32 * ROW_PITCH));
                        }
                    }
                    v.len() as f32 * ROW_PITCH
                }
                AllSection::Albums(v) => {
                    slots.extend(
                        v.iter()
                            .take(cards)
                            .filter_map(|a| self.album_cover(a))
                            .map(|u| (u, y)),
                    );
                    HOME_CARD_H
                }
                AllSection::Artists(v) => {
                    slots.extend(
                        v.iter()
                            .take(cards)
                            .filter_map(|a| a.thumbnail_url.as_deref())
                            .map(|u| (yutu_core::hires_thumb_url(u, 544), y)),
                    );
                    HOME_CARD_H
                }
                AllSection::Playlists(v) => {
                    slots.extend(
                        v.iter()
                            .take(cards)
                            .filter_map(|p| p.thumbnail_url.as_deref())
                            .map(|u| (yutu_core::hires_thumb_url(u, 544), y)),
                    );
                    HOME_CARD_H
                }
            };
            y += body_h + SEARCH_SECTION_GAP;
        }
        slots
    }

    /// Card-grid art slots: row-major at the wrapped column count.
    pub(crate) fn grid_art_slots(&self, y0: f32, urls: Vec<String>) -> Vec<(String, f32)> {
        let cols = self.grid_cols();
        urls.into_iter()
            .enumerate()
            .map(|(i, url)| (url, y0 + (i / cols) as f32 * GRID_PITCH))
            .collect()
    }

    /// Cover/photo art by URL at any size (albums, artists).
    pub(crate) fn art_thumb(&self, url: Option<&str>, size: f32) -> iced::Element<'_, Message> {
        self.lazy_image(url, size)
    }

    /// Artist photo: a circle everywhere (cards, rows, headers, menus),
    /// like YouTube Music, with a person glyph until the photo lands.
    /// Same fixed footprint as [`Self::art_thumb`].
    pub(crate) fn artist_art(&self, url: Option<&str>, size: f32) -> iced::Element<'_, Message> {
        use iced::widget::{container, image};
        let body: iced::Element<'_, Message> = match url.and_then(|u| self.art_handle(u)) {
            Some(handle) => image(handle.clone())
                .width(size)
                .height(size)
                .border_radius(size / 2.0)
                .into(),
            None => icon("user-round", size * 0.4, tk().text_muted),
        };
        container(body)
            .style(art_bg_round(size))
            .padding(0)
            .width(iced::Length::Fixed(size))
            .height(iced::Length::Fixed(size))
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .into()
    }

    /// Art for a picture that is an artist (`round`) or not.
    pub(crate) fn art_or_artist(
        &self,
        url: Option<&str>,
        size: f32,
        round: bool,
    ) -> iced::Element<'_, Message> {
        if round {
            self.artist_art(url, size)
        } else {
            self.art_thumb(url, size)
        }
    }

    /// 40px artwork for rows/panel, music-note placeholder until loaded.
    /// A mix loading from this song spins on its art in every row that
    /// shows it (the menu that started it is gone).
    pub(crate) fn thumb(&self, track: &Track) -> iced::Element<'_, Message> {
        let busy = self.pending_look(PendingKind::Mix, &track.id);
        self.pending_art(self.thumb_sized(track, ROW_ART), busy, ROW_ART, 14.0)
    }

    /// Two-line song label for the narrow queue sidebar: the title
    /// wraps to at most two lines (40 chars + ellipsis), the artist is
    /// always a single truncated line below it, and the compact block
    /// is vertically centered by the fixed-height row container. The
    /// column clips, so a narrower window cuts text instead of painting
    /// over the duration/remove controls.
    pub(crate) fn track_text<'a>(
        title: &str,
        artist: &str,
        title_size: u16,
        color: iced::Color,
        explicit: bool,
    ) -> iced::Element<'a, Message> {
        use iced::widget::text::{LineHeight, Wrapping};
        use iced::widget::{column, text};
        use iced::Fill;
        // Explicit 1.25 line height keeps 1- and 2-line titles compact.
        const LH: f32 = 1.25;
        let artist_px = f32::from(title_size.saturating_sub(2).max(11));
        let title = text(truncate_title(title, 40))
            .size(f32::from(title_size))
            .color(color)
            .width(Fill)
            .line_height(LineHeight::Relative(LH));
        let artist = text(truncate_title(artist, 32))
            .size(artist_px)
            .color(tk().text_muted)
            .width(Fill)
            .wrapping(Wrapping::None)
            .line_height(LineHeight::Relative(LH));
        // The title wraps to two lines here, so the label leads the
        // one-line artist instead: the title keeps its full width and
        // the row its height.
        let artist: iced::Element<'a, Message> = if explicit {
            iced::widget::row![explicit_badge(), artist]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center)
                .into()
        } else {
            artist.into()
        };
        column![title, artist]
            .spacing(2)
            .width(Fill)
            .clip(true)
            .into()
    }

    /// Single-line song label for wide lists (search, library, radio,
    /// queue page): title and artist both truncate with an ellipsis and
    /// never wrap. The column clips, so in a narrow window the text cuts
    /// instead of painting over the duration/action controls, and every
    /// row shares one fixed height.
    pub(crate) fn track_text_single<'a>(
        title: &str,
        artist: &str,
        title_size: u16,
        color: iced::Color,
        explicit: bool,
        link: Option<&str>,
    ) -> iced::Element<'a, Message> {
        Self::track_text_weighted(title, artist, title_size, color, false, explicit, link)
    }

    /// Button-row variant of [`track_text_single`]: same two-line
    /// layout, button-weight type (queue rows sit inside buttons).
    pub(crate) fn btn_track_text_single<'a>(
        title: &str,
        artist: &str,
        title_size: u16,
        color: iced::Color,
        explicit: bool,
        link: Option<&str>,
    ) -> iced::Element<'a, Message> {
        Self::track_text_weighted(title, artist, title_size, color, true, explicit, link)
    }

    /// Two-line title/artist cell shared by both variants above.
    /// `link` names the artist inside the `artist` line ("Song ·
    /// Queen" holds "Queen"): that part opens the artist page
    /// ([`artist_line`]), the rest of the cell still plays.
    pub(crate) fn track_text_weighted<'a>(
        title: &str,
        artist: &str,
        title_size: u16,
        color: iced::Color,
        bold: bool,
        explicit: bool,
        link: Option<&str>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, text};
        use iced::Fill;
        let budget = if explicit {
            row_title_chars()
                .saturating_sub(EXPLICIT_TITLE_CHARS)
                .max(1)
        } else {
            row_title_chars()
        };
        let title = text(truncate_title(title, budget))
            .size(f32::from(title_size))
            .color(color)
            .wrapping(Wrapping::None);
        // Fill without the label (the row's old shape, pixel for
        // pixel); shrink with it, so the label sits right after.
        let title = if explicit { title } else { title.width(Fill) };
        let title = if bold {
            title.font(medium_font())
        } else {
            title
        };
        let title = with_explicit_badge(title, explicit);
        let artist_budget = row_title_chars().min(40);
        let artist_px = f32::from(title_size.saturating_sub(2).max(11));
        let artist: iced::Element<'a, Message> = match link {
            Some(name) => {
                let line = artist_line(artist, name, artist_budget)
                    .size(artist_px)
                    .width(Fill)
                    .wrapping(Wrapping::None);
                if bold {
                    line.font(medium_font()).into()
                } else {
                    line.into()
                }
            }
            None => {
                let line = text(truncate_title(artist, artist_budget))
                    .size(artist_px)
                    .color(tk().text_muted)
                    .width(Fill)
                    .wrapping(Wrapping::None);
                if bold {
                    line.font(medium_font()).into()
                } else {
                    line.into()
                }
            }
        };
        column![title, artist,]
            .spacing(2)
            .width(Fill)
            .clip(true)
            .into()
    }

    /// Idle remove-slot glyph: the blank frame at button-icon size.
    /// Parsed once (same precedent as the heart fill-flip); no tint
    /// needed since there is nothing to paint.
    pub(crate) fn empty_slot_icon(size: f32) -> iced::Element<'static, Message> {
        use iced::widget::svg;
        static EMPTY_HANDLE: std::sync::LazyLock<svg::Handle> =
            std::sync::LazyLock::new(|| svg::Handle::from_memory(EMPTY_SLOT_SVG.as_bytes()));
        svg(EMPTY_HANDLE.clone())
            .width(size)
            .height(size)
            .style(|_: &iced::Theme, _| svg::Style { color: None })
            .into()
    }
}
