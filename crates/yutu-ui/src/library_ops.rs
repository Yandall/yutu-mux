//! yutu-ui library_ops: discovery, playlists, likes and artist/album pages (split from lib.rs, no behavior change).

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
    /// Create a local playlist shell seeded with `tracks` (deduped by
    /// id), persist it, and mirror it on YouTube Music when signed in
    /// (the create sends the songs too; the sync migrates the shell to
    /// the server id). Returns the new local id, `None` when the title
    /// is empty.
    pub(crate) fn create_playlist(
        &mut self,
        spec: NewPlaylistSpec,
        tracks: Vec<Track>,
    ) -> (Option<String>, iced::Task<Message>) {
        let title = spec.title.trim().to_string();
        if title.is_empty() {
            self.status = self.language.playlist_name_empty();
            self.publish_mpris();
            return (None, iced::Task::none());
        }
        let mut seen = HashSet::new();
        let tracks: Vec<Track> = tracks
            .into_iter()
            .filter(|t| seen.insert(t.id.clone()))
            .collect();
        let spec = NewPlaylistSpec {
            title: title.clone(),
            video_ids: tracks.iter().map(|t| t.id.clone()).collect(),
            ..spec
        };
        let tracks = self.register_tracks(tracks);
        self.playlist_seq += 1;
        let id = format!("u{}", self.playlist_seq);
        self.user_playlists.push(Playlist {
            id: id.clone(),
            title: title.clone(),
            tracks: tracks.clone(),
        });
        if tracks.is_empty() {
            self.persist_playlist_created(&id, &title);
        } else if let Ok(store) = LibraryStore::open(&self.library_path) {
            // One transaction for the whole list (imports run to
            // hundreds of songs).
            let _ = store.sync_server_playlist(&id, &title, &tracks);
            self.refresh_playlist_added(&id);
        }
        // The create row carries the title only: a replay after a failed
        // push creates a plain list and flushes every song as an add.
        self.record_pending("create", Some(&id), None, Some(&title));
        self.status = self.language.playlist_created(&title, &id);
        self.publish_mpris();
        let task = Self::playlist_create_sync_task(id.clone(), spec);
        (Some(id), task)
    }

    /// Whether the queue can be saved as a playlist: something is
    /// queued and it is not a playlist played as-is (saving one would
    /// only copy it).
    pub(crate) fn queue_saveable(&self) -> bool {
        !self.playing_from_playlist && !(self.queue.is_empty() && self.autoplay.is_empty())
    }

    /// Why a queue save was refused (status line).
    pub(crate) fn save_queue_refusal(&self) -> String {
        if self.playing_from_playlist {
            self.language.save_queue_is_playlist()
        } else {
            self.language.save_queue_empty()
        }
    }

    /// New-playlist dialog CTA. Create mode makes the list right away;
    /// Import mode validates the link and starts the source fetch (the
    /// dialog stays open, busy, until [`Self::finish_playlist_import`]).
    pub(crate) fn submit_new_playlist(&mut self) -> iced::Task<Message> {
        let Some(form) = self.new_playlist.clone() else {
            return iced::Task::none();
        };
        if form.busy {
            return iced::Task::none();
        }
        match form.mode {
            NewPlaylistMode::Create => {
                if form.title.trim().is_empty() {
                    if let Some(f) = self.new_playlist.as_mut() {
                        f.error = Some(self.language.playlist_name_empty());
                    }
                    return iced::Task::none();
                }
                self.new_playlist = None;
                let seed = form.seed_tracks();
                let spec = NewPlaylistSpec {
                    title: form.title,
                    description: Some(form.description),
                    privacy: form.privacy,
                    video_ids: Vec::new(),
                };
                let (id, sync) = self.create_playlist(spec, seed);
                let open = id
                    .map(|id| self.update_sync(Message::OpenPlaylist(id)))
                    .unwrap_or_else(iced::Task::none);
                iced::Task::batch([sync, open])
            }
            NewPlaylistMode::Import => {
                let Some(source) = yutu_core::playlist_sources::detect_source(&form.link) else {
                    if let Some(f) = self.new_playlist.as_mut() {
                        f.error = Some(self.language.new_playlist_bad_link());
                    }
                    return iced::Task::none();
                };
                #[cfg(feature = "innertube")]
                {
                    self.new_playlist_gen += 1;
                    if let Some(f) = self.new_playlist.as_mut() {
                        f.busy = true;
                        f.progress = None;
                        f.error = None;
                    }
                    Self::link_import_task(self.new_playlist_gen, source)
                }
                #[cfg(not(feature = "innertube"))]
                {
                    let _ = source;
                    if let Some(f) = self.new_playlist.as_mut() {
                        f.error = Some(self.language.needs_innertube_playlists());
                    }
                    iced::Task::none()
                }
            }
        }
    }

    /// Linked playlist arrived: create the copy (form title, else the
    /// source's) and open it, or report the failure inside the dialog.
    /// Songs not found or a capped source keep the dialog open on a
    /// summary (release builds show no info status lines, so the dialog
    /// is where the user learns it). Arrivals for a closed or
    /// resubmitted dialog are dropped.
    pub(crate) fn finish_playlist_import(
        &mut self,
        generation: u64,
        platform: String,
        result: Result<LinkImport, String>,
    ) -> iced::Task<Message> {
        if generation != self.new_playlist_gen {
            return iced::Task::none();
        }
        let Some(form) = self.new_playlist.clone().filter(|f| f.busy) else {
            return iced::Task::none();
        };
        let fail = |s: &mut Self, msg: String| {
            if let Some(f) = s.new_playlist.as_mut() {
                f.busy = false;
                f.progress = None;
                f.error = Some(msg);
            }
            iced::Task::none()
        };
        let fetched = match result {
            Ok(fetched) => fetched,
            Err(e) => {
                yutu_core::app_log::warn("yutu-import", format!("{platform} import: {e}"));
                let msg = self.language.new_playlist_import_failed_from(&platform);
                return fail(self, msg);
            }
        };
        if fetched.tracks.is_empty() {
            let msg = if fetched.missing.is_empty() {
                self.language.new_playlist_import_empty()
            } else {
                self.language.new_playlist_none_found()
            };
            return fail(self, msg);
        }
        if !fetched.missing.is_empty() {
            yutu_core::app_log::info(
                "yutu-import",
                format!(
                    "{platform} import: {} not found: {}",
                    fetched.missing.len(),
                    fetched.missing.join(" | ")
                ),
            );
        }
        let title = [form.title.trim(), fetched.title.trim()]
            .into_iter()
            .find(|t| !t.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.language.new_playlist_imported_title());
        let spec = NewPlaylistSpec {
            title,
            description: Some(form.description),
            privacy: form.privacy,
            video_ids: Vec::new(),
        };
        let found = fetched.tracks.len();
        let (id, sync) = self.create_playlist(spec, fetched.tracks);
        let created = id
            .as_deref()
            .and_then(|id| self.user_playlists.iter().find(|p| p.id == id))
            .map(|p| (p.title.clone(), p.tracks.len()));
        if let Some((title, n)) = &created {
            self.status = self.language.playlist_imported(title, *n, fetched.swapped);
        }
        match created {
            Some((title, imported)) => {
                // Repeats: dropped in the source, plus rows that found the
                // same YouTube Music song (the playlist keeps one copy).
                let repeats = fetched.repeats + found.saturating_sub(imported);
                let total = fetched
                    .source_rows
                    .max(imported + repeats + fetched.missing.len());
                let notes = imported < total || fetched.limit.is_some();
                if notes {
                    if let Some(f) = self.new_playlist.as_mut() {
                        f.busy = false;
                        f.progress = None;
                        f.summary = Some(ImportSummary {
                            title,
                            total,
                            imported,
                            repeats,
                            missing: fetched.missing,
                            limit: fetched.limit,
                        });
                    }
                } else {
                    self.new_playlist = None;
                }
            }
            None => self.new_playlist = None,
        }
        let open = id
            .map(|id| self.update_sync(Message::OpenPlaylist(id)))
            .unwrap_or_else(iced::Task::none);
        iced::Task::batch([sync, open])
    }

    /// Weekly Mix from persisted history + in-memory likes + real catalog.
    /// Disliked ("don't recommend") tracks never appear.
    pub fn weekly_mix_tracks(&self) -> Vec<Track> {
        weekly_mix(
            &self.discovery_history(),
            &self.liked,
            self.catalog.values(),
            10,
            now_unix(),
        )
        .into_iter()
        .filter(|t| !self.disliked.contains(&t.id) && !self.hides_track(t))
        .collect()
    }

    /// Forgotten Favorites from in-memory likes + persisted history + catalog.
    /// Disliked ("don't recommend") tracks never appear.
    pub fn forgotten_tracks(&self) -> Vec<Track> {
        forgotten_favorites(
            &self.liked,
            &self.discovery_history(),
            self.catalog.values(),
            now_unix(),
        )
        .into_iter()
        .filter(|t| !self.disliked.contains(&t.id) && !self.hides_track(t))
        .collect()
    }

    /// Virtual Favorites id (never persisted, never a `uN` user id).
    pub(crate) const FAVORITES_ID: &'static str = "__favorites";

    /// Every playlist (built-in Favorites first, then user playlists),
    /// borrowed: per-frame views only need ids, titles, counts and the
    /// first row, so they never clone any playlist's tracks.
    pub(crate) fn playlist_heads(&self) -> Vec<PlaylistHead<'_>> {
        let mut liked = self
            .liked_order
            .iter()
            .filter_map(|id| self.catalog.get(id.as_str()));
        let first = liked.next();
        let mut out = vec![PlaylistHead {
            id: Self::FAVORITES_ID,
            title: "Favorites",
            len: usize::from(first.is_some()) + liked.count(),
            first,
            tracks: &[],
        }];
        if self.downloaded_listed() {
            let saved = self.downloads.saved_ids();
            out.push(PlaylistHead {
                id: Self::DOWNLOADED_ID,
                title: Self::DOWNLOADED_TITLE,
                len: saved.len(),
                first: saved.iter().find_map(|id| self.catalog.get(id)),
                tracks: &[],
            });
        }
        out.extend(self.user_playlists.iter().map(|p| PlaylistHead {
            id: p.id.as_str(),
            title: p.title.as_str(),
            len: p.tracks.len(),
            first: p.tracks.first(),
            tracks: &p.tracks,
        }));
        out
    }

    /// Liked tracks in add order via catalog (unresolved skipped).
    pub(crate) fn favorite_tracks(&self) -> Vec<Track> {
        self.liked_order
            .iter()
            .filter_map(|id| self.find_track(id))
            .collect()
    }

    /// Like helper: membership plus add-order append.
    pub(crate) fn like_id(&mut self, id: &str) {
        if self.liked.insert(id.to_string()) {
            self.liked_order.push(id.to_string());
        }
    }

    /// Unlike helper: membership plus order removal.
    pub(crate) fn unlike_id(&mut self, id: &str) {
        self.liked.remove(id);
        self.liked_order.retain(|x| x != id);
    }

    /// Dislike helper: membership plus add-order append.
    pub(crate) fn dislike_id(&mut self, id: &str) {
        if self.disliked.insert(id.to_string()) {
            self.disliked_order.push(id.to_string());
        }
    }

    /// Undislike helper: membership plus order removal.
    pub(crate) fn undislike_id(&mut self, id: &str) {
        self.disliked.remove(id);
        self.disliked_order.retain(|x| x != id);
    }

    pub(crate) fn find_playlist(&self, id: &str) -> Option<Playlist> {
        // Favorites skips the clone plus sort of the whole library.
        if id == Self::FAVORITES_ID {
            return Some(Playlist {
                id: Self::FAVORITES_ID.into(),
                title: "Favorites".into(),
                tracks: self.favorite_tracks(),
            });
        }
        if id == Self::DOWNLOADED_ID {
            return Some(self.downloaded_playlist());
        }
        // Clone only the match (the playlist page asks every frame).
        self.user_playlists.iter().find(|p| p.id == id).cloned()
    }

    /// Sort key for the pref store.
    pub(crate) fn playlist_sort_key(playlist_id: &str) -> String {
        format!("playlist_sort_{playlist_id}")
    }

    /// Current sort for an own playlist (cached, lazy-loaded from prefs,
    /// default Manual so existing installs keep stored order).
    pub(crate) fn playlist_sort(&mut self, playlist_id: &str) -> PlaylistSort {
        if let Some(s) = self.playlist_sorts.get(playlist_id) {
            return *s;
        }
        let sort = LibraryStore::open(&self.library_path)
            .ok()
            .and_then(|store| store.get_pref(&Self::playlist_sort_key(playlist_id)).ok())
            .flatten()
            .map(|raw| PlaylistSort::parse(&raw))
            .unwrap_or_else(|| self.default_sort(playlist_id));
        let sort = self.sort_for(playlist_id, sort);
        self.playlist_sorts.insert(playlist_id.to_string(), sort);
        sort
    }

    /// Cached sort for immutable views (default Manual when not loaded
    /// yet; `OpenPlaylist` preloads, so first frames already agree).
    pub(crate) fn playlist_sort_cached(&self, playlist_id: &str) -> PlaylistSort {
        let sort = self
            .playlist_sorts
            .get(playlist_id)
            .copied()
            .unwrap_or_else(|| self.default_sort(playlist_id));
        self.sort_for(playlist_id, sort)
    }

    /// Sort before any pick: Manual (stored order) for playlists, Oldest
    /// first (like order, what it always showed) for Favorites.
    pub(crate) fn default_sort(&self, playlist_id: &str) -> PlaylistSort {
        if playlist_id == Self::FAVORITES_ID {
            PlaylistSort::OldestFirst
        } else if playlist_id == Self::DOWNLOADED_ID {
            PlaylistSort::NewestFirst
        } else {
            PlaylistSort::Manual
        }
    }

    /// A sort pick valid for `playlist_id`: Favorites maps picks it does
    /// not offer (Manual, Liked first) to its default, Oldest first.
    pub(crate) fn sort_for(&self, playlist_id: &str, sort: PlaylistSort) -> PlaylistSort {
        if playlist_id == Self::FAVORITES_ID {
            sort.for_favorites()
        } else if playlist_id == Self::DOWNLOADED_ID && !PlaylistSort::DOWNLOADED.contains(&sort) {
            PlaylistSort::NewestFirst
        } else {
            sort
        }
    }

    /// Persist a sort pick (cache plus pref write-through).
    pub(crate) fn persist_playlist_sort(&mut self, playlist_id: &str, sort: PlaylistSort) {
        self.playlist_sorts.insert(playlist_id.to_string(), sort);
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(&Self::playlist_sort_key(playlist_id), sort.stored());
        }
    }

    /// Insertion time of every row of `tracks` (a playlist's rows in
    /// stored order), aligned with it: a song listed twice gives its
    /// n-th row the n-th stored time, so each copy sorts by its own add
    /// date. 0 when unknown: unknown rows read as oldest, so they lead
    /// oldest-first and trail newest-first (only tests that bypass the
    /// store hit this, real rows backfill).
    pub(crate) fn playlist_row_added(&self, playlist_id: &str, tracks: &[Track]) -> Vec<i64> {
        let times = self.playlist_added.get(playlist_id);
        let mut seen: HashMap<&str, usize> = HashMap::new();
        tracks
            .iter()
            .map(|t| {
                let nth = seen.entry(t.id.as_str()).or_default();
                let at = times
                    .and_then(|m| m.get(&t.id))
                    .and_then(|v| v.get(*nth))
                    .copied()
                    .unwrap_or(0);
                *nth += 1;
                at
            })
            .collect()
    }

    /// Title + CSV body for exporting playlist `id`, songs in the order
    /// its page shows them. `None` for an unknown id.
    pub(crate) fn playlist_export_csv(&self, id: &str) -> Option<(String, String)> {
        let p = self.find_playlist(id)?;
        let tracks = self.playlist_ordered_tracks(&p);
        let csv = yutu_core::playlist_sources::to_csv(&p.title, &tracks);
        Some((p.title, csv))
    }

    /// Open playlist page row a hover key names (index into the ordered
    /// view): row keys carry their index (`playlist_row_hover_key`), so
    /// a song the list holds twice maps to the hovered copy; a bare
    /// `playlist:` track key maps to its first row. Other lists' keys,
    /// stale indexes and other routes name none.
    pub(crate) fn pl_hover_for_key(&self, key: &str) -> Option<usize> {
        let rest = key.strip_prefix("playlist:")?;
        let Route::PlaylistDetail(pid) = &self.route else {
            return None;
        };
        let ordered = self.playlist_ordered_tracks(&self.find_playlist(pid)?);
        match rest.rsplit_once('#') {
            Some((id, i)) => {
                let i: usize = i.parse().ok()?;
                ordered.get(i).filter(|t| t.id == id).map(|_| i)
            }
            None => ordered.iter().position(|t| t.id == rest),
        }
    }

    /// Which copy of a song a playlist page row is: the displayed row
    /// (`index` in the current sort) mapped back to its stored row, then
    /// counted among the song's copies in stored order (copies carry
    /// their own add dates, so a sort can swap them).
    pub(crate) fn playlist_entry_at(
        &self,
        playlist_id: &str,
        index: usize,
    ) -> Option<PlaylistEntry> {
        let p = self.find_playlist(playlist_id)?;
        let sort = self.playlist_sort_cached(&p.id);
        let stored = *self.playlist_display_rows(&p, sort).get(index)?;
        let t = p.tracks.get(stored)?;
        let occurrence = p.tracks[..stored].iter().filter(|o| o.id == t.id).count();
        Some(PlaylistEntry {
            playlist_id: p.id.clone(),
            track_id: t.id.clone(),
            occurrence,
        })
    }

    /// How many copies of a song an own playlist holds.
    pub(crate) fn playlist_copies(&self, playlist_id: &str, track_id: &str) -> usize {
        self.user_playlists
            .iter()
            .find(|p| p.id == playlist_id)
            .map_or(0, |p| p.tracks.iter().filter(|t| t.id == track_id).count())
    }

    /// Display order for a playlist: stored Manual order untouched, every
    /// other pick a pure sort over it (stable, deterministic). Favorites
    /// is stored in like order (oldest first) with no insertion-time
    /// map, so Oldest first keeps it and Newest first reverses it.
    pub(crate) fn playlist_ordered_tracks(&self, playlist: &Playlist) -> Vec<Track> {
        let sort = self.playlist_sort_cached(&playlist.id);
        self.playlist_ordered_tracks_with(playlist, sort)
    }

    /// Sort helper with an explicit pick (pure, unit-tested; the view
    /// passes the cached pick via [`Self::playlist_ordered_tracks`]).
    pub(crate) fn playlist_ordered_tracks_with(
        &self,
        playlist: &Playlist,
        sort: PlaylistSort,
    ) -> Vec<Track> {
        self.playlist_display_rows(playlist, sort)
            .into_iter()
            .map(|i| playlist.tracks[i].clone())
            .collect()
    }

    /// The display order as stored row indexes (`playlist.tracks`), so
    /// a shown row always knows which copy of a repeated song it is.
    pub(crate) fn playlist_display_rows(
        &self,
        playlist: &Playlist,
        sort: PlaylistSort,
    ) -> Vec<usize> {
        let tracks = &playlist.tracks;
        let mut rows: Vec<usize> = (0..tracks.len()).collect();
        let lower = |s: &str| s.to_lowercase();
        match sort {
            PlaylistSort::Manual if playlist.id == Self::FAVORITES_ID => {
                // Likes hold each song once, so ids map back to rows.
                let at: HashMap<&str, usize> = tracks
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (t.id.as_str(), i))
                    .collect();
                rows = self
                    .favorites_manual(tracks.clone())
                    .iter()
                    .filter_map(|t| at.get(t.id.as_str()).copied())
                    .collect();
            }
            PlaylistSort::Manual => {}
            PlaylistSort::OldestFirst => {
                // No times cached (tests that bypass the store): stored
                // order already is insertion order. Stable, so songs
                // added in the same second (bulk adds share YouTube
                // Music's add time) keep their manual order, in both
                // directions, like on the website. Each copy of a
                // repeated song sorts by its own add time.
                if self.playlist_added.contains_key(&playlist.id) {
                    let added = self.playlist_row_added(&playlist.id, tracks);
                    rows.sort_by_key(|&i| added[i]);
                }
            }
            PlaylistSort::NewestFirst => {
                if self.playlist_added.contains_key(&playlist.id) {
                    let added = self.playlist_row_added(&playlist.id, tracks);
                    rows.sort_by_key(|&i| std::cmp::Reverse(added[i]));
                } else {
                    rows.reverse();
                }
            }
            PlaylistSort::Title => {
                rows.sort_by(|&a, &b| {
                    let (a, b) = (&tracks[a], &tracks[b]);
                    lower(&a.title)
                        .cmp(&lower(&b.title))
                        .then_with(|| lower(&a.artist).cmp(&lower(&b.artist)))
                        .then_with(|| a.id.cmp(&b.id))
                });
            }
            PlaylistSort::Artist => {
                rows.sort_by(|&a, &b| {
                    let (a, b) = (&tracks[a], &tracks[b]);
                    lower(&a.artist)
                        .cmp(&lower(&b.artist))
                        .then_with(|| lower(&a.title).cmp(&lower(&b.title)))
                        .then_with(|| a.id.cmp(&b.id))
                });
            }
            PlaylistSort::Album => {
                rows.sort_by(|&a, &b| {
                    let (a, b) = (&tracks[a], &tracks[b]);
                    lower(a.album.as_deref().unwrap_or(""))
                        .cmp(&lower(b.album.as_deref().unwrap_or("")))
                        .then_with(|| lower(&a.title).cmp(&lower(&b.title)))
                        .then_with(|| a.id.cmp(&b.id))
                });
            }
            PlaylistSort::LikedFirst => {
                rows.sort_by_key(|&i| {
                    (!self.liked.contains(&tracks[i].id), lower(&tracks[i].title))
                });
            }
        }
        rows
    }

    /// Favorites in their hand-made order: ids from `favorites_order`
    /// first (still-liked ones), then every other like in like order.
    pub(crate) fn favorites_manual(&self, liked: Vec<Track>) -> Vec<Track> {
        let mut rest: Vec<Option<Track>> = liked.into_iter().map(Some).collect();
        let index: HashMap<String, usize> = rest
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.as_ref().map(|t| (t.id.clone(), i)))
            .collect();
        let mut out = Vec::with_capacity(rest.len());
        for id in &self.favorites_order {
            if let Some(&i) = index.get(id) {
                if let Some(t) = rest[i].take() {
                    out.push(t);
                }
            }
        }
        out.extend(rest.into_iter().flatten());
        out
    }

    /// Record how many songs of a synced playlist YouTube Music counts
    /// but sent no playable row for (`server` = header count, `read` =
    /// rows imported); saved only when it changed.
    #[cfg(feature = "innertube")]
    pub(crate) fn note_playlist_unavailable(&mut self, id: &str, server: usize, read: usize) {
        let missing = server.saturating_sub(read);
        let changed = if missing > 0 {
            self.playlist_unavailable.insert(id.to_string(), missing) != Some(missing)
        } else {
            self.playlist_unavailable.remove(id).is_some()
        };
        if !changed {
            return;
        }
        let mut rows: Vec<_> = self.playlist_unavailable.iter().collect();
        rows.sort();
        let raw: Vec<String> = rows.iter().map(|(id, n)| format!("{id}\t{n}")).collect();
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(PLAYLIST_UNAVAILABLE_PREF, &raw.join("\n"));
        }
    }

    /// Parse the `playlist_unavailable` pref (`id<TAB>count` lines);
    /// malformed or zero rows are skipped.
    pub(crate) fn parse_playlist_unavailable(raw: &str) -> HashMap<String, usize> {
        raw.lines()
            .filter_map(|line| {
                let (id, n) = line.split_once('\t')?;
                let n: usize = n.trim().parse().ok()?;
                (!id.is_empty() && n > 0).then(|| (id.to_string(), n))
            })
            .collect()
    }

    /// Save Favorites' manual order (memory + pref).
    pub(crate) fn persist_favorites_order(&mut self, ids: Vec<String>) {
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(FAVORITES_ORDER_PREF, &ids.join("\n"));
        }
        self.favorites_order = ids;
    }

    /// True while a manual playlist drag has moved past slop.
    /// Latched playlist slot filtered to real moves (own-spot hovers are
    /// None, mirroring the queue drag). Needs the list length: stale
    /// drags from a navigated-away list never open a gap.
    pub(crate) fn pl_effective_slot(&self, len: usize) -> Option<usize> {
        let drag = self.pl_drag?;
        if !drag.live {
            return None;
        }
        self.pl_drag_id.as_deref()?;
        drag.slot
            .filter(|s| slot_commit(len, drag.from, *s).is_some())
    }

    /// Cancel any in-flight manual playlist drag.
    pub(crate) fn cancel_pl_drag(&mut self) {
        self.pl_drag = None;
        self.pl_press_snap = None;
        self.pl_drag_id = None;
    }

    /// Release path for a manual playlist press (shared by the `DragEnd`
    /// release subscription and direct `PlDragEnd` sends): a live drag on
    /// a committing slot reorders (positions persist, `added_at` stable);
    /// otherwise a clean press/release over the same unmutated row plays
    /// it (same snapshot guard, same-song no-op as `PlayPlaylistAt`).
    /// Returns the play task on a click-to-play, else none.
    pub(crate) fn pl_release_task(&mut self) -> iced::Task<Message> {
        let snap = self.pl_press_snap.take();
        let drag = self.pl_drag.take();
        let drag_id = self.pl_drag_id.take();
        let (Some(drag), Some(pid)) = (drag, drag_id) else {
            return iced::Task::none();
        };
        let ordered = self
            .find_playlist(&pid)
            .map(|p| self.playlist_ordered_tracks(&p))
            .unwrap_or_default();
        let current_len = ordered.len();
        let snap_ok = snap.as_ref().is_some_and(|s| {
            s.from == drag.from
                && current_len == s.len
                && ordered.get(s.from).is_some_and(|t| t.id == s.id)
        });
        let manual = self.playlist_sort_cached(&pid) == PlaylistSort::Manual;
        // Reorder: only a live drag on a committing slot, Manual only.
        if snap_ok && drag.live && manual {
            if let Some(slot) = drag.slot {
                if let Some(to) = slot_commit(current_len, drag.from, slot) {
                    // Favorites: the new on-screen order becomes its
                    // local manual order (likes themselves are untouched).
                    if pid == Self::FAVORITES_ID && drag.from < current_len {
                        let mut ids: Vec<String> = ordered.iter().map(|t| t.id.clone()).collect();
                        let item = ids.remove(drag.from);
                        ids.insert(to.min(ids.len()), item);
                        self.persist_favorites_order(ids);
                        self.status = self.language.playlist_reordered();
                        self.just_reordered_at = Some(std::time::Instant::now());
                        return iced::Task::none();
                    }
                    if let Some(pos) = self.user_playlists.iter().position(|p| p.id == pid) {
                        let mut ids: Vec<String> = self.user_playlists[pos]
                            .tracks
                            .iter()
                            .map(|t| t.id.clone())
                            .collect();
                        if drag.from < ids.len() {
                            let item = ids.remove(drag.from);
                            ids.insert(to.min(ids.len()), item);
                            let mut tracks: Vec<Track> = ids
                                .iter()
                                .filter_map(|id| {
                                    self.user_playlists[pos]
                                        .tracks
                                        .iter()
                                        .find(|t| &t.id == id)
                                        .cloned()
                                })
                                .collect();
                            if tracks.len() == self.user_playlists[pos].tracks.len() {
                                std::mem::swap(&mut self.user_playlists[pos].tracks, &mut tracks);
                                self.persist_playlist_reordered(&pid, &ids);
                                self.status = self.language.playlist_reordered();
                                self.just_reordered_at = Some(std::time::Instant::now());
                                // Server lists mirror the new order on
                                // YouTube Music (pending until it lands,
                                // so a sync cannot undo it meanwhile).
                                if Self::is_server_playlist(&pid) {
                                    // The row carries the order itself
                                    // (replays run without app state).
                                    self.record_pending(
                                        "order",
                                        Some(&pid),
                                        None,
                                        Some(&ids.join("\n")),
                                    );
                                    return Self::playlist_order_sync_task(pid, ids);
                                }
                                return iced::Task::none();
                            }
                        }
                    }
                }
            }
        }
        // Click-to-play: no commit plus a clean press/release over the
        // same unmutated row with the cursor still on it (a move voids
        // the click via the release distance below; a reorder voids it
        // via the commit above). Modal layers suppress it like every
        // other row click, and the reorder grace eats the click that
        // shares a committing release.
        let modal = self.context_menu.is_some()
            || self.pl_menu.is_some()
            || self.coll_menu.is_some()
            || self.sort_menu.is_some()
            || self.show_suggest;
        let click = !modal
            && snap.as_ref().is_some_and(|s| {
                snap_ok
                    && !self
                        .just_reordered_at
                        .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(150))
                    && release_is_click_at(s.pos, self.cursor)
                    && self.pl_hover == Some(s.from)
            });
        if !click {
            return iced::Task::none();
        }
        let Some(s) = snap else {
            return iced::Task::none();
        };
        // Same-song no-op (app contract): clicking the live track's own
        // row never restarts audio.
        if self.queue.current().is_some_and(|t| t.id == s.id) {
            return iced::Task::none();
        }
        self.close_menu();
        self.play_playlist_from(&pid, &s.id, s.from)
    }

    /// Play one playlist from a clicked row (row buttons and the manual
    /// sort's click-to-play share it): the whole displayed (sorted) list
    /// replaces the queue and playback starts at the clicked song, so
    /// the earlier songs sit behind it. Anchored by id, with the index
    /// as fallback when the id left the list. Callers own the
    /// same-song no-op.
    pub(crate) fn play_playlist_from(
        &mut self,
        playlist_id: &str,
        track_id: &str,
        index: usize,
    ) -> iced::Task<Message> {
        let Some(p) = self.find_playlist(playlist_id) else {
            self.status = self.language.playlist_not_found_plain();
            return iced::Task::none();
        };
        let display = self.playlist_ordered_tracks(&p);
        let start = display
            .iter()
            .position(|t| t.id == track_id)
            .unwrap_or(index.min(display.len()));
        let label = self.language.playlist_queue_label(&p.title);
        if start >= display.len() {
            self.status = self.language.nothing_to_play(&label);
            return iced::Task::none();
        }
        // Fresh context like PlayNow: the old queue and tail go away.
        self.clear_queue();
        self.autoplay.clear();
        self.autoplay_for = None;
        self.drag = None;
        self.queue_playlist_at(display, &label, start)
    }

    /// Fold the current search results into the page entity sets
    /// (see [`Self::absorb_page_entities`]).
    pub(crate) fn sync_page_entities(&mut self) {
        let artists: Vec<Artist> = self
            .results
            .artists
            .iter()
            .chain(&self.all_results.artists)
            .cloned()
            .collect();
        let albums: Vec<Album> = self
            .results
            .albums
            .iter()
            .chain(&self.all_results.albums)
            .cloned()
            .collect();
        self.absorb_page_entities(artists, albums);
    }

    /// Merge searched artists and albums into the page entity sets:
    /// upsert by id, the fresh copy moves to the end (newest wins on
    /// name lookups). Never drops what a search left out, so an open
    /// page only ever gains newer data about its own artist/album.
    pub(crate) fn absorb_page_entities(
        &mut self,
        artists: impl IntoIterator<Item = Artist>,
        albums: impl IntoIterator<Item = Album>,
    ) {
        fn upsert<T>(dst: &mut Vec<T>, src: impl IntoIterator<Item = T>, id: impl Fn(&T) -> &str) {
            for item in src {
                dst.retain(|d| id(d) != id(&item));
                dst.push(item);
            }
            if dst.len() > PAGE_ENTITY_CAP {
                let extra = dst.len() - PAGE_ENTITY_CAP;
                dst.drain(..extra);
            }
        }
        const PAGE_ENTITY_CAP: usize = 1000;
        upsert(&mut self.page_artists, artists, |a: &Artist| a.id.as_str());
        upsert(&mut self.page_albums, albums, |a: &Album| a.id.as_str());
    }

    /// Accept an artist id, a catalog track id, or a plain name. A
    /// route whose channel is known shows the channel's own spelling
    /// (a song row may write "System Of A Down" for the channel's
    /// "System of A Down"), so every entry point names it the same.
    pub(crate) fn resolve_artist_name(&self, id_or_name: &str) -> String {
        let channel = self.artist_channel_id(id_or_name);
        for id in [Some(id_or_name), channel.as_deref()].into_iter().flatten() {
            if let Some(a) = self.page_artists.iter().rev().find(|a| a.id == id) {
                return a.name.clone();
            }
            if let Some(a) = self.artist_meta.get(id) {
                return a.name.clone();
            }
        }
        if let Some(t) = self.catalog.get(id_or_name) {
            return t.artist.clone();
        }
        id_or_name.to_string()
    }

    pub(crate) fn artist_tracks(&self, artist: &str) -> Vec<Track> {
        let mut v: Vec<Track> = self
            .catalog
            .values()
            .filter(|t| Self::same_artist_name(&t.artist, artist))
            .cloned()
            .collect();
        v.sort_by(|a, b| a.title.cmp(&b.title));
        v
    }

    /// Artist names compare case aside: song rows and the channel
    /// header can capitalize the same artist differently.
    pub(crate) fn same_artist_name(a: &str, b: &str) -> bool {
        a == b || a.to_lowercase() == b.to_lowercase()
    }

    /// Open an artist page (every entry point funnels here so the
    /// live top-songs fetch fires exactly once per browse id): catalog
    /// paints instantly, the server rank swaps in on arrival. Bare
    /// names without a known channel resolve through a scoped artist
    /// search first, then chain into the same fetch.
    pub(crate) fn open_artist(&mut self, route_id: String) -> iced::Task<Message> {
        self.go(Route::Artist(route_id.clone()));
        self.publish_mpris();
        // Aliases record unconditionally (pure, offline-safe): later
        // searches replacing `results` must keep resolving.
        if let Some(channel) = self.artist_channel_id(&route_id) {
            let name = self.resolve_artist_name(&route_id);
            Self::alias_insert(&mut self.artist_alias, route_id.clone(), channel.clone());
            Self::alias_insert(&mut self.artist_alias, name, channel.clone());
        }
        #[cfg(feature = "innertube")]
        {
            let mut tasks = vec![self.ensure_visible_tasks()];
            if let Some(channel) = self.artist_channel_id(&route_id) {
                tasks.extend(self.artist_top_fetch(&channel));
                tasks.extend(self.artist_page_fetch(&channel));
                tasks.extend(self.artist_full_fetch(&channel));
            } else {
                yutu_core::app_log::info(
                    "live-detail",
                    format_args!("artist top skipped, no browse id for route: {route_id}"),
                );
                if self.artist_resolving.as_deref() != Some(route_id.as_str()) {
                    self.artist_resolving = Some(route_id.clone());
                    tasks.push(Self::artist_resolve_task(
                        route_id.clone(),
                        self.resolve_artist_name(&route_id),
                    ));
                }
            }
            iced::Task::batch(tasks)
        }
        #[cfg(not(feature = "innertube"))]
        {
            self.ensure_visible_tasks()
        }
    }

    /// Top songs fetch for a channel (once per id: cached lists and
    /// in-flight fetches skip). Offline builds fetch nothing.
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_top_fetch(&mut self, channel: &str) -> Option<iced::Task<Message>> {
        if self.artist_top.contains_key(channel) || self.artist_loading.as_deref() == Some(channel)
        {
            return None;
        }
        self.artist_loading = Some(channel.to_string());
        yutu_core::app_log::info("live-detail", format_args!("artist top fetch: {channel}"));
        Some(Self::artist_top_task(channel.to_string()))
    }

    /// Full top songs list for a channel (every page, plus the server's
    /// song count for the header), started with the artist page so the
    /// header shows the server's numbers and "Show all" opens at once.
    /// Once per id: landed lists and the in-flight fetch skip.
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_full_fetch(&mut self, channel: &str) -> Option<iced::Task<Message>> {
        if self.artist_full.contains(channel)
            || self.artist_full_loading.as_deref() == Some(channel)
        {
            return None;
        }
        self.artist_full_loading = Some(channel.to_string());
        yutu_core::app_log::info("live-detail", format_args!("artist full fetch: {channel}"));
        Some(Self::artist_full_task(channel.to_string()))
    }

    /// Shelf page fetch for a channel (once per id: cached pages and
    /// in-flight fetches skip). Offline builds fetch nothing.
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_page_fetch(&mut self, channel: &str) -> Option<iced::Task<Message>> {
        if self.artist_pages.contains_key(channel)
            || self.artist_page_loading.as_deref() == Some(channel)
        {
            return None;
        }
        self.artist_page_loading = Some(channel.to_string());
        yutu_core::app_log::info(
            "live-detail",
            format_args!("artist shelves fetch: {channel}"),
        );
        Some(Self::artist_page_task(
            channel.to_string(),
            self.language.hl(),
        ))
    }

    /// Cached shelf page for an artist route (None until it lands).
    pub(crate) fn artist_page(&self, route_id: &str) -> Option<&yutu_core::ArtistPage> {
        let channel = self.artist_channel_id(route_id)?;
        self.artist_pages.get(&channel)
    }

    /// Shelf fetch in flight for this artist route.
    pub(crate) fn artist_page_pending(&self, route_id: &str) -> bool {
        self.artist_channel_id(route_id)
            .is_some_and(|c| self.artist_page_loading.as_deref() == Some(c.as_str()))
    }

    /// Cache key of a "More" grid.
    pub(crate) fn artist_grid_key(browse_id: &str, params: &str) -> String {
        format!("{browse_id}|{params}")
    }

    /// Store a landed shelf page: capped cache, plus the metadata that
    /// lets its cards open like search hits (albums, artists,
    /// playlists) and the channel's own name and photo.
    /// Shown subscription state of a loaded artist page.
    pub(crate) fn set_artist_subscribed(&mut self, channel: &str, subscribed: bool) {
        if let Some(page) = self.artist_pages.get_mut(channel) {
            page.actions.subscribed = Some(subscribed);
        }
    }

    /// Shown hide-recommendations state of a loaded artist page.
    pub(crate) fn set_artist_recs_hidden(&mut self, channel: &str, hidden: bool) {
        if let Some(recs) = self
            .artist_pages
            .get_mut(channel)
            .and_then(|p| p.actions.recs.as_mut())
        {
            recs.hidden = hidden;
        }
    }

    pub(crate) fn store_artist_page(&mut self, channel: String, page: yutu_core::ArtistPage) {
        if !page.name.is_empty() {
            // The channel's own header is the newest word on its name
            // and photo (newer than any search hit met before).
            self.absorb_page_entities(
                [Artist {
                    id: channel.clone(),
                    name: page.name.clone(),
                    thumbnail_url: page.thumbnail_url.clone(),
                }],
                [],
            );
            self.artist_meta.insert(
                channel.clone(),
                Artist {
                    id: channel.clone(),
                    name: page.name.clone(),
                    thumbnail_url: page.thumbnail_url.clone(),
                },
            );
        }
        for shelf in &page.shelves {
            self.register_shelf_items(&shelf.items, &page.name);
        }
        if !self.artist_pages.contains_key(&channel) {
            self.artist_pages_order.push(channel.clone());
        }
        self.artist_pages.insert(channel, page);
        while self.artist_pages_order.len() > 64 {
            let old = self.artist_pages_order.remove(0);
            self.artist_pages.remove(&old);
        }
    }

    /// Record shelf cards so their pages and menus resolve (see
    /// [`Self::store_artist_page`]). Existing search hits win.
    pub(crate) fn register_shelf_items(&mut self, items: &[yutu_core::ShelfItem], owner: &str) {
        use yutu_core::ShelfItemKind;
        for item in items {
            match item.kind {
                ShelfItemKind::Album => {
                    self.album_meta.entry(item.id.clone()).or_insert(Album {
                        id: item.id.clone(),
                        title: item.title.clone(),
                        artist: if owner.is_empty() {
                            item.artist.clone().unwrap_or_default()
                        } else {
                            owner.to_string()
                        },
                        year: item.year,
                        thumbnail_url: item.thumbnail_url.clone(),
                    });
                }
                ShelfItemKind::Artist => {
                    self.artist_meta.entry(item.id.clone()).or_insert(Artist {
                        id: item.id.clone(),
                        name: item.title.clone(),
                        thumbnail_url: item.thumbnail_url.clone(),
                    });
                }
                ShelfItemKind::Playlist => {
                    self.remote_playlist_meta.entry(item.id.clone()).or_insert(
                        yutu_core::PlaylistHit {
                            id: item.id.clone(),
                            title: item.title.clone(),
                            author: String::new(),
                            detail: item.subtitle.clone(),
                            thumbnail_url: item.thumbnail_url.clone(),
                        },
                    );
                }
                ShelfItemKind::Video => {}
            }
        }
    }

    /// Playable track for a shelf video card: the page's artist (not
    /// the uploader channel, so lyrics and scrobbles match), a video
    /// flag, and the card art.
    pub(crate) fn shelf_video_track(item: &yutu_core::ShelfItem, owner: &str) -> Track {
        Track {
            id: item.id.clone(),
            title: item.title.clone(),
            // Home cards have no page owner: the subtitle's artist.
            artist: if owner.is_empty() {
                item.artist.clone().unwrap_or_default()
            } else {
                owner.to_string()
            },
            album: None,
            album_id: None,
            duration_secs: 0,
            thumbnail_url: item.thumbnail_url.clone(),
            thumbnail_large_url: item.thumbnail_url.clone(),
            plays: None,
            is_video: true,
            explicit: false,
        }
    }

    /// Shelf of a cached artist page by index.
    pub(crate) fn artist_shelf(
        &self,
        channel: &str,
        shelf: usize,
    ) -> Option<&yutu_core::ArtistShelf> {
        self.artist_pages.get(channel)?.shelves.get(shelf)
    }

    /// Grid key of the shelf page on screen (None elsewhere).
    pub(crate) fn artist_shelf_grid_key(&self) -> Option<String> {
        let Route::ArtistShelf { channel, shelf } = &self.route else {
            return None;
        };
        match &self.artist_shelf(channel, *shelf)?.more {
            Some(yutu_core::ShelfMore::Grid { browse_id, params }) => {
                Some(Self::artist_grid_key(browse_id, params))
            }
            _ => None,
        }
    }

    /// Cards of a shelf's full page: the fetched grid when it landed,
    /// else the shelf's own cards (shown while the grid loads).
    pub(crate) fn artist_shelf_cards(
        &self,
        channel: &str,
        shelf: usize,
    ) -> Vec<yutu_core::ShelfItem> {
        let Some(s) = self.artist_shelf(channel, shelf) else {
            return Vec::new();
        };
        if let Some(yutu_core::ShelfMore::Grid { browse_id, params }) = &s.more {
            if let Some(items) = self
                .artist_grids
                .get(&Self::artist_grid_key(browse_id, params))
            {
                return items.clone();
            }
        }
        s.items.clone()
    }

    /// Shelf "More": the Videos playlist opens on the playlist page,
    /// the discography on its grid page (fetched once per grid).
    pub(crate) fn open_artist_shelf_more(
        &mut self,
        channel: String,
        shelf: usize,
    ) -> iced::Task<Message> {
        let Some(s) = self.artist_shelf(&channel, shelf).cloned() else {
            return iced::Task::none();
        };
        let owner = self
            .artist_pages
            .get(&channel)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        match s.more {
            Some(yutu_core::ShelfMore::Playlist(id)) => {
                self.remote_playlist_meta
                    .entry(id.clone())
                    .or_insert(yutu_core::PlaylistHit {
                        id: id.clone(),
                        title: s.title.clone(),
                        author: owner,
                        detail: String::new(),
                        thumbnail_url: s.items.first().and_then(|i| i.thumbnail_url.clone()),
                    });
                self.open_search_playlist(id)
            }
            Some(yutu_core::ShelfMore::Grid { browse_id, params }) => {
                self.go(Route::ArtistShelf { channel, shelf });
                self.publish_mpris();
                #[allow(unused_mut)]
                let mut tasks = vec![self.ensure_visible_tasks()];
                #[cfg(feature = "innertube")]
                {
                    let key = Self::artist_grid_key(&browse_id, &params);
                    if !self.artist_grids.contains_key(&key)
                        && self.artist_grid_loading.as_deref() != Some(key.as_str())
                    {
                        self.artist_grid_loading = Some(key.clone());
                        tasks.push(Self::artist_grid_task(
                            key,
                            browse_id,
                            params,
                            self.language.hl(),
                        ));
                    }
                }
                #[cfg(not(feature = "innertube"))]
                let _ = (browse_id, params);
                iced::Task::batch(tasks)
            }
            None => iced::Task::none(),
        }
    }

    /// Searched or shelf-met artist with this exact channel id (page
    /// entities, never the live results: see `page_artists`).
    pub(crate) fn artist_hit(&self, id: &str) -> Option<&Artist> {
        self.page_artists
            .iter()
            .rev()
            .find(|a| a.id == id)
            .or_else(|| self.artist_meta.get(id))
    }

    /// Searched or shelf-met album with this exact browse id (page
    /// entities, never the live results).
    pub(crate) fn album_hit(&self, id: &str) -> Option<&Album> {
        self.page_albums
            .iter()
            .find(|a| a.id == id)
            .or_else(|| self.album_meta.get(id))
    }

    /// Open an album page (same funnel rule as [`Self::open_artist`]:
    /// live `track_no` tracklist once per browse id, title routes
    /// resolving through a scoped album search when unknown).
    pub(crate) fn open_album(&mut self, route_id: String) -> iced::Task<Message> {
        self.go(Route::Album(route_id.clone()));
        self.publish_mpris();
        self.seed_saved_album(&route_id);
        // The 180px header renders the hires key while row slots
        // only warm row rasters: warm it here (shared key helper).
        let mut tasks = vec![self.ensure_visible_tasks()];
        // Aliases record unconditionally (pure, offline-safe): later
        // title routes must keep resolving after `results` churn.
        let title = self.resolve_album_title(&route_id);
        let route_owner = self.album_owner(&route_id);
        if let Some(browse) = self.album_browse_id(&route_id) {
            Self::alias_insert(&mut self.album_alias, route_id.clone(), browse.clone());
            // Bare-title alias only for owner-less routes: an
            // artist-qualified album must never answer for a
            // same-titled album by someone else.
            if route_owner.is_none() {
                Self::alias_insert(&mut self.album_alias, title.clone(), browse.clone());
            }
        }
        tasks.extend(self.album_fetch_tasks(&route_id));
        if let Some(url) = self.album_header_cover(&route_id) {
            tasks.extend(self.artwork_tasks_for_urls(&[url]));
        }
        iced::Task::batch(tasks)
    }

    /// Live tracklist fetch for an album route (the page and the album
    /// menu share it): the browse fetch when the id is known and not
    /// cached or in flight, else the title resolve. Offline builds
    /// fetch nothing.
    pub(crate) fn album_fetch_tasks(&mut self, route_id: &str) -> Vec<iced::Task<Message>> {
        #[allow(unused_mut)]
        let mut tasks = Vec::new();
        #[cfg(feature = "innertube")]
        {
            if let Some(browse) = self.album_browse_id(route_id) {
                if !self.album_live.contains_key(&browse)
                    && self.album_loading.as_deref() != Some(browse.as_str())
                {
                    self.album_loading = Some(browse.clone());
                    yutu_core::app_log::info(
                        "live-detail",
                        format_args!("album tracklist fetch: {browse}"),
                    );
                    tasks.push(Self::album_live_task(browse));
                }
            } else {
                yutu_core::app_log::info(
                    "live-detail",
                    format_args!("album tracklist skipped, no browse id for route: {route_id}"),
                );
                let title = self.resolve_album_title(route_id);
                let owner = self.album_owner(route_id).or_else(|| {
                    self.catalog
                        .values()
                        .find(|t| t.album.as_deref() == Some(title.as_str()))
                        .map(|t| t.artist.clone())
                });
                if self.album_resolving.as_deref() != Some(route_id) {
                    self.album_resolving = Some(route_id.to_string());
                    tasks.push(Self::album_resolve_task(route_id.to_string(), title, owner));
                }
            }
        }
        #[cfg(not(feature = "innertube"))]
        let _ = route_id;
        tasks
    }

    /// Album menu header: cover (544 key), title, and subtitle for any
    /// album route, search hit or not (album page, artist page cards).
    pub(crate) fn album_menu_cover(&self, id: &str) -> Option<String> {
        self.album_hit(id)
            .and_then(|a| self.album_cover(a))
            .or_else(|| self.album_header_cover(id))
    }

    /// Album menu title and artist for any album route (see
    /// [`Self::album_menu_cover`]); the year when a search hit knows it.
    pub(crate) fn album_menu_info(&self, id: &str) -> (String, String, Option<u16>) {
        if let Some(a) = self.album_search_hit(id) {
            return (a.title.clone(), a.artist.clone(), a.year);
        }
        let title = self.resolve_album_title(id);
        let artist = self
            .album_owner(id)
            .or_else(|| {
                self.album_display_tracks(id)
                    .first()
                    .map(|t| t.artist.clone())
            })
            .unwrap_or_default();
        (title, artist, None)
    }

    /// Exact artist name match (case-insensitive) for the resolve
    /// fallback: first-hit guessing would land on the wrong artist.
    /// Pure helper (offline tests cover it); only the task needs the
    /// network feature.
    #[cfg_attr(not(feature = "innertube"), allow(dead_code))]
    pub(crate) fn pick_artist_channel(artists: &[Artist], name: &str) -> Option<String> {
        artists
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name.trim()))
            .map(|a| a.id.clone())
    }

    /// Album browse match for the resolve fallback: exact title first
    /// (case aside), disambiguated by the catalog owner when titles
    /// collide. With an owner, that artist's edition of the title also
    /// counts ("Hybrid Theory (20th Anniversary Edition)" for a library
    /// song tagged "Hybrid Theory"): YouTube Music often lists only the
    /// reissue. Pure helper (offline tests cover it); only the task
    /// needs the network feature.
    #[cfg_attr(not(feature = "innertube"), allow(dead_code))]
    pub(crate) fn pick_album_browse(
        albums: &[Album],
        title: &str,
        owner: Option<&str>,
    ) -> Option<String> {
        let want = title.trim().to_lowercase();
        let exact = |a: &&Album| a.title.trim().to_lowercase() == want;
        let edition = |a: &&Album| {
            a.title
                .trim()
                .to_lowercase()
                .strip_prefix(&want)
                .is_some_and(|rest| [" (", " [", " - "].iter().any(|s| rest.starts_with(s)))
        };
        match owner {
            Some(owner) => {
                let mine: Vec<&Album> = albums
                    .iter()
                    .filter(|a| a.artist.trim().eq_ignore_ascii_case(owner.trim()))
                    .collect();
                mine.iter()
                    .copied()
                    .find(|a| exact(a))
                    .or_else(|| mine.iter().copied().find(|a| edition(a)))
                    .map(|a| a.id.clone())
            }
            None => albums.iter().find(|a| exact(a)).map(|a| a.id.clone()),
        }
    }

    /// "artist · album" subtitle for top-song rows (either side may
    /// be blank upstream): empty parts drop out, never a dangling
    /// separator. Mirrors [`Self::hero_song_subtitle`].
    pub(crate) fn artist_album_sub(artist: &str, album: Option<&str>) -> String {
        let artist = artist.trim();
        let album = album.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("");
        match (artist.is_empty(), album.is_empty()) {
            (false, false) => format!("{artist} · {album}"),
            (false, true) => artist.to_string(),
            (true, false) => album.to_string(),
            (true, true) => String::new(),
        }
    }

    /// Artist top-song row: rank, art, title + "artist · album"
    /// subtitle, plays + duration, song actions. Same shape as
    /// [`Self::numbered_track_row`] (the shared Popular look) with the
    /// album column YouTube shows.
    pub(crate) fn artist_top_row(
        &self,
        t: &Track,
        n: usize,
        artist_id: &str,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        let hover_id = track_hover_key("artist-top", &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        let (heart, more) = self.song_actions(t, hovered);
        let play_msg = RowPlay::ArtistAt(artist_id.to_string()).message(&t.id, n);
        mouse_area(
            container(
                row![
                    text(format!("{n}"))
                        .size(13)
                        .color(tk().text_muted)
                        .width(28),
                    self.art_play_button(t, hovered, play_msg),
                    Self::track_text_single(
                        &t.title,
                        &Self::artist_album_sub(&t.artist, t.album.as_deref()),
                        14,
                        tk().text,
                        self.is_explicit(t),
                        Some(&t.artist)
                    ),
                    song_meta_text(self.row_plays(t), self.track_secs(t)),
                    heart,
                    more,
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(TRACK_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_right_press(Message::OpenContext(t.id.clone()))
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
    }

    /// Channel browse id for an artist route: real search ids pass
    /// through, bare names resolve via the searched artists, then via
    /// recorded aliases and the live cache itself (later searches may
    /// replace `results` while a cached list survives). Unknown names
    /// mean catalog-only.
    pub(crate) fn artist_channel_id(&self, route_id: &str) -> Option<String> {
        if self.page_artists.iter().any(|a| a.id == route_id) {
            return Some(route_id.to_string());
        }
        if let Some(hit) = self
            .page_artists
            .iter()
            .rev()
            .find(|a| a.name == route_id)
            .or_else(|| {
                self.page_artists
                    .iter()
                    .rev()
                    .find(|a| Self::same_artist_name(&a.name, route_id))
            })
            .map(|a| a.id.clone())
        {
            return Some(hit);
        }
        if let Some(hit) = self.artist_alias.get(route_id) {
            return Some(hit.clone());
        }
        // Channel met on a shelf (Fans might also like) or a page.
        if self.artist_meta.contains_key(route_id) {
            return Some(route_id.to_string());
        }
        // Direct channel route whose results were replaced since.
        if self.artist_top.contains_key(route_id) {
            return Some(route_id.to_string());
        }
        None
    }

    /// Live server-ranked top songs when fetched (None when absent):
    /// the ranked UI (Popular head + full list) reads this; PLAY,
    /// warming, and the radio seed read [`Self::artist_display_tracks`].
    pub(crate) fn artist_live_tracks(&self, route_id: &str) -> Option<Vec<Track>> {
        let channel = self.artist_channel_id(route_id)?;
        let ids = self.artist_top.get(&channel)?;
        let live: Vec<Track> = ids.iter().filter_map(|id| self.find_track(id)).collect();
        (!live.is_empty()).then_some(live)
    }

    /// Displayed artist songs: live server-ranked top songs when
    /// fetched (keyed by channel browse id, so name routes share the
    /// one fetch), else the catalog fallback (alphabetical, counts
    /// only where a search provided them).
    pub(crate) fn artist_display_tracks(&self, route_id: &str) -> Vec<Track> {
        if let Some(live) = self.artist_live_tracks(route_id) {
            return live;
        }
        self.artist_tracks(&self.resolve_artist_name(route_id))
    }

    pub(crate) fn artist_albums(&self, artist: &str) -> Vec<Album> {
        let mut albums: Vec<Album> = self
            .page_albums
            .iter()
            .filter(|a| Self::same_artist_name(&a.artist, artist))
            .cloned()
            .collect();
        for t in self.artist_tracks(artist) {
            if let Some(title) = t.album.clone() {
                if !albums.iter().any(|a| a.title == title) {
                    // The song's own spelling: album pages match their
                    // owner exactly.
                    albums.push(Album {
                        id: Self::album_route(&title, &t.artist),
                        title,
                        artist: t.artist.clone(),
                        year: None,
                        thumbnail_url: t.thumbnail_url.clone(),
                    });
                }
            }
        }
        albums
    }

    /// Accept an album id, a catalog track id, or a plain title.
    pub(crate) fn resolve_album_title(&self, id_or_title: &str) -> String {
        if let Some(a) = self.album_hit(id_or_title) {
            return a.title.clone();
        }
        if let Some(t) = self.catalog.get(id_or_title) {
            if let Some(album) = t.album.as_deref() {
                return album.to_string();
            }
        }
        // Synthetic routes (`ax-Title`, or `ax-Title<US>Artist` from
        // `album_route`): strip back to the title.
        if let Some((title, _)) = Self::split_album_route(id_or_title) {
            return title.to_string();
        }
        // Plain title passthrough (OpenTrackAlbum already passes titles).
        if self
            .catalog
            .values()
            .any(|t| t.album.as_deref() == Some(id_or_title))
        {
            return id_or_title.to_string();
        }
        // Browse id whose search hit is gone: the fetched tracklist
        // still names its album (page header and album menu).
        if let Some(album) = self.album_live.get(id_or_title).and_then(|ids| {
            ids.iter()
                .find_map(|id| self.catalog.get(id)?.album.clone())
        }) {
            return album;
        }
        id_or_title.to_string()
    }

    /// Separator between title and artist in synthetic album routes
    /// (ASCII unit separator: never part of a real title or name).
    const ALBUM_ROUTE_SEP: char = '\u{1f}';

    /// Synthetic album route carrying its artist, so same-titled albums
    /// by different artists ("Greatest Hits") never share a page.
    pub(crate) fn album_route(title: &str, artist: &str) -> String {
        format!("ax-{title}{}{artist}", Self::ALBUM_ROUTE_SEP)
    }

    /// `(title, artist)` of a synthetic `ax-` route (artist absent on
    /// legacy title-only routes); `None` for every other id.
    pub(crate) fn split_album_route(route_id: &str) -> Option<(&str, Option<&str>)> {
        let rest = route_id.strip_prefix("ax-")?;
        Some(match rest.split_once(Self::ALBUM_ROUTE_SEP) {
            Some((title, artist)) => (title, Some(artist).filter(|a| !a.is_empty())),
            None => (rest, None),
        })
    }

    /// Artist an album route belongs to, when the route says so: the
    /// synthetic route's artist, a searched album's artist, or the
    /// owner of a catalog track id. Bare titles have no owner.
    pub(crate) fn album_owner(&self, route_id: &str) -> Option<String> {
        if let Some((_, artist)) = Self::split_album_route(route_id) {
            return artist.map(str::to_string);
        }
        if let Some(a) = self.album_hit(route_id) {
            return Some(a.artist.clone()).filter(|a| !a.is_empty());
        }
        self.catalog.get(route_id).map(|t| t.artist.clone())
    }

    /// Track artist belongs to the album owner: exact, or a credit
    /// that lists the owner first ("Queen & David Bowie" for Queen).
    pub(crate) fn artist_matches_owner(track_artist: &str, owner: &str) -> bool {
        track_artist == owner
            || track_artist
                .strip_prefix(owner)
                .is_some_and(|rest| rest.starts_with([' ', ',', '&']))
    }

    pub(crate) fn album_tracks(&self, id_or_title: &str) -> Vec<Track> {
        let title = self.resolve_album_title(id_or_title);
        let owner = self.album_owner(id_or_title);
        let mut v: Vec<Track> = self
            .catalog
            .values()
            .filter(|t| t.album.as_deref() == Some(title.as_str()))
            .filter(|t| {
                owner
                    .as_deref()
                    .is_none_or(|o| Self::artist_matches_owner(&t.artist, o))
            })
            .cloned()
            .collect();
        v.sort_by(|a, b| a.title.cmp(&b.title));
        v
    }

    /// Album browse id for an album route: real search ids pass
    /// through, synthetic `ax-` cards and plain titles resolve via the
    /// searched albums (disambiguated by the catalog owner when titles
    /// collide across artists), then via recorded aliases and the live
    /// cache itself. Unknown titles mean catalog-only.
    /// YouTube Music link for an album menu or page id: real browse
    /// ids pass through, synthetic routes resolve via
    /// [`Self::album_browse_id`]; `None` hides the menu entry.
    pub(crate) fn album_share_link(&self, route_id: &str) -> Option<String> {
        yutu_core::share::album_link(route_id).or_else(|| {
            self.album_browse_id(route_id)
                .and_then(|id| yutu_core::share::album_link(&id))
        })
    }

    /// YouTube Music link for an artist id or name route (see
    /// [`Self::artist_channel_id`]); `None` hides the menu entry.
    pub(crate) fn artist_share_link(&self, route_id: &str) -> Option<String> {
        yutu_core::share::artist_link(route_id).or_else(|| {
            self.artist_channel_id(route_id)
                .and_then(|id| yutu_core::share::artist_link(&id))
        })
    }

    pub(crate) fn album_browse_id(&self, route_id: &str) -> Option<String> {
        if self.album_hit(route_id).is_some() {
            return Some(route_id.to_string());
        }
        let title = self.resolve_album_title(route_id);
        let route_owner = self.album_owner(route_id);
        if let Some(owner) = route_owner.as_deref() {
            // The route names its artist: only that artist's album
            // counts, and the bare-title alias (which may point at a
            // same-titled album by someone else) is never consulted.
            if let Some(hit) = self
                .page_albums
                .iter()
                .find(|a| a.title == title && a.artist == owner)
            {
                return Some(hit.id.clone());
            }
            return self
                .catalog_album_id(&title, Some(owner))
                .or_else(|| self.album_alias.get(route_id).cloned());
        }
        let mut candidates = self.page_albums.iter().filter(|a| a.title == title);
        if let Some(first) = candidates.next() {
            // Duplicate titles across artists: prefer the one owning
            // catalog tracks under this title.
            let owner = self
                .catalog
                .values()
                .find(|t| t.album.as_deref() == Some(title.as_str()))
                .map(|t| t.artist.clone());
            if let Some(owner) = owner {
                if let Some(hit) = std::iter::once(first)
                    .chain(candidates)
                    .find(|a| a.artist == owner)
                {
                    return Some(hit.id.clone());
                }
            }
            return Some(first.id.clone());
        }
        if let Some(id) = self.catalog_album_id(&title, None) {
            return Some(id);
        }
        if let Some(hit) = self
            .album_alias
            .get(route_id)
            .or_else(|| self.album_alias.get(&title))
        {
            return Some(hit.clone());
        }
        // Direct album route whose results were replaced since.
        if self.album_live.contains_key(route_id) {
            return Some(route_id.to_string());
        }
        None
    }

    /// Album browse id the catalog's own songs carry for `title` (by
    /// `owner` when known): the id came with the song from search, home,
    /// artist or album pages, so no title lookup is needed.
    pub(crate) fn catalog_album_id(&self, title: &str, owner: Option<&str>) -> Option<String> {
        self.catalog
            .values()
            .filter(|t| t.album.as_deref() == Some(title))
            .filter(|t| owner.is_none_or(|o| Self::artist_matches_owner(&t.artist, o)))
            .find_map(|t| t.album_id.clone())
    }

    /// Live `track_no`-ordered tracklist when fetched (None when
    /// absent): the view reads this; PLAY and warming read
    /// [`Self::album_display_tracks`].
    pub(crate) fn album_live_tracks(&self, route_id: &str) -> Option<Vec<Track>> {
        let browse = self.album_browse_id(route_id)?;
        let ids = self.album_live.get(&browse)?;
        let live: Vec<Track> = ids.iter().filter_map(|id| self.find_track(id)).collect();
        (!live.is_empty()).then_some(live)
    }

    /// Displayed album songs: live `track_no`-ordered tracklist when
    /// fetched (keyed by album browse id), else the catalog fallback
    /// (alphabetical).
    pub(crate) fn album_display_tracks(&self, route_id: &str) -> Vec<Track> {
        if let Some(live) = self.album_live_tracks(route_id) {
            return live;
        }
        self.album_tracks(route_id)
    }

    /// Capped detail-cache insert (live lists): past 64 keys the
    /// oldest goes (detail pages are small, so this bounds long
    /// sessions without LRU machinery). Returns the evicted key, if
    /// any, so paired sets (see `artist_full`) can drop it too.
    pub(crate) fn capped_detail_insert(
        map: &mut HashMap<String, Vec<String>>,
        order: &mut Vec<String>,
        key: String,
        value: Vec<String>,
    ) -> Option<String> {
        use std::collections::hash_map::Entry;
        match map.entry(key) {
            Entry::Occupied(mut slot) => {
                slot.insert(value);
                None
            }
            Entry::Vacant(slot) => {
                order.push(slot.key().clone());
                slot.insert(value);
                let mut evicted = None;
                while order.len() > 64 {
                    let old = order.remove(0);
                    map.remove(&old);
                    evicted = Some(old);
                }
                evicted
            }
        }
    }

    /// Alias insert (route/title → browse id): latest wins so a
    /// corrected browse id repairs a stale one in-session. Skips
    /// blank keys (a blank upstream name must never resolve).
    /// Recorded only at fetch launch (fresh context), never on
    /// arrival, so a late response for a same-titled page cannot
    /// poison lookups for the page being viewed. Plain `HashMap`
    /// insert: aliases are tiny strings, capped only by distinct
    /// pages visited.
    /// Parse the saved library album ids (see [`ALBUM_LINKS_PREF`]):
    /// only synthetic routes with a shareable album id survive, so a
    /// corrupt or foreign entry never feeds a bad link.
    pub(crate) fn parse_album_links(raw: &str) -> Vec<(String, String)> {
        serde_json::from_str::<Vec<(String, String)>>(raw)
            .unwrap_or_default()
            .into_iter()
            .filter(|(route, id)| {
                route.starts_with("ax-") && yutu_core::share::album_link(id).is_some()
            })
            .collect()
    }

    /// Save a library album's looked-up id (newest last, capped).
    pub(crate) fn remember_album_link(&self, route: &str, browse: &str) {
        if !route.starts_with("ax-") || yutu_core::share::album_link(browse).is_none() {
            return;
        }
        let Ok(store) = yutu_core::LibraryStore::open(&self.library_path) else {
            return;
        };
        let mut links = store
            .get_pref(ALBUM_LINKS_PREF)
            .unwrap_or(None)
            .map(|raw| Self::parse_album_links(&raw))
            .unwrap_or_default();
        links.retain(|(r, _)| r != route);
        links.push((route.to_string(), browse.to_string()));
        let excess = links.len().saturating_sub(ALBUM_LINKS_CAP);
        links.drain(..excess);
        if let Ok(raw) = serde_json::to_string(&links) {
            let _ = store.set_pref(ALBUM_LINKS_PREF, &raw);
        }
    }

    pub(crate) fn alias_insert(map: &mut HashMap<String, String>, key: String, value: String) {
        if !key.trim().is_empty() && !value.trim().is_empty() {
            map.insert(key, value);
        }
    }

    /// True while the live artist list is still on its way (fetch or
    /// resolve in flight, nothing cached): the view shows a loading
    /// row instead of the stale catalog fallback, so the page never
    /// flashes two versions. Offline and failed fetches never set the
    /// markers, so they fall straight through to the catalog.
    pub(crate) fn artist_list_pending(&self, route_id: &str) -> bool {
        if self.artist_live_tracks(route_id).is_some() {
            return false;
        }
        let loading = self
            .artist_channel_id(route_id)
            .is_some_and(|c| self.artist_loading.as_deref() == Some(c.as_str()));
        loading || self.artist_resolving.as_deref() == Some(route_id)
    }

    /// Same rule for album tracklists (see [`Self::artist_list_pending`]).
    pub(crate) fn album_list_pending(&self, route_id: &str) -> bool {
        if self.album_live_tracks(route_id).is_some() {
            return false;
        }
        let loading = self
            .album_browse_id(route_id)
            .is_some_and(|b| self.album_loading.as_deref() == Some(b.as_str()));
        loading || self.album_resolving.as_deref() == Some(route_id)
    }

    /// True when the current route is the detail page whose browse id
    /// is `browse` (artist pages match channel ids, album pages album
    /// ids): arrival statuses must not leak onto pages already left.
    pub(crate) fn route_shows_browse(&self, browse: &str, artist: bool) -> bool {
        match &self.route {
            Route::Artist(rid) | Route::ArtistSongs(rid) if artist => {
                self.artist_channel_id(rid).as_deref() == Some(browse)
            }
            Route::Album(rid) if !artist => self.album_browse_id(rid).as_deref() == Some(browse),
            _ => false,
        }
    }

    /// Merge live detail tracks into the catalog without clobbering:
    /// existing art, durations, albums, and counts survive non-empty
    /// live fields; live values fill only blanks. Memory-first, then a
    /// blank-preserving SQLite write-through (titles for brand-new ids
    /// survive restarts; the `tracks` table carries no plays column, so
    /// counts themselves re-fetch on revisit). Returns the
    /// server-ordered ids for the view.
    pub(crate) fn merge_live_tracks(&mut self, tracks: Vec<Track>) -> Vec<String> {
        let ids: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
        for t in tracks {
            match self.catalog.get_mut(&t.id) {
                Some(existing) => {
                    if existing.thumbnail_url.is_none() {
                        existing.thumbnail_url = t.thumbnail_url.clone();
                    }
                    if existing.thumbnail_large_url.is_none() {
                        existing.thumbnail_large_url = t.thumbnail_large_url.clone();
                    }
                    if existing.duration_secs == 0 {
                        existing.duration_secs = t.duration_secs;
                    }
                    if existing.plays.is_none() {
                        existing.plays = t.plays.clone();
                    }
                    if existing.album_id.is_none()
                        && (existing.album.is_none() || existing.album == t.album)
                    {
                        existing.album_id = t.album_id.clone();
                    }
                    if existing.album.is_none() {
                        existing.album = t.album.clone();
                    }
                }
                None => {
                    self.catalog.insert(t.id.clone(), t);
                }
            }
        }
        // Write-through of the MERGED rows (never the raw live ones):
        // blank-preserving upsert, so stored art is safe and new ids
        // keep their titles across restarts.
        let merged: Vec<Track> = ids
            .iter()
            .filter_map(|id| self.catalog.get(id).cloned())
            .collect();
        self.cache_tracks(&merged);
        ids
    }

    /// Add an album's displayed tracklist to a playlist (Favorites =
    /// likes), in album order, skipping songs already there. The Add to
    /// playlist dialog stays open (multi-add, like songs). Server syncs
    /// chain one after another so the server keeps the album order.
    pub(crate) fn add_album_to_playlist(
        &mut self,
        playlist_id: &str,
        album_id: &str,
    ) -> iced::Task<Message> {
        let title = self.resolve_album_title(album_id);
        let tracks = self.album_display_tracks(album_id);
        if tracks.is_empty() {
            // Tracklist still on its way (instant menus): the add waits
            // for it, or says why it cannot run.
            return self.album_menu_action(
                album_id.to_string(),
                AlbumMenuAction::AddToPlaylist(playlist_id.to_string()),
                true,
            );
        }
        self.add_tracks_to_playlist(playlist_id, &title, tracks)
    }

    /// Add every song of a source (album or another playlist, titled
    /// `title`) to a playlist, skipping songs it already holds.
    pub(crate) fn add_tracks_to_playlist(
        &mut self,
        playlist_id: &str,
        title: &str,
        tracks: Vec<Track>,
    ) -> iced::Task<Message> {
        let tracks: Vec<Track> = tracks
            .iter()
            .map(|t| self.resolve_for_play_mem(t))
            .collect();
        let playlist_id = yutu_core::canonical_playlist_id(playlist_id);
        let mut syncs: Vec<iced::Task<Message>> = Vec::new();
        let list_title;
        let mut added = 0usize;
        if playlist_id == Self::FAVORITES_ID {
            list_title = self
                .find_playlist(Self::FAVORITES_ID)
                .map(|p| p.title)
                .unwrap_or_default();
            for t in &tracks {
                if self.liked.contains(&t.id) {
                    continue;
                }
                self.like_id(&t.id);
                self.persist_like_track(t, true);
                self.record_pending("like", None, Some(&t.id), None);
                syncs.push(Self::like_sync_task(t.id.clone(), true));
                added += 1;
            }
        } else {
            let Some(i) = self.user_playlists.iter().position(|p| p.id == playlist_id) else {
                self.status = self.language.playlist_readonly(&playlist_id);
                return iced::Task::none();
            };
            list_title = self.user_playlists[i].title.clone();
            let server = Self::is_server_playlist(&playlist_id);
            for t in &tracks {
                if self.user_playlists[i].tracks.iter().any(|x| x.id == t.id) {
                    continue;
                }
                self.user_playlists[i].tracks.push(t.clone());
                self.persist_playlist_added(&playlist_id, t);
                if server {
                    self.record_pending("add", Some(&playlist_id), Some(&t.id), None);
                }
                syncs.push(Self::playlist_add_sync_task(
                    playlist_id.clone(),
                    t.id.clone(),
                ));
                added += 1;
            }
            if added > 0 {
                self.refresh_playlist_added(&playlist_id);
            }
        }
        self.status = if added == 0 {
            self.language.already_in_playlist(title, &list_title)
        } else {
            self.language
                .album_added_to_playlist(title, &list_title, added)
        };
        self.publish_mpris();
        syncs
            .into_iter()
            .reduce(|chain, next| chain.chain(next))
            .unwrap_or_else(iced::Task::none)
    }

    /// True when every song of the album is already in the playlist
    /// (the Add to playlist dialog reads Added).
    pub(crate) fn album_in_playlist(&self, playlist_id: &str, tracks: &[Track]) -> bool {
        !tracks.is_empty() && tracks.iter().all(|t| self.playlist_has(playlist_id, &t.id))
    }

    /// Album tracklist art wins over whatever the catalog holds (a
    /// song id shared with a music video keeps the video frame from
    /// search otherwise): rows, queue, and player all read catalog art.
    /// Runs before [`Self::merge_live_tracks`], whose write-through
    /// then persists the cover.
    pub(crate) fn adopt_album_art(&mut self, tracks: &[Track]) {
        for t in tracks {
            if t.thumbnail_url.is_none() {
                continue;
            }
            if let Some(existing) = self.catalog.get_mut(&t.id) {
                existing.thumbnail_url = t.thumbnail_url.clone();
                existing.thumbnail_large_url = t.thumbnail_large_url.clone();
            }
        }
    }

    /// Album header cover (180px): hires of the first track thumb, else
    /// the album thumb. Shared by the album view and `OpenAlbum` warming
    /// so the key never drifts (row slots only warm row rasters now).
    /// Playlist header cover source: the first song (catalog copy when
    /// known, for fresher art), same pick as the Home card.
    pub(crate) fn playlist_cover_track(&self, id: &str) -> Option<Track> {
        let p = self.find_playlist(id)?;
        let first = p.tracks.first()?;
        Some(self.find_track(&first.id).unwrap_or_else(|| first.clone()))
    }

    /// Album page cover, same rule as the search card: the album's
    /// own art first, then the official tracklist's songs, then the
    /// library's (songs before music videos, whose thumbnails are
    /// video frames).
    pub(crate) fn album_header_cover(&self, id: &str) -> Option<String> {
        self.album_search_hit(id)
            .and_then(|a| a.thumbnail_url.clone())
            .or_else(|| {
                self.album_live_tracks(id)
                    .and_then(|live| Self::album_art_from_tracks(&live))
            })
            .or_else(|| Self::album_art_from_tracks(&self.album_tracks(id)))
            .map(|u| yutu_core::hires_thumb_url(&u, 544))
    }

    /// Searched album matching an album route: the exact id, else the
    /// title, restricted to the route's artist when it names one.
    pub(crate) fn album_search_hit(&self, route_id: &str) -> Option<&Album> {
        if let Some(a) = self.album_hit(route_id) {
            return Some(a);
        }
        let title = self.resolve_album_title(route_id);
        let owner = self.album_owner(route_id);
        self.page_albums
            .iter()
            .find(|a| a.title == title && owner.as_deref().is_none_or(|o| a.artist == o))
    }

    /// Display label for a search-result playlist id (title when known).
    pub(crate) fn search_playlist_label(&self, id: &str) -> String {
        self.remote_playlist_hit(id)
            .map(|p| p.title)
            .unwrap_or_else(|| id.to_string())
    }

    /// Search-result playlist metadata: the copy captured on open
    /// first (survives new searches), then either result list.
    pub(crate) fn remote_playlist_hit(&self, id: &str) -> Option<PlaylistHit> {
        self.remote_playlist_meta
            .get(id)
            .or_else(|| self.results.playlists.iter().find(|p| p.id == id))
            .or_else(|| self.all_results.playlists.iter().find(|p| p.id == id))
            .cloned()
    }

    /// Fetched tracks of a search-result playlist page, server order
    /// (empty until the live fetch lands).
    pub(crate) fn remote_playlist_tracks(&self, id: &str) -> Vec<Track> {
        self.remote_playlist_live
            .get(id)
            .map(|ids| ids.iter().filter_map(|i| self.find_track(i)).collect())
            .unwrap_or_default()
    }

    /// Search-result playlist page header cover (hires hit art).
    pub(crate) fn remote_playlist_cover(&self, id: &str) -> Option<String> {
        self.remote_playlist_hit(id)
            .and_then(|p| p.thumbnail_url)
            .map(|u| yutu_core::hires_thumb_url(&u, 544))
    }

    /// Library id of a remote playlist id when it is in the user's
    /// library (either id form, `VL` or not): `LM` is Favorites.
    pub(crate) fn library_playlist_id(&self, id: &str) -> Option<String> {
        let canon = yutu_core::canonical_playlist_id(id);
        if canon == "LM" {
            return Some(Self::FAVORITES_ID.to_string());
        }
        self.user_playlists
            .iter()
            .any(|p| p.id == canon)
            .then_some(canon)
    }

    /// Open a search-result playlist on its own page: capture the hit
    /// metadata, then fetch the tracklist live (once per session per
    /// id; the cache is capped like album lists).
    pub(crate) fn open_search_playlist(&mut self, id: String) -> iced::Task<Message> {
        self.close_menu();
        // One of the user's own playlists (found by search, a pasted
        // link, an artist shelf...) opens its library page, actions
        // and all, exactly like a sidebar click.
        if let Some(own) = self.library_playlist_id(&id) {
            return self.update(Message::OpenPlaylist(own));
        }
        #[cfg(feature = "innertube")]
        let known = self.remote_playlist_live.contains_key(&id);
        self.seed_saved_playlist(&id);
        if let Some(hit) = self.remote_playlist_hit(&id) {
            self.remote_playlist_meta.insert(id.clone(), hit);
        }
        self.go(Route::RemotePlaylist(id.clone()));
        self.publish_mpris();
        let mut tasks = vec![self.ensure_visible_tasks()];
        if let Some(url) = self.remote_playlist_cover(&id) {
            tasks.extend(self.artwork_tasks_for_urls(&[url]));
        }
        #[cfg(feature = "innertube")]
        {
            if !known && self.remote_playlist_loading.as_deref() != Some(id.as_str()) {
                self.remote_playlist_loading = Some(id.clone());
                tasks.push(Self::remote_playlist_task(id));
            }
        }
        #[cfg(not(feature = "innertube"))]
        {
            self.status = self.language.needs_innertube_playlists();
        }
        iced::Task::batch(tasks)
    }

    /// Store a landed public playlist tracklist (page or menu fetch):
    /// status lines only for the page being watched.
    pub(crate) fn remote_playlist_loaded(
        &mut self,
        id: String,
        result: Result<Vec<Track>, String>,
        watching: bool,
    ) -> iced::Task<Message> {
        match result {
            Ok(tracks) => {
                let ids = self.merge_live_tracks(tracks);
                if ids.is_empty() {
                    if self.route == Route::RemotePlaylist(id.clone()) {
                        let label = self.search_playlist_label(&id);
                        self.status = self.language.playlist_nothing_playable(&label);
                    }
                } else {
                    self.refresh_saved_playlist(&id, &ids);
                    let _ = Self::capped_detail_insert(
                        &mut self.remote_playlist_live,
                        &mut self.remote_playlist_live_order,
                        id.clone(),
                        ids,
                    );
                    if self.route == Route::RemotePlaylist(id) {
                        return self.ensure_visible_tasks();
                    }
                }
            }
            Err(e) => {
                yutu_core::app_log::warn(
                    "live-detail",
                    format_args!("playlist tracklist failed: {id} ({e})"),
                );
                if watching && self.route == Route::RemotePlaylist(id) {
                    self.status = self.failure_line(self.language.fail_live_playlist(), &e);
                }
            }
        }
        iced::Task::none()
    }

    /// Play one search-result playlist: fetch its tracks live first
    /// (`shuffle` shuffles the fresh queue like hero actions).
    pub(crate) fn play_search_playlist(
        &mut self,
        id: String,
        shuffle: bool,
    ) -> iced::Task<Message> {
        self.close_menu();
        // Already fetched (its page was opened): play straight away.
        let cached = self.remote_playlist_tracks(&id);
        if !cached.is_empty() {
            let label = self.search_playlist_label(&id);
            let label = self.language.playlist_queue_label(&label);
            return self.play_fresh_playlist(cached, &label, shuffle);
        }
        #[cfg(feature = "innertube")]
        {
            let label = self.search_playlist_label(&id);
            let kind = if shuffle {
                PendingKind::PlaylistShuffled
            } else {
                PendingKind::Playlist
            };
            self.begin_pending(kind, &id, true);
            self.status = self.language.loading_playlist(&label);
            self.publish_mpris();
            Self::search_playlist_task(id, label, shuffle)
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = (id, shuffle);
            self.status = self.language.needs_innertube_playlists();
            self.publish_mpris();
            iced::Task::none()
        }
    }

    /// Hover expand/collapse of the side panels for a cursor at `p`
    /// (latched hysteresis: expand on rail/edge entry, stay open inside
    /// panel + grace, collapse only outside).
    pub(crate) fn hover_latch(&mut self, p: iced::Point) {
        // Fullscreen Now Playing has no panels to expand.
        if self.np_fs_anim > 0.0 {
            return;
        }
        // Modal freeze: hover latch never glides behind menus
        // or dialogs.
        let modal = self.modal_freeze();
        // Latched hover hysteresis: expand on rail/edge entry, stay
        // open anywhere inside panel + grace, collapse only outside.
        // Y-gated above the player zone so the bottom strip never
        // expands the rails.
        let above_player = !self.in_player_zone(p.y);
        // Hover expand runs on the rails only: Narrow has no
        // rail (header buttons open its drawers), and overlay
        // modes ignore the pin.
        let mode = self.layout();
        let hover_mode = mode != LayoutMode::Narrow;
        // Measured against the width each panel is opening to, so
        // a fast cursor never outruns the glide; mirrored when the
        // theme swaps the panels' sides.
        if (!self.sidebar_pinned || mode.panels_overlay()) && hover_mode && !modal {
            if let Some(open) = self.edge_latch(true, p.x, above_player) {
                self.sidebar_latched = open;
            }
        }
        if (!self.right_pinned || mode.panels_overlay()) && hover_mode && !modal {
            if let Some(open) = self.edge_latch(false, p.x, above_player) {
                // A held queue drag keeps the panel open wherever the
                // cursor goes (edge auto-scroll, trackpad slips); the
                // release re-checks (see `update`).
                if open || self.drag.is_none() {
                    self.right_latched = open;
                }
            }
        }
    }

    /// Iced entry point: dispatch the message, then let the mini
    /// player's synced ticker notice a changed current line (the
    /// position moves in many handlers; one place catches them all).
    pub fn update(&mut self, message: Message) -> iced::Task<Message> {
        let dragging = self.drag.is_some();
        // A menu opened over the search popup: an action picked from it
        // closes the popup too; a plain dismiss (scrim, Esc, side
        // buttons) leaves the popup open.
        let menu_over_popup = self.show_suggest && self.any_menu_open();
        let dismiss = matches!(
            message,
            Message::CloseContext | Message::NavBack | Message::NavForward
        );
        if !matches!(message, Message::ImageSweep) {
            self.image_sweep.touch();
        }
        let mut task = self.dispatch(message);
        if menu_over_popup && !dismiss && !self.any_menu_open() {
            self.show_suggest = false;
            self.suggest_idx = None;
        }
        let verse_was = self.verse_at.clone();
        self.verse_sync();
        // The drawer scroll follows on the same update the highlight
        // moves: the position also advances outside the 500ms Tick (the
        // karaoke frame clock), and waiting for the Tick left the scroll
        // trailing the highlight, then catching up in a jump.
        if self.verse_at != verse_was {
            task = iced::Task::batch([task, self.lyric_follow_task()]);
        }
        // The spectrum analyzer runs only while the Winamp skin shows it.
        if let Some(audio) = &self.audio {
            audio.set_meter(self.mini.is_some_and(|m| m.classic) && self.classic.is_some());
        }
        // Follow the current song with its music video (drop a stale
        // one, look up / buffer the new one while it could be seen).
        let video = self.video_after_update();
        task = iced::Task::batch([task, video]);
        // An open info dialog starts the read it waits on once its id
        // (album browse id, artist channel) is known.
        if let Some(fetch) = self.info_sync() {
            task = iced::Task::batch([task, fetch]);
        }
        // Now Playing tabs follow the song (and fetch what the open tab
        // shows while Now Playing is up).
        if let Some(fetch) = self.np_tabs_sync() {
            task = iced::Task::batch([task, fetch]);
        }
        // Autoplay keeps a tail after whatever the queue now ends with.
        if let Some(fetch) = self.autoplay_sync() {
            task = iced::Task::batch([task, fetch]);
        }
        // Fullscreen belongs to Now Playing: whatever closed the drawer
        // (navigation, the chevron, a control command) leaves it too.
        if self.np_fullscreen && !self.drawer_open {
            task = iced::Task::batch([task, self.set_np_fullscreen(false)]);
        }
        task = iced::Task::batch([task, self.sync_np_window()]);
        // macOS: the traffic lights follow the left panel's edge.
        #[cfg(target_os = "macos")]
        if let Some(place) = self.traffic_lights_sync() {
            task = iced::Task::batch([task, place]);
        }
        // Windows: the backdrop follows the pick and light/dark mode.
        if let Some(ask) = self.backdrop_sync() {
            task = iced::Task::batch([task, ask]);
        }
        // Fullscreen playback keeps the screen on (the sleep guard
        // combines this with the playing state on its own thread).
        yutu_desktop::sleep_guard::set_fullscreen(self.np_fullscreen || self.video.fullscreen);
        // A queue drag held the hover-expanded panel open: once it ends
        // (release, cancel), the panel follows the cursor again.
        if dragging && self.drag.is_none() {
            if let Some(p) = self.cursor {
                self.hover_latch(p);
            }
        }
        if let Some(y) = self.body_scroll_to.take() {
            task = iced::Task::batch([task, Self::body_scroll_task(y)]);
        }
        // Lyrics land in many handlers; one place starts romaji jobs.
        if let Some(romaji) = self.romaji_job_task() {
            task = iced::Task::batch([task, romaji]);
        }
        // Same for translations of the lyrics on screen.
        if let Some(translate) = self.translate_job_task() {
            task = iced::Task::batch([task, translate]);
        }
        match self.queue_scroll_restore() {
            Some(restore) => iced::Task::batch([task, restore]),
            None => task,
        }
    }

    /// Dispatcher: actions with async follow-ups (scrobble submits) return
    /// their task directly; everything else goes through `update_sync`.
    /// MPRIS state is published on every path that returns here.
    pub(crate) fn dispatch(&mut self, message: Message) -> iced::Task<Message> {
        match message {
            Message::Control(call) => {
                let task = self.control(call);
                self.publish_mpris();
                task
            }
            #[cfg(feature = "cast")]
            Message::Cast(msg) => {
                let task = self.update_cast(msg);
                self.publish_mpris();
                task
            }
            Message::Video(msg) => self.update_video(msg),
            #[cfg(feature = "recognize")]
            Message::Recognize(msg) => self.update_recognize(msg),
            Message::Info(msg) => self.update_info(msg),
            Message::NpTabs(msg) => self.update_np_tabs(msg),
            Message::Translate(msg) => self.update_translate(msg),
            Message::Account(msg) => self.update_account(msg),
            Message::ConnectionProbed(reached) => self.on_connection_probed(reached),
            Message::Settings(msg) => self.update_settings(msg),
            Message::Key(key, modified, modifiers) => self.on_key(key, modified, modifiers),
            Message::Keybinds(msg) => self.update_keybinds(msg),
            Message::Save(msg) => self.update_save(msg),
            Message::Downloads(msg) => {
                let task = self.update_downloads(msg);
                self.publish_mpris();
                task
            }
            Message::Library(msg) => self.update_library(msg),
            Message::PlayTrack(i) => {
                self.show_suggest = false;
                let task = self.play_index(i);
                self.publish_mpris();
                task
            }
            Message::EnqueueTrack(id) => {
                self.show_suggest = false;
                self.close_menu();
                self.cancel_drag();
                let task = self.enqueue_track_task(&id);
                self.publish_mpris();
                task
            }
            Message::ScrobbleSubmitted { target, result } => {
                self.status = match &result {
                    Ok(()) => self.language.scrobbled_to(&target),
                    Err(e) => {
                        yutu_core::app_log::warn("yutu-scrobble", format!("{target}: {e}"));
                        self.failure_line(self.language.fail_scrobble_target(&target), e)
                    }
                };
                self.publish_mpris();
                iced::Task::none()
            }
            message => self.update_sync(message),
        }
    }
}
