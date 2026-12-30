//! yutu-ui update: Elm update dispatcher and sync update (split from lib.rs, no behavior change).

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
    /// Synchronous state updates (plus stream-resolve tasks, which are
    /// Iced-side async, not scrobble submits). Publishes MPRIS before
    /// returning; the `PlayStreamId` early return publishes explicitly.
    pub(crate) fn update_sync(&mut self, message: Message) -> iced::Task<Message> {
        match message {
            Message::Control(_) => unreachable!("control calls are dispatched in update()"),
            #[cfg(feature = "cast")]
            Message::Cast(_) => unreachable!("cast messages are dispatched in update()"),
            Message::Video(_) => unreachable!("video messages are dispatched in update()"),
            #[cfg(feature = "recognize")]
            Message::Recognize(_) => {
                unreachable!("recognize messages are dispatched in update()")
            }
            Message::Info(_) => unreachable!("info messages are dispatched in update()"),
            Message::NpTabs(_)
            | Message::Translate(_)
            | Message::Account(_)
            | Message::ConnectionProbed(_)
            | Message::Key(..)
            | Message::Keybinds(_)
            | Message::Settings(_) => {
                unreachable!(
                    "tab, translate, account, connection, key and settings messages are dispatched in update()"
                )
            }
            Message::Save(_) | Message::Downloads(_) | Message::Library(_) => {
                unreachable!("save, download and library messages are dispatched in update()")
            }
            Message::PlayTrack(_) | Message::EnqueueTrack(_) => {
                unreachable!("play actions are dispatched in update()")
            }
            Message::ScrobbleSubmitted { .. } => {
                unreachable!("scrobble results are dispatched in update()")
            }
            Message::Navigate(r) => {
                // Search tab lands here: focus the top search field
                // with its query selected for replacing.
                let focus = if r == Route::Search {
                    Self::focus_search_select_all()
                } else {
                    iced::Task::none()
                };
                self.navigate(r);
                self.publish_mpris();
                let explore = self.explore_tick(std::time::Instant::now());
                #[cfg(feature = "innertube")]
                let explore =
                    iced::Task::batch([explore, self.library_tick(std::time::Instant::now())]);
                return iced::Task::batch([self.ensure_visible_tasks(), focus, explore]);
            }
            Message::OpenUrl(url) => {
                // Best effort: a missing opener only logs (stderr
                // keeps the detail, the status line stays quiet).
                if let Err(e) = open::that_detached(&url) {
                    yutu_core::app_log::warn("yutu-ui", format!("open {url} failed: {e}"));
                }
            }
            Message::CopyLink(url) => {
                self.close_menu();
                self.status = self.language.link_copied();
                return iced::clipboard::write(url);
            }
            Message::NoOp => {}
            Message::CheckForUpdates => {
                // One probe at a time, and never under a download (the
                // settings button is replaced then; button spam and Tick
                // races collapse into the in-flight work).
                if self.update_checking || self.update_phase != UpdatePhase::Idle {
                    return iced::Task::none();
                }
                #[cfg(feature = "update")]
                {
                    self.update_manual = true;
                    self.update_checking = true;
                    self.status = self.language.checking_for_updates();
                    self.publish_mpris();
                }
                #[cfg(not(feature = "update"))]
                {
                    self.status = self.language.needs_update_check();
                    self.publish_mpris();
                }
                // Offline builds: no HTTP client, the task is a no-op.
                return Self::update_check_task(crate::APP_VERSION.to_string());
            }
            Message::UpdateCheckCompleted { result } => {
                self.update_checking = false;
                self.update_checked = true;
                let manual = std::mem::replace(&mut self.update_manual, false);
                match result {
                    Ok(info) => {
                        // Omitted tags never arm the auto-modal (manual
                        // checks still report them: explicit intent).
                        let omitted =
                            self.update_skipped_tag.as_deref() == Some(info.latest_tag.as_str());
                        if info.newer && (manual || !omitted) {
                            self.update_available = Some(info.clone());
                            if !manual {
                                self.pending_update = Some(info.clone());
                                if self.modal_target() == 0.0 {
                                    self.modal_anim = 0.0;
                                }
                                self.clear_hovers();
                                self.status = self.language.update_available(&info.latest_tag);
                                self.publish_mpris();
                                return Self::unfocus_task();
                            }
                            self.status = self.language.update_available(&info.latest_tag);
                            self.publish_mpris();
                        } else {
                            self.update_available = None;
                            // The silent startup probe stays out of the
                            // way when there is nothing to report; only
                            // manual checks confirm up-to-date.
                            if manual {
                                self.status = self.language.up_to_date(crate::APP_VERSION);
                                self.publish_mpris();
                            }
                        }
                    }
                    Err(e) => {
                        self.update_available = None;
                        yutu_core::app_log::warn("yutu-update", format!("check: {e}"));
                        // Same silence rule as up-to-date: startup stays
                        // on Ready, manual checks report honestly.
                        if manual {
                            self.status = self.failure_line(self.language.fail_update_check(), &e);
                            self.publish_mpris();
                        }
                    }
                }
            }
            Message::UpdateAndRestart => {
                // One download at a time (the button is replaced while
                // busy; spam collapses here).
                if self.update_phase != UpdatePhase::Idle {
                    return iced::Task::none();
                }
                let Some(info) = self
                    .pending_update
                    .clone()
                    .or_else(|| self.update_available.clone())
                else {
                    return iced::Task::none();
                };
                #[cfg(feature = "update")]
                {
                    if yutu_core::release_asset_for(&info.latest_tag).is_none() {
                        self.status = self.language.update_no_build();
                        self.publish_mpris();
                        return iced::Task::none();
                    }
                    self.update_gen += 1;
                    let gen = self.update_gen;
                    self.update_phase = UpdatePhase::Downloading;
                    self.update_progress = Some((0, None));
                    // Progress lives in the modal: make sure it is open
                    // (settings starts it closed).
                    if self.pending_update.is_none() {
                        self.pending_update = Some(info.clone());
                        if self.modal_target() == 0.0 {
                            self.modal_anim = 0.0;
                        }
                    }
                    self.publish_mpris();
                    return Self::update_download_task(info.latest_tag, gen);
                }
                #[cfg(not(feature = "update"))]
                {
                    let _ = info;
                    self.status = self.language.needs_update_check();
                    self.publish_mpris();
                    return iced::Task::none();
                }
            }
            Message::UpdateOmitVersion => {
                // Skip this version forever: persisted, the auto-modal
                // never shows it again (a newer tag still prompts).
                if let Some(info) = self
                    .pending_update
                    .clone()
                    .or_else(|| self.update_available.clone())
                {
                    self.update_skipped_tag = Some(info.latest_tag.clone());
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ = store.set_pref("update_skipped_tag", &info.latest_tag);
                    }
                }
                self.update_available = None;
                self.dismiss_update_modal();
            }
            Message::UpdateLater => {
                // Dismiss for this session only: the settings row keeps
                // offering the update, next launch prompts again.
                self.dismiss_update_modal();
            }
            Message::UpdateProgress {
                gen,
                downloaded,
                total,
            } => {
                // Stale ticks from a dismissed modal drop (same
                // quarantine as the import ticks).
                if gen != self.update_gen {
                    return iced::Task::none();
                }
                self.update_progress = Some((downloaded, total));
            }
            Message::UpdateDownloaded { gen, result } => {
                if gen != self.update_gen {
                    return iced::Task::none();
                }
                match result {
                    Ok(downloaded) => {
                        self.update_phase = UpdatePhase::Installing;
                        self.publish_mpris();
                        return Self::update_install_task(downloaded);
                    }
                    Err(e) => {
                        self.update_phase = UpdatePhase::Idle;
                        self.update_progress = None;
                        yutu_core::app_log::warn("yutu-update", format!("download: {e}"));
                        self.status = self.failure_line(self.language.fail_update_download(), &e);
                        self.publish_mpris();
                    }
                }
            }
            Message::UpdateInstalled { result } => match result {
                Ok(relaunch) => {
                    #[cfg(feature = "update")]
                    {
                        use yutu_core::Relaunch as R;
                        // Persist the session before leaving (the Tick
                        // saver may not have run since the last change).
                        self.persist_queue();
                        let come_back = match relaunch {
                            R::Exec(exe) => yutu_core::relaunch_at(&exe),
                            R::OpenApp(app) => yutu_core::open_path(&app),
                            R::SpawnedInstaller => Ok(()),
                        };
                        match come_back {
                            Ok(()) => std::process::exit(0),
                            Err(e) => {
                                self.update_phase = UpdatePhase::Idle;
                                self.update_progress = None;
                                yutu_core::app_log::warn("yutu-update", format!("restart: {e}"));
                                self.status =
                                    self.failure_line(self.language.fail_update_restart(), &e);
                                self.publish_mpris();
                            }
                        }
                    }
                    #[cfg(not(feature = "update"))]
                    {
                        let _ = relaunch;
                    }
                }
                Err(e) => {
                    self.update_phase = UpdatePhase::Idle;
                    self.update_progress = None;
                    yutu_core::app_log::warn("yutu-update", format!("install: {e}"));
                    self.status = self.failure_line(self.language.fail_update_install(), &e);
                    self.publish_mpris();
                }
            },
            Message::NavBack => {
                // Side buttons never disturb a drag (Esc owns cancel);
                // menus and the popup dismiss first, second press goes.
                // Header buttons share this message, so they inherit the
                // same dismiss-first order by design (one code path).
                if self.drag.is_some() {
                    return iced::Task::none();
                }
                if self.context_menu.is_some()
                    || self.pl_menu.is_some()
                    || self.coll_menu.is_some()
                    || self.sort_menu.is_some()
                {
                    self.close_menu();
                    return iced::Task::none();
                }
                if self.show_suggest {
                    self.show_suggest = false;
                    return iced::Task::none();
                }
                self.go_back();
                self.publish_mpris();
                return self.ensure_visible_tasks();
            }
            Message::NavForward => {
                if self.drag.is_some() {
                    return iced::Task::none();
                }
                if self.context_menu.is_some()
                    || self.pl_menu.is_some()
                    || self.coll_menu.is_some()
                    || self.sort_menu.is_some()
                {
                    self.close_menu();
                    return iced::Task::none();
                }
                if self.show_suggest {
                    self.show_suggest = false;
                    return iced::Task::none();
                }
                self.go_forward();
                self.publish_mpris();
                return self.ensure_visible_tasks();
            }
            Message::ReloadPage => {
                let task = self.reload_page();
                self.publish_mpris();
                return task;
            }
            Message::SetSearchFilter(f) => {
                self.search_filter = f;
            }
            Message::HomeSearchChanged(q) => {
                self.search_focused = true;
                return self.apply_search_input(q, true);
            }
            Message::PickSuggestion(q) => {
                return self.apply_search_input(q, false);
            }
            Message::RemoveSearchHistory(text) => {
                return self.remove_search_history(text);
            }
            Message::SearchHistoryRemoved { text, result } => {
                if let Err(e) = result {
                    yutu_core::app_log::warn("yutu-sync", format!("remove search history: {e}"));
                    // The next fetch shows it again: the account kept it.
                    self.history_removed.remove(&text);
                    let label = self.language.fail_remove_search_history(&text);
                    self.status = Self::failure_status(label, &e);
                }
            }
            Message::SuggestMoveUp => {
                self.move_suggest(false);
            }
            Message::SuggestMoveDown => {
                self.move_suggest(true);
            }
            Message::SuggestPick => {
                return self.pick_suggest();
            }
            Message::SuggestCompleted { gen, result } => {
                if gen != self.suggest_gen {
                    return iced::Task::none();
                }
                match result {
                    Ok(rows) => self.store_suggestions(rows),
                    Err(_) => {
                        self.suggest.clear();
                    }
                }
                self.clamp_suggest();
                let tasks = self.popup_art_tasks();
                self.publish_mpris();
                return iced::Task::batch(tasks);
            }
            Message::SearchDebounced { gen, query } => {
                // Stale keystroke (user kept typing): drop silently.
                if gen != self.search_gen {
                    return iced::Task::none();
                }
                let q = query.trim().to_string();
                if q.is_empty() || q.len() < 2 {
                    return iced::Task::none();
                }
                // Query changed while debouncing (Enter fired first): skip.
                if q != self.search_query.trim() {
                    return iced::Task::none();
                }
                #[cfg(feature = "innertube")]
                {
                    self.status = self.language.searching_for(&q);
                    self.searching = true;
                    self.publish_mpris();
                    // Repeat query (retype, Enter-after-popup): paint the
                    // cached results with no network round trip.
                    if let Some(task) = self.search_cache_hit_task(&q) {
                        return task;
                    }
                    return Self::search_task(q);
                }
                #[cfg(not(feature = "innertube"))]
                {
                    // Cached queries still paint offline.
                    if let Some(task) = self.search_cache_hit_task(&q) {
                        return task;
                    }
                    self.status = self.language.needs_innertube_search_offline();
                }
            }
            Message::SearchStay => {
                self.show_suggest = false;
                // Cancel any pending keystroke debounce: the explicit
                // submit below owns this query, so the timer must not
                // fire a duplicate search for it.
                self.search_gen = self.search_gen.wrapping_add(1);
                self.go(Route::Search);
                let q = self.search_query.trim().to_string();
                #[cfg(feature = "innertube")]
                {
                    if q.is_empty() {
                        self.status = self.language.type_to_search();
                    } else {
                        self.status = self.language.searching_for(&q);
                        self.searching = true;
                        self.publish_mpris();
                        if let Some(task) = self.search_cache_hit_task(&q) {
                            return task;
                        }
                        return Self::search_task(q);
                    }
                }
                #[cfg(not(feature = "innertube"))]
                {
                    if let Some(task) = self.search_cache_hit_task(&q) {
                        return task;
                    }
                    self.status = self.language.needs_innertube_search_offline();
                }
            }
            Message::SearchChanged(q) => {
                self.search_query = q.clone();
                // Typed back to a query the server already answered:
                // its whole answer, never a narrowed older one.
                if let Some(hit) = self.search_cache_get(&q) {
                    self.results = hit.filtered;
                    self.all_results = hit.all;
                } else {
                    self.results = filter_results(&self.search_base, &q);
                    self.all_results = filter_all(&self.search_all_base, &q);
                }
            }
            Message::Search => {
                // Same debounce cancel as SearchStay: the explicit submit
                // owns this query.
                self.search_gen = self.search_gen.wrapping_add(1);
                let q = self.search_query.trim().to_string();
                #[cfg(feature = "innertube")]
                {
                    if q.is_empty() {
                        self.status = self.language.type_to_search();
                    } else {
                        self.status = self.language.searching_for(&q);
                        self.searching = true;
                        self.publish_mpris();
                        if let Some(task) = self.search_cache_hit_task(&q) {
                            return task;
                        }
                        return Self::search_task(q);
                    }
                }
                #[cfg(not(feature = "innertube"))]
                {
                    if let Some(task) = self.search_cache_hit_task(&q) {
                        return task;
                    }
                    self.status = self.language.needs_innertube_search_offline();
                    self.go(Route::Search);
                }
            }
            Message::SearchCompleted { query, result } => {
                self.searching = false;
                self.clamp_suggest();
                match result {
                    Ok(search) => {
                        self.search_cache_put(&query, (*search).clone());
                        // Out-of-order arrival (user typed on): keep the
                        // tracks in the catalog, but never overwrite the
                        // newer query's results.
                        if query.trim() == self.search_query.trim() {
                            return self.apply_search_hit(&query, *search);
                        }
                        self.stage_stale_search(*search);
                        return iced::Task::none();
                    }
                    Err(e) => {
                        // Stale-query errors stay silent; current ones report.
                        if query.trim() == self.search_query.trim() {
                            yutu_core::app_log::warn("yutu-search", format!("{query}: {e}"));
                            self.status = self.failure_line(self.language.fail_search(), &e);
                        }
                    }
                }
            }
            Message::Pause => {
                if let Some(a) = &self.audio {
                    a.pause();
                    self.paused = true;
                    self.status = self.language.paused_word();
                }
            }
            Message::TogglePause => {
                // Explicit transport takes over any startup autoload
                // (its landing must play, not buffer paused).
                self.autoload = false;
                if let Some(task) = self.take_restored_play() {
                    return task;
                }
                if let Some(a) = &self.audio {
                    if self.paused {
                        a.resume();
                        self.paused = false;
                        self.paused_seek = false;
                        self.status = self.language.resumed_word();
                    } else {
                        a.pause();
                        self.paused = true;
                        self.status = self.language.paused_word();
                    }
                } else {
                    self.paused = !self.paused;
                    self.status = self.language.no_audio_device();
                }
            }
            Message::Stop => {
                // Stopped is not finished: disarm the EOF-idle net (the
                // backend is silent with no next song coming), device or
                // no device. A held seek drag dies with the load too.
                self.heard_audio = false;
                self.stream_opened_at = None;
                self.seek_drag = None;
                self.seek_drag_at = None;
                self.seek_paused = false;
                self.pending_seek = None;
                self.autoload = false;
                // Stop mid-load cancels it: the in-flight resolve lands
                // as stale and drops instead of starting the song.
                self.cancel_load();
                self.release_held();
                if let Some(a) = &self.audio {
                    a.stop();
                    self.paused = false;
                    self.status = self.language.stopped_word();
                }
            }
            Message::Next => {
                if self.advance_queue_manual() {
                    self.apply_volume();
                    self.publish_mpris();
                    return self.play_current_task();
                }
            }
            Message::Prev => {
                return self.prev_task();
            }
            Message::Like(id) => {
                // Local state applies first; the server push (if signed
                // in) only ever reports failures, so the row never lies.
                // Like and dislike are one status server-side: setting one
                // clears the other locally too.
                let liked: bool;
                if self.liked.contains(&id) {
                    self.unlike_id(&id);
                    self.persist_like(&id, false);
                    self.status = self.language.removed_favorite(&id);
                    liked = false;
                } else {
                    let known = self.find_track(&id).is_some();
                    self.like_id(&id);
                    self.persist_like(&id, true);
                    if self.disliked.contains(&id) {
                        self.undislike_id(&id);
                        self.persist_dislike(&id, false);
                    }
                    liked = true;
                    if known {
                        self.status = self.language.added_favorite(&id);
                    } else {
                        // Bare id with no metadata yet (older installs only
                        // stored ids): keep the like, fetch the info so the
                        // row appears without a manual search.
                        self.status = self.language.added_favorite_fetching(&id);
                        self.publish_mpris();
                        // ListenBrainz love: only when the song is the
                        // one announced (no metadata for a lookup yet).
                        let lb = self.lb_feedback_on_action(&id);
                        #[cfg(feature = "innertube")]
                        {
                            return iced::Task::batch(vec![
                                Self::hydrate_task(vec![id.clone()]),
                                Self::like_sync_task(id, true),
                                lb,
                            ]);
                        }
                        #[cfg(not(feature = "innertube"))]
                        {
                            return iced::Task::batch([Self::hydrate_task(vec![id]), lb]);
                        }
                    }
                }
                self.publish_mpris();
                self.record_pending(if liked { "like" } else { "unlike" }, None, Some(&id), None);
                // ListenBrainz love/clear (see `scrobbling.rs`).
                let lb = self.lb_feedback_on_action(&id);
                return iced::Task::batch([Self::like_sync_task(id, liked), lb]);
            }
            Message::Dislike(id) => {
                // "Don't recommend": local dislike first, server push only
                // reports failures. Mutual exclusion with likes (see Like).
                let disliked: bool = if self.disliked.contains(&id) {
                    self.undislike_id(&id);
                    self.persist_dislike(&id, false);
                    self.status = self.language.undislike_removed(&id);
                    false
                } else {
                    self.dislike_id(&id);
                    self.persist_dislike(&id, true);
                    if self.liked.contains(&id) {
                        self.unlike_id(&id);
                        self.persist_like(&id, false);
                    }
                    self.status = self.language.disliked(&id);
                    true
                };
                self.publish_mpris();
                self.record_pending(
                    if disliked { "dislike" } else { "undislike" },
                    None,
                    Some(&id),
                    None,
                );
                // ListenBrainz hate/clear (see `scrobbling.rs`).
                let lb = self.lb_feedback_on_action(&id);
                return iced::Task::batch([Self::dislike_sync_task(id, disliked), lb]);
            }
            Message::SetVolume(v) => {
                self.volume = v.clamp(0.0, 1.0);
                // Dragging the slider always unmutes (standard mixer
                // behavior); the mute button owns the muted flag.
                self.muted = false;
                self.apply_volume();
            }
            Message::VolumePopupOpen(open) => {
                self.volume_popup_open = open;
            }
            Message::ToggleMute => {
                self.muted = !self.muted;
                self.apply_volume();
                self.publish_mpris();
            }
            Message::QueueClear => {
                self.cancel_drag();
                self.clear_up_next();
                self.status = if self.autoplay.is_empty() {
                    "Queue cleared.".into()
                } else {
                    format!("Queue cleared ({} autoplay kept).", self.autoplay.len())
                };
            }
            Message::OpenArtist(id) => {
                self.close_menu();
                return self.open_artist(id);
            }
            Message::OpenAlbum(id) => {
                self.close_menu();
                return self.open_album(id);
            }
            Message::OpenPlaylist(id) => {
                // Canonicalise: pre-migration sessions may hand a browse id.
                let id = yutu_core::canonical_playlist_id(&id);
                // Preload the sort pick so the view (immutable) sees it
                // on first frame (the ordered helper reads the cache).
                let _ = self.playlist_sort(&id);
                self.cancel_pl_drag();
                self.pl_hover = None;
                self.pl_action_hover = None;
                // Header cover: every mosaic tile's large art (same pick
                // as the Home card), warmed here so it lands with the page.
                let cover: Vec<iced::Task<Message>> = self
                    .playlist_mosaic_tracks(&id)
                    .iter()
                    .filter_map(|t| self.large_art_task(t))
                    .collect();
                self.go(Route::PlaylistDetail(id));
                self.publish_mpris();
                // Glow decode now (a frame later at most), not next Tick.
                let glow = self.art_blur_task();
                return iced::Task::batch(
                    [self.ensure_visible_tasks(), glow].into_iter().chain(cover),
                );
            }
            Message::OpenLyrics(id) => {
                self.close_menu();
                self.go(Route::Lyrics(id.clone()));
                #[cfg(any(feature = "lyrics", feature = "innertube"))]
                {
                    match self.find_track(&id) {
                        None => {
                            // Unknown id with nothing cached: hydrate
                            // metadata first (same as before).
                            if self.lyrics_display_entry(&id).is_none()
                                && !self.lyrics_fetch_pending(&id)
                            {
                                self.status = self.language.fetching_info(&id);
                                self.publish_mpris();
                                return Self::hydrate_task(vec![id]);
                            }
                        }
                        Some(t) => {
                            let tasks = self.start_lyrics_fetch(t);
                            if !tasks.is_empty() {
                                self.publish_mpris();
                                return iced::Task::batch(tasks);
                            }
                        }
                    }
                }
            }
            Message::LyricsReady {
                track_id,
                provider,
                result,
            } => {
                // Per-key removal: a late arrival never clears a newer
                // in-flight fetch for another provider or track.
                self.lyrics_loading.remove(&(track_id.clone(), provider));
                match result {
                    Ok(lyrics) => {
                        self.save_lyrics_to_disk(&track_id, provider, &lyrics);
                        self.cache_lyrics(track_id, lyrics, provider);
                    }
                    Err(e) => {
                        // A lyrics miss is routine (no record on this
                        // provider, a network flake after retries): it
                        // always lands in the log, but the bottom bar only
                        // shows it with the `debug-panel` flag. Without it
                        // the bar stays clean: the song plays fine
                        // without lyrics.
                        yutu_core::app_log::warn(
                            "yutu-lyrics",
                            format!("{track_id} ({}): {e}", provider.label()),
                        );
                        #[cfg(feature = "debug-panel")]
                        {
                            self.status = self.language.lyrics_failed(&e);
                        }
                    }
                }
            }
            Message::CycleLyricsProvider(dir) => {
                // Picking closes pick lists, but the Now Playing options
                // menu stays open for more steps.
                if self.sort_menu != Some(SelectMenu::NowPlaying) {
                    self.sort_menu = None;
                }
                // A manual pick pins the viewed track to that provider
                // (no automatic pick); fresh songs stay automatic.
                let target = match &self.route {
                    Route::Lyrics(id) => Some(id.clone()),
                    _ => self.queue.current().map(|t| t.id.clone()),
                };
                let Some(id) = target else {
                    return iced::Task::none();
                };
                let shown = self.lyrics_shown_provider(&id);
                let next = if dir >= 0 { shown.next() } else { shown.prev() };
                if self.lyrics_manual.len() >= LYRICS_MANUAL_CAP {
                    self.lyrics_manual.clear();
                }
                self.lyrics_manual.insert(id.clone(), next);
                self.publish_mpris();
                // Every provider preloads at song start, so switching is
                // instant when cached; fetch here only tops up whatever
                // is still missing (e.g. an earlier failure).
                #[cfg(any(feature = "lyrics", feature = "innertube"))]
                if let Some(t) = self.find_track(&id) {
                    let tasks = self.start_lyrics_fetch(t);
                    if !tasks.is_empty() {
                        self.status = self.language.fetching_lyrics(next.label());
                        return iced::Task::batch(tasks);
                    }
                }
            }
            Message::SetLyricsRomaji(on) => self.set_lyrics_romaji(on),
            Message::SetReportPlays(on) => self.set_report_plays(on),
            Message::SetHideExplicit(on) => self.set_hide_explicit(on),
            Message::SetDiscordPresence(on) => self.set_discord_presence(on),
            Message::SetLogVolume(on) => self.set_log_volume(on),
            Message::SetAutoplay(on) => self.set_autoplay(on),
            Message::PlayReported { id, result } => self.on_play_reported(&id, result),
            #[cfg(feature = "romaji")]
            Message::RomajiReady(result) => self.romaji_ready(result),
            Message::MiniCoverReady { url, rgba } => self.mini_cover_ready(url, rgba),
            Message::ArtBlurReady { url, rgba } => {
                self.art_blur_loading.remove(&url);
                if let Some(rgba) = rgba {
                    // Tiny entries, but a long session plays many songs.
                    if self.art_blur.len() >= ART_BLUR_CAP {
                        self.art_blur.clear();
                        self.art_blur_tone.clear();
                        self.art_lava.clear();
                    }
                    let lava = crate::lava::Lava::from_glow(&rgba, ART_BLUR_PX);
                    if let Some((light, dark)) = yutu_core::theme::art_tones(&rgba) {
                        // The blobs are the lightest thing over the glow:
                        // the veil guards text against them too.
                        let light = match &lava {
                            Some(l) if l.brightest().luminance() > light.luminance() => {
                                l.brightest()
                            }
                            _ => light,
                        };
                        self.art_blur_tone.insert(url.clone(), (light, dark));
                    }
                    if let Some(lava) = lava {
                        self.art_lava.insert(url.clone(), lava);
                    }
                    let handle =
                        iced::widget::image::Handle::from_rgba(ART_BLUR_PX, ART_BLUR_PX, rgba);
                    self.art_blur.insert(url, handle);
                }
            }
            Message::ArtworkReady { url, result } => {
                self.artwork_loading.remove(&url);
                match &result {
                    Ok(bytes) if bytes.len() > 512 => {
                        Self::note_success(&mut self.artwork_failed, &url);
                    }
                    _ => {
                        // Tiny/errored bodies never decode: cool down so
                        // chained visible scans do not refetch in a loop.
                        Self::note_failed(&mut self.artwork_failed, url.clone());
                    }
                }
                if let Ok(bytes) = result {
                    if bytes.len() > 512 {
                        // The disk cache holds every fetched cover (TTL
                        // swept, size capped), so rows render from disk
                        // when the in-memory handle is gone, online or off.
                        self.maybe_prune_artwork();
                        save_artwork(&url, &bytes);
                        // The file is the source of truth from here: the
                        // handle points at it instead of pinning a copy
                        // of the encoded bytes in RAM (iced decodes once
                        // and caches the texture per path).
                        let handle = artwork_path_for(&url)
                            .map(iced::widget::image::Handle::from_path)
                            .unwrap_or_else(|| iced::widget::image::Handle::from_bytes(bytes));
                        if self.artwork.len() >= ART_MEM_CAP {
                            // Drop expired covers first: a browsing burst
                            // must not nuke hot entries while stale ones
                            // linger.
                            self.artwork
                                .retain(|_, (_, at)| art_age_fresh(at.elapsed()));
                            if self.artwork.len() >= ART_MEM_CAP {
                                // Oldest half goes (not everything: a full
                                // clear would refetch the viewport at once
                                // and spike back to the cap immediately).
                                let mut oldest: Vec<(std::time::Instant, String)> = self
                                    .artwork
                                    .iter()
                                    .map(|(k, (_, at))| (*at, k.clone()))
                                    .collect();
                                oldest.sort();
                                let drop_n =
                                    (self.artwork.len() - ART_MEM_CAP + 1).max(ART_MEM_CAP / 2);
                                for (_, key) in oldest.into_iter().take(drop_n) {
                                    self.artwork.remove(&key);
                                }
                            }
                        }
                        self.artwork
                            .insert(url, (handle, std::time::Instant::now()));
                    }
                }
                // Cover the rest of the screenful: the batch cap (12 tasks)
                // leaves remainder that only an arrival can pick up.
                // Self-terminating: memory, in-flight, disk, and cooldown
                // gates make this a no-op when done.
                self.publish_mpris();
                // A wanted backdrop may decode now instead of next Tick.
                return iced::Task::batch([self.ensure_visible_tasks(), self.art_blur_task()]);
            }
            Message::StartRadio(seed) => {
                self.close_menu();
                #[cfg(feature = "innertube")]
                {
                    // No view change: the mix lands in the queue (see
                    // `MixReady`). The response carries the seed's own
                    // metadata, so unknown seeds need no hydration first.
                    self.mix_gen = self.mix_gen.wrapping_add(1);
                    self.mix_from = self.queue.current().map(|t| t.id.clone());
                    // A mix for the live song only refills the queue
                    // around it (`play_mix`); any other seed starts it.
                    let keeps_live =
                        self.mix_from.as_deref() == Some(seed.as_str()) && self.playback_alive();
                    self.begin_pending(PendingKind::Mix, &seed, !keeps_live);
                    self.status = match self.find_track(&seed) {
                        Some(t) => self.language.starting_mix(&t.title, &t.artist),
                        None => self.language.fetching_info(&seed),
                    };
                    self.publish_mpris();
                    return Self::mix_task(self.mix_gen, seed);
                }
                #[cfg(not(feature = "innertube"))]
                {
                    let _ = seed;
                    self.status = self.language.needs_innertube_radio();
                }
            }
            Message::MixReady { gen, seed, result } => {
                // Superseded mix, the queue was replaced meanwhile, or
                // the user moved to another song while it loaded.
                let cur = self.queue.current().map(|t| t.id.clone());
                if gen != self.mix_gen {
                    return iced::Task::none();
                }
                if cur != self.mix_from {
                    self.cancel_pending(&[PendingKind::Mix]);
                    return iced::Task::none();
                }
                self.finish_pending(PendingKind::Mix, &seed, result.is_ok());
                match result {
                    Ok(tracks) => return self.play_mix(&seed, tracks),
                    Err(e) => {
                        yutu_core::app_log::warn("yutu-mix", format!("{seed}: {e}"));
                        self.status = self.failure_line(self.language.fail_mix(), &e);
                    }
                }
            }
            Message::QueueTrack(id) => {
                self.show_suggest = false;
                self.close_menu();
                self.cancel_drag();
                match self.find_track(&id) {
                    None => {
                        return self.unknown_track_task(&id);
                    }
                    Some(t) => {
                        self.absorb_autoplay(&t.id);
                        let was_empty = self.queue.is_empty();
                        self.queue.push(t.clone());
                        self.status = self.language.queued_confirm(&t.title, &t.artist, was_empty);
                    }
                }
            }
            Message::QueueJump(i) => {
                // Jumping to the live song is a no-op (never restarts it).
                if self.queue.position() == Some(i) {
                    return iced::Task::none();
                }
                // A reorder shares its release click with the row: eat it.
                if self
                    .just_reordered_at
                    .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(150))
                {
                    self.just_reordered_at = None;
                    return iced::Task::none();
                }
                self.just_reordered_at = None;
                if self.queue.jump_to(i) {
                    self.apply_volume();
                    self.publish_mpris();
                    return self.play_current_task();
                }
            }
            Message::ToggleShuffle => {
                let on = !self.queue.shuffle;
                self.cancel_drag();
                self.set_shuffle(on);
                self.status = if on {
                    "Shuffle on: queue reordered.".into()
                } else {
                    "Shuffle off: original order back.".into()
                };
            }
            Message::CycleRepeat => {
                let mode = self.queue.cycle_repeat();
                self.status = self.language.repeat_line(mode);
            }
            Message::PlayAll => return self.play_all_tracks(false),
            Message::PlayAllShuffled => return self.play_all_tracks(true),
            Message::PlayPlaylistAt {
                playlist_id,
                index,
                track_id,
            } => {
                self.close_menu();
                // Same-song no-op (app contract): clicking the live
                // track's own row never restarts audio.
                if self.queue.current().is_some_and(|t| t.id == track_id) {
                    return iced::Task::none();
                }
                self.cancel_drag();
                self.cancel_pl_drag();
                return self.play_playlist_from(&playlist_id, &track_id, index);
            }
            Message::PlayArtistAt {
                artist_id,
                index,
                track_id,
            } => {
                self.close_menu();
                // Same-song no-op (app contract): clicking the live
                // track's own row never restarts audio.
                if self.queue.current().is_some_and(|t| t.id == track_id) {
                    return iced::Task::none();
                }
                self.cancel_drag();
                // Same suffix rule as playlists: the displayed list
                // (live rank when fetched) plays from the clicked song.
                // The clicked id anchors the head: catalog inserts
                // between render and click fall back to the index.
                // Label from the queued songs (never a stale resolve).
                let display = self.artist_display_tracks(&artist_id);
                let start = display
                    .iter()
                    .position(|t| t.id == track_id)
                    .unwrap_or(index.min(display.len()));
                let tracks: Vec<Track> = display.into_iter().skip(start).collect();
                let artist_name = tracks
                    .first()
                    .map(|t| t.artist.clone())
                    .unwrap_or_else(|| self.resolve_artist_name(&artist_id));
                let label = self.language.artist_queue_label(&artist_name);
                if tracks.is_empty() {
                    self.status = self.language.nothing_to_play(&label);
                    return iced::Task::none();
                }
                self.clear_queue();
                self.autoplay.clear();
                self.autoplay_for = None;
                return self.queue_many(tracks, &label);
            }
            Message::PlayAlbumAt {
                album_id,
                index,
                track_id,
            } => {
                self.close_menu();
                // Same-song no-op (app contract): clicking the live
                // track's own row never restarts audio.
                if self.queue.current().is_some_and(|t| t.id == track_id) {
                    return iced::Task::none();
                }
                self.cancel_drag();
                // Same rule as playlists: the whole displayed tracklist
                // (`track_no` order when live) is queued and playback
                // starts at the click, earlier songs sit behind it.
                let display = self.album_display_tracks(&album_id);
                let start = display
                    .iter()
                    .position(|t| t.id == track_id)
                    .unwrap_or(index.min(display.len()));
                let album_title = display
                    .get(start)
                    .and_then(|t| t.album.clone())
                    .unwrap_or_else(|| self.resolve_album_title(&album_id));
                let label = self.language.album_queue_label(&album_title);
                if start >= display.len() {
                    self.status = self.language.nothing_to_play(&label);
                    return iced::Task::none();
                }
                self.clear_queue();
                self.autoplay.clear();
                self.autoplay_for = None;
                return self.queue_many_at(display, &label, start);
            }
            Message::PlayArtistShuffled(name) => {
                self.close_menu();
                // Same list as the page shows (live rank when fetched).
                let tracks = self.artist_display_tracks(&name);
                return self.shuffle_tracks(tracks, self.language.artist_queue_label(&name));
            }
            Message::PlayAlbumShuffled(id) => {
                self.close_menu();
                let title = self.resolve_album_title(&id);
                let tracks = self.album_display_tracks(&id);
                return self.shuffle_tracks(tracks, self.language.album_queue_label(&title));
            }
            Message::OpenSearchPlaylist(id) => {
                return self.open_search_playlist(id);
            }
            Message::RemotePlaylistLoaded { id, result } => {
                let watching = self.remote_playlist_loading.as_deref() == Some(id.as_str());
                if watching {
                    self.remote_playlist_loading = None;
                }
                // A menu entry waiting on these songs runs once they
                // are stored (or the fetch failed).
                let key = id.clone();
                let page = self.remote_playlist_loaded(id, result, watching);
                return match self.settle_pending_playlist_menu(&key) {
                    Some(menu) => iced::Task::batch([page, menu]),
                    None => page,
                };
            }
            Message::PlayRemotePlaylistAt {
                playlist_id,
                index,
                track_id,
            } => {
                self.close_menu();
                // Same-song no-op (app contract).
                if self.queue.current().is_some_and(|t| t.id == track_id) {
                    return iced::Task::none();
                }
                self.cancel_drag();
                let display = self.remote_playlist_tracks(&playlist_id);
                let start = display
                    .iter()
                    .position(|t| t.id == track_id)
                    .unwrap_or(index.min(display.len()));
                let label = self
                    .language
                    .playlist_queue_label(&self.search_playlist_label(&playlist_id));
                if start >= display.len() {
                    self.status = self.language.nothing_to_play(&label);
                    return iced::Task::none();
                }
                // Whole playlist queued, playback starts at the click.
                self.clear_queue();
                self.autoplay.clear();
                self.autoplay_for = None;
                return self.queue_playlist_at(display, &label, start);
            }
            Message::PlaySearchPlaylist(id) => {
                return self.play_search_playlist(id, false);
            }
            Message::PlaySearchPlaylistShuffled(id) => {
                return self.play_search_playlist(id, true);
            }
            Message::SearchPlaylistReady {
                id,
                label,
                shuffle,
                result,
            } => match result {
                Ok(tracks) => {
                    let tracks = self.register_tracks(tracks);
                    let kind = if shuffle {
                        PendingKind::PlaylistShuffled
                    } else {
                        PendingKind::Playlist
                    };
                    self.finish_pending(kind, &id, !tracks.is_empty());
                    if tracks.is_empty() {
                        self.status = self.language.playlist_nothing_playable(&label);
                        return iced::Task::none();
                    }
                    let label = self.language.playlist_queue_label(&label);
                    return self.play_fresh_playlist(tracks, &label, shuffle);
                }
                Err(e) => {
                    let kind = if shuffle {
                        PendingKind::PlaylistShuffled
                    } else {
                        PendingKind::Playlist
                    };
                    self.finish_pending(kind, &id, false);
                    self.status = self.language.playlist_detail_error(&label, &id, &e);
                }
            },
            Message::CreatePlaylist(title) => {
                return self
                    .create_playlist(NewPlaylistSpec::titled(title), Vec::new())
                    .1;
            }
            Message::OpenNewPlaylist => {
                self.close_menu();
                // Restart the entrance only when nothing is open (shared
                // ticker, see OpenRenamePlaylist).
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.new_playlist = Some(NewPlaylistForm::default());
                self.clear_hovers();
                return Self::unfocus_task();
            }
            Message::OpenSaveQueue => {
                self.close_menu();
                if !self.queue_saveable() {
                    self.status = self.save_queue_refusal();
                    self.publish_mpris();
                    return iced::Task::none();
                }
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.new_playlist = Some(NewPlaylistForm {
                    title: self.playing_from.clone().unwrap_or_default(),
                    saving_queue: true,
                    seed: self.queue.items().to_vec(),
                    seed_autoplay: self.autoplay.clone(),
                    include_autoplay: true,
                    ..NewPlaylistForm::default()
                });
                self.clear_hovers();
                return Self::unfocus_task();
            }
            Message::SaveQueueAsPlaylist(title) => {
                if !self.queue_saveable() {
                    self.status = self.save_queue_refusal();
                    self.publish_mpris();
                    return iced::Task::none();
                }
                let seed: Vec<Track> = self
                    .queue
                    .items()
                    .iter()
                    .chain(&self.autoplay)
                    .cloned()
                    .collect();
                return self.create_playlist(NewPlaylistSpec::titled(title), seed).1;
            }
            Message::SaveQueueIncludeAutoplay(on) => {
                if let Some(f) = self.new_playlist.as_mut() {
                    f.include_autoplay = on;
                }
            }
            Message::CloseNewPlaylist => {
                self.new_playlist = None;
                self.new_playlist_gen += 1;
            }
            Message::NewPlaylistModeChanged(mode) => {
                if let Some(f) = self.new_playlist.as_mut() {
                    // A queue save is Create only.
                    if !f.busy && !f.saving_queue {
                        f.mode = mode;
                        f.error = None;
                    }
                }
            }
            Message::NewPlaylistTitleChanged(v) => {
                if let Some(f) = self.new_playlist.as_mut() {
                    f.title = v;
                    f.error = None;
                }
            }
            Message::NewPlaylistDescriptionChanged(v) => {
                if let Some(f) = self.new_playlist.as_mut() {
                    f.description = v;
                }
            }
            Message::NewPlaylistPrivacyChanged(p) => {
                if let Some(f) = self.new_playlist.as_mut() {
                    f.privacy = p;
                }
            }
            Message::NewPlaylistLinkChanged(v) => {
                if let Some(f) = self.new_playlist.as_mut() {
                    if !f.busy {
                        f.link = v;
                        f.error = None;
                    }
                }
            }
            Message::SubmitNewPlaylist => return self.submit_new_playlist(),
            Message::PlaylistImportFetched {
                generation,
                platform,
                result,
            } => return self.finish_playlist_import(generation, platform, result),
            Message::PickImportFile => {
                #[cfg(feature = "innertube")]
                return Self::import_file_browse_task();
            }
            Message::ImportFilePicked(path) => {
                if let (Some(path), Some(f)) = (path, self.new_playlist.as_mut()) {
                    if !f.busy {
                        f.link = path;
                        f.error = None;
                    }
                }
            }
            Message::PlaylistImportProgress {
                generation,
                done,
                total,
            } => {
                if generation == self.new_playlist_gen {
                    if let Some(f) = self.new_playlist.as_mut().filter(|f| f.busy) {
                        f.progress = Some((done, total));
                    }
                }
            }
            Message::AddToPlaylist {
                playlist_id,
                track_id,
            } => match self.find_track(&track_id) {
                None => {
                    return self.unknown_track_task(&track_id);
                }
                Some(track) => {
                    // Accept either stored form: older sessions kept browse
                    // (`VL...`) ids, storage is canonical (edit form) now.
                    let playlist_id = yutu_core::canonical_playlist_id(&playlist_id);
                    // Virtual Favorites maps to likes, never SQLite.
                    if playlist_id == Self::FAVORITES_ID {
                        if self.liked.contains(&track.id) {
                            self.status = self.language.already_in_favorites(&track.title);
                            self.publish_mpris();
                            return iced::Task::none();
                        }
                        self.like_id(&track.id);
                        self.persist_like_track(&track, true);
                        self.record_pending("like", None, Some(&track.id), None);
                        self.status = self.language.added_to_favorites(&track.title);
                        self.publish_mpris();
                        return Self::like_sync_task(track.id.clone(), true);
                    }
                    match self.user_playlists.iter().position(|p| p.id == playlist_id) {
                        None => {
                            self.status = self.language.playlist_readonly(&playlist_id);
                        }
                        Some(i) => {
                            if self.user_playlists[i]
                                .tracks
                                .iter()
                                .any(|t| t.id == track.id)
                            {
                                self.status = self.language.already_in_playlist(
                                    &track.title,
                                    &self.user_playlists[i].title,
                                );
                            } else {
                                let title = self.user_playlists[i].title.clone();
                                self.user_playlists[i].tracks.push(track.clone());
                                self.persist_playlist_added(&playlist_id, &track);
                                self.refresh_playlist_added(&playlist_id);
                                if Self::is_server_playlist(&playlist_id) {
                                    self.record_pending(
                                        "add",
                                        Some(&playlist_id),
                                        Some(&track.id),
                                        None,
                                    );
                                }
                                self.status = self.language.added_to_playlist(&track.title, &title);
                                self.publish_mpris();
                                // Server lists mirror on YouTube Music;
                                // local shells stay local-only.
                                return Self::playlist_add_sync_task(playlist_id, track.id.clone());
                            }
                        }
                    }
                }
            },
            Message::AddAlbumToPlaylist {
                playlist_id,
                album_id,
            } => {
                return self.add_album_to_playlist(&playlist_id, &album_id);
            }
            Message::RemoveFromPlaylist {
                playlist_id,
                track_id,
            } => {
                // Same either-form rule as adds (see AddToPlaylist).
                let playlist_id = yutu_core::canonical_playlist_id(&playlist_id);
                // The Downloaded list holds what is saved.
                if playlist_id == Self::DOWNLOADED_ID {
                    return self.update_downloads(crate::DownloadMsg::RemoveSong(track_id));
                }
                // Virtual Favorites maps to unlikes, never SQLite.
                if playlist_id == Self::FAVORITES_ID {
                    if !self.liked.contains(&track_id) {
                        self.status = self.language.track_not_in_favorites(&track_id);
                        self.publish_mpris();
                        return iced::Task::none();
                    }
                    self.unlike_id(&track_id);
                    self.persist_like(&track_id, false);
                    self.record_pending("unlike", None, Some(&track_id), None);
                    self.status = self.language.removed_track_favorites(&track_id);
                    self.publish_mpris();
                    return Self::like_sync_task(track_id, false);
                }
                match self.user_playlists.iter().position(|p| p.id == playlist_id) {
                    None => {
                        self.status = self.language.playlist_readonly(&playlist_id);
                    }
                    Some(i) => {
                        let title = self.user_playlists[i].title.clone();
                        self.user_playlists[i].tracks.retain(|t| t.id != track_id);
                        self.persist_playlist_removed(&playlist_id, &track_id);
                        self.refresh_playlist_added(&playlist_id);
                        if Self::is_server_playlist(&playlist_id) {
                            self.record_pending(
                                "remove",
                                Some(&playlist_id),
                                Some(&track_id),
                                None,
                            );
                        }
                        self.status = self.language.removed_track_playlist(&track_id, &title);
                        self.publish_mpris();
                        // Server lists mirror the removal on YouTube Music
                        // (setVideoId resolved from raw browse JSON);
                        // local shells stay local-only.
                        return Self::playlist_remove_sync_task(playlist_id, track_id);
                    }
                }
            }
            Message::RemovePlaylistEntry {
                playlist_id,
                track_id,
                occurrence,
            } => {
                let playlist_id = yutu_core::canonical_playlist_id(&playlist_id);
                let Some(i) = self.user_playlists.iter().position(|p| p.id == playlist_id) else {
                    self.status = self.language.playlist_readonly(&playlist_id);
                    return iced::Task::none();
                };
                let copies: Vec<usize> = self.user_playlists[i]
                    .tracks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.id == track_id)
                    .map(|(k, _)| k)
                    .collect();
                self.close_menu();
                self.pl_hover = None;
                self.pl_action_hover = None;
                // That row is gone: the Add to playlist dialog's next
                // remove takes the plain path.
                if self
                    .save
                    .entry
                    .as_ref()
                    .is_some_and(|e| e.playlist_id == playlist_id && e.track_id == track_id)
                {
                    self.save.entry = None;
                }
                // One copy (or none): the plain remove, same as the
                // Add to playlist dialog.
                if copies.len() < 2 {
                    return self.update(Message::RemoveFromPlaylist {
                        playlist_id,
                        track_id,
                    });
                }
                let at = copies
                    .get(occurrence)
                    .or(copies.last())
                    .copied()
                    .unwrap_or(0);
                let occurrence = copies.iter().position(|&k| k == at).unwrap_or(0);
                let keep = copies.len() - 1;
                let title = self.user_playlists[i].title.clone();
                self.user_playlists[i].tracks.remove(at);
                self.persist_playlist_entry_removed(&playlist_id, &track_id, occurrence);
                self.refresh_playlist_added(&playlist_id);
                let copy = format!("{occurrence}/{keep}");
                if Self::is_server_playlist(&playlist_id) {
                    self.record_pending("remove", Some(&playlist_id), Some(&track_id), Some(&copy));
                }
                self.status = self.language.removed_track_playlist(&track_id, &title);
                self.publish_mpris();
                return Self::playlist_remove_one_sync_task(playlist_id, track_id, copy);
            }
            Message::RequestDeletePlaylist(id) => {
                self.close_menu();
                // Same either-form rule as adds (see AddToPlaylist).
                let id = yutu_core::canonical_playlist_id(&id);
                if Self::is_builtin_playlist(&id) {
                    self.status = self.language.favorites_locked();
                    return iced::Task::none();
                }
                if self.find_playlist(&id).is_none() {
                    self.status = self.language.playlist_locked(&id);
                    return iced::Task::none();
                }
                // Restart the entrance only when nothing is open: the
                // ticker is shared, so resetting under a settled dialog
                // would make its card jump down and re-rise.
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.pending_playlist_rename = None;
                self.rename_playlist_name.clear();
                self.pending_playlist_delete = Some(id);
                // Nothing behind the dialog stays interactive: frozen
                // hovers clear and keyboard focus drops (same for every
                // modal arming below).
                self.clear_hovers();
                return Self::unfocus_task();
            }
            Message::CancelDeletePlaylist => {
                self.pending_playlist_delete = None;
            }
            Message::ExportPlaylist(id) => {
                self.close_menu();
                let Some((title, csv)) = self.playlist_export_csv(&id) else {
                    self.status = self.language.playlist_locked(&id);
                    return iced::Task::none();
                };
                #[cfg(feature = "innertube")]
                return Self::export_csv_task(title, csv);
                #[cfg(not(feature = "innertube"))]
                {
                    let _ = (title, csv);
                    return iced::Task::none();
                }
            }
            Message::PlaylistExported { title, result } => match result {
                Ok(Some(path)) => {
                    self.status = self.language.playlist_exported(&title, &path);
                }
                Ok(None) => {}
                Err(e) => {
                    yutu_core::app_log::warn("yutu-export", format!("{title}: {e}"));
                    self.status = self.failure_line(self.language.fail_export(&title), &e);
                }
            },
            Message::RequestRenamePlaylist(id) => {
                self.close_menu();
                // Same either-form rule as adds (see AddToPlaylist).
                let id = yutu_core::canonical_playlist_id(&id);
                if Self::is_builtin_playlist(&id) {
                    self.status = self.language.favorites_locked();
                    return iced::Task::none();
                }
                let Some(current) = self.find_playlist(&id).map(|p| p.title.clone()) else {
                    self.status = self.language.playlist_locked(&id);
                    return iced::Task::none();
                };
                // Restart the entrance only when nothing is open: the
                // ticker is shared, so resetting under a settled dialog
                // would make its card jump down and re-rise.
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.pending_playlist_delete = None;
                self.pending_playlist_rename = Some(id);
                self.rename_playlist_name = current;
                self.clear_hovers();
                return Self::unfocus_task();
            }
            Message::RenamePlaylistNameChanged(name) => {
                self.rename_playlist_name = name;
            }
            Message::CancelRenamePlaylist => {
                self.pending_playlist_rename = None;
                self.rename_playlist_name.clear();
            }
            Message::RenamePlaylist { playlist_id, title } => {
                self.close_menu();
                let pending = self.pending_playlist_rename.clone();
                self.pending_playlist_rename = None;
                self.rename_playlist_name.clear();
                // Same either-form rule as adds (see AddToPlaylist).
                let id = yutu_core::canonical_playlist_id(&playlist_id);
                if Self::is_builtin_playlist(&id) {
                    self.status = self.language.favorites_locked();
                    self.publish_mpris();
                    return iced::Task::none();
                }
                let title = title.trim().to_string();
                if title.is_empty() {
                    self.status = self.language.playlist_name_empty();
                    self.publish_mpris();
                    return iced::Task::none();
                }
                let Some(pos) = self.user_playlists.iter().position(|p| p.id == id) else {
                    self.status = self.language.playlist_locked(&id);
                    self.publish_mpris();
                    return iced::Task::none();
                };
                if self.user_playlists[pos].title == title {
                    // Same name: still close the dialog, but only when it
                    // was the armed one (a stale confirm never clobbers).
                    if pending.as_deref() != Some(id.as_str()) {
                        self.status = self.language.playlist_locked(&id);
                    }
                    return iced::Task::none();
                }
                self.user_playlists[pos].title = title.clone();
                self.persist_playlist_renamed(&id, &title);
                if Self::is_server_playlist(&id) {
                    self.record_pending("rename", Some(&id), None, Some(&title));
                } else {
                    // Local shells have no server row yet: the pending
                    // create carries the title, so refresh it instead of
                    // recording a rename the server could never apply.
                    self.record_pending("create", Some(&id), None, Some(&title));
                }
                self.status = self.language.renamed_playlist(&title);
                self.publish_mpris();
                // Server lists mirror the rename on YouTube Music;
                // local shells stay local-only.
                return Self::playlist_rename_sync_task(id, title);
            }
            Message::DeletePlaylist(id) => {
                self.close_menu();
                self.pending_playlist_delete = None;
                self.pending_playlist_rename = None;
                self.rename_playlist_name.clear();
                // Same either-form rule as adds (see AddToPlaylist).
                let id = yutu_core::canonical_playlist_id(&id);
                if Self::is_builtin_playlist(&id) {
                    self.status = self.language.favorites_locked();
                    self.publish_mpris();
                    return iced::Task::none();
                }
                let before = self.user_playlists.len();
                self.user_playlists.retain(|p| p.id != id);
                if self.user_playlists.len() < before {
                    self.persist_playlist_deleted(&id);
                    self.remove_collection_download(&id);
                    // Nothing it queued may replay, and a stopped-syncing
                    // record pointing at it dies with it.
                    #[cfg(feature = "innertube")]
                    {
                        if let Ok(store) = LibraryStore::open(&self.library_path) {
                            for server_id in store.forget_playlist(&id).unwrap_or_default() {
                                self.unsynced_playlists.remove(&server_id);
                            }
                        }
                        self.uploading_playlists.remove(&id);
                    }
                    self.playlist_sorts.remove(&id);
                    self.playlist_added.remove(&id);
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ = store.set_pref(&Self::playlist_sort_key(&id), "");
                    }
                    self.cancel_pl_drag();
                    self.pl_hover = None;
                    self.pl_action_hover = None;
                    if Self::is_server_playlist(&id) {
                        self.record_pending("delete", Some(&id), None, None);
                    }
                    if self.route == Route::PlaylistDetail(id.clone()) {
                        self.go(Route::Home);
                    }
                    self.status = self.language.deleted_playlist(&id);
                    self.publish_mpris();
                    // Server lists mirror the delete on YouTube Music.
                    return Self::playlist_delete_sync_task(id);
                } else {
                    self.status = self.language.playlist_locked(&id);
                }
            }
            Message::SelectEqPreset(name) => self.select_eq_preset(&name),
            Message::SetEqBand(index, gain) => self.set_eq_band(index, gain),
            Message::SetEqPreamp(db) => self.set_eq_preamp(db),
            Message::EqToggled(on) => self.toggle_eq(on),
            Message::VolumeLevelingToggled(on) => self.toggle_volume_leveling(on),
            Message::KaraokeToggled(on) => return self.toggle_karaoke(on),
            Message::KaraokeShowVocals(show) => self.karaoke_menu_vocals = show,
            Message::KaraokeCpuToggled(cpu) => self.set_karaoke_cpu(cpu),
            Message::KaraokeLeadToggled(on) => return self.set_karaoke_lead(on),
            Message::SetKaraokeVocals(v) => self.set_karaoke_vocals(v),
            Message::KaraokeDownloadProgress { gen, done, total } => {
                self.karaoke_download_progress(gen, done, total);
            }
            Message::KaraokeFilesReady { gen, result } => self.karaoke_files_ready(gen, result),
            Message::ScrobbleToggled(on) => {
                self.scrobble_enabled = on;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref("scrobble_enabled", if on { "1" } else { "0" });
                }
                self.status = if on {
                    "Scrobbling enabled (submits when credentials are set).".into()
                } else {
                    "Scrobbling disabled.".into()
                };
            }
            Message::ScrobbleLbTokenChanged(t) => {
                self.scrobble_lb_token = t;
            }
            Message::ListenBrainzNowPlaying { track_id, result } => {
                return self.on_lb_now_playing(track_id, result);
            }
            Message::ListenBrainzFeedback {
                track_id,
                score,
                result,
            } => self.on_lb_feedback(&track_id, score, result),
            Message::PlayWeeklyMix => {
                let tracks = self.weekly_mix_tracks();
                if tracks.is_empty() {
                    self.status = self.language.weekly_empty();
                } else {
                    let task = self.queue_many(tracks, self.language.weekly_mix());
                    self.publish_mpris();
                    return task;
                }
            }
            Message::PlayForgotten => {
                let tracks = self.forgotten_tracks();
                if tracks.is_empty() {
                    self.status = self.language.forgotten_empty();
                } else {
                    let task = self.queue_many(tracks, self.language.forgotten());
                    self.publish_mpris();
                    return task;
                }
            }
            Message::PlayQuickPicks => {
                let tracks = self.quick_pick_tracks(8);
                if tracks.is_empty() {
                    self.status = self.language.quick_empty();
                } else {
                    let task = self.queue_many(tracks, self.language.quick_picks());
                    self.publish_mpris();
                    return task;
                }
            }
            Message::PlayHomeAlbum { album, artist } => {
                return self.home_album_action(album, artist, AlbumIntent::Play);
            }
            Message::OpenHomeAlbumMenu { album, artist } => {
                self.open_coll_for(CollectionMenu::HomeAlbum {
                    album: album.clone(),
                    artist: artist.clone(),
                });
                if self.coll_menu.is_none() {
                    return iced::Task::none();
                }
                // Fetch the real tracklist now (the card knows only the
                // cached songs), so the actions usually run at once.
                let mut tasks = self.album_fetch_tasks(&Self::album_route(&album, &artist));
                // Same hero-header contract as playlist menus: warm
                // the first track's hero so the menu never
                // placeholders for its lifetime.
                tasks.extend(
                    self.home_album_tracks(&album, &artist)
                        .first()
                        .and_then(|t| self.find_track(&t.id))
                        .and_then(|t| self.large_art_task(&t)),
                );
                return iced::Task::batch(tasks);
            }
            Message::QueueHomeAlbum { album, artist } => {
                return self.home_album_action(album, artist, AlbumIntent::Queue);
            }
            Message::QueueAlbum(id) => {
                self.close_menu();
                self.show_suggest = false;
                let title = self.resolve_album_title(&id);
                let label = self.language.album_queue_label(&title);
                let tracks = self.album_display_tracks(&id);
                if tracks.is_empty() {
                    self.status = self.language.nothing_to_queue(&label);
                    return iced::Task::none();
                }
                return self.append_tracks(tracks, &label);
            }
            Message::ShuffleHomeAlbum { album, artist } => {
                return self.home_album_action(album, artist, AlbumIntent::Shuffle);
            }
            Message::PlayNow(id) => {
                self.close_menu();
                self.show_suggest = false;
                // Re-clicking the live song is a no-op (never restarts it).
                if self.queue.current().is_some_and(|t| t.id == id) {
                    return iced::Task::none();
                }
                self.cancel_drag();
                match self.find_track(&id) {
                    None => {
                        return self.unknown_track_task(&id);
                    }
                    Some(t) => {
                        self.clear_queue();
                        // The autoplay tail is this song's radio.
                        self.playing_from = Some(self.language.radio_of(&t.title, &t.artist));
                        self.queue.push(t);
                        self.queue.jump_to(0);
                        // Off: no tail (see `autoplay.rs`).
                        self.autoplay_for = self.autoplay_enabled.then(|| id.clone());
                        self.autoplay.clear();
                        self.apply_volume();
                        self.publish_mpris();
                        let play = self.play_current_task();
                        #[cfg(feature = "innertube")]
                        if self.autoplay_enabled {
                            let auto = Self::autoplay_task(id);
                            return iced::Task::batch([play, auto]);
                        }
                        #[cfg(not(feature = "innertube"))]
                        let _ = id;
                        return play;
                    }
                }
            }
            Message::AutoplayReady { seed, result } => {
                match result {
                    Err(e) => {
                        // Quiet: the tail is best-effort, but keep the log.
                        self.log_error(format!("Autoplay for {seed} failed: {e}"));
                    }
                    Ok(tracks) => {
                        let tracks = self.register_tracks(tracks);
                        // Stale (user moved on): catalog only, no append.
                        if self.autoplay_for.as_deref() != Some(seed.as_str()) {
                            return iced::Task::none();
                        }
                        let known: std::collections::HashSet<String> = self
                            .queue
                            .items()
                            .iter()
                            .chain(self.autoplay.iter())
                            .map(|t| t.id.clone())
                            .collect();
                        let fresh: Vec<Track> = tracks
                            .into_iter()
                            .filter(|t| {
                                t.id != seed
                                    && !known.contains(&t.id)
                                    && !self.disliked.contains(&t.id)
                                    && !self.hides_track(t)
                            })
                            .collect();
                        if fresh.is_empty() {
                            return iced::Task::none();
                        }
                        let art = self.artwork_tasks(&fresh);
                        self.autoplay.extend(fresh);
                        self.publish_mpris();
                        return iced::Task::batch(art);
                    }
                }
            }
            Message::PlayNext(id) => {
                self.close_menu();
                self.show_suggest = false;
                self.cancel_drag();
                match self.find_track(&id) {
                    None => {
                        return self.unknown_track_task(&id);
                    }
                    Some(t) => {
                        self.absorb_autoplay(&t.id);
                        if self.queue.is_empty() {
                            self.queue.push(t);
                            self.queue.jump_to(0);
                            self.apply_volume();
                            self.publish_mpris();
                            return self.play_current_task();
                        }
                        let at = self.queue.insert_next(t.clone());
                        self.status = self.language.queue_next(&t.title, &t.artist);
                        let _ = at;
                    }
                }
            }
            Message::PlayAutoplay(i) => {
                self.close_menu();
                self.cancel_drag();
                match self.autoplay.get(i).cloned() {
                    None => {
                        self.status = self.language.no_autoplay_at(i);
                    }
                    Some(t) => {
                        self.autoplay.remove(i);
                        self.queue.push(t);
                        self.queue.jump_to(self.queue.len().saturating_sub(1));
                        self.apply_volume();
                        self.publish_mpris();
                        return self.play_current_task();
                    }
                }
            }
            Message::RemoveFromQueue(id) => {
                self.close_menu();
                self.cancel_drag();
                match self.queue.find_id(&id) {
                    Some(i) => return self.remove_queue_at(i),
                    None => self.status = self.language.not_in_queue(&id),
                }
            }
            Message::RemoveQueueAt(i) => {
                self.close_menu();
                self.cancel_drag();
                return self.remove_queue_at(i);
            }
            Message::RemoveAutoplay(i) => {
                self.close_menu();
                if i < self.autoplay.len() {
                    let t = self.autoplay.remove(i);
                    self.status = self.language.removed_from_autoplay(&t.title);
                } else {
                    self.status = self.language.no_autoplay_at(i);
                }
            }
            Message::MoveToAutoplay(id) => {
                self.close_menu();
                self.cancel_drag();
                // The upcoming copy first, never the one playing.
                let pos = self.queue.position();
                let i = self
                    .queue
                    .find_id(&id)
                    .filter(|&i| Some(i) != pos)
                    .or_else(|| {
                        (0..self.queue.len())
                            .find(|&i| Some(i) != pos && self.queue.items()[i].id == id)
                    });
                match i.map(|i| (i, self.queue.items()[i].title.clone())) {
                    Some((i, title)) if self.move_queue_to_autoplay(i, 0) => {
                        self.status = self.language.moved_to_autoplay(&title);
                    }
                    _ => self.status = self.language.not_in_queue(&id),
                }
            }
            Message::QueueExit(i) => {
                // Match-guarded: a stale exit (enter(new) already
                // latched before this exit in the same event batch) must
                // never wipe the live hover. Other families are already
                // None here (every enter clears them), so only our own
                // field needs the guard.
                if self.hovered_queue == Some(i) {
                    self.hovered_queue = None;
                }
            }
            Message::HistoryHover(h) => {
                // Modal open: rows behind scrims never highlight.
                if self.modal_freeze() {
                    self.hovered_history = None;
                } else {
                    self.hovered_history = h;
                }
                self.hovered_auto = None;
                self.hovered_album = None;
                self.hovered_artist = None;
                self.hovered_search_playlist = None;
            }
            Message::HistoryExit(i) => {
                if self.hovered_history == Some(i) {
                    self.hovered_history = None;
                }
            }
            Message::TrackHover(h) => {
                // The open search popup freezes the rows behind it, not
                // its own rows (`suggest` / `suggest-link` scopes).
                let popup_row = h.as_deref().is_some_and(is_suggest_hover_key);
                let frozen = if popup_row && self.show_suggest {
                    self.menu_freeze()
                } else {
                    self.modal_freeze()
                };
                if frozen {
                    self.hovered_track = None;
                    self.pl_hover = None;
                    self.pl_action_hover = None;
                } else {
                    self.hovered_track = h.clone();
                    // Playlist detail highlight follows the same hover:
                    // derive the ordered index so manual rows light up
                    // without a second enter message. The payload is a
                    // scoped key (`playlist:id` on this route); only it
                    // derives, so another list's hover never moves the
                    // detail highlight.
                    self.pl_hover = h.as_deref().and_then(|k| self.pl_hover_for_key(k));
                }
                // Entering a non-queue row drops stale queue hovers so a
                // press there never arms a drag off old state.
                self.hovered_queue = None;
                self.hovered_history = None;
                self.hovered_auto = None;
                self.hovered_album = None;
                self.hovered_artist = None;
                self.hovered_search_playlist = None;
            }
            Message::TrackExit(id) => {
                if self.hovered_track.as_deref() == Some(id.as_str()) {
                    self.hovered_track = None;
                }
                // Clear the derived playlist hover when its row exits
                // (a fast move onto the next row may have set it already).
                let off_page = !matches!(self.route, Route::PlaylistDetail(_));
                if off_page
                    || (self.pl_hover.is_some() && self.pl_hover == self.pl_hover_for_key(&id))
                {
                    self.pl_hover = None;
                }
            }
            Message::AlbumHover(h) => {
                self.hovered_album = self.coll_hover(h);
                self.hovered_track = None;
                self.hovered_artist = None;
                self.hovered_search_playlist = None;
                self.hovered_playlist = None;
                self.hovered_queue = None;
                self.hovered_auto = None;
                self.hover_remove = None;
            }
            Message::ArtistHover(h) => {
                self.hovered_artist = self.coll_hover(h);
                self.hovered_track = None;
                self.hovered_album = None;
                self.hovered_search_playlist = None;
                self.hovered_playlist = None;
                self.hovered_queue = None;
                self.hovered_auto = None;
                self.hover_remove = None;
            }
            Message::SearchPlaylistHover(h) => {
                self.hovered_search_playlist = self.coll_hover(h);
                self.hovered_track = None;
                self.hovered_album = None;
                self.hovered_artist = None;
                self.hovered_playlist = None;
                self.hovered_queue = None;
                self.hovered_auto = None;
                self.hover_remove = None;
            }
            Message::AlbumExit(id) => {
                if self.hovered_album.as_deref() == Some(id.as_str()) {
                    self.hovered_album = None;
                }
            }
            Message::ArtistExit(id) => {
                if self.hovered_artist.as_deref() == Some(id.as_str()) {
                    self.hovered_artist = None;
                }
            }
            Message::SearchPlaylistExit(id) => {
                if self.hovered_search_playlist.as_deref() == Some(id.as_str()) {
                    self.hovered_search_playlist = None;
                }
            }
            Message::ClearHovers => {
                // The popup's scrim spans under the popup card and fires
                // right after a row's own enter (Stack layers): keep a
                // popup row's hover, its own exit clears it.
                let keep = self
                    .hovered_track
                    .take()
                    .filter(|k| self.show_suggest && is_suggest_hover_key(k));
                self.clear_hovers();
                self.hovered_track = keep;
            }
            Message::RemoveHover(h) => {
                self.hover_remove = if self.modal_freeze() { None } else { h };
            }
            Message::RemoveExit(i) => {
                if self.hover_remove == Some(i) {
                    self.hover_remove = None;
                }
            }
            Message::PlActionHover(h) => {
                self.pl_action_hover = if self.modal_freeze() { None } else { h };
            }
            Message::PlActionExit(i) => {
                if self.pl_action_hover == Some(i) {
                    self.pl_action_hover = None;
                }
            }
            Message::PlaylistHover(h) => {
                if self.modal_freeze() {
                    self.hovered_playlist = None;
                } else {
                    self.hovered_playlist = h;
                }
                self.hovered_queue = None;
                self.hovered_auto = None;
                self.hovered_album = None;
                self.hovered_artist = None;
                self.hovered_search_playlist = None;
            }
            Message::PlaylistExit(id) => {
                if self.hovered_playlist.as_deref() == Some(id.as_str()) {
                    self.hovered_playlist = None;
                }
            }
            Message::AutoHover(h) => {
                if self.modal_freeze() {
                    self.hovered_auto = None;
                } else {
                    self.hovered_auto = h;
                }
                self.hovered_queue = None;
                self.hovered_album = None;
                self.hovered_artist = None;
                self.hovered_search_playlist = None;
            }
            Message::AutoExit(i) => {
                if self.hovered_auto == Some(i) {
                    self.hovered_auto = None;
                }
            }
            Message::PanelHover(i) => {
                if self.modal_freeze() {
                    self.hovered_queue = None;
                } else {
                    self.hovered_queue = Some(i);
                }
                self.hovered_auto = None;
                self.hovered_album = None;
                self.hovered_artist = None;
                self.hovered_search_playlist = None;
            }
            Message::DragStart(from) => {
                // Two-row lists reorder via the trailing edge slot, so
                // drags start at two rows and up. Never from the remove
                // button: slipping off delete must not reorder. Arming
                // is invisible: slots go live only after the cursor moves
                // past click slop, so a plain click never shifts rows.
                if from < self.queue.len()
                    && self.queue.len() >= 2
                    && self.hover_remove != Some(from)
                {
                    self.drag = Some(DragState {
                        from,
                        ..Default::default()
                    });
                    self.press_snap = Some(PressSnap {
                        from,
                        pos: self.cursor,
                        id: self
                            .queue
                            .items()
                            .get(from)
                            .map(|t| t.id.clone())
                            .unwrap_or_default(),
                        len: self.queue.len(),
                    });
                }
            }
            Message::GlobalPress => {
                // Arm from the hovered queue row: one press path for text,
                // art, and gaps (only the remove button owns its press).
                // Row buttons coexist order-independently (a shared
                // release either jumps once or no-ops). Armed, not live:
                // no layout change until the cursor actually moves.
                // Autoplay rows arm the same way (one song is enough: it
                // can still move into the queue).
                if self.drag.is_none() {
                    if let Some(i) = self.hovered_queue.filter(|_| self.queue.len() >= 2) {
                        if i < self.queue.len() && self.hover_remove != Some(i) {
                            self.drag = Some(DragState {
                                from: i,
                                ..Default::default()
                            });
                            self.press_snap = Some(PressSnap {
                                from: i,
                                pos: self.cursor,
                                id: self
                                    .queue
                                    .items()
                                    .get(i)
                                    .map(|t| t.id.clone())
                                    .unwrap_or_default(),
                                len: self.queue.len(),
                            });
                        }
                    } else if let Some(i) = self.hovered_auto.filter(|_| !self.mix_loading()) {
                        if i < self.autoplay.len() && self.hover_auto_actions != Some(i) {
                            self.drag = Some(DragState {
                                from: i,
                                auto: true,
                                ..Default::default()
                            });
                            self.press_snap = Some(PressSnap {
                                from: i,
                                pos: self.cursor,
                                id: self.autoplay[i].id.clone(),
                                len: self.autoplay.len(),
                            });
                        }
                    }
                }
            }
            Message::DragSlot(k) => {
                // Slots only count while live (edges included);
                // anything else is a stale hover (no-op). Latching a slot
                // goes live: in tests the hover is sent without a cursor
                // move, and in the app a row half only reports a slot
                // once the drag is moving.
                if let Some(drag) = self.drag.as_mut() {
                    if k <= self.queue.len() {
                        drag.slot = Some(k);
                        drag.auto_slot = None;
                        drag.live = true;
                    }
                }
            }
            Message::AutoDragSlot(k) => {
                // Autoplay slots: an autoplay drag reorders there; a
                // queue song (never the one playing) lands there.
                let pos = self.queue.position();
                let on = self.autoplay_enabled;
                if let Some(drag) = self
                    .drag
                    .as_mut()
                    .filter(|d| d.auto || (on && Some(d.from) != pos))
                {
                    if k <= self.autoplay.len() {
                        drag.auto_slot = Some(k);
                        drag.slot = None;
                        drag.live = true;
                    }
                }
            }
            Message::AutoActionsHover(h) => {
                self.hover_auto_actions = h;
            }
            Message::DragEnd => {
                let snap = self.press_snap.take();
                if let Some(drag) = self.drag.filter(|d| d.auto) {
                    self.drag = None;
                    return self.auto_drag_end(drag, snap);
                }
                if let Some(drag) = self.drag.take() {
                    // No move plus a clean press/release over the same
                    // unmutated row: the whole row clicks (plays it).
                    // Snapshot-guarded on both paths: a queue mutated
                    // mid-press (remove, play-all, mix) never jumps or
                    // reorders off stale indices.
                    let snap_ok = snap.as_ref().is_some_and(|s| {
                        s.from == drag.from
                            && self.queue.len() == s.len
                            && self.queue.items().get(s.from).is_some_and(|t| t.id == s.id)
                    });
                    let mut committed = false;
                    // Only a live drag (moved past slop, slots live)
                    // can reorder: an armed press released in place is a
                    // click even if a stale slot hover arrived.
                    if snap_ok && drag.live {
                        if let Some(k) = drag.auto_slot {
                            if self.move_queue_to_autoplay(drag.from, k) {
                                self.status = self.language.queue_reordered();
                                self.just_reordered_at = Some(std::time::Instant::now());
                                committed = true;
                            }
                        } else if let Some(slot) = drag.slot {
                            if let Some(to) = slot_commit(self.queue.len(), drag.from, slot) {
                                if self.queue.move_to(drag.from, to) {
                                    self.status = self.language.queue_reordered();
                                    self.just_reordered_at = Some(std::time::Instant::now());
                                    committed = true;
                                }
                            }
                        }
                    }
                    let modal = self.context_menu.is_some()
                        || self.pl_menu.is_some()
                        || self.coll_menu.is_some()
                        || self.sort_menu.is_some()
                        || self.show_suggest;
                    let click = !committed
                        && !modal
                        && snap.as_ref().is_some_and(|s| {
                            snap_ok
                                && !self.just_reordered_at.is_some_and(|at| {
                                    at.elapsed() < std::time::Duration::from_millis(150)
                                })
                                && release_is_click_at(s.pos, self.cursor)
                                && self.hovered_queue == Some(s.from)
                                && self.queue.position() != Some(s.from)
                        });
                    if click {
                        let from = snap.as_ref().map(|s| s.from).unwrap_or(0);
                        if self.queue.jump_to(from) {
                            self.apply_volume();
                            self.publish_mpris();
                            return self.play_current_task();
                        }
                    }
                }
                // Release-anywhere also settles a manual playlist press
                // (the subscription only sends DragEnd): a move to a
                // slot reorders, a clean press/release plays the row.
                if self.pl_drag.is_some() {
                    return self.pl_release_task();
                }
            }
            Message::PlaylistSortSelected { playlist_id, sort } => {
                let sort = self.sort_for(&playlist_id, sort);
                self.persist_playlist_sort(&playlist_id, sort);
                self.sort_menu = None;
                self.cancel_pl_drag();
                self.pl_hover = None;
                self.pl_action_hover = None;
            }
            Message::PlRowHover(i) => {
                if self.modal_freeze() {
                    self.pl_hover = None;
                } else {
                    self.pl_hover = Some(i);
                }
            }
            Message::PlRowExit(i) => {
                if self.pl_hover == Some(i) {
                    self.pl_hover = None;
                }
            }
            Message::PlDragStart { playlist_id, index } => {
                // Manual mode only, two rows and up (single rows have no
                // order to change). Never from an action button: slipping
                // off like/menu must not reorder. Arming is invisible:
                // slots go live only after the cursor moves past click
                // slop, so a plain click never shifts rows.
                if self.pl_action_hover == Some(index) {
                    return iced::Task::none();
                }
                if self.playlist_sort_cached(&playlist_id) != PlaylistSort::Manual {
                    return iced::Task::none();
                }
                let len = self
                    .find_playlist(&playlist_id)
                    .map(|p| p.tracks.len())
                    .unwrap_or(0);
                if index >= len || len < 2 {
                    return iced::Task::none();
                }
                let id = self
                    .find_playlist(&playlist_id)
                    .and_then(|p| {
                        self.playlist_ordered_tracks(&p)
                            .get(index)
                            .map(|t| t.id.clone())
                    })
                    .unwrap_or_default();
                self.pl_drag = Some(DragState {
                    from: index,
                    ..Default::default()
                });
                self.pl_drag_id = Some(playlist_id);
                self.pl_press_snap = Some(PressSnap {
                    from: index,
                    pos: self.cursor,
                    id,
                    len,
                });
            }
            Message::PlDragSlot(k) => {
                // Length from the drag's own playlist (navigating away
                // changes the detail page, stale slots never latch).
                let len = self
                    .pl_drag_id
                    .as_deref()
                    .and_then(|id| self.find_playlist(id))
                    .map(|p| p.tracks.len())
                    .unwrap_or(0);
                if let Some(drag) = self.pl_drag.as_mut() {
                    if k <= len {
                        drag.slot = Some(k);
                        drag.live = true;
                    }
                }
            }
            Message::PlDragEnd => {
                return self.pl_release_task();
            }
            Message::Animate => {
                // Drag edge auto-scroll runs whatever the animation
                // setting (an accessibility aid, not decoration).
                let edge = self.drag_edge_scroll_task();
                let edge = match (edge, self.step_strips(std::time::Instant::now())) {
                    (Some(a), Some(b)) => Some(iced::Task::batch([a, b])),
                    (a, b) => a.or(b),
                };
                self.tick_pending(std::time::Instant::now());
                self.step_download_hold();
                if self.accent_glide.is_some() {
                    self.step_accent_glide();
                }
                if !self.animations_enabled {
                    self.sidebar_w = self.sidebar_target();
                    self.right_w = self.right_target();
                    self.drawer_anim = if self.drawer_open { 1.0 } else { 0.0 };
                    self.np_fs_anim = if self.np_fullscreen { 1.0 } else { 0.0 };
                    self.np_fs_bar = self.np_fs_bar_target();
                    self.np_fs_top = self.np_fs_top_target();
                    self.np_fs_face = self.np_fs_face_target();
                    self.np_fs_heart = self.np_fs_heart_target();
                    self.np_art_hover = self.np_art_hover_target();
                    self.np_panel = self.np_panel_target();
                    self.search_expand = self.search_expand_target();
                    self.pl_search_expand = self.pl_search_expand_target();
                    self.modal_anim = self.modal_target();
                    self.step_settings_dim(None);
                    self.drag_gap = self.drag_gap_target();
                    for (_, o) in self.scroll_hint.values_mut() {
                        *o = 0.0;
                    }
                    self.step_video_drawers(false);
                } else {
                    // Duration-based steps with a 1px floor: each glide
                    // finishes near the slider ms, and short nudges still
                    // move at least a pixel per tick.
                    let (sidebar_step, right_step, unit_step) = anim_steps(self.anim_ms);
                    self.sidebar_w =
                        ease_toward(self.sidebar_w, self.sidebar_target(), sidebar_step);
                    self.right_w = ease_toward(self.right_w, self.right_target(), right_step);
                    let target = if self.drawer_open { 1.0 } else { 0.0 };
                    self.drawer_anim = ease_toward(self.drawer_anim, target, unit_step);
                    let fs = if self.np_fullscreen { 1.0 } else { 0.0 };
                    self.np_fs_anim = ease_toward(self.np_fs_anim, fs, unit_step);
                    let bar_step = ANIM_TICK_MS as f32 / NP_FS_BAR_MS;
                    self.np_fs_bar = ease_toward(self.np_fs_bar, self.np_fs_bar_target(), bar_step);
                    self.np_fs_top = ease_toward(self.np_fs_top, self.np_fs_top_target(), bar_step);
                    self.np_fs_face =
                        ease_toward(self.np_fs_face, self.np_fs_face_target(), bar_step);
                    self.np_fs_heart =
                        ease_toward(self.np_fs_heart, self.np_fs_heart_target(), bar_step);
                    self.np_art_hover =
                        ease_toward(self.np_art_hover, self.np_art_hover_target(), bar_step);
                    self.np_panel = ease_toward(self.np_panel, self.np_panel_target(), unit_step);
                    // Search fields run on their own fixed clock (the
                    // eased curve is applied at render time).
                    let search_step = ANIM_TICK_MS as f32 / SEARCH_ANIM_MS;
                    self.search_expand =
                        ease_toward(self.search_expand, self.search_expand_target(), search_step);
                    self.pl_search_expand = ease_toward(
                        self.pl_search_expand,
                        self.pl_search_expand_target(),
                        search_step,
                    );
                    self.modal_anim = ease_toward(self.modal_anim, self.modal_target(), unit_step);
                    self.step_settings_dim(Some(unit_step));
                    self.drag_gap = ease_toward(self.drag_gap, self.drag_gap_target(), unit_step);
                    self.step_video_drawers(true);
                    // Scrollbar fades ease out after their idle delay (a
                    // real transition: bars light on motion, then fade).
                    for (at, o) in self.scroll_hint.values_mut() {
                        if *o > 0.0
                            && at.elapsed() > std::time::Duration::from_millis(SCROLL_FADE_DELAY_MS)
                        {
                            *o = (*o - SCROLL_FADE_STEP).max(0.0);
                        }
                    }
                    // Spinners advance one step per tick while anything
                    // spins (the frame drives the rotated glyphs; nothing
                    // else moves): the pipeline, the artist full shelf,
                    // update probes and downloads, the cast picker, and
                    // the play button while a song loads.
                    if self.spinner_running() {
                        self.spin_frame = self.spin_frame.wrapping_add(1);
                    }
                    // While lines resize after a verse change, re-measure
                    // the followed verse every frame: the target moves
                    // with the line to its final spot instead of being
                    // corrected (a visible bounce) after the resize.
                    let probe = self.lyric_glide_probe();
                    // Lyrics follow glide: ease toward the verse target
                    // one step per tick (smooth follow instead of a jump).
                    let glide = self.lyrics_glide_task();
                    if glide.is_some() || probe.is_some() {
                        self.publish_mpris();
                        return iced::Task::batch(glide.into_iter().chain(probe).chain(edge));
                    }
                }
                if let Some(edge) = edge {
                    return edge;
                }
            }
            Message::ToggleDrawer => {
                self.drawer_open = !self.drawer_open;
                if self.drawer_open {
                    self.drawer_scroll = 0.0;
                    // Fresh follow run: the next tick centers the verse
                    // as the drawer glides open (no commands yet, so the
                    // initial echo cannot trip the takeover check).
                    self.lyrics_follow = true;
                    self.lyrics_follow_at = None;
                    self.lyrics_cmds.clear();
                }
                // Warm the hi-res hero and the lyrics on open: the drawer
                // is the lyrics home, but no fetch trigger fires for it.
                if self.drawer_open {
                    if let Some(t) = self.queue.current().cloned() {
                        let tasks = self.track_start_tasks(&t);
                        if !tasks.is_empty() {
                            return iced::Task::batch(tasks);
                        }
                    }
                }
            }
            Message::ToggleNpFullscreen => {
                let on = !self.np_fullscreen;
                let mut tasks = Vec::new();
                if on && !self.drawer_open {
                    tasks.push(self.update(Message::ToggleDrawer));
                }
                tasks.push(self.set_np_fullscreen(on));
                return iced::Task::batch(tasks);
            }
            Message::OpenMiniPlayer => return self.open_mini_player(),
            Message::ToggleMiniPlayer => return self.toggle_mini_player(),
            Message::MiniClose => return self.dismiss_mini_player(),
            Message::MiniCloseYielded(id) => {
                if self.mini.is_some_and(|m| m.id == id) {
                    return self.close_mini_behind();
                }
            }
            Message::MiniRestore => return self.restore_from_mini(),
            Message::MiniToggleLyrics => return self.toggle_mini_lyrics(),
            Message::MiniHover(over) => self.mini_hover(over),
            Message::MiniDrag => return self.mini_drag(),
            Message::MiniMoved(at) => self.mini_moved(at),
            Message::MainMoved(at) => self.main_pos = Some(at),
            Message::MainMaximized(max) => self.main_maximized = max,
            Message::ShowMainWindow => return self.show_main_window(),
            Message::DragMainWindow => {
                if let Some(id) = self.main_window {
                    #[cfg(target_os = "macos")]
                    return crate::mini_player::macos_drag(id);
                    #[cfg(not(target_os = "macos"))]
                    return iced::window::drag(id);
                }
            }
            Message::ZoomMainWindow => {
                if let Some(id) = self.main_window {
                    return iced::window::toggle_maximize(id);
                }
            }
            Message::WindowClosed(id) => {
                // The main window owns the session: closing it quits
                // (the daemon would otherwise keep running headless).
                if self.main_window == Some(id) {
                    #[cfg(feature = "cast")]
                    self.close_cast_for_exit();
                    // Keep the mini player's spot for the next launch.
                    return self.close_mini_player().chain(iced::exit());
                }
                self.video_window_closed(id);
                return self.mini_window_closed(id);
            }
            Message::LyricRowMeasured(g) => return self.apply_lyric_row(g),
            Message::LyricsResumeFollow => {
                // Like a verse tap: follow back on, and a cleared verse
                // record forces the glide to the live verse.
                self.lyrics_follow = true;
                self.lyrics_follow_at = None;
                return self.lyric_follow_task();
            }
            Message::DrawerScrolled(y, view_h, content_h) => {
                let prev = self.drawer_scroll;
                self.drawer_scroll = y.max(0.0);
                // Rows resizing (the verse glide grows and shrinks lines
                // every frame) re-report the viewport with a new content
                // height and can clamp the offset near the end: that is
                // a layout echo, never a user scroll.
                let relayout = content_h > 0.0
                    && self
                        .drawer_content_h
                        .is_some_and(|old| (old - content_h).abs() > 0.5);
                if content_h > 0.0 {
                    self.drawer_content_h = Some(content_h);
                }
                // A resized viewport (window resize, sticky header
                // showing up) moves the centering point and can clamp
                // the offset: a layout change, never a user scroll.
                let resized = view_h > 0.0
                    && self
                        .drawer_view_h
                        .is_some_and(|old| (old - view_h).abs() > 1.0);
                if view_h > 0.0 {
                    self.drawer_view_h = Some(view_h);
                    // Drop the recorded verse so the next tick retargets.
                    if resized && self.lyrics_follow {
                        self.lyrics_follow_at = None;
                    }
                }
                // Anything but a follow command echo (exact, or clamped
                // to the scroll end), a relayout or a report with the
                // offset unmoved is a real user scroll: only that lights
                // the scrollbar (the auto follow scrolls quietly) and
                // takes over from follow. The echo check runs first so
                // every echo retires the commands before it.
                let echo = self.take_lyrics_echo(self.drawer_scroll);
                let unmoved = self.drawer_scroll == prev;
                if !echo && !relayout && !resized && !unmoved {
                    self.lit_scroll("drawer");
                    self.lyrics_follow = false;
                }
            }
            Message::ScrolledView(key, view) => {
                self.scroll_views.insert(key, view);
                return self.update(Message::Scrolled(key, view.offset_y));
            }
            Message::StripScrolled { id, fade, pos } => {
                self.strips.insert(id, pos);
                return self.update(Message::Scrolled(fade, pos.x));
            }
            Message::StripPage { id, next } => return self.page_strip(id, next),
            Message::Scrolled(key, y) => {
                self.lit_scroll(key);
                self.scroll_offsets.insert(key, y.max(0.0));
                return self.sweep_visible_art(key, false);
            }
            Message::OpenPlaylistEntryMenu {
                playlist_id,
                index,
                track_id,
            } => {
                let task = self.update(Message::OpenContext(track_id.clone()));
                self.context_entry = self
                    .playlist_entry_at(&playlist_id, index)
                    .filter(|e| e.track_id == track_id);
                return task;
            }
            Message::OpenContext(id) => {
                // The search popup stays under the menu (like the album
                // and artist menus); a picked action closes it after.
                self.open_menu(id.clone());
                // The menu header renders the 544px hero while rows only
                // warm the row raster (menus never scroll-sweep): warm it
                // here so the header never placeholders for its lifetime.
                if let Some(t) = self.find_track(&id) {
                    if let Some(task) = self.large_art_task(&t) {
                        return task;
                    }
                }
            }
            Message::OpenPlaylistMenu(id) => {
                self.open_pl_menu(id.clone());
                // Same hero-header contract as track menus: warm the
                // first resolved track's hero (the unknown-track
                // fallback reads the row raster, already warmed).
                if let Some(task) = self
                    .find_playlist(&id)
                    .and_then(|p| p.tracks.first().cloned())
                    .and_then(|t| self.find_track(&t.id))
                    .and_then(|t| self.large_art_task(&t))
                {
                    return task;
                }
            }
            Message::OpenSelectMenu(menu) => {
                self.open_select_menu(menu);
            }
            Message::OpenAlbumMenu(id) => {
                self.open_coll_for(CollectionMenu::Album(id.clone()));
                if self.coll_menu.is_none() {
                    return iced::Task::none();
                }
                self.publish_mpris();
                // Menu headers render the 544 key (rows warm the small
                // raster now, and menus never sweep): warm it on open.
                // Cards never opened yet fetch their tracklist, so the
                // menu actions cover the whole album.
                let mut tasks = self.album_fetch_tasks(&id);
                if let Some(url) = self.album_menu_cover(&id) {
                    tasks.extend(self.artwork_tasks_for_urls(&[url]));
                }
                return iced::Task::batch(tasks);
            }
            Message::OpenArtistMenu(id) => {
                self.open_coll_for(CollectionMenu::Artist(id.clone()));
                let mut tasks = Vec::new();
                // Signed in: the menu's Don't recommend reads its token
                // from the artist page, so a card menu warms it.
                // Its songs warm too (Shuffle play, Start mix), so the
                // entries usually run at once.
                #[cfg(feature = "innertube")]
                if self.coll_menu.is_some() {
                    if let Some(channel) = self.artist_channel_id(&id) {
                        tasks.extend(self.artist_top_fetch(&channel));
                        if self.signed_in() {
                            tasks.extend(self.artist_page_fetch(&channel));
                        }
                    }
                }
                // Same contract (the menu reads the hit thumb at 544).
                if let Some(url) = self
                    .artist_hit(&id)
                    .and_then(|a| a.thumbnail_url.clone())
                    .map(|u| yutu_core::hires_thumb_url(&u, 544))
                {
                    self.publish_mpris();
                    tasks.extend(self.artwork_tasks_for_urls(&[url]));
                }
                return iced::Task::batch(tasks);
            }
            Message::AlbumMenu { album_id, action } => {
                return self.album_menu_action(album_id, action, true);
            }
            Message::ArtistMenu { id, action } => {
                return self.artist_menu_action(id, action, true);
            }
            Message::ToggleArtistSubscribe(channel_id) => {
                let Some(now) = self
                    .artist_pages
                    .get(&channel_id)
                    .and_then(|p| p.actions.subscribed)
                else {
                    return iced::Task::none();
                };
                if !self.signed_in() {
                    return iced::Task::none();
                }
                let want = !now;
                self.set_artist_subscribed(&channel_id, want);
                return Self::artist_subscribe_task(channel_id, want);
            }
            Message::ArtistSubscribeSynced {
                channel_id,
                subscribed,
                result,
            } => {
                if let Err(e) = result {
                    yutu_core::app_log::warn(
                        "yutu-sync",
                        format!("subscribe={subscribed} {channel_id}: {e}"),
                    );
                    self.set_artist_subscribed(&channel_id, !subscribed);
                    let name = self.resolve_artist_name(&channel_id);
                    let label = if subscribed {
                        self.language.fail_subscribe(&name)
                    } else {
                        self.language.fail_unsubscribe(&name)
                    };
                    self.status = self.failure_line(label, &e);
                }
            }
            Message::ToggleArtistRecs(channel_id) => {
                self.close_menu();
                let Some(recs) = self
                    .artist_pages
                    .get(&channel_id)
                    .and_then(|p| p.actions.recs.clone())
                else {
                    return iced::Task::none();
                };
                if !self.signed_in() {
                    return iced::Task::none();
                }
                let hide = !recs.hidden;
                let token = if hide {
                    recs.hide_token
                } else {
                    recs.unhide_token
                };
                self.set_artist_recs_hidden(&channel_id, hide);
                return Self::artist_recs_task(channel_id, hide, token);
            }
            Message::ArtistRecsSynced {
                channel_id,
                hidden,
                result,
            } => {
                if let Err(e) = result {
                    yutu_core::app_log::warn(
                        "yutu-sync",
                        format!("hide-recs={hidden} {channel_id}: {e}"),
                    );
                    self.set_artist_recs_hidden(&channel_id, !hidden);
                    let name = self.resolve_artist_name(&channel_id);
                    let label = if hidden {
                        self.language.fail_hide_artist(&name)
                    } else {
                        self.language.fail_unhide_artist(&name)
                    };
                    self.status = self.failure_line(label, &e);
                }
            }
            Message::OpenSearchPlaylistMenu(id) => {
                self.open_coll_for(CollectionMenu::Playlist(id.clone()));
                // Same contract (`playlist_art` at menu size).
                if let Some(url) = self
                    .remote_playlist_hit(&id)
                    .and_then(|p| p.thumbnail_url)
                    .map(|u| yutu_core::hires_thumb_url(&u, 544))
                {
                    self.publish_mpris();
                    return iced::Task::batch(self.artwork_tasks_for_urls(&[url]));
                }
            }
            Message::PlaylistMenu { id, action } => {
                return self.playlist_menu_action(id, action, true);
            }
            Message::PlayPlaylist(id) => {
                self.close_menu();
                self.show_suggest = false;
                let Some(p) = self.find_playlist(&id) else {
                    self.status = self.language.playlist_not_found(&id);
                    return iced::Task::none();
                };
                if p.tracks.is_empty() {
                    self.status = self.language.playlist_nothing_to_queue(&p.title);
                    return iced::Task::none();
                }
                self.clear_queue();
                self.autoplay.clear();
                self.autoplay_for = None;
                self.cancel_drag();
                self.cancel_pl_drag();
                let title = p.title.clone();
                let ordered = self.playlist_ordered_tracks(&p);
                // queue_many resolves each row against the catalog itself.
                let label = self.language.playlist_queue_label(&title);
                let task = self.queue_playlist_at(ordered, &label, 0);
                self.publish_mpris();
                return task;
            }
            Message::QueuePlaylist(id) => {
                self.close_menu();
                self.show_suggest = false;
                let Some(p) = self.find_playlist(&id) else {
                    self.status = self.language.playlist_not_found(&id);
                    return iced::Task::none();
                };
                if p.tracks.is_empty() {
                    self.status = self.language.playlist_nothing_to_queue(&p.title);
                    return iced::Task::none();
                }
                let title = p.title.clone();
                let ordered = self.playlist_ordered_tracks(&p);
                let n = ordered.len();
                let was_empty = self.queue.is_empty();
                let incoming: std::collections::HashSet<&str> =
                    ordered.iter().map(|t| t.id.as_str()).collect();
                self.autoplay.retain(|t| !incoming.contains(t.id.as_str()));
                // Resolve in memory first, persist once: per-track SQLite
                // traffic freezes the GUI on long playlists.
                let resolved: Vec<Track> = ordered
                    .iter()
                    .map(|t| self.resolve_for_play_mem(t))
                    .collect();
                self.cache_tracks(&resolved);
                for rt in resolved {
                    self.queue.push(rt);
                }
                self.status = self.language.playlist_queued(&title, n);
                self.publish_mpris();
                if was_empty {
                    // The queue is just this playlist.
                    self.playing_from_playlist = true;
                    self.queue.jump_to(0);
                    self.apply_volume();
                    return self.play_current_task();
                }
                return iced::Task::none();
            }
            Message::ShufflePlaylist(id) => {
                self.close_menu();
                self.show_suggest = false;
                let Some(p) = self.find_playlist(&id) else {
                    self.status = self.language.playlist_not_found(&id);
                    return iced::Task::none();
                };
                if p.tracks.is_empty() {
                    self.status = self.language.playlist_nothing_to_queue(&p.title);
                    return iced::Task::none();
                }
                let title = p.title.clone();
                // Same path as the page Shuffle pill: fully shuffled with
                // a random head, always reshuffled.
                self.cancel_drag();
                self.cancel_pl_drag();
                // Shuffle ignores display order (always reshuffled).
                let label = self.language.playlist_queue_label(&title);
                return self.play_fresh_playlist(p.tracks.clone(), &label, true);
            }
            Message::CursorMoved(p) => {
                self.cursor = Some(p);
                // Press moved past click slop: the armed drag goes live
                // and the drop slots go live. Until then the layout stays
                // exactly as at rest, so a plain click never shifts rows
                // under the cursor.
                if let Some(drag) = self.drag.as_mut() {
                    if !drag.live {
                        let moved = match self.press_snap.as_ref().and_then(|s| s.pos) {
                            Some(a) => {
                                let dx = a.x - p.x;
                                let dy = a.y - p.y;
                                dx * dx + dy * dy >= CLICK_SLOP_PX * CLICK_SLOP_PX
                            }
                            // No press position (cursor never tracked):
                            // any motion counts as a drag.
                            None => true,
                        };
                        if moved {
                            drag.live = true;
                        }
                    }
                }
                if let Some(drag) = self.pl_drag.as_mut() {
                    if !drag.live {
                        let moved = match self.pl_press_snap.as_ref().and_then(|s| s.pos) {
                            Some(a) => {
                                let dx = a.x - p.x;
                                let dy = a.y - p.y;
                                dx * dx + dy * dy >= CLICK_SLOP_PX * CLICK_SLOP_PX
                            }
                            None => true,
                        };
                        if moved {
                            drag.live = true;
                        }
                    }
                }
                self.hover_latch(p);
                return iced::Task::none();
            }
            Message::HoverLost => {
                // Hover modes only: Narrow drawers open on a click and
                // stay until dismissed. Menus/dialogs and drags freeze
                // the latch like `CursorMoved` does (a menu anchored in
                // an expanded rail must not lose its panel).
                let frozen = self.modal_freeze() || self.drag.is_some() || self.pl_drag.is_some();
                if self.layout() != LayoutMode::Narrow && !frozen {
                    self.sidebar_latched = false;
                    self.right_latched = false;
                }
                return iced::Task::none();
            }
            Message::WindowResized(sz) => {
                let first = self.window.is_none();
                let before = self.layout();
                self.window = Some(sz);
                // AppKit put the traffic lights back: place them again.
                #[cfg(target_os = "macos")]
                {
                    self.mac_lights_x = None;
                }
                let after = self.layout();
                // Crossing a layout breakpoint resets the panels: overlay
                // modes start closed, push modes go back to the pins.
                if before != after {
                    if after.panels_overlay() {
                        self.sidebar_latched = false;
                        self.right_latched = false;
                    } else {
                        self.sidebar_latched = self.sidebar_pinned;
                        self.right_latched = self.right_pinned;
                    }
                }
                // First real size: start at the mode's resting widths
                // instead of gliding there from the 1280px defaults.
                if first {
                    self.sidebar_w = self.sidebar_target();
                    self.right_w = self.right_target();
                }
                // Geometry changed: re-snap the followed verse once
                // (unless the user took over scrolling).
                if self.drawer_open && self.lyrics_follow {
                    self.lyrics_follow_at = None;
                }
                return iced::Task::none();
            }
            Message::CloseContext => {
                // Esc closes the video quality list, then leaves the
                // full screen video.
                if self.video.quality_open {
                    self.video.quality_open = false;
                    return iced::Task::none();
                }
                if self.video.fullscreen {
                    return self.set_video_fullscreen(false);
                }
                // Topmost first: the cast picker renders above every
                // other dialog.
                #[cfg(feature = "cast")]
                if self.cast.open {
                    self.cast.open = false;
                    return iced::Task::none();
                }
                // The recognize dialog sits right under it.
                #[cfg(feature = "recognize")]
                if self.recognize.open {
                    return self.update_recognize(crate::recognize::RecognizeMsg::Close);
                }
                // The info dialog sits right under it.
                if self.info.open.is_some() {
                    self.info.open = None;
                    return iced::Task::none();
                }
                // Then the Add to playlist dialog.
                if self.save.open.is_some() {
                    // Its New playlist field closes first.
                    if self.save.creating.is_some() {
                        return self.update_save(crate::save_to_playlist::SaveMsg::NewCancel);
                    }
                    self.close_save_dialog();
                    return iced::Task::none();
                }
                // Topmost first: the confirm dialogs render above the
                // credentials dialog, so Esc dismisses them first.
                // Scrim/Esc keeps the playlist / stays signed in.
                if self.pending_playlist_delete.is_some() {
                    self.pending_playlist_delete = None;
                    return iced::Task::none();
                }
                if self.pending_playlist_rename.is_some() {
                    self.pending_playlist_rename = None;
                    self.rename_playlist_name.clear();
                    return iced::Task::none();
                }
                if self.new_playlist.is_some() {
                    self.new_playlist = None;
                    self.new_playlist_gen += 1;
                    return iced::Task::none();
                }
                // No update-modal arm here by design: Esc never
                // dismisses it (an explicit action does).
                // Library choice: Esc cancels the import (nothing cleared).
                #[cfg(feature = "innertube")]
                if self.pending_import_choice.is_some() {
                    self.pending_import_choice = None;
                    return iced::Task::none();
                }
                #[cfg(feature = "innertube")]
                if self.pending_signout {
                    self.pending_signout = false;
                    return iced::Task::none();
                }
                // The Settings dialog sits under the dialogs above: a
                // dropdown open inside it closes first, then the dialog.
                if self.settings.open {
                    if self.sort_menu.is_some() {
                        self.close_menu();
                    } else {
                        return self.update_settings(crate::settings::SettingsMsg::Close);
                    }
                    return iced::Task::none();
                }
                if self.account.menu_open {
                    self.account.menu_open = false;
                    return iced::Task::none();
                }
                // Topmost first: menus, popup, drag, drawer. Menus sit
                // above the popup in the layer stack.
                if self.context_menu.is_some()
                    || self.pl_menu.is_some()
                    || self.coll_menu.is_some()
                    || self.sort_menu.is_some()
                {
                    self.close_menu();
                } else if self.show_suggest {
                    self.show_suggest = false;
                    self.suggest_idx = None;
                } else if self.drag.is_some() {
                    // Esc cancels an in-progress drag first (it owns the
                    // pointer); the drawer goes on the next Esc.
                    self.cancel_drag();
                } else if self.pl_drag.is_some() {
                    self.cancel_pl_drag();
                } else if self.drawers_open() {
                    // Library/queue drawers float above the Now Playing
                    // sheet, so they close first.
                    self.close_drawers();
                } else if self.np_fullscreen {
                    // Fullscreen first: Esc steps back to the windowed
                    // Now Playing, the next one closes it.
                    return self.set_np_fullscreen(false);
                } else if self.drawer_open {
                    self.drawer_open = false;
                }
            }
            Message::CloseSuggest => {
                self.show_suggest = false;
                self.suggest_idx = None;
            }
            Message::LinkResolved { gen, id, tracks } => {
                return self.link_resolved(gen, id, tracks);
            }
            Message::LinkDebounced { gen } => {
                return self.link_fetch(gen);
            }
            Message::LinkCollectionResolved { gen, landed } => {
                return self.link_collection_resolved(gen, landed);
            }
            Message::OpenTrackAlbum(id) => {
                self.close_menu();
                match self.find_track(&id) {
                    Some(t) => match t.album.clone() {
                        Some(album) => {
                            return self.open_album(Self::album_route(&album, &t.artist));
                        }
                        None => {
                            self.status = self.language.no_album_for(&t.title, &t.artist);
                        }
                    },
                    None => {
                        return self.unknown_track_task(&id);
                    }
                }
            }
            Message::OpenTrackArtist(id) => {
                self.close_menu();
                match self.find_track(&id) {
                    Some(t) => return self.open_artist(t.artist.clone()),
                    None => {
                        return self.unknown_track_task(&id);
                    }
                }
            }
            Message::ToggleLibraryDrawer => {
                self.sidebar_latched = !self.sidebar_latched;
                if self.sidebar_latched {
                    self.right_latched = false;
                }
            }
            Message::ToggleQueueDrawer => {
                self.right_latched = !self.right_latched;
                if self.right_latched {
                    self.sidebar_latched = false;
                }
            }
            Message::CloseDrawers => {
                self.close_drawers();
            }
            Message::ToggleSidebarPin => {
                self.sidebar_pinned = !self.sidebar_pinned;
                self.persist_pin(SIDEBAR_PINNED_PREF, self.sidebar_pinned);
                // Recompute the latch from the current cursor so unpinning
                // with the cursor far away collapses immediately. Y-gated
                // like CursorMoved so the player strip never expands.
                self.sidebar_latched = self.sidebar_pinned
                    || self.cursor.is_some_and(|p| {
                        self.edge_latch(true, p.x, !self.in_player_zone(p.y)) == Some(true)
                    });
            }
            Message::ToggleRightPin => {
                self.right_pinned = !self.right_pinned;
                self.persist_pin(RIGHT_PINNED_PREF, self.right_pinned);
                self.right_latched = self.right_pinned
                    || self.cursor.is_some_and(|p| {
                        self.edge_latch(false, p.x, !self.in_player_zone(p.y)) == Some(true)
                    });
            }
            Message::AnimationsToggled(on) => {
                self.animations_enabled = on;
                // Killing animations mid-glide would strand the verse:
                // snap to the live target instead of waiting for a change.
                if !on && self.drawer_open && self.lyrics_follow {
                    if let Some(t) = self.queue.current() {
                        let id = t.id.clone();
                        if let Some(at) = self.lyric_cursor_at(&id) {
                            if let Some(raw) = self.lyric_center_y(&id, at) {
                                self.lyrics_target = raw;
                                self.lyrics_target_for = Some((id.clone(), at));
                                let y = self.clamp_follow(raw);
                                self.lyrics_follow_at = Some((id, at));
                                self.record_lyrics_cmd(y);
                                self.publish_mpris();
                                return Self::lyrics_scroll_task(y);
                            }
                        }
                    }
                }
            }
            Message::AnimMsChanged(ms) => {
                let ms = (ms as u64).clamp(ANIM_MIN_MS, ANIM_MAX_MS);
                self.anim_ms = ms;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref("anim_ms", &ms.to_string());
                }
            }
            Message::WindowBackdropSelected(pick) => self.set_window_backdrop(pick),
            Message::BackdropApplied(pick, live) => self.backdrop_applied(pick, live),
            Message::FontFamilyChanged(family) => {
                self.sort_menu = None;
                self.font_family = family;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref("font_family", &family.stored());
                }
                // The renderer font is fixed at startup: a changed pick
                // notes the relaunch, a re-pick of the live one leaves
                // the status alone (release builds show failures only,
                // so a no-op must never erase a visible failure).
                if let Some(note) = font_pick_status(family, effective_font()) {
                    self.status = note;
                }
            }
            Message::ThemeSelected(id) => {
                self.sort_menu = None;
                self.theme_pick = id;
                self.save_theme_pref("theme", &self.theme_pick);
                self.apply_theme();
                return self.sync_mini_style(false);
            }
            Message::ThemeLightSelected(id) => {
                self.sort_menu = None;
                self.theme_light = id;
                self.save_theme_pref("theme_light", &self.theme_light);
                self.apply_theme();
                return self.sync_mini_style(false);
            }
            Message::ThemeDarkSelected(id) => {
                self.sort_menu = None;
                self.theme_dark = id;
                self.save_theme_pref("theme_dark", &self.theme_dark);
                self.apply_theme();
                return self.sync_mini_style(false);
            }
            Message::SystemThemeChanged(mode) => {
                // `None` (no preference reported) keeps the last mode.
                match mode {
                    iced::theme::Mode::Light => self.system_light = true,
                    iced::theme::Mode::Dark => self.system_light = false,
                    iced::theme::Mode::None => {}
                }
                self.apply_theme();
                return self.sync_mini_style(false);
            }
            Message::MainFocus(focused) => {
                self.main_focused = focused;
                // Alt's release may land in another window (Alt+Tab).
                self.key_hints = false;
                if !focused {
                    // Away from the app: return freed C memory.
                    crate::video_view::trim_c_heap();
                }
                return self.update(if focused {
                    Message::ReloadThemes
                } else {
                    Message::HoverLost
                });
            }
            Message::LavaTick => {
                self.lava_tick(std::time::Instant::now());
            }
            Message::LiveVisTick(now) => self.live_vis_tick(now),
            Message::ImageSweep => self.image_sweep.sweep(),
            Message::ReloadThemes => {
                self.reload_themes();
                return self.sync_mini_style(false);
            }
            Message::ClassicButton(b) => return self.classic_button(b),
            Message::ClassicVisTick => self.classic_vis_tick(),
            Message::KaraokeTick(now) => self.karaoke_tick(now),
            Message::ClassicMarqueeTick => {
                self.classic_marquee = self.classic_marquee.wrapping_add(1);
            }
            Message::ClassicResizeTo(scale) => return self.classic_resize_to(scale),
            Message::ClassicResizeEnd => return self.classic_resize_end(),
            Message::ClassicResizeNative => return self.classic_resize_native(),
            Message::MiniResized(size) => return self.mini_resized(size),
            Message::SkinScaleSelected(scale) => {
                self.skin_scale = snap_skin_scale(scale);
                self.save_theme_pref(SKIN_SCALE_PREF, &self.skin_scale.to_string());
                return self.sync_mini_style(true);
            }
            Message::OpenThemesFolder => {
                let dir = themes_dir(&self.library_path);
                // Detached: `open::that` waits for the opener, and some
                // file managers keep it alive until their window closes,
                // which froze the whole UI.
                if let Err(e) =
                    std::fs::create_dir_all(&dir).and_then(|_| open::that_detached(&dir))
                {
                    yutu_core::app_log::warn("theme", format_args!("open folder: {e}"));
                    self.status = self.language.theme_folder_failed();
                }
            }
            Message::ImportThemeBrowse => {
                #[cfg(feature = "file-picker")]
                return Self::theme_browse_task();
            }
            Message::ThemeImportPicked(path) => {
                if let Some(path) = path {
                    match self.import_theme_file(&path) {
                        Ok(id) => return self.update(Message::ThemeSelected(id)),
                        Err(e) => {
                            yutu_core::app_log::warn("theme", format_args!("import: {e}"));
                            self.status = self.language.theme_import_failed(&e);
                        }
                    }
                }
            }
            Message::AccentFromArtToggled(on) => {
                self.accent_from_art = Some(on);
                self.save_theme_pref("accent_from_art", if on { "1" } else { "0" });
                self.apply_theme();
                return self.art_accent_task();
            }
            Message::ArtAccentReady { url, accent } => {
                if self.art_accent_url.as_deref() == Some(url.as_str()) {
                    // Glide from what is on screen now (mid-glide too).
                    let from = self.glide_accent().unwrap_or_else(|| self.target_accent());
                    self.art_accent = accent;
                    if self.animations_enabled && from != self.target_accent() {
                        self.accent_glide = Some((from, std::time::Instant::now()));
                    }
                    self.apply_theme();
                }
            }
            Message::UiScaleChanged(scale) => {
                let scale = clamp_scale(scale);
                self.ui_scale = scale;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref("ui_scale", &scale.to_string());
                }
            }
            Message::LanguageChanged(language) => {
                self.sort_menu = None;
                self.language = language;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref("language", language.stored());
                }
            }
            Message::SystemFontsLoaded(mut names) => {
                // Belt and braces (the task already sorts): picker rows
                // stay ordered and unique whatever arrived.
                names.sort();
                names.dedup();
                self.system_font_rows = names;
                self.font_rows = font_option_rows(&self.system_font_rows);
            }
            Message::ArtistTopLoaded { channel_id, result } => {
                // The keyed cache makes staleness a non-issue (a revisit
                // reuses it, no refetch); the marker only scopes the
                // failure status to the page still awaiting it.
                let watching = self.artist_loading.as_deref() == Some(channel_id.as_str());
                if watching {
                    self.artist_loading = None;
                }
                match result {
                    Ok(tracks) => {
                        yutu_core::app_log::info(
                            "live-detail",
                            format_args!(
                                "artist top arrived: {channel_id} ({} songs)",
                                tracks.len()
                            ),
                        );
                        let ids = self.merge_live_tracks(tracks);
                        // Empty answers stay uncached: the next visit
                        // retries instead of locking in the fallback.
                        // A late head never clobbers a landed full shelf.
                        if !ids.is_empty() && !self.artist_full.contains(&channel_id) {
                            if let Some(evicted) = Self::capped_detail_insert(
                                &mut self.artist_top,
                                &mut self.artist_top_order,
                                channel_id.clone(),
                                ids,
                            ) {
                                self.artist_full.remove(&evicted);
                                self.artist_full_count.remove(&evicted);
                            }
                        }
                    }
                    // "failed" keeps it visible in release builds
                    // (status shows failures only); the catalog
                    // fallback stays on screen regardless. Stays on
                    // the page that launched it.
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "live-detail",
                            format_args!("artist top failed: {channel_id} ({e})"),
                        );
                        if watching && self.route_shows_browse(&channel_id, true) {
                            self.status = self.failure_line(self.language.fail_live_top(), &e);
                        }
                    }
                }
                if let Some(task) = self.settle_pending_artist_menu(&channel_id) {
                    return task;
                }
            }
            Message::HomeFeedLoaded { gen, more, result } => {
                return self.on_home_feed_loaded(gen, more, result);
            }
            Message::ExploreLoaded {
                gen,
                target,
                result,
            } => {
                return self.on_explore_loaded(gen, target, result);
            }
            Message::HomeChip(params) => {
                return self.pick_home_chip(params);
            }
            Message::ReloadHome => {
                return self.home_feed_reload();
            }
            Message::PlayHomeShelf(index) => {
                return self.play_home_shelf(index);
            }
            Message::ArtistPageLoaded { channel_id, result } => {
                let watching = self.artist_page_loading.as_deref() == Some(channel_id.as_str());
                if watching {
                    self.artist_page_loading = None;
                }
                match result {
                    Ok(page) => {
                        yutu_core::app_log::info(
                            "live-detail",
                            format_args!(
                                "artist shelves arrived: {channel_id} ({} shelves)",
                                page.shelves.len()
                            ),
                        );
                        // Empty answers stay uncached: the next visit
                        // retries (same rule as the top songs).
                        if !page.shelves.is_empty() {
                            self.store_artist_page(channel_id.clone(), page);
                            if self.route_shows_browse(&channel_id, true) {
                                let mut tasks = vec![self.ensure_visible_tasks()];
                                tasks.extend(self.settle_pending_artist_menu(&channel_id));
                                return iced::Task::batch(tasks);
                            }
                        }
                    }
                    // The page keeps its local fallback (albums known
                    // from searches and the library).
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "live-detail",
                            format_args!("artist shelves failed: {channel_id} ({e})"),
                        );
                        if watching && self.route_shows_browse(&channel_id, true) {
                            self.status =
                                self.failure_line(self.language.fail_artist_shelves(), &e);
                        }
                    }
                }
                if let Some(task) = self.settle_pending_artist_menu(&channel_id) {
                    return task;
                }
            }
            Message::ArtistGridLoaded { key, result } => {
                let watching = self.artist_grid_loading.as_deref() == Some(key.as_str());
                if watching {
                    self.artist_grid_loading = None;
                }
                let showing = self.artist_shelf_grid_key().as_deref() == Some(key.as_str());
                match result {
                    Ok(items) => {
                        yutu_core::app_log::info(
                            "live-detail",
                            format_args!("artist grid arrived: {key} ({} cards)", items.len()),
                        );
                        if !items.is_empty() {
                            let owner = match &self.route {
                                Route::ArtistShelf { channel, .. } => self
                                    .artist_pages
                                    .get(channel)
                                    .map(|p| p.name.clone())
                                    .unwrap_or_default(),
                                _ => String::new(),
                            };
                            self.register_shelf_items(&items, &owner);
                            self.artist_grids.insert(key, items);
                            if showing {
                                return self.ensure_visible_tasks();
                            }
                        }
                    }
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "live-detail",
                            format_args!("artist grid failed: {key} ({e})"),
                        );
                        if watching && showing {
                            self.status =
                                self.failure_line(self.language.fail_artist_shelves(), &e);
                        }
                    }
                }
            }
            Message::OpenArtistShelfMore { channel, shelf } => {
                self.close_menu();
                return self.open_artist_shelf_more(channel, shelf);
            }
            Message::ShelfVideo { track, menu } => {
                let id = track.id.clone();
                // Into the catalog first: play and the track menu both
                // resolve ids there (merge keeps richer known fields).
                self.merge_live_tracks(vec![track]);
                return self.update(if menu {
                    Message::OpenContext(id)
                } else {
                    Message::PlayNow(id)
                });
            }
            Message::ArtistFullLoaded { channel_id, result } => {
                let watching = self.artist_full_loading.as_deref() == Some(channel_id.as_str());
                if watching {
                    self.artist_full_loading = None;
                }
                match result {
                    Ok(list) => {
                        yutu_core::app_log::info(
                            "live-detail",
                            format_args!(
                                "artist full arrived: {channel_id} ({} songs, header {:?})",
                                list.tracks.len(),
                                list.total
                            ),
                        );
                        let ids = self.merge_live_tracks(list.tracks);
                        // Empty answers stay uncached (same retry rule
                        // as the head fetch).
                        if !ids.is_empty() {
                            if let Some(evicted) = Self::capped_detail_insert(
                                &mut self.artist_top,
                                &mut self.artist_top_order,
                                channel_id.clone(),
                                ids,
                            ) {
                                self.artist_full.remove(&evicted);
                                self.artist_full_count.remove(&evicted);
                            }
                            match list.total {
                                Some(n) => self.artist_full_count.insert(channel_id.clone(), n),
                                None => self.artist_full_count.remove(&channel_id),
                            };
                            self.artist_full.insert(channel_id);
                        }
                    }
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "live-detail",
                            format_args!("artist full failed: {channel_id} ({e})"),
                        );
                        if watching && self.route_shows_browse(&channel_id, true) {
                            self.status = self.failure_line(self.language.fail_live_top(), &e);
                        }
                    }
                }
            }
            Message::AlbumLiveLoaded { album_id, result } => {
                let key = album_id.clone();
                let mut tasks: Vec<iced::Task<Message>> = Vec::new();
                let watching = self.album_loading.as_deref() == Some(album_id.as_str());
                if watching {
                    self.album_loading = None;
                }
                match result {
                    Ok(tracks) => {
                        yutu_core::app_log::info(
                            "live-detail",
                            format_args!(
                                "album tracklist arrived: {album_id} ({} songs)",
                                tracks.len()
                            ),
                        );
                        self.adopt_album_art(&tracks);
                        let ids = self.merge_live_tracks(tracks);
                        if !ids.is_empty() {
                            let showing = self.route_shows_browse(&album_id, false);
                            let _ = Self::capped_detail_insert(
                                &mut self.album_live,
                                &mut self.album_live_order,
                                album_id,
                                ids,
                            );
                            // The tracklist can change the header pick
                            // (song art over a library video): warm it.
                            if showing {
                                if let Route::Album(rid) = self.route.clone() {
                                    if let Some(url) = self.album_header_cover(&rid) {
                                        tasks.extend(self.artwork_tasks_for_urls(&[url]));
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "live-detail",
                            format_args!("album tracklist failed: {album_id} ({e})"),
                        );
                        if watching && self.route_shows_browse(&album_id, false) {
                            self.status = self.failure_line(self.language.fail_live_album(), &e);
                        }
                    }
                }
                // A home album action waiting on this list runs now
                // (the cached songs stand in when the fetch failed).
                tasks.extend(self.settle_pending_album(&key));
                tasks.extend(self.settle_pending_album_menu(&key));
                if !tasks.is_empty() {
                    return iced::Task::batch(tasks);
                }
            }
            Message::ArtistChannelResolved {
                route_id,
                name,
                result,
            } => {
                let watching = self.artist_resolving.as_deref() == Some(route_id.as_str());
                if watching {
                    self.artist_resolving = None;
                }
                // Statuses stay on the page that launched them.
                let showing = matches!(&self.route, Route::Artist(rid) if rid == &route_id);
                match result {
                    Ok(channel) => {
                        yutu_core::app_log::info(
                            "live-detail",
                            format_args!("artist resolved: {name} -> {channel}"),
                        );
                        Self::alias_insert(&mut self.artist_alias, name, channel.clone());
                        Self::alias_insert(&mut self.artist_alias, route_id, channel.clone());
                        #[allow(unused_mut)]
                        let mut tasks: Vec<iced::Task<Message>> = Vec::new();
                        if !self.artist_top.contains_key(&channel) {
                            self.artist_loading = Some(channel.clone());
                            #[cfg(feature = "innertube")]
                            tasks.push(Self::artist_top_task(channel.clone()));
                        }
                        #[cfg(feature = "innertube")]
                        tasks.extend(self.artist_page_fetch(&channel));
                        #[cfg(feature = "innertube")]
                        tasks.extend(self.artist_full_fetch(&channel));
                        if !tasks.is_empty() {
                            return iced::Task::batch(tasks);
                        }
                    }
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "live-detail",
                            format_args!("artist resolve failed: {name} ({e})"),
                        );
                        if watching && showing {
                            self.status = self.failure_line(self.language.fail_artist_lookup(), &e);
                        }
                    }
                }
            }
            Message::AlbumBrowseResolved {
                route_id,
                title,
                result,
            } => {
                let key = route_id.clone();
                let watching = self.album_resolving.as_deref() == Some(route_id.as_str());
                if watching {
                    self.album_resolving = None;
                }
                let showing = matches!(&self.route, Route::Album(rid) if rid == &route_id);
                match result {
                    Ok(browse) => {
                        yutu_core::app_log::info(
                            "live-detail",
                            format_args!("album resolved: {title} -> {browse}"),
                        );
                        // Bare-title alias only for owner-less routes
                        // (see `open_album`).
                        if self.album_owner(&route_id).is_none() {
                            Self::alias_insert(&mut self.album_alias, title, browse.clone());
                        }
                        self.remember_album_link(&route_id, &browse);
                        Self::alias_insert(&mut self.album_alias, route_id, browse.clone());
                        if !self.album_live.contains_key(&browse) {
                            self.album_loading = Some(browse.clone());
                            // A waiting Copy link runs now (it only
                            // needed the browse id).
                            let copy = self.settle_pending_album_menu(&key);
                            #[cfg(feature = "innertube")]
                            {
                                let mut tasks = vec![Self::album_live_task(browse)];
                                tasks.extend(copy);
                                return iced::Task::batch(tasks);
                            }
                            #[cfg(not(feature = "innertube"))]
                            if let Some(task) = copy {
                                return task;
                            }
                        }
                    }
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "live-detail",
                            format_args!("album resolve failed: {title} ({e})"),
                        );
                        if watching && showing {
                            self.status = self.failure_line(self.language.fail_album_lookup(), &e);
                        }
                    }
                }
                // Failed (or already cached) lists settle a waiting home
                // album action; a launched fetch settles on arrival.
                let mut tasks: Vec<iced::Task<Message>> = Vec::new();
                tasks.extend(self.settle_pending_album(&key));
                tasks.extend(self.settle_pending_album_menu(&key));
                if !tasks.is_empty() {
                    return iced::Task::batch(tasks);
                }
            }
            Message::OpenArtistSongs(route_id) => {
                self.close_menu();
                // Own page (playlist layout), so the artist page keeps
                // its shelves in place below the Popular head.
                let channel = self.artist_channel_id(&route_id);
                self.go(Route::ArtistSongs(route_id));
                self.publish_mpris();
                #[allow(unused_mut)]
                let mut tasks = vec![self.ensure_visible_tasks()];
                #[cfg(not(feature = "innertube"))]
                let _ = channel;
                #[cfg(feature = "innertube")]
                {
                    // The artist page already started the full list;
                    // this covers routes opened directly (`ctl`) and a
                    // retry after a failed fetch. Cached lists show
                    // instantly, otherwise the head paints and the
                    // rest loads behind skeleton rows.
                    if let Some(channel) = channel {
                        tasks.extend(self.artist_full_fetch(&channel));
                    }
                }
                return iced::Task::batch(tasks);
            }
            Message::RelaunchNow => {
                // One-click restart for the pending font pick: the font
                // pref is already stored. Identity + EQ flush first (a
                // manual quit relies on the same savers, so this keeps
                // parity with it); a failed save cancels instead of
                // exiting into a lost session. Deliberately untestable
                // (the success path diverges).
                if !(self.persist_eq() && self.persist_queue()) {
                    self.status = self.language.relaunch_cancelled();
                    yutu_core::app_log::warn(
                        "relaunch",
                        format_args!("session save failed, staying put"),
                    );
                } else {
                    match std::env::current_exe() {
                        Ok(exe) => match std::process::Command::new(&exe).spawn() {
                            Ok(_) => std::process::exit(0),
                            Err(e) => {
                                self.status =
                                    "Relaunch failed: quit and start the app manually.".into();
                                yutu_core::app_log::warn(
                                    "relaunch",
                                    format_args!("spawn {} failed: {e}", exe.display()),
                                );
                            }
                        },
                        Err(e) => {
                            self.status =
                                "Relaunch failed: quit and start the app manually.".into();
                            yutu_core::app_log::warn(
                                "relaunch",
                                format_args!("current_exe failed: {e}"),
                            );
                        }
                    }
                }
            }
            Message::PlaylistFilterChanged(f) => {
                self.playlist_filter = f;
                self.pl_search_focused = true;
                // Rows keep their full-list index, but the one under
                // the cursor may have vanished: drop the stale hover.
                self.pl_hover = None;
            }
            Message::FocusProbe => return Self::focus_probe(),
            Message::FocusSearch => return Self::focus_search_select_all(),
            Message::FocusPageSearch => {
                // Own playlists and History carry the in-page search.
                if matches!(self.route, Route::History | Route::PlaylistDetail(_)) {
                    return iced::widget::operation::focus(PL_SEARCH_INPUT_ID)
                        .chain(iced::widget::operation::select_all(PL_SEARCH_INPUT_ID))
                        .chain(Self::focus_probe());
                }
                return Self::focus_search_select_all();
            }
            Message::SearchFocused(f) => {
                let gained = f && !self.search_focused;
                self.search_focused = f;
                if gained && !self.show_suggest {
                    // Empty box just focused: recent searches.
                    return self.open_search_history();
                }
            }
            Message::PlaylistSearchFocused(f) => {
                self.pl_search_focused = f;
            }
            Message::HistoryFilterChanged(f) => {
                self.history_filter = f;
                // Typing counts as focus (same as the playlist search).
                self.pl_search_focused = true;
                // A new query restarts the render window (and any stale
                // row hover dies with the old indices).
                self.history_limit = HISTORY_PAGE_SIZE;
                self.hovered_history = None;
            }
            Message::HistoryMore => {
                self.history_limit = self.history_limit.saturating_add(HISTORY_PAGE_SIZE);
            }
            #[cfg(feature = "innertube")]
            Message::SignInWithGoogle => {
                if self.cookie_logged_in || self.login_busy || self.import_active {
                    return iced::Task::none();
                }
                if self.sign_in_helper.is_none() {
                    return iced::Task::none();
                }
                // Over a local library, ask what to keep before the
                // window opens (the dialog's pick opens it).
                if let Some(prompt) = self.import_choice_prompt() {
                    self.pending_import_choice = Some(prompt);
                    return iced::Task::none();
                }
                // Nothing local: still drop stale pushes on sign-in.
                return self.open_sign_in_window(ImportChoice::StartFresh);
            }
            #[cfg(feature = "innertube")]
            Message::SignInWindowClosed(outcome) => {
                use yutu_core::sign_in_window::Outcome;
                self.sign_in_open = false;
                // The window closed by itself (signed in or failed):
                // bring the app back so the user sees the result. A
                // cancel was the user's own close, so focus stays theirs.
                let focus = if matches!(outcome, Outcome::Cancelled) {
                    iced::Task::none()
                } else {
                    self.focus_main_window(crate::mini_player::MiniPlatform::detect().hyprland())
                };
                let choice = self.sign_in_choice.take();
                match outcome {
                    Outcome::Signed(header) => {
                        match yutu_core::CookieAuth::from_header_str(&header) {
                            Ok(auth) => {
                                // The library choice lands only now: a
                                // cancelled or failed window clears nothing.
                                if let Some(choice) = choice {
                                    self.reset_library_for_import(choice);
                                }
                                self.session_gen += 1;
                                self.cookie_refresh_busy = false;
                                self.cookie_refresh_at = None;
                                self.import_active = true;
                                self.sync_active = false;
                                self.status = self.language.importing_library();
                                self.publish_mpris();
                                return iced::Task::batch([
                                    focus,
                                    Self::signed_in_import_task(auth, self.library_path.clone()),
                                ]);
                            }
                            Err(e) => {
                                self.login_busy = false;
                                yutu_core::app_log::warn(
                                    "yutu-login",
                                    format!("sign-in window: {e}"),
                                );
                                self.status = self.failure_line(self.language.fail_signin(), &e);
                            }
                        }
                    }
                    Outcome::Cancelled => {
                        self.login_busy = false;
                        self.status.clear();
                    }
                    Outcome::Failed(e) => {
                        self.login_busy = false;
                        yutu_core::app_log::warn("yutu-login", format!("sign-in window: {e}"));
                        self.status = self.failure_line(self.language.fail_signin(), &e);
                    }
                }
                self.publish_mpris();
                return focus;
            }
            #[cfg(feature = "innertube")]
            Message::CookieRefreshed { gen, result } => {
                use yutu_core::cookie_refresh::RefreshError;
                // Signed out or signed in again since: not this session.
                if gen != self.session_gen {
                    return iced::Task::none();
                }
                self.cookie_refresh_busy = false;
                if !self.cookie_logged_in {
                    return iced::Task::none();
                }
                match result {
                    Ok(Some(fresh)) => {
                        yutu_core::app_log::info("yutu-login", "session cookies refreshed");
                        return iced::Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    crate::storage::save_cookie_header(fresh.header_value())
                                })
                                .await
                                .map_err(|e| e.to_string())
                                .and_then(|r| r)
                            },
                            |saved| {
                                if let Err(e) = saved {
                                    yutu_core::app_log::warn(
                                        "yutu-login",
                                        format!("refreshed session not saved: {e}"),
                                    );
                                }
                                Message::NoOp
                            },
                        );
                    }
                    Ok(None) => {}
                    Err(RefreshError::Failed(e)) => {
                        // Offline or a hiccup: the next interval retries.
                        yutu_core::app_log::info("yutu-login", format!("cookie refresh: {e}"));
                    }
                    Err(RefreshError::Revoked) => {
                        // Google ended the session: stop posing as
                        // signed in and say so.
                        yutu_core::app_log::warn("yutu-login", "Google ended the session");
                        let _ = delete_cookie_session_secure();
                        self.session_gen += 1;
                        self.cookie_logged_in = false;
                        self.status = self.language.session_revoked();
                        self.publish_mpris();
                    }
                }
            }
            #[cfg(feature = "innertube")]
            Message::ImportStageReady { kind, result } => match result {
                Ok(staged) => {
                    let stages = self.begin_playlist_stages(kind, staged);
                    // The session is saved now: Home shows the
                    // signed-in feed (see `reload.rs`).
                    if kind.signs_in() && self.cookie_logged_in {
                        return iced::Task::batch([stages, self.home_feed_after_sign_in()]);
                    }
                    return stages;
                }
                Err(e) => {
                    self.login_busy = false;
                    self.import_active = false;
                    self.sync_active = false;
                    // The keep-playlists pick belongs to this run only.
                    self.import_keep_local = false;
                    // A dead saved session must not keep posing as signed
                    // in: drop it so the panel offers sign-in again.
                    // Network trouble proves nothing about the cookies, so
                    // the session stays (a dropped connection once signed
                    // the user out mid-sync).
                    if matches!(kind, ImportKind::Cookie | ImportKind::Sync)
                        && e.contains("saved cookie session")
                        && !yutu_core::connect_error_is_transient(&e)
                    {
                        let _ = delete_cookie_session_secure();
                        self.cookie_logged_in = false;
                        self.session_gen += 1;
                    }
                    self.status = if kind == ImportKind::Sync {
                        yutu_core::app_log::warn("yutu-import", format!("sync: {e}"));
                        self.failure_line(self.language.fail_sync(), &e)
                    } else {
                        yutu_core::app_log::warn("yutu-import", format!("{}: {e}", kind.label()));
                        self.failure_line(self.language.import_failed(kind), &e)
                    };
                }
            },
            #[cfg(feature = "innertube")]
            Message::PlaylistImported {
                kind,
                gen,
                title,
                index,
                total,
                count,
                result,
            } => {
                // Stragglers from an older run (re-import, sign-out):
                // ignore, never merge, never touch the counters.
                if gen != self.import_gen {
                    return iced::Task::none();
                }
                // A newer run re-staged while this list was in flight:
                // same treatment (totals belong to the new run).
                if total != self.import_total {
                    return iced::Task::none();
                }
                let _ = index;
                self.import_done += 1;
                let done = self.import_done;
                // This list leaves the live set: its songs now count via
                // Completed songs already count via `import_songs`;
                // failures drop their share out of the expected total
                // (so the bar can still reach 100%). A Done that
                // beat its ticks here still carries the details count, so
                // the expected total stays exact in every ordering.
                if let Some(live) = self.import_live.remove(&index) {
                    if result.is_err() {
                        if let Some(c) = live.count {
                            self.import_expected = self.import_expected.saturating_sub(c);
                        }
                    }
                } else if let Some(c) = count {
                    self.import_expected += c;
                }
                self.import_finished.insert(index);
                let finish = |s: &mut Self| {
                    s.login_busy = false;
                    s.import_active = false;
                    s.sync_active = false;
                    s.mark_synced();
                    if kind.signs_in() {
                        s.cookie_logged_in = cookie_session_exists();
                    }
                };
                match result {
                    Ok(playlist) => {
                        let n = playlist.tracks.len();
                        let pid = playlist.id.clone();
                        // YouTube Music's count includes private and
                        // removed videos it sends no row for: remember
                        // the gap so the header can explain it.
                        if let Some(server) = count {
                            self.note_playlist_unavailable(&pid, server, n);
                        }
                        self.import_songs += n;
                        let tasks = self.merge_imported(Vec::new(), Vec::new(), vec![playlist]);
                        self.refresh_playlist_added(&pid);
                        if done >= total {
                            finish(self);
                            self.status = self.language.import_done_lists(
                                kind,
                                self.import_songs,
                                self.import_likes,
                                total,
                            );
                        } else {
                            self.status = self
                                .language
                                .playlist_fetch_progress(&title, n, done, total);
                        }
                        self.publish_mpris();
                        return iced::Task::batch(tasks);
                    }
                    Err(e) => {
                        if done >= total {
                            finish(self);
                            // "failures" keeps the release status filter
                            // (`status_text` shows only lines with "fail").
                            self.status = self.language.import_done_lists_errors(
                                kind,
                                self.import_songs,
                                self.import_likes,
                                done,
                                total,
                            );
                        } else {
                            self.status =
                                self.language.playlist_fetch_failed(&title, &e, done, total);
                        }
                        self.publish_mpris();
                    }
                }
            }
            #[cfg(feature = "innertube")]
            Message::PlaylistTick {
                gen,
                index,
                arrived,
                count,
            } => {
                // Quarantine stale or already-finished arrivals; ticks only
                // move banner counters, never merge data (no publish: the
                // status text is untouched, so widgets see no change).
                if gen != self.import_gen || self.import_finished.contains(&index) {
                    return iced::Task::none();
                }
                match self.import_live.get_mut(&index) {
                    Some(live) => {
                        live.arrived = arrived;
                        if live.count.is_none() {
                            live.count = count;
                        }
                    }
                    None => {
                        yutu_core::app_log::info(
                            "yutu-import",
                            format_args!("playlist {index}: {arrived} songs arrived"),
                        );
                        if let Some(c) = count {
                            self.import_expected += c;
                        }
                        self.import_live
                            .insert(index, PlaylistLive { arrived, count });
                    }
                }
            }
            #[cfg(feature = "innertube")]
            Message::CookieSessionImport => {
                if !cookie_session_exists() {
                    self.status = self.language.cookie_session_lost();
                } else {
                    self.login_busy = true;
                    self.import_active = true;
                    self.sync_active = false;
                    self.status = self.language.importing_library();
                    self.publish_mpris();
                    return Self::cookie_session_import_task(self.library_path.clone());
                }
            }
            #[cfg(feature = "innertube")]
            Message::ImportChoice(choice) => {
                if self.pending_import_choice.take().is_none() {
                    return iced::Task::none();
                }
                return self.open_sign_in_window(choice);
            }
            #[cfg(feature = "innertube")]
            Message::CancelImportChoice => {
                self.pending_import_choice = None;
            }
            #[cfg(feature = "innertube")]
            Message::UploadPlaylist(id) => {
                self.close_menu();
                return self.upload_playlist(&id);
            }
            #[cfg(feature = "innertube")]
            Message::StopPlaylistSync(id) => {
                self.close_menu();
                self.stop_playlist_sync(&id);
            }
            #[cfg(feature = "innertube")]
            Message::RequestSignOut => {
                // Restart the entrance only when nothing is open: the
                // ticker is shared, so resetting under a settled dialog
                // would make its card jump down and re-rise.
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.pending_signout = true;
                self.clear_hovers();
                return Self::unfocus_task();
            }
            #[cfg(feature = "innertube")]
            Message::CancelSignOut => {
                self.pending_signout = false;
            }
            #[cfg(feature = "innertube")]
            Message::CookieLogout => {
                self.pending_signout = false;
                // Any refresh in flight belongs to the old session.
                self.session_gen += 1;
                self.cookie_refresh_busy = false;
                self.cookie_refresh_at = None;
                // Orphan in-flight playlist arrivals (generation bump).
                self.import_gen += 1;
                self.import_done = 0;
                self.import_total = 0;
                self.import_active = false;
                self.sync_active = false;
                self.import_expected = 0;
                self.import_shown = 0;
                self.import_live.clear();
                self.import_finished.clear();
                if cookie_session_exists() {
                    match delete_cookie_session_secure() {
                        Ok(()) => {
                            self.cookie_logged_in = false;
                            self.status = self.language.cookie_cleared();
                        }
                        Err(e) => {
                            yutu_core::app_log::warn("yutu-auth", format!("sign-out: {e}"));
                            self.status = self.failure_line(self.language.fail_signout(), &e);
                        }
                    }
                } else {
                    self.cookie_logged_in = false;
                    self.status = self.language.cookie_cleared();
                }
            }
            #[cfg(feature = "innertube")]
            Message::LikeSynced {
                track_id,
                liked,
                result,
            } => match result {
                Ok(()) => self.clear_pending_rate(if liked { "like" } else { "unlike" }, &track_id),
                Err(e) => {
                    let verb = if liked { "like" } else { "unlike" };
                    yutu_core::app_log::warn("yutu-sync", format!("{verb} {track_id}: {e}"));
                    self.status =
                        self.failure_line(self.language.fail_youtube_op(verb, &track_id), &e);
                }
            },
            #[cfg(feature = "innertube")]
            Message::DislikeSynced {
                track_id,
                disliked,
                result,
            } => match result {
                Ok(()) => self
                    .clear_pending_rate(if disliked { "dislike" } else { "undislike" }, &track_id),
                Err(e) => {
                    let verb = if disliked {
                        "don't-recommend"
                    } else {
                        "clear-dislike"
                    };
                    yutu_core::app_log::warn("yutu-sync", format!("{verb} {track_id}: {e}"));
                    self.status =
                        self.failure_line(self.language.fail_youtube_op(verb, &track_id), &e);
                }
            },
            #[cfg(feature = "innertube")]
            Message::ServerPlaylistCreated {
                local_id,
                title,
                seeded,
                result,
            } => match result {
                Ok(server_id) => {
                    self.uploading_playlists.remove(&local_id);
                    let seeded: HashSet<&str> = seeded.iter().map(String::as_str).collect();
                    // The create row clears first (by shell id), then any
                    // add/remove rows recorded mid-flight move shell id to
                    // server id for the flush below.
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ = store.clear_pending("create", Some(&local_id), None);
                        let _ = store.repoint_pending(&local_id, &server_id);
                        let _ = store.relink_unsynced(&local_id, &server_id);
                    }
                    // Migrate the local shell to the real server id, in
                    // memory and in SQLite, so later edits sync. Tracks
                    // added while the create was in flight ride along:
                    // they flush to the server id below.
                    let Some(pos) = self.user_playlists.iter().position(|p| p.id == local_id)
                    else {
                        self.status = self.language.created_on_youtube(&title, &server_id);
                        return iced::Task::none();
                    };
                    let pl = self.user_playlists.remove(pos);
                    self.repoint_download(&local_id, &server_id);
                    if self.route == Route::PlaylistDetail(local_id.clone()) {
                        self.go(Route::PlaylistDetail(server_id.clone()));
                    }
                    // Import race: fold the shell rows into the existing
                    // server list instead of duplicating it.
                    let merged = match self.user_playlists.iter().find(|p| p.id == server_id) {
                        Some(existing) => {
                            let mut m = existing.clone();
                            for t in &pl.tracks {
                                if !m.tracks.iter().any(|x| x.id == t.id) {
                                    m.tracks.push(t.clone());
                                }
                            }
                            m
                        }
                        None => Playlist {
                            id: server_id.clone(),
                            title: pl.title.clone(),
                            tracks: pl.tracks,
                        },
                    };
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ =
                            store.sync_server_playlist(&server_id, &merged.title, &merged.tracks);
                        let _ = store.delete_playlist(&local_id);
                    }
                    // Carry the sort pick + insertion times to the server
                    // id (the shell id dies here): existing server picks
                    // win on import races, otherwise the shell pick moves.
                    if let Some(sort) = self.playlist_sorts.remove(&local_id) {
                        if !self.playlist_sorts.contains_key(&server_id) {
                            self.persist_playlist_sort(&server_id, sort);
                        }
                        if let Ok(store) = LibraryStore::open(&self.library_path) {
                            let _ = store.set_pref(&Self::playlist_sort_key(&local_id), "");
                        }
                    }
                    self.playlist_added.remove(&local_id);
                    self.refresh_playlist_added(&server_id);
                    if self.pl_drag_id.as_deref() == Some(local_id.as_str()) {
                        self.cancel_pl_drag();
                    }
                    self.pl_hover = None;
                    self.pl_action_hover = None;
                    match self.user_playlists.iter().position(|p| p.id == server_id) {
                        Some(i) => self.user_playlists[i] = merged.clone(),
                        None => self
                            .user_playlists
                            .insert(pos.min(self.user_playlists.len()), merged.clone()),
                    }
                    self.status = self.language.created_synced(&merged.title);
                    self.publish_mpris();
                    // Flush any in-flight rows to the server id (failures
                    // report per track, the local rows are kept). Songs
                    // the create already copied (link imports) stay put.
                    return iced::Task::batch(
                        merged
                            .tracks
                            .iter()
                            .filter(|t| !seeded.contains(t.id.as_str()))
                            .map(|t| Self::playlist_add_sync_task(server_id.clone(), t.id.clone()))
                            .collect::<Vec<_>>(),
                    );
                }
                Err(e) => {
                    self.uploading_playlists.remove(&local_id);
                    yutu_core::app_log::warn("yutu-sync", format!("create {title}: {e}"));
                    self.status = self.failure_line(self.language.fail_created_local(&title), &e);
                }
            },
            #[cfg(feature = "innertube")]
            Message::ServerPlaylistSynced { detail, op, result } => match result {
                Ok(()) => match &op {
                    PlaylistSyncOp::Add {
                        playlist_id,
                        track_id,
                    } => {
                        if let Ok(store) = LibraryStore::open(&self.library_path) {
                            let _ = store.clear_pending(
                                "add",
                                Some(playlist_id.as_str()),
                                Some(track_id.as_str()),
                            );
                        }
                    }
                    PlaylistSyncOp::Remove {
                        playlist_id,
                        track_id,
                        copy,
                    } => {
                        if let Ok(store) = LibraryStore::open(&self.library_path) {
                            let _ = match copy {
                                // Only this exact one-copy push: a newer
                                // one for the same song stays queued.
                                Some(copy) => store.clear_pending_exact(
                                    "remove",
                                    Some(playlist_id.as_str()),
                                    Some(track_id.as_str()),
                                    Some(copy.as_str()),
                                ),
                                None => store.clear_pending(
                                    "remove",
                                    Some(playlist_id.as_str()),
                                    Some(track_id.as_str()),
                                ),
                            };
                        }
                    }
                    PlaylistSyncOp::Delete { playlist_id } => {
                        if let Ok(store) = LibraryStore::open(&self.library_path) {
                            let _ = store.clear_pending("delete", Some(playlist_id.as_str()), None);
                        }
                    }
                    PlaylistSyncOp::Rename { playlist_id, title } => {
                        if let Ok(store) = LibraryStore::open(&self.library_path) {
                            let _ = store.clear_pending_rename(playlist_id, title);
                        }
                    }
                    PlaylistSyncOp::Order { playlist_id, order } => {
                        // Only the row of this exact order: a newer
                        // reorder recorded meanwhile stays queued.
                        if let Ok(store) = LibraryStore::open(&self.library_path) {
                            let _ =
                                store.clear_pending_titled("order", playlist_id, &order.join("\n"));
                        }
                    }
                },
                Err(e) => {
                    yutu_core::app_log::warn("yutu-sync", format!("{detail}: {e}"));
                    self.status = self.failure_line(self.language.fail_kept_locally(&detail), &e);
                }
            },
            #[cfg(feature = "innertube")]
            Message::GoogleLoginStart => {
                self.login_busy = true;
                self.status = self.language.google_device_code();
                self.publish_mpris();
                return Self::google_begin_task();
            }
            #[cfg(feature = "innertube")]
            Message::GoogleLoginBegan { result } => {
                self.login_busy = false;
                match result {
                    Ok(login) => {
                        // Terminal copy: the URL is clickable there; the
                        // Settings panel shows it as text (Iced copy TBA).
                        yutu_core::app_log::info(
                            "yutu-login",
                            format_args!(
                                "open {} and enter {}",
                                login.verification_url, login.user_code
                            ),
                        );
                        self.google_login = Some(login);
                        self.status =
                            "Approve in your browser, then press “I’ve approved: check”.".into();
                    }
                    Err(e) => {
                        yutu_core::app_log::warn("yutu-login", format!("begin: {e}"));
                        self.status = self.failure_line(self.language.fail_signin(), &e);
                    }
                }
            }
            #[cfg(feature = "innertube")]
            Message::GoogleLoginPoll => match self.google_login.clone() {
                None => {
                    self.status = self.language.google_signin_first();
                }
                Some(login) => {
                    self.login_busy = true;
                    self.status = self.language.checking_approval();
                    self.publish_mpris();
                    return Self::google_poll_task(login);
                }
            },
            #[cfg(feature = "innertube")]
            Message::GoogleLoginPolled { result } => {
                self.login_busy = false;
                match result {
                    Ok(Some(persist)) => {
                        match persist.save_to_file(std::path::Path::new(&oauth_path())) {
                            Ok(()) => {
                                self.logged_in = true;
                                self.google_login = None;
                                self.login_busy = true;
                                self.import_active = true;
                                self.sync_active = false;
                                self.status = self.language.signed_in_importing();
                                self.publish_mpris();
                                return Self::library_import_task(self.library_path.clone());
                            }
                            Err(e) => {
                                yutu_core::app_log::warn(
                                    "yutu-login",
                                    format!("save session: {e}"),
                                );
                                self.status = self.failure_line(self.language.fail_signin(), &e);
                            }
                        }
                    }
                    Ok(None) => {
                        self.status =
                            "Still waiting: approve in your browser, then press Check again."
                                .into();
                    }
                    Err(e) => {
                        if e.contains("expired") {
                            self.google_login = None;
                            self.status =
                                "Code expired: press “Sign in with Google” to restart.".into();
                        } else {
                            yutu_core::app_log::warn("yutu-login", format!("poll: {e}"));
                            self.status = self.failure_line(self.language.fail_check(), &e);
                        }
                    }
                }
            }
            #[cfg(feature = "innertube")]
            Message::GoogleLogout => {
                let _ = std::fs::remove_file(oauth_path());
                // Orphan in-flight playlist arrivals (generation bump).
                self.import_gen += 1;
                self.import_done = 0;
                self.import_total = 0;
                self.import_active = false;
                self.sync_active = false;
                self.import_expected = 0;
                self.import_shown = 0;
                self.import_live.clear();
                self.import_finished.clear();
                self.logged_in = false;
                self.google_login = None;
                self.status = self.language.signed_out_token();
            }
            #[cfg(feature = "innertube")]
            Message::LibraryImport => {
                if !self.logged_in {
                    self.status = self.language.google_signin_needed();
                } else {
                    self.login_busy = true;
                    self.import_active = true;
                    self.sync_active = false;
                    self.status = self.language.reading_library();
                    self.publish_mpris();
                    return Self::library_import_task(self.library_path.clone());
                }
            }
            #[cfg(feature = "innertube")]
            Message::SyncNow => {
                // Sync now also re-reads the history (next Tick on the
                // History page).
                self.server_history_tried = None;
                return self.start_sync(false);
            }
            #[cfg(feature = "innertube")]
            Message::ServerHistoryLoaded {
                gen,
                fetched_at,
                result,
            } => {
                self.server_history_busy = false;
                if gen != self.session_gen {
                    return iced::Task::none();
                }
                match result {
                    Ok(entries) => {
                        // An empty page next to a non-empty copy reads as a
                        // layout change, not a wiped history: keep the copy.
                        if entries.is_empty()
                            && self
                                .server_history
                                .as_ref()
                                .is_some_and(|s| s.gen == gen && !s.rows.is_empty())
                        {
                            return iced::Task::none();
                        }
                        let rows: Vec<(yutu_core::ServerPeriod, String)> = entries
                            .iter()
                            .map(|e| (yutu_core::server_period(&e.period), e.track.id.clone()))
                            .collect();
                        self.merge_live_tracks(entries.into_iter().map(|e| e.track).collect());
                        self.server_history = Some(ServerHistorySnap {
                            gen,
                            fetched_at,
                            rows,
                        });
                        self.server_history_failed = None;
                        return self.ensure_visible_tasks();
                    }
                    Err(e) => {
                        // The page keeps its last copy, or stops waiting
                        // and falls back to the local log.
                        self.server_history_failed = Some(gen);
                        yutu_core::app_log::warn("yutu-ui", format!("history fetch failed: {e}"));
                    }
                }
            }
            #[cfg(feature = "innertube")]
            Message::AutoSyncToggled(on) => {
                self.auto_sync = on;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref("auto_sync", if on { "1" } else { "0" });
                }
                self.status = if on {
                    "Auto-sync on (every 15 min while signed in).".into()
                } else {
                    "Auto-sync off.".into()
                };
            }
            Message::Frame(at) => {
                // Debug FPS meter: fold the frame interval into the EMA.
                // The subscription only exists where the readout does
                // (debug builds / `debug-panel`), so release builds
                // never wake up just to count.
                if let Some(last) = self.last_frame {
                    let dt = at.saturating_duration_since(last).as_secs_f32();
                    self.fps = Self::fps_ema(self.fps, dt);
                }
                self.last_frame = Some(at);
                return iced::Task::none();
            }
            Message::Tick(now) => {
                let connection = self.connection_tick(now);
                // Desktop transport commands first (widget / media keys).
                let mut tasks = vec![
                    connection,
                    self.drain_player_commands(),
                    // Keeps a paused music video on the song's frame.
                    self.video_sync(),
                    self.art_blur_task(),
                    self.mini_cover_task(),
                    self.art_accent_task(),
                    self.classic_resize_settle(),
                ];
                // A cast device that dropped hands playback back here
                // before this Tick reads any position from it.
                #[cfg(feature = "cast")]
                tasks.push(self.cast_tick());
                // Playlist page cover: keep asking for the large art (the
                // fetch itself skips cached, in-flight and cooled URLs),
                // so a cover that missed the open warm still lands.
                if let Route::PlaylistDetail(id) = &self.route {
                    for t in self.playlist_mosaic_tracks(&id.clone()) {
                        tasks.extend(self.large_art_task(&t));
                    }
                }
                // First frame after launch: lazily fetch only the Home
                // screenful (cached titles + disk covers already painted).
                // Startup itself does zero network so the window opens fast.
                if !self.lazy_init_done {
                    self.lazy_init_done = true;
                    tasks.push(self.ensure_visible_tasks());
                }
                // History page open while signed in: keep the account's
                // YouTube Music history fresh (paced, one at a time).
                #[cfg(feature = "innertube")]
                tasks.push(self.server_history_tick(now));
                // Header avatar: the account's name and photo, once per
                // session (dropped when signed out).
                #[cfg(feature = "innertube")]
                tasks.push(self.account_tick(now));
                // Downloads: follow edited playlists, start what is due.
                tasks.push(self.downloads_tick(now));
                #[cfg(feature = "innertube")]
                tasks.push(self.library_tick(now));
                // Lengths for rows whose source sent none (search All,
                // artist top songs, some playlists): batched probes,
                // throttled since the scan walks whole lists.
                if !self.connection.offline
                    && self
                        .duration_scan_at
                        .is_none_or(|at| now.duration_since(at).as_secs() >= DURATION_SCAN_SECS)
                {
                    self.duration_scan_at = Some(now);
                    tasks.push(self.duration_tasks());
                }
                // Home/Discovery shelves rank the whole catalog on every
                // view build otherwise; the tick re-ranks the memo only
                // when its inputs changed (or it aged out), so frames and
                // keystrokes stay cheap while data stays fresh.
                if matches!(self.route, Route::Home | Route::Discovery) {
                    self.refresh_home_shelves_if_stale(now);
                }
                // YouTube Music home feed: first sight, aged out, or
                // another session (see `home_feed.rs`).
                if self.route == Route::Home {
                    tasks.push(self.home_feed_tick(now));
                }
                tasks.push(self.explore_tick(now));
                self.settle_reload();
                // Position clock: manual advance while a user seek settles
                // (the backend reports the stale pre-seek position for a
                // tick or two: that stale tick is the lyrics flicker).
                let dt = self
                    .last_tick
                    .map(|last| now.duration_since(last).as_secs_f64())
                    .unwrap_or(0.0)
                    .clamp(0.0, 2.0);
                self.last_tick = Some(now);
                // Session saver: queue changes land within a tick, the
                // playing position refreshes every 30s.
                self.maybe_persist_queue(now);
                // EQ trailing edge: slider nudges deferred by the drag
                // throttle land here (at most one extra `af` push).
                // Bypassed EQ never pushes (the curve waits for the
                // toggle).
                if self.eq_enabled
                    && self.eq_dirty
                    && self.eq_cooldown_until.is_none_or(|until| now >= until)
                {
                    self.eq_dirty = false;
                    self.eq_cooldown_until = Some(now + std::time::Duration::from_millis(600));
                    self.apply_eq_curve();
                }
                // EQ curve saver: gains/bypass persist on change (drags
                // settle within a tick, no write storm).
                if self.eq_saved.as_ref().is_none_or(|(n, g, e, p)| {
                    *n != self.eq_preset
                        || *g != self.eq_gains
                        || *e != self.eq_enabled
                        || *p != self.eq_preamp
                }) {
                    self.persist_eq();
                }
                self.persist_karaoke();
                self.karaoke_poll();
                if self.seek_drag.is_some() {
                    // Drag preview holds the display: no backend reads
                    // (paused) and no clock math until release commits.
                    // Orphaned drags (canvas flag lost, e.g. a layout
                    // switch mid-gesture) expire after 10s motionless:
                    // cancel, resuming a drag-pause, instead of gating
                    // the advance forever.
                    if let Some(at) = self.seek_drag_at {
                        if now.duration_since(at).as_secs() >= 10 {
                            self.seek_drag = None;
                            self.seek_drag_at = None;
                            if self.seek_paused {
                                self.seek_paused = false;
                                if let Some(audio) = &self.audio {
                                    audio.resume();
                                }
                                self.paused = false;
                                self.paused_seek = false;
                            }
                        }
                    }
                } else if self.loading_track.is_some() {
                    // A new load stopped the backend (0.0) while the
                    // URL/bytes resolve: keep the manual position (0.0
                    // or a queued seek) instead of syncing the stopped
                    // clock, or the bar snaps back until audio lands.
                } else if self.pending_seek.is_some() {
                    // A seek the backend could not take yet (fresh
                    // stream still demuxing): retry until it lands and
                    // keep showing the target meanwhile, or the bar
                    // snaps back to the stale clock.
                    self.flush_pending_seek();
                } else if self.seek_hold_until.is_some_and(|until| now < until) {
                    if !self.paused {
                        self.position_secs = (self.position_secs + dt).max(0.0);
                    }
                    // Paused: freeze the user-set position either way.
                } else if self.paused && self.paused_seek {
                    // Seek landed while paused and the backend never caught
                    // up: keep the manual position until resume.
                } else {
                    self.seek_hold_until = None;
                    self.paused_seek = false;
                    self.position_secs = self.audio_position();
                }
                let duration = self.audio_duration();
                // Raw backend clock (no metadata fallback): mpv reports
                // 0/0 when idle, which is exactly the EOF signature.
                let raw_pos = self
                    .audio
                    .as_ref()
                    .map(|a| a.position_secs())
                    .unwrap_or(0.0)
                    .max(0.0);
                let raw_dur = self
                    .audio
                    .as_ref()
                    .map(|a| a.duration_secs(0.0))
                    .unwrap_or(0.0)
                    .max(0.0);
                // Audible playback seen for this load: any nonzero raw
                // position means the demuxer produced timestamps (past
                // the silent load gap), so the net below cannot mistake
                // a slow start (or an instant failure, which never
                // leaves 0.0) for a finished song.
                if raw_pos > 0.0 {
                    self.heard_audio = true;
                    self.stream_opened_at = None;
                }
                // YouTube Music play report (once per load, after real
                // listening; see `play_report.rs`).
                tasks.push(self.play_report_tick(dt));
                // Scrobbling: now playing once heard, the scrobble after
                // real listening (see `scrobbling.rs`).
                tasks.push(self.scrobble_tick(dt));
                // Length learning: a playing track whose metadata had no
                // duration takes the backend's (only once audio is heard
                // for this load, so a stale previous file never counts).
                if self.heard_audio && self.loading_track.is_none() && raw_dur > 1.0 {
                    if let Some(t) = self.queue.current().cloned() {
                        self.learn_duration(&t, raw_dur);
                    }
                }
                // Stream that never opened (edge refused the URL): mpv
                // went idle with nothing heard. Drop the dead URL and
                // take the normal retry/skip path (fresh resolve).
                if self.stream_open_failed(now) {
                    if let Some((_, id)) = self.stream_opened_at.take() {
                        // The URL may have come from a direct resolver:
                        // rest both so the retry asks yt-dlp instead (a
                        // bad preloaded file says nothing about them).
                        #[cfg_attr(not(feature = "innertube"), allow(unused_variables))]
                        let preload_failed = self.preload.forget(&id);
                        #[cfg(feature = "innertube")]
                        if !preload_failed {
                            yutu_core::direct_player::back_off("mpv never opened a stream");
                            yutu_core::premium_player::back_off("mpv never opened a stream");
                        }
                        self.url_cache.remove(&id);
                        if self.prefetched.as_ref().is_some_and(|(p, _)| p == &id) {
                            self.prefetched = None;
                        }
                        tasks.push(self.retry_or_skip_failed(
                            id,
                            "the stream never started (server refused the URL)".into(),
                        ));
                    }
                }
                // Prefetch the next song early in the current one, so
                // skips and the advance land on a warm URL. One attempt
                // per track: failures stay silent until the advance,
                // which retries with its own budget.
                if let Some(id) = self.prefetch_due(self.position_secs) {
                    if self.prefetch_attempted.as_deref() != Some(id.as_str()) {
                        self.prefetch_attempted = Some(id.clone());
                        tasks.push(Self::prefetch_task(id));
                    }
                }
                tasks.push(self.preload_tick());
                // Auto-advance once per track end. The threshold sits 1s
                // before the reported duration: mpv's time-pos can hold just
                // short of it, and the rodio wall-clock can overshoot, so
                // both cross (duration - 1) exactly once per song. Held
                // drags never advance (the preview is not a position);
                // neither does an unapplied queued seek (aspirational,
                // not real: applying it near the end must not skip).
                if !self.paused
                    && !self.end_advanced
                    && self.seek_drag.is_none()
                    && self.pending_seek.is_none()
                    && duration > 2.0
                    && self.position_secs >= duration - 1.0
                    && self.advance_queue()
                {
                    yutu_core::app_log::info("yutu-play", "track reached its end: advancing");
                    self.end_advanced = true;
                    self.publish_mpris();
                    tasks.push(self.play_current_task());
                }
                // EOF safety net: at end-of-file the backend goes idle
                // (mpv time-pos errors to 0.0) while the metadata
                // duration survives, so the threshold above can never
                // fire when the last live read sat below it (frozen
                // tail, short reads). A backend gone silent after
                // audible playback is a finished track: advance the
                // same way (a mid-play stream death skips rather than
                // wedging the queue; the give-up path still logs). Held
                // drags pin it too (release re-arms from the new spot),
                // as does an unapplied queued seek.
                if self.seek_drag.is_none()
                    && self.pending_seek.is_none()
                    && self.eof_idle(raw_pos, raw_dur)
                    && self.advance_queue()
                {
                    yutu_core::app_log::info(
                        "yutu-play",
                        "backend went idle after audible playback: advancing",
                    );
                    self.end_advanced = true;
                    self.publish_mpris();
                    tasks.push(self.play_current_task());
                }
                // Import banner smoothing toward the true arrived count.
                #[cfg(feature = "innertube")]
                {
                    self.ease_import_shown();
                }
                // Drawer lyrics follow: centers the verse on change.
                tasks.push(self.lyric_follow_task());
                // Scheduled sync: web changes arrive on their own while
                // signed in (plus Sync now in Settings). Idle only: never
                // while a pull is already in flight.
                #[cfg(feature = "innertube")]
                if !self.connection.offline {
                    if sync_due(self.auto_sync, self.last_sync, self.started_at, now)
                        && Self::has_session()
                    {
                        tasks.push(self.start_sync(true));
                    }
                    // Keep the cookie session fresh, like an open
                    // YouTube tab does.
                    if self.cookie_refresh_due(now) {
                        tasks.push(self.start_cookie_refresh(now));
                    }
                }
                self.publish_mpris();
                return iced::Task::batch(tasks);
            }
            Message::SeekTo(pos) => {
                self.seek_or_preview(pos as f64);
                // Retarget like a verse tap (the ticker glides there).
                self.lyrics_follow_at = None;
            }
            Message::SeekPreview(pos) => self.preview_seek(pos),
            Message::SeekRelease => self.release_seek(),
            Message::SeekToMs(ms) => {
                self.seek_or_preview(ms as f64 / 1000.0);
                // Force the snap even inside the live verse (equality
                // would otherwise suppress it while off-verse).
                self.lyrics_follow_at = None;
                self.publish_mpris();
                return self.lyric_follow_task();
            }
            Message::UrlResolved { track_id, result } => {
                // Only the in-flight track may report; anything else is stale.
                if self.loading_track.as_deref() != Some(track_id.as_str()) {
                    return iced::Task::none();
                }
                self.loading_track = None;
                match result {
                    Err(e) => {
                        return self.retry_or_skip_failed(track_id, e);
                    }
                    Ok(url) => {
                        self.cache_stream_url(&track_id, &url);
                        if let Some(t) = self.queue.current().cloned() {
                            if t.id == track_id && !self.try_play_url(&url, &t) {
                                // Stream play failed: fall back to bytes.
                                self.loading_track = Some(t.id.clone());
                                self.publish_mpris();
                                return Self::resolve_task(t.id);
                            }
                        }
                    }
                }
            }
            Message::UrlPrefetched { track_id, result } => {
                if let Ok(url) = result {
                    // Cached either way: a queue edit can bring it back.
                    self.cache_stream_url(&track_id, &url);
                    // The slot only holds the upcoming track.
                    if self.peek_next_id().as_deref() == Some(track_id.as_str()) {
                        self.karaoke_prepare_next(&track_id, &url);
                        self.prefetched = Some((track_id, url));
                    }
                }
            }
            Message::AudioPreloaded { track_id, result } => {
                self.audio_preloaded(track_id, result);
            }
            Message::StreamResolved { video_id, result } => {
                // Stale errors (user moved on mid-fetch) must not retry
                // or skip the new song: only the loader may report.
                if result.is_err() && self.loading_track.as_deref() != Some(video_id.as_str()) {
                    return iced::Task::none();
                }
                match result {
                    Err(e) => {
                        return self.retry_or_skip_failed(video_id, e);
                    }
                    Ok(bytes) => {
                        // Stale arrival (user moved on): drop without
                        // touching the new load's flag, or its resolve
                        // would be orphaned and the song never starts.
                        if self.loading_track.as_deref() != Some(video_id.as_str()) {
                            return iced::Task::none();
                        }
                        self.loading_track = None;
                        // Jumped away mid-fetch: drop, keep playing.
                        let current_id = self
                            .queue
                            .current()
                            .map(|t| t.id.clone())
                            .unwrap_or_default();
                        if video_id != current_id {
                            return iced::Task::none();
                        }
                        // Checked just above: the loader is the current song.
                        let Some(track) = self.queue.current().cloned() else {
                            return iced::Task::none();
                        };
                        let format =
                            yutu_core::AudioFormat::from_bytes(&bytes, track.duration_secs);
                        if let (Some(format), Some(_)) = (format, &self.audio) {
                            self.info.put_stream_format(&video_id, format);
                        }
                        match &self.audio {
                            None => {
                                self.pending_resume = None;
                                self.pending_seek = None;
                                self.status = self.language.stream_fetched_no_device(&video_id);
                            }
                            Some(audio) => match audio.play_track_bytes(bytes, &track) {
                                Ok(()) => {
                                    // Paused mid-load: honor it on landing
                                    // (same as the autoload buffer below).
                                    let paused_mid_load = self.paused;
                                    self.paused = false;
                                    self.end_advanced = false;
                                    self.position_secs = 0.0;
                                    if let Some(t) = self.queue.current() {
                                        self.status =
                                            self.language.playing_line(&t.title, &t.artist);
                                    }
                                    self.consume_deferred_seeks();
                                    // A startup autoload buffers paused.
                                    if self.autoload || paused_mid_load {
                                        self.autoload = false;
                                        if let Some(audio) = &self.audio {
                                            audio.pause();
                                        }
                                        self.paused = true;
                                        if let Some(t) = self.queue.current() {
                                            self.status =
                                                self.language.paused_line(&t.title, &t.artist);
                                        }
                                    }
                                }
                                Err(e) => {
                                    // Fresh bytes that will not play: treat
                                    // like a failed fetch (retry, then skip).
                                    return self.retry_or_skip_failed(video_id, e.to_string());
                                }
                            },
                        }
                    }
                }
            }
            Message::DurationsFetched { requested, found } => {
                self.apply_durations(requested, found);
                return iced::Task::none();
            }
            Message::TracksHydrated { requested, tracks } => {
                // Probes landed (or failed): clear the in-flight marks so a
                // later navigation can retry what is still visible.
                for id in &requested {
                    self.hydrating.remove(id);
                }
                if tracks.is_empty() {
                    // Offline or removed videos: cool down so chained
                    // visible scans do not re-probe in a loop. Explicit
                    // navigation retries after the cooldown expires.
                    for id in requested {
                        Self::note_failed(&mut self.hydrate_cooldown, id);
                    }
                    return iced::Task::none();
                }
                let registered = self.register_tracks(tracks);
                let tasks = self.artwork_tasks(&registered);
                // Still-missing ids are unresolvable right now: cool them
                // down instead of letting art arrivals re-probe at once.
                let still_missing: Vec<String> = requested
                    .into_iter()
                    .filter(|id| !self.catalog.contains_key(id))
                    .collect();
                if !still_missing.is_empty() {
                    yutu_core::app_log::warn(
                        "yutu-hydrate",
                        format_args!("{} still missing after batch", still_missing.len()),
                    );
                    for id in still_missing {
                        Self::note_failed(&mut self.hydrate_cooldown, id);
                    }
                }
                let n = registered.len();
                yutu_core::app_log::info("yutu-hydrate", format_args!("restored {n} track(s)"));
                // Nudge the status only when Favorites was empty before:
                // otherwise this is a silent background heal.
                if self.favorite_tracks().len() <= n {
                    self.status = self.language.restored_songs(n);
                }
                self.publish_mpris();
                return iced::Task::batch(tasks);
            }
        }
        self.publish_mpris();
        iced::Task::none()
    }

    /// Resolve + fetch (memory-only) task for a video ID. Runs on iced's tokio executor.
    pub(crate) fn resolve_task(video_id: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = match tokio::time::timeout(
                    std::time::Duration::from_secs(RESOLVE_BYTES_TIMEOUT_SECS),
                    resolve_and_fetch(&video_id),
                )
                .await
                {
                    Ok(r) => r,
                    Err(_) => Err(format!(
                        "fetch timed out after {RESOLVE_BYTES_TIMEOUT_SECS}s"
                    )),
                };
                (video_id, result)
            },
            |(video_id, result)| Message::StreamResolved { video_id, result },
        )
    }
}
