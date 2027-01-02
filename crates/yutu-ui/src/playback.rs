//! yutu-ui playback: queue advance, resolve and transport core (split from lib.rs, no behavior change).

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
    /// Hero art URL: large preferred, rewritten to 544px server-side so
    /// the 300px drawer hero stays crisp. Shared by display and fetch so
    /// the cache key never drifts.
    pub(crate) fn hero_art_url(t: &Track) -> Option<String> {
        t.thumbnail_large_url
            .clone()
            .or(t.thumbnail_url.clone())
            .map(|u| yutu_core::hires_thumb_url(&u, 544))
    }

    /// Catalog-aware hero URL: stale queue rows fall back to catalog art,
    /// same as thumb_sized, so the drawer never stays empty while the
    /// player bar shows art.
    pub(crate) fn hero_art_for(&self, t: &Track) -> Option<String> {
        let merged = self.catalog.get(&t.id).unwrap_or(t);
        Self::hero_art_url(merged)
    }

    /// Decoded glow for the current collection page: a playlist glows
    /// with its cover song's glow (any decoded source, so it never
    /// swaps when the large cover lands), albums and artists by URL.
    pub(crate) fn page_backdrop_handle(&self) -> Option<iced::widget::image::Handle> {
        // Home's gradient, or the theme's (`home_backdrop.rs`).
        if let Some(glow) = self.page_glow() {
            return Some(glow.base.clone());
        }
        match &self.route {
            // Favorites glows from its generated cover (same 8x8 rule).
            Route::PlaylistDetail(id) if id == Self::FAVORITES_ID => {
                self.favorites_cover().map(|c| c.glow.clone())
            }
            Route::PlaylistDetail(id) => self
                .playlist_cover_track(id)
                .and_then(|t| self.track_blur(&t)),
            _ => self
                .page_backdrop_url()
                .and_then(|u| self.art_blur.get(&u).cloned()),
        }
    }

    /// Tones of the glow `track_blur` returns (same URL pick).
    pub(crate) fn track_blur_tone(
        &self,
        t: &Track,
    ) -> Option<(yutu_core::theme::Rgba, yutu_core::theme::Rgba)> {
        [self.hero_art_for(t), self.art_url_for(t, 40.0)]
            .into_iter()
            .flatten()
            .find(|u| self.art_blur.contains_key(u))
            .and_then(|u| self.art_blur_tone.get(&u).copied())
    }

    /// Tones of the glow `page_backdrop_handle` returns (none for the
    /// generated Favorites cover, whose gradient is theme-safe enough).
    pub(crate) fn page_backdrop_tone(
        &self,
    ) -> Option<(yutu_core::theme::Rgba, yutu_core::theme::Rgba)> {
        // Home's generated mid tones need no floor, a theme's may.
        if let Some(glow) = self.page_glow() {
            return glow.tones;
        }
        match &self.route {
            Route::PlaylistDetail(id) if id == Self::FAVORITES_ID => None,
            Route::PlaylistDetail(id) => self
                .playlist_cover_track(id)
                .and_then(|t| self.track_blur_tone(&t)),
            _ => self
                .page_backdrop_url()
                .and_then(|u| self.art_blur_tone.get(&u).copied()),
        }
    }

    /// Decoded glow for a song: its hero cover's, else its row art's.
    pub(crate) fn track_blur(&self, t: &Track) -> Option<iced::widget::image::Handle> {
        [self.hero_art_for(t), self.art_url_for(t, 40.0)]
            .into_iter()
            .flatten()
            .find_map(|u| self.art_blur.get(&u).cloned())
    }

    /// Cover file to decode a song's glow from: the hero art when it is
    /// on disk, else the row art (already cached from the lists).
    pub(crate) fn blur_source_url(&self, t: &Track) -> Option<String> {
        [self.hero_art_for(t), self.art_url_for(t, 40.0)]
            .into_iter()
            .flatten()
            .find(|u| artwork_file_exists(u))
    }

    /// Cover behind the top of a collection page (playlist cover,
    /// album cover, artist photo); `None` on every other page.
    pub(crate) fn page_backdrop_url(&self) -> Option<String> {
        match &self.route {
            // Generated in memory: nothing to download or decode.
            Route::PlaylistDetail(id) if id == Self::FAVORITES_ID => None,
            Route::PlaylistDetail(id) => self
                .playlist_cover_track(id)
                .and_then(|t| self.blur_source_url(&t).or_else(|| self.hero_art_for(&t))),
            Route::Album(id) => self.album_header_cover(id),
            Route::RemotePlaylist(id) => self.remote_playlist_cover(id),
            Route::Artist(id) => self.artist_banner_url(id),
            Route::ArtistSongs(id) => self.artist_header_photo(id),
            // The All tab glows with its top result (a song's row art
            // serves when the large cover is not on disk yet).
            Route::Search if self.search_filter == SearchFilter::All => {
                match all_plan(&self.all_results, |t| self.hides_track(t)).hero? {
                    SearchHit::Song(t) => self
                        .blur_source_url(t)
                        .or_else(|| self.search_hero_url(&SearchHit::Song(t))),
                    hero => self.search_hero_url(&hero),
                }
            }
            _ => None,
        }
    }

    /// Backdrops: once a wanted cover is on disk (the Now Playing cover
    /// while the drawer is open, the current page's cover), decode it on
    /// a blocking thread and keep an 8x8 downscale (a few bytes; views
    /// stretch it with linear filtering, which reads as a heavy blur of
    /// the cover's colors). Polled from Tick, so it lands whenever the
    /// cover does.
    pub(crate) fn art_blur_task(&mut self) -> iced::Task<Message> {
        let mut wanted: Vec<String> = Vec::with_capacity(5);
        // Now Playing glow for the live song and its neighbors, decoded
        // ahead so a song change shows its glow instantly (8x8 each, so
        // whichever cover is on disk serves: hero or row art).
        let items = self.queue.items();
        let pos = self.queue.position();
        let picks: Vec<Track> = match pos {
            Some(p) => (p.saturating_sub(1)..(p + 3).min(items.len()))
                .filter_map(|i| items.get(i).cloned())
                .collect(),
            None => Vec::new(),
        };
        for t in &picks {
            if self.track_blur(t).is_none() {
                wanted.extend(self.blur_source_url(t));
            }
        }
        if self.page_backdrop_handle().is_none() {
            wanted.extend(self.page_backdrop_url());
        }
        // Every library playlist's glow, a few per call, so opening one
        // paints its glow on the first frame (row covers are on disk).
        let mut ahead = 0;
        // Borrowed (runs every Tick): no playlist or track clones.
        for pl in self.playlist_heads() {
            if ahead >= BLUR_PREFETCH_PER_TICK {
                break;
            }
            if pl.id == Self::FAVORITES_ID {
                continue;
            }
            // Catalog row wins (fresh art); stored row is the fallback.
            let Some(t) = pl
                .first
                .map(|f| self.catalog.get(f.id.as_str()).unwrap_or(f))
            else {
                continue;
            };
            if self.track_blur(t).is_some() {
                continue;
            }
            if let Some(u) = self.blur_source_url(t) {
                if !self.art_blur_loading.contains(&u) && !wanted.contains(&u) {
                    wanted.push(u);
                    ahead += 1;
                }
            }
        }
        iced::Task::batch(
            wanted
                .into_iter()
                .map(|url| self.art_blur_decode(url))
                .collect::<Vec<_>>(),
        )
    }

    fn art_blur_decode(&mut self, url: String) -> iced::Task<Message> {
        if self.art_blur.contains_key(&url) || self.art_blur_loading.contains(&url) {
            return iced::Task::none();
        }
        let Some(path) = artwork_path_for(&url).filter(|p| std::path::Path::new(p).exists()) else {
            return iced::Task::none();
        };
        self.art_blur_loading.insert(url.clone());
        let look = tk().backdrop;
        iced::Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let img = image::open(&path).ok()?;
                    let side = look.blur.map_or(ART_BLUR_PX, |_| ART_BLUR_SHARP_PX);
                    let mut small = img
                        .resize_exact(side, side, image::imageops::FilterType::Triangle)
                        .to_rgba8();
                    // A theme's blur is in pixels of a full window.
                    if let Some(px) = look.blur {
                        let sigma = px * ART_BLUR_SHARP_PX as f32 / 1920.0;
                        small = image::imageops::blur(&small, sigma);
                    }
                    let mut rgba = small.into_raw();
                    look.grade(&mut rgba);
                    Some(rgba)
                })
                .await
                .ok()
                .flatten()
            },
            move |rgba| Message::ArtBlurReady {
                url: url.clone(),
                rgba,
            },
        )
    }

    /// Fetch the hero artwork unless cached/in-flight/cooled (drawer
    /// hero): the large URL first, falling back to the small one like
    /// the hero does. Catalog-aware so stale rows warm the same key
    /// they display.
    pub(crate) fn large_art_task(&mut self, t: &Track) -> Option<iced::Task<Message>> {
        let url = self.hero_art_for(t)?;
        if self.connection.offline
            || self.art_mem(&url).is_some()
            || self.artwork_loading.contains(&url)
            || artwork_file_exists(&url)
            || Self::cooled(&self.artwork_failed, &url)
        {
            return None;
        }
        self.artwork_loading.insert(url.clone());
        let url_for_msg = url.clone();
        Some(iced::Task::perform(
            async move { yutu_player::fetch_bytes(&url).await },
            move |result| Message::ArtworkReady {
                url: url_for_msg.clone(),
                result: result.map_err(|e| e.to_string()),
            },
        ))
    }

    /// Remove the manual-queue row at `i` (exactly that row, even when the
    /// song is queued twice). Removing the current song moves playback on,
    /// or stops when nothing follows.
    pub(crate) fn remove_queue_at(&mut self, i: usize) -> iced::Task<Message> {
        let Some(id) = self.queue.items().get(i).map(|t| t.id.clone()) else {
            self.status = self.language.not_in_queue(&format!("#{i}"));
            return iced::Task::none();
        };
        let was_current = self.queue.position() == Some(i);
        self.queue.remove_at(i);
        self.status = self.language.removed_from_queue(&id);
        if was_current {
            // The ghost must not keep playing: move on, or stop.
            if self.advance_queue() {
                self.apply_volume();
                self.publish_mpris();
                return self.play_current_task();
            }
            if let Some(a) = &self.audio {
                a.stop();
            }
            // Stopped, not finished: disarm both idle nets
            // (the index fell back to the previous song).
            self.heard_audio = false;
            self.stream_opened_at = None;
            self.position_secs = 0.0;
            self.loading_track = None;
        }
        iced::Task::none()
    }

    /// Play whatever is current (no-op on an empty queue). Fast paths first:
    /// a prefetched URL or a fresh cached URL plays instantly with no
    /// fetch; otherwise a resolve task runs (mpv streams the URL, rodio
    /// fetches the bytes). Sets `loading_track` so stale arrivals drop.
    pub(crate) fn play_current_task(&mut self) -> iced::Task<Message> {
        let Some(t) = self.queue.current().cloned() else {
            return iced::Task::none();
        };
        // Every audible play funnels through here: log it now so
        // Next, Prev, jumps, auto-advances, repeats, skips and bulk
        // plays all land in Recent, not just click-to-play.
        if !self.out_of_reach(&t) {
            self.log_play(&t);
        }
        // Immediate feedback: silence the old song the instant a new load
        // starts (resolving takes ~1s; the old track must not play over it).
        if let Some(audio) = &self.audio {
            audio.stop();
        }
        if self.prefetched.as_ref().is_some_and(|(id, _)| id != &t.id) {
            self.prefetched = None;
        }
        self.prefetch_attempted = None;
        self.preload.start_song(&t.id);
        self.resolve_attempts = 0;
        self.heard_audio = false;
        self.reset_play_report();
        self.reset_scrobble();
        self.stream_opened_at = None;
        self.loading_track = Some(t.id.clone());
        self.end_advanced = false;
        self.paused = false;
        self.paused_seek = false;
        self.seek_hold_until = None;
        self.position_secs = 0.0;
        // A new load cancels any pending resume seek (it belongs to a
        // previous track); the resume flow re-arms it afterwards.
        // A queued seek from the old track dies here too; seeks made
        // during this load re-arm it.
        self.pending_resume = None;
        self.pending_seek = None;
        self.autoload = false;
        self.restored_pending = false;
        // A new load also cancels any held seek drag (the preview
        // belongs to the old track); release afterwards is a no-op.
        self.seek_drag = None;
        self.seek_drag_at = None;
        self.seek_paused = false;
        // Lyrics page follows playback: swap the id in place (no back-stack
        // spam) and fetch the new song's lyrics unless cached.
        let mut follow_tasks: Vec<iced::Task<Message>> = Vec::new();
        if matches!(self.route, Route::Lyrics(_)) && self.route != Route::Lyrics(t.id.clone()) {
            self.route = Route::Lyrics(t.id.clone());
        }
        // Lyrics + hero warming on every track start, whatever the route.
        follow_tasks.extend(self.track_start_tasks(&t));
        // Saved on this device or preloaded: no network at all.
        if self.try_play_file(&t) {
            return iced::Task::batch(follow_tasks);
        }
        if self.connection.offline {
            self.hold_offline(&t);
            return iced::Task::batch(follow_tasks);
        }
        // Prefetched URL: instant, unless its expiry passed while we
        // sat paused (a stale URL fails slow in mpv; re-resolve fast).
        if let Some((_, url)) = self.prefetched.take() {
            let fresh =
                url_expiry(&url).is_none_or(|exp| exp > now_unix() as u64 + URL_FRESH_MARGIN_SECS);
            if fresh && self.try_play_url(&url, &t) {
                return iced::Task::batch(follow_tasks);
            }
        }
        // Fresh cached URL: instant (back/prev/replay never re-resolve).
        if let Some((url, expires)) = self.url_cache.get(&t.id).cloned() {
            if expires > now_unix() as u64 + URL_FRESH_MARGIN_SECS && self.try_play_url(&url, &t) {
                return iced::Task::batch(follow_tasks);
            }
        }
        self.status = self.language.loading_track(&t.title, &t.artist);
        let audio_task = match &self.audio {
            Some(a) if a.wants_stream() => Self::resolve_url_task(t.id),
            _ => Self::resolve_task(t.id),
        };
        follow_tasks.push(audio_task);
        iced::Task::batch(follow_tasks)
    }

    /// Startup autoload: buffer the restored track paused at the saved
    /// position so the first play/seek is instant (resolving takes ~1s).
    /// Unlike [`Self::play_current_task`] the display position is
    /// preserved (never flashes 00:00), the landing pauses instead
    /// of playing (see `autoload`: explicit transport clears it), and
    /// nothing is logged (buffering is not a play; the track is
    /// already the history tail from last session).
    pub(crate) fn autoload_current_task(&mut self) -> iced::Task<Message> {
        let Some(t) = self.queue.current().cloned() else {
            return iced::Task::none();
        };
        if let Some(audio) = &self.audio {
            audio.stop();
        }
        self.prefetch_attempted = None;
        self.preload.start_song(&t.id);
        self.resolve_attempts = 0;
        self.heard_audio = false;
        self.reset_play_report();
        self.reset_scrobble();
        self.stream_opened_at = None;
        self.loading_track = Some(t.id.clone());
        self.end_advanced = false;
        self.paused = true;
        self.paused_seek = false;
        self.seek_hold_until = None;
        // Display stays at the saved position through the load (Tick
        // preserves it while loading); the backend seeks there on
        // landing via `pending_resume`.
        self.pending_resume = (self.position_secs > 5.0).then_some(self.position_secs);
        self.pending_seek = None;
        self.restored_pending = false;
        self.autoload = true;
        self.seek_drag = None;
        self.seek_drag_at = None;
        self.seek_paused = false;
        let mut follow_tasks = self.track_start_tasks(&t);
        if self.try_play_file(&t) {
            return iced::Task::batch(follow_tasks);
        }
        if self.connection.offline {
            self.hold_offline(&t);
            return iced::Task::batch(follow_tasks);
        }
        self.status = self.language.loading_track(&t.title, &t.artist);
        let audio_task = match &self.audio {
            Some(a) if a.wants_stream() => Self::resolve_url_task(t.id),
            _ => Self::resolve_task(t.id),
        };
        follow_tasks.push(audio_task);
        iced::Task::batch(follow_tasks)
    }

    /// Abandon the in-flight load (Stop): its URL/bytes arrival no
    /// longer matches `loading_track`, so it drops as stale and never
    /// starts playback. The restore seek dies with it.
    pub(crate) fn cancel_load(&mut self) {
        self.loading_track = None;
        self.resolve_attempts = 0;
        self.pending_resume = None;
    }

    /// Resolve failure for the loading track: retry the same load up
    /// to [`MAX_RESOLVE_ATTEMPTS`] (transient yt-dlp/network flakes),
    /// then skip forward when a next song exists, else report honestly
    /// and hold. Never silently stuck, never an error loop (landing
    /// back on the same id, e.g. repeat loops, stops instead).
    pub(crate) fn retry_or_skip_failed(
        &mut self,
        failed_id: String,
        err: String,
    ) -> iced::Task<Message> {
        if self.connection_lost() {
            // Trying again (or the next song) would fail the same way.
            if let Some(t) = self.queue.current().cloned() {
                self.hold_offline(&t);
            }
            return iced::Task::none();
        }
        self.loading_track = None;
        self.pending_resume = None;
        // A queued seek survives retries of the same track (it is still
        // the user's target); skips clear it via `play_current_task`,
        // and the end-of-queue give-up below clears it outright.
        self.resolve_attempts += 1;
        if self.resolve_attempts < MAX_RESOLVE_ATTEMPTS {
            self.loading_track = Some(failed_id.clone());
            yutu_core::app_log::warn(
                "yutu-play",
                format_args!(
                    "resolve failed for {failed_id} ({err}); retrying ({}/{MAX_RESOLVE_ATTEMPTS})",
                    self.resolve_attempts
                ),
            );
            self.status = self
                .language
                .stream_retrying(self.resolve_attempts, MAX_RESOLVE_ATTEMPTS);
            self.publish_mpris();
            // Same backend choice as a fresh load (the queue never
            // moved, so no other state resets).
            return match &self.audio {
                Some(a) if a.wants_stream() => Self::resolve_url_task(failed_id),
                _ => Self::resolve_task(failed_id),
            };
        }
        let title = self
            .find_track(&failed_id)
            .map(|t| t.title.clone())
            .unwrap_or(failed_id.clone());
        self.log_error(format!(
            "Giving up on {failed_id} after {MAX_RESOLVE_ATTEMPTS} resolve attempts: {err}"
        ));
        if self.advance_queue() && !self.queue.current().is_some_and(|t| t.id == failed_id) {
            self.status = self.language.stream_skipped(&title, MAX_RESOLVE_ATTEMPTS);
            self.publish_mpris();
            // A startup autoload that skips stays paused (the user never
            // pressed play); play_current_task clears the flag, so carry
            // it over the track change.
            let autoload = self.autoload;
            let task = self.play_current_task();
            self.autoload = autoload;
            return task;
        }
        // Same song (repeat loop) or end of line: stop loudly instead
        // of cycling, and pin the end flag so Tick never retriggers.
        // (The give-up error above is the log entry for this stop too:
        // one entry per dead track, never per retry.)
        self.end_advanced = true;
        self.pending_seek = None;
        self.autoload = false;
        self.status = self.failure_line(self.language.fail_playback_tail(&title), &err);
        self.publish_mpris();
        iced::Task::none()
    }

    /// Best-effort instant play of a stream URL. True on success.
    /// Failures stay quiet here (status only): the bytes fallback
    /// usually recovers, and the give-up path logs if nothing does.
    pub(crate) fn try_play_url(&mut self, url: &str, t: &Track) -> bool {
        match &self.audio {
            Some(audio) => match audio.play_stream_url(url, t) {
                Ok(()) => {
                    if let Some(format) = yutu_core::AudioFormat::from_stream_url(url) {
                        self.info.put_stream_format(&t.id, format);
                    }
                    self.land_playback(t);
                    true
                }
                Err(e) => {
                    self.pending_resume = None;
                    self.status = self.failure_line(self.language.fail_playback(&t.title), &e);
                    false
                }
            },
            None => {
                self.pending_resume = None;
                self.pending_seek = None;
                self.status = self.language.stream_no_device();
                false
            }
        }
    }

    /// The backend took the current song (a stream or a saved file):
    /// apply what the user did while it loaded.
    pub(crate) fn land_playback(&mut self, t: &Track) {
        // Paused mid-load (play/pause while "Loading..."):
        // the landing must honor it, not start the song.
        let paused_mid_load = self.paused && !self.autoload;
        self.loading_track = None;
        self.stream_opened_at = Some((std::time::Instant::now(), t.id.clone()));
        self.status = self.language.playing_line(&t.title, &t.artist);
        let held = self.seek_drag.is_some();
        self.consume_deferred_seeks();
        // A resolve landing mid-drag stays silent until
        // release (the bar is held, not the backend).
        if held {
            if let Some(audio) = &self.audio {
                audio.pause();
            }
        }
        // A startup autoload buffers paused: silence the
        // backend right after the load (the user never
        // pressed play).
        if self.autoload {
            self.autoload = false;
            if let Some(audio) = &self.audio {
                audio.pause();
            }
            self.paused = true;
            self.status = self.language.paused_line(&t.title, &t.artist);
        } else if paused_mid_load {
            if let Some(audio) = &self.audio {
                audio.pause();
            }
            self.status = self.language.paused_line(&t.title, &t.artist);
        }
    }

    /// Flip shuffle. Turning on snapshots the order and physically shuffles
    /// the whole queue with the current track first (index 0); turning off
    /// restores the snapshot. Playback never skips: reorder retargets the
    /// current index by track id. Drags made while shuffled are absorbed by
    /// the id-restore (effectively undone on toggle-off).
    pub(crate) fn set_shuffle(&mut self, on: bool) {
        if self.queue.shuffle == on {
            return;
        }
        self.queue.shuffle = on;
        if !on {
            self.restore_shuffle();
            return;
        }
        self.pre_shuffle = Some(self.queue.items().iter().map(|t| t.id.clone()).collect());
        self.pre_shuffle_cur = self.queue.position().and_then(|cur| {
            self.queue.current().map(|t| {
                let rank = self.queue.items()[..cur]
                    .iter()
                    .filter(|x| x.id == t.id)
                    .count();
                (t.id.clone(), rank)
            })
        });
        let len = self.queue.len();
        if len <= 1 {
            return;
        }
        // Fisher-Yates over everything but current (xorshift, nanos seed);
        // the current track leads the new order at index 0.
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64)
            .unwrap_or(0x2545F491)
            ^ 0x9E3779B97F4A7C15;
        if seed == 0 {
            seed = 0x2545F491;
        }
        match self.queue.position() {
            None => {
                // Nothing playing yet: full shuffle, index stays None.
                let mut order: Vec<usize> = (0..len).collect();
                for i in (1..order.len()).rev() {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    order.swap(i, (seed as usize) % (i + 1));
                }
                let _ = self.queue.reorder(&order);
            }
            Some(cur) => {
                let cur = cur.min(len - 1);
                let mut others: Vec<usize> = (0..len).filter(|&i| i != cur).collect();
                for i in (1..others.len()).rev() {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    others.swap(i, (seed as usize) % (i + 1));
                }
                let mut order = vec![cur];
                order.extend(others);
                let _ = self.queue.reorder(&order);
            }
        }
    }

    /// Fisher-Yates permutation of 0..len (xorshift, nanos seed).
    pub(crate) fn shuffled_order(len: usize) -> Vec<usize> {
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64)
            .unwrap_or(0x2545F491)
            ^ 0x9E3779B97F4A7C15;
        if seed == 0 {
            seed = 0x2545F491;
        }
        let mut order: Vec<usize> = (0..len).collect();
        for i in (1..len).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            order.swap(i, (seed as usize) % (i + 1));
        }
        order
    }

    /// Drop the queue together with its "Playing from" context. Bumps
    /// the mix generation too, so a mix still in flight can never land
    /// on top of a queue the user replaced or cleared meanwhile.
    pub(crate) fn clear_queue(&mut self) {
        self.queue.clear();
        self.clear_queue_context();
    }

    /// The part of [`Self::clear_queue`] that is not the rows: "Playing
    /// from" and in-flight mixes.
    fn clear_queue_context(&mut self) {
        self.playing_from = None;
        self.playing_from_playlist = false;
        self.mix_gen = self.mix_gen.wrapping_add(1);
        self.cancel_pending(&[PendingKind::Mix, PendingKind::Album]);
    }

    /// The queue panel's Clear: drops every manual row except the live
    /// song (it keeps playing and stays "Now playing"), plus the
    /// "Playing from" context like [`Self::clear_queue`]. With nothing
    /// live, the whole queue goes.
    pub(crate) fn clear_up_next(&mut self) {
        let live = self.playback_alive();
        let shuffle = self.queue.shuffle;
        self.clear_queue_context();
        if live {
            self.queue.clear_except_current();
        } else {
            self.queue.clear();
        }
        if shuffle {
            // The unshuffle snapshot holds only what is left.
            self.pre_shuffle = Some(self.queue.items().iter().map(|t| t.id.clone()).collect());
            self.pre_shuffle_cur = self.queue.current().map(|t| (t.id.clone(), 0));
        }
    }

    /// Rows the queue panel's Clear would remove (the live song stays).
    pub(crate) fn clearable_queue_len(&self) -> usize {
        let live = self.playback_alive() && self.queue.current().is_some();
        self.queue.len() - usize::from(live)
    }

    /// Whether the current queue entry holds a live session: loading,
    /// paused (incl. a restored queue awaiting play), or a backend that
    /// still has a file. Stopped and end-of-queue idle report false.
    /// Rodio has no idle signal, so it always counts as alive there.
    pub(crate) fn playback_alive(&self) -> bool {
        self.loading_track.is_some()
            || self.paused
            || self.restored_pending
            || self.audio.as_ref().is_some_and(|a| !a.is_idle())
    }

    /// Play a YouTube Music mix (the `RDAMVM<seed>` watch radio): the
    /// seed leads, then the server's curated order (deduped, dislikes
    /// dropped). Replaces the queue and autoplay tail like any fresh
    /// context and labels it "Mix of Song - Artist" in the queue
    /// sidebar; never navigates. A mix of the live song keeps it
    /// playing (same-song no-op): only the rows around it change.
    pub(crate) fn play_mix(&mut self, seed: &str, tracks: Vec<Track>) -> iced::Task<Message> {
        let tracks = self.register_tracks(tracks);
        let seed_track = tracks
            .iter()
            .find(|t| t.id == seed)
            .cloned()
            .or_else(|| self.find_track(seed));
        let mut seen: HashSet<String> = HashSet::new();
        let mut seq: Vec<Track> = Vec::with_capacity(tracks.len() + 1);
        if let Some(t) = seed_track {
            seen.insert(t.id.clone());
            seq.push(t);
        }
        for t in tracks {
            if !self.disliked.contains(&t.id) && !self.hides_track(&t) && seen.insert(t.id.clone())
            {
                seq.push(t);
            }
        }
        let Some(head) = seq.first() else {
            self.status = self.language.mix_no_results(seed);
            return iced::Task::none();
        };
        let label = self.language.mix_of(&head.title, &head.artist);
        self.cancel_drag();
        // The mix plays in the server's curated order: drop shuffle and
        // the old queue's snapshot so toggling never resurrects it.
        self.queue.shuffle = false;
        self.pre_shuffle = None;
        self.pre_shuffle_cur = None;
        // Keep the seed only when it is actually live (playing, paused,
        // loading, or a restored session waiting on play). A stopped or
        // finished seed starts playing like any fresh mix.
        let live = self
            .queue
            .current()
            .filter(|t| t.id == seed && self.playback_alive())
            .cloned();
        let task = match live {
            Some(cur) => {
                // Keep the live entry (already resolved) and its audio;
                // only the queue around it is replaced.
                self.clear_queue();
                self.autoplay.clear();
                self.autoplay_for = None;
                let rest: Vec<Track> = seq[1..]
                    .iter()
                    .map(|t| self.resolve_for_play_mem(t))
                    .collect();
                self.cache_tracks(&rest);
                let art = self.artwork_tasks(&rest);
                self.queue.push(cur);
                for t in rest {
                    self.queue.push(t);
                }
                self.queue.jump_to(0);
                self.status = self.language.queued_tracks(&label, seq.len());
                iced::Task::batch(art)
            }
            None => self.play_fresh(seq, &label, false),
        };
        self.playing_from = Some(label);
        self.playing_from_playlist = false;
        self.publish_mpris();
        task
    }

    /// Tag the queue as a playlist played as-is when `label` (a
    /// `playlist_queue_label`) is what it now plays from: called after
    /// a playlist play path, so a refused play (nothing playable) never
    /// tags the old queue.
    pub(crate) fn mark_playlist_source(&mut self, label: &str) {
        if self.playing_from.as_deref() == Some(label) {
            self.playing_from_playlist = true;
        }
    }

    /// [`Self::play_fresh`] for a playlist played as-is (tagged, so the
    /// queue panel offers no "Save as playlist").
    pub(crate) fn play_fresh_playlist(
        &mut self,
        tracks: Vec<Track>,
        label: &str,
        shuffle: bool,
    ) -> iced::Task<Message> {
        let task = self.play_fresh(tracks, label, shuffle);
        self.mark_playlist_source(label);
        task
    }

    /// [`Self::queue_many_at`] for a playlist played as-is (tagged).
    pub(crate) fn queue_playlist_at(
        &mut self,
        tracks: Vec<Track>,
        label: &str,
        start: usize,
    ) -> iced::Task<Message> {
        let task = self.queue_many_at(tracks, label, start);
        self.mark_playlist_source(label);
        task
    }

    /// Fresh-context play with optional full shuffle: replaces the
    /// queue, snapshots the incoming order for toggle-off, shuffles the
    /// source list first (so the queued order - and its first fetch -
    /// is already shuffled, random head included), then queues. Always
    /// reshuffles, even when shuffle mode was already on.
    pub(crate) fn play_fresh(
        &mut self,
        tracks: Vec<Track>,
        label: &str,
        shuffle: bool,
    ) -> iced::Task<Message> {
        self.clear_queue();
        self.autoplay.clear();
        self.autoplay_for = None;
        self.drag = None;
        let mut tracks = tracks;
        if shuffle {
            self.pre_shuffle = Some(tracks.iter().map(|t| t.id.clone()).collect());
            let order = Self::shuffled_order(tracks.len());
            let mut shuffled = Vec::with_capacity(tracks.len());
            for i in order {
                shuffled.push(tracks[i].clone());
            }
            tracks = shuffled;
        }
        let task = self.queue_many(tracks, label);
        if shuffle {
            // First-occurrence seating if duplicates exist (see restore).
            self.pre_shuffle_cur = self.queue.current().map(|t| (t.id.clone(), 0));
            self.queue.shuffle = true;
        }
        self.publish_mpris();
        task
    }

    /// Restore the pre-shuffle order. Ids added while shuffled keep their
    /// relative order at the end; removed ids vanish with their rows.
    /// Duplicate ids are matched occurrence-by-occurrence (used-index set)
    /// so the result is always a valid permutation. The current track
    /// keeps playing: an unchanged current re-seats its snapshot
    /// occurrence, a moved current re-seats its restore-time occurrence
    /// (`reorder` alone retargets duplicates by first match). Pure index
    /// moves: playback never restarts.
    pub(crate) fn restore_shuffle(&mut self) {
        let Some(snap) = self.pre_shuffle.take() else {
            return;
        };
        let snap_cur = self.pre_shuffle_cur.take();
        let cur_fix: Option<(String, usize)> = self.queue.position().and_then(|cur| {
            self.queue.current().map(|t| {
                let rank = self.queue.items()[..cur]
                    .iter()
                    .filter(|x| x.id == t.id)
                    .count();
                // Unchanged since snapshot: the snapshot occurrence is
                // the track the user was on, not this first match.
                if snap_cur.as_ref().is_some_and(|(id, _)| id == &t.id) {
                    snap_cur.clone().expect("checked")
                } else {
                    (t.id.clone(), rank)
                }
            })
        });
        let items = self.queue.items();
        let mut used = vec![false; items.len()];
        let mut order: Vec<usize> = Vec::with_capacity(items.len());
        for id in &snap {
            if let Some(i) = items
                .iter()
                .enumerate()
                .filter(|(i, _)| !used[*i])
                .find(|(_, t)| &t.id == id)
                .map(|(i, _)| i)
            {
                used[i] = true;
                order.push(i);
            }
        }
        for (i, _) in items.iter().enumerate() {
            if !used[i] {
                order.push(i);
            }
        }
        let _ = self.queue.reorder(&order);
        // Re-seat the exact occurrence (see doc comment above).
        if let Some((id, rank)) = cur_fix {
            let mut seen = 0;
            for (i, t) in self.queue.items().iter().enumerate() {
                if t.id == id {
                    if seen == rank {
                        self.queue.jump_to(i);
                        break;
                    }
                    seen += 1;
                }
            }
        }
    }

    /// Next-song prefetch due check (pure for tests): once the current
    /// song has played [`PREFETCH_AFTER_SECS`] (songs skipped past in
    /// a flick never fire), with nothing loading and the next song not
    /// already warm (prefetch slot or a fresh cached URL). A queue edit
    /// that changes the next song makes it due again. Fires once per
    /// track (see `prefetch_attempted`); failures stay silent until the
    /// advance, which retries with its own budget.
    pub(crate) fn prefetch_due(&self, position_secs: f64) -> Option<String> {
        if self.connection.offline
            || self.paused
            || self.loading_track.is_some()
            || position_secs < PREFETCH_AFTER_SECS
        {
            return None;
        }
        let next = self.peek_next_id()?;
        // Plays from a file: nothing to warm.
        if self.downloads.is_saved(&next) || self.preload.has(&next) {
            return None;
        }
        if self.prefetched.as_ref().is_some_and(|(id, _)| *id == next) {
            return None;
        }
        let now = now_unix() as u64;
        if self
            .url_cache
            .get(&next)
            .is_some_and(|(_, expires)| *expires > now + URL_FRESH_MARGIN_SECS)
        {
            return None;
        }
        Some(next)
    }

    /// Remember a resolved stream URL until its `expire=` stamp (URLs
    /// without one are not cached). Dead entries are swept first, then
    /// the cap holds: unbounded sessions must not pin a URL per song.
    pub(crate) fn cache_stream_url(&mut self, track_id: &str, url: &str) {
        let Some(expires) = url_expiry(url) else {
            return;
        };
        let now = now_unix() as u64;
        self.url_cache.retain(|_, (_, exp)| *exp > now);
        if self.url_cache.len() >= URL_CACHE_CAP && !self.url_cache.contains_key(track_id) {
            if let Some(key) = self.url_cache.keys().next().cloned() {
                self.url_cache.remove(&key);
            }
        }
        self.url_cache
            .insert(track_id.to_string(), (url.to_string(), expires));
    }

    /// Open-failure watchdog predicate (pure, Tick-tested): a stream
    /// URL handed to mpv at least [`STREAM_OPEN_GRACE`] ago, with the
    /// backend idle (no file) and nothing ever heard. The EOF net's
    /// mirror image: it needs heard audio, this needs none. Paused,
    /// loading, and drag-held states never qualify (a paused autoload
    /// that failed is caught on resume); rodio never reports idle.
    pub(crate) fn stream_open_failed(&self, now: std::time::Instant) -> bool {
        !self.paused
            && !self.heard_audio
            && self.loading_track.is_none()
            && self.seek_drag.is_none()
            && self.stream_opened_at.as_ref().is_some_and(|(at, id)| {
                now.saturating_duration_since(*at) >= STREAM_OPEN_GRACE
                    && self.queue.current().is_some_and(|t| &t.id == id)
            })
            && self
                .audio
                .as_ref()
                .is_some_and(|a| a.wants_stream() && a.is_idle())
    }

    /// EOF safety net predicate (pure, Tick-tested): true when the raw
    /// backend clock reads idle (0/0) after audible playback of a live
    /// load, or when the backend itself reports holding no file (mpv
    /// idle: the duration property can outlive the file, so 0/0 alone
    /// can miss the end). Paused, already-advanced, loading,
    /// never-heard, and empty states never qualify, so gaps, failures,
    /// and Stop stay put.
    pub(crate) fn eof_idle(&self, raw_pos: f64, raw_dur: f64) -> bool {
        !self.paused
            && !self.end_advanced
            && self.loading_track.is_none()
            && self.heard_audio
            && self.queue.current().is_some()
            && ((raw_pos <= 0.0 && raw_dur <= 1.0)
                || self.audio.as_ref().is_some_and(|a| a.is_idle()))
    }

    /// Id of the likely next track (repeat-all wraps), for prefetching.
    /// Repeat One needs none: the same song replays from the cache.
    pub(crate) fn peek_next_id(&self) -> Option<String> {
        if self.queue.repeat == yutu_player::RepeatMode::One {
            return None;
        }
        let items = self.queue.items();
        if items.is_empty() {
            return self.autoplay.first().map(|t| t.id.clone());
        }
        let pos = self.queue.position().unwrap_or(0);
        if pos + 1 < items.len() {
            Some(items[pos + 1].id.clone())
        } else if self.queue.repeat == yutu_player::RepeatMode::All {
            items.first().map(|t| t.id.clone())
        } else {
            self.autoplay.first().map(|t| t.id.clone())
        }
    }

    /// Same fetch without touching the status line (bulk actions keep theirs).
    /// Lyrics + hero art warming for a track start (every advance path
    /// funnels through play/fetch_current_task, so both call this).
    pub(crate) fn track_start_tasks(&mut self, t: &Track) -> Vec<iced::Task<Message>> {
        let mut tasks = Vec::new();
        // New song with the drawer open: back to the top (hero)
        // instead of keeping the old song's scroll depth; the follow
        // run re-arms from scratch (same rule as opening the drawer)
        // and centers the verse once playback passes its timestamp.
        // The 0.0 echo matches a pending command, so no takeover fires.
        if self.drawer_open {
            self.drawer_scroll = 0.0;
            self.lyrics_follow = true;
            self.lyrics_follow_at = None;
            self.record_lyrics_cmd(0.0);
            tasks.push(Self::lyrics_scroll_task(0.0));
        }
        if let Some(art) = self.large_art_task(t) {
            tasks.push(art);
        }
        // Warm rows ahead (current + next 5, thumbs): art lands without
        // waiting for another payload, and failures retry since
        // ArtworkReady clears the loading flag on error.
        if let Some(pos) = self.queue.position() {
            let ahead: Vec<Track> = self
                .queue
                .items()
                .iter()
                .skip(pos)
                .take(6)
                .cloned()
                .collect();
            tasks.extend(self.artwork_tasks(&ahead));
        }
        #[cfg(any(feature = "lyrics", feature = "innertube"))]
        {
            tasks.extend(self.start_lyrics_fetch(t.clone()));
        }
        tasks
    }

    pub(crate) fn fetch_current_task(&mut self) -> iced::Task<Message> {
        match self.queue.current().cloned() {
            None => iced::Task::none(),
            Some(t) => {
                // Same logging contract as `play_current_task`: every
                // audible play lands in Recent with durable metadata.
                if !self.out_of_reach(&t) {
                    self.log_play(&t);
                }
                // Same cut-the-old-song feedback as the streaming path.
                if let Some(audio) = &self.audio {
                    audio.stop();
                }
                self.resolve_attempts = 0;
                self.heard_audio = false;
                self.stream_opened_at = None;
                self.prefetch_attempted = None;
                self.preload.start_song(&t.id);
                self.loading_track = Some(t.id.clone());
                self.end_advanced = false;
                self.paused = false;
                self.paused_seek = false;
                self.seek_hold_until = None;
                self.position_secs = 0.0;
                // New load cancels any pending resume seek (see above).
                // A queued seek from the old track dies here too.
                self.pending_resume = None;
                self.pending_seek = None;
                self.autoload = false;
                self.restored_pending = false;
                // ...and any held seek drag (preview belongs to the old
                // track); release afterwards is a no-op.
                self.seek_drag = None;
                self.seek_drag_at = None;
                self.seek_paused = false;
                let mut tasks = self.track_start_tasks(&t);
                if !self.try_play_file(&t) {
                    if self.connection.offline {
                        self.hold_offline(&t);
                    } else {
                        tasks.push(Self::resolve_task(t.id));
                    }
                }
                iced::Task::batch(tasks)
            }
        }
    }

    /// Manual queue first (shuffle/repeat apply there); when it truly ends
    /// and repeat is Off, the autoplay tail shifts in head-first so the
    /// single current-pointer (progress/lyrics/MPRIS) keeps working.
    /// True when current changed.
    pub(crate) fn advance_queue(&mut self) -> bool {
        self.advance_inner(false)
    }

    /// Manual Next path: Repeat One never replays here, only at the
    /// natural end of a song.
    pub(crate) fn advance_queue_manual(&mut self) -> bool {
        self.advance_inner(true)
    }

    /// Back button (bar, key, widget): past the first seconds the song
    /// restarts from 00:00 (instant seek, no reload); inside them the
    /// previous song plays. At the head with no previous song, restart
    /// in place instead of reloading (same sound, no network round
    /// trip). The clock read is the displayed position, matching what
    /// the progress bar shows.
    pub(crate) fn prev_task(&mut self) -> iced::Task<Message> {
        if self.position_secs > PREV_RESTART_SECS {
            self.seek_to_secs(0.0);
            self.publish_mpris();
            return iced::Task::none();
        }
        let before = self.queue.position();
        if self.queue.prev_track().is_some() {
            if self.queue.position() == before {
                self.seek_to_secs(0.0);
                self.publish_mpris();
                return iced::Task::none();
            }
            self.apply_volume();
            self.publish_mpris();
            return self.play_current_task();
        }
        iced::Task::none()
    }

    pub(crate) fn advance_inner(&mut self, manual: bool) -> bool {
        if self.connection.offline && self.advance_to_saved() {
            return true;
        }
        // Shuffle is a physical order (see set_shuffle), so the walk is
        // always linear: no repeats, a real end, then autoplay.
        let advanced = if manual {
            self.queue.next_manual().is_some()
        } else {
            self.queue.next_track().is_some()
        };
        if advanced {
            return true;
        }
        // Repeat All/One loop the manual queue by design (like
        // Spotify's repeat); only Off reaches autoplay.
        if self.queue.repeat != yutu_player::RepeatMode::Off {
            return false;
        }
        if self.autoplay.is_empty() {
            return false;
        }
        let t = self.autoplay.remove(0);
        self.queue.push(t);
        self.queue.jump_to(self.queue.len().saturating_sub(1));
        true
    }
}
