//! yutu-ui downloads: songs, playlists and albums saved on this device.
//!
//! Rules:
//! - Rows live in the library database (`yutu_core::downloads`), files
//!   in `downloads/` beside it: `audio/<id>.<m4a|webm>`, `art/` for
//!   covers. Lyrics of every provider go to `lyrics_cache`, where a
//!   saved song's rows never expire.
//! - A song is wanted while it was downloaded by itself or is listed by
//!   a saved collection. One reconcile step does everything: wanted but
//!   missing songs download (two at a time), saved but unwanted ones
//!   are deleted. Unfinished work resumes on the next launch.
//! - A saved playlist follows its live list (new songs download, removed
//!   ones go), except to an empty one: a failed sync never wipes files.
//!   A list that left the library keeps its last known songs.
//! - A saved song always plays from its file, on every output. A missing
//!   or broken file falls back to streaming.
//! - "Downloaded" is a virtual playlist like Favorites: every saved
//!   song, shown while the setting is on and something is saved.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;
use yutu_core::{
    Album, LibraryStore, LyricsProvider, LyricsResult, OfflineCollection, OfflineKind,
    OfflineTrack, Playlist, PlaylistHit, Track,
};

/// Songs downloading at once.
const PARALLEL: usize = 2;
/// Wait after the 1st, 2nd, 3rd... failure of a song; the last repeats.
const RETRY_SECS: [u64; 4] = [30, 120, 900, 3600];
/// Lyrics never hold a finished song back longer than this.
const LYRICS_WAIT: Duration = Duration::from_secs(45);
/// Pref of the Downloaded playlist switch (on unless "0").
const SHOW_PREF: &str = "downloaded_playlist";

/// Lyrics found for a song, by provider.
type FoundLyrics = Vec<(LyricsProvider, LyricsResult)>;

#[derive(Debug, Clone)]
pub enum DownloadMsg {
    /// Save one song.
    Song(String),
    /// Forget a song saved by itself.
    RemoveSong(String),
    /// Forget a saved playlist or album (its collection id).
    RemoveCollection(String),
    /// The Downloaded playlist switch.
    ShowPlaylist(bool),
    /// A song's download ended: its file name and size.
    Landed {
        id: String,
        audio: Result<(String, u64), String>,
        lyrics: FoundLyrics,
    },
}

/// How much of a collection is on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SavedState {
    No,
    Saving { done: usize, total: usize },
    Saved,
}

pub(crate) struct Downloads {
    /// `downloads/` beside the library database.
    pub(crate) dir: PathBuf,
    rows: HashMap<String, OfflineTrack>,
    /// Songs with a file, oldest first.
    saved: Vec<String>,
    pub(crate) collections: Vec<OfflineCollection>,
    active: HashSet<String>,
    failed: HashMap<String, (usize, Instant)>,
    pub(crate) show_playlist: bool,
    /// Nothing left to fetch (no scan until something changes).
    settled: bool,
}

impl Downloads {
    pub(crate) fn new(library_path: &str) -> Self {
        let path = Path::new(library_path);
        // Another database in the same folder never shares files.
        let name = match path.file_stem().and_then(|s| s.to_str()) {
            Some("library") | None => "downloads".to_string(),
            Some(stem) => format!("{stem}-downloads"),
        };
        let dir = path.with_file_name(name);
        Self {
            dir,
            rows: HashMap::new(),
            saved: Vec::new(),
            collections: Vec::new(),
            active: HashSet::new(),
            failed: HashMap::new(),
            show_playlist: true,
            settled: true,
        }
    }

    fn audio_dir(&self) -> PathBuf {
        self.dir.join("audio")
    }

    /// Songs that should be on this device, in download order.
    fn wanted(&self) -> Vec<&str> {
        let mut singles: Vec<&OfflineTrack> = self.rows.values().filter(|r| r.single).collect();
        singles.sort_by(|a, b| (a.saved_at, &a.id).cmp(&(b.saved_at, &b.id)));
        let mut seen: HashSet<&str> = HashSet::new();
        singles
            .into_iter()
            .map(|r| r.id.as_str())
            .chain(
                self.collections
                    .iter()
                    .flat_map(|c| c.track_ids.iter().map(String::as_str)),
            )
            .filter(|id| seen.insert(id))
            .collect()
    }

    pub(crate) fn is_saved(&self, id: &str) -> bool {
        self.rows.get(id).is_some_and(|r| !r.file.is_empty())
    }

    /// Saved, or on its way by its own request.
    pub(crate) fn has_song(&self, id: &str) -> bool {
        self.rows.contains_key(id)
    }

    pub(crate) fn saved_ids(&self) -> &[String] {
        &self.saved
    }

    pub(crate) fn collection(&self, id: &str) -> Option<&OfflineCollection> {
        self.collections.iter().find(|c| c.id == id)
    }

    pub(crate) fn state(&self, id: &str) -> SavedState {
        let Some(c) = self.collection(id) else {
            return SavedState::No;
        };
        let ids: HashSet<&str> = c.track_ids.iter().map(String::as_str).collect();
        let done = ids.iter().filter(|id| self.is_saved(id)).count();
        if done == ids.len() {
            SavedState::Saved
        } else {
            SavedState::Saving {
                done,
                total: ids.len(),
            }
        }
    }

    fn cooling(&self, id: &str, now: Instant) -> bool {
        self.failed.get(id).is_some_and(|(tries, at)| {
            let wait = RETRY_SECS[tries.saturating_sub(1).min(RETRY_SECS.len() - 1)];
            now.saturating_duration_since(*at).as_secs() < wait
        })
    }
}

/// Container by its first bytes: only what the resolver hands out.
fn audio_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.get(4..8) == Some(b"ftyp") {
        Some("m4a")
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("webm")
    } else {
        None
    }
}

/// Write a song into `dir` (whole or not at all): file name and size.
fn store_audio(dir: &Path, id: &str, bytes: &[u8]) -> Result<(String, u64), String> {
    let ext = audio_ext(bytes).ok_or("the server sent no audio")?;
    let name = format!("{}.{ext}", sanitize_filename(id));
    let part = dir.join(format!("{name}.part"));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, dir.join(&name))
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&part);
        e.to_string()
    })?;
    Ok((name, bytes.len() as u64))
}

/// Audio, covers and lyrics of one song, fetched together.
async fn fetch_song(
    audio_dir: PathBuf,
    art_dir: String,
    track: Track,
    art_urls: Vec<String>,
    providers: Vec<LyricsProvider>,
) -> (Result<(String, u64), String>, FoundLyrics) {
    let id = track.id.clone();
    let audio = async {
        let wait = Duration::from_secs(RESOLVE_BYTES_TIMEOUT_SECS);
        let bytes = tokio::time::timeout(wait, resolve_and_fetch(&id))
            .await
            .map_err(|_| "timed out".to_string())??;
        let id = id.clone();
        tokio::task::spawn_blocking(move || store_audio(&audio_dir, &id, &bytes))
            .await
            .map_err(|e| e.to_string())?
    };
    let (audio, (), lyrics) = tokio::join!(
        audio,
        fetch_art(art_dir, art_urls),
        fetch_lyrics(track, providers)
    );
    (audio, lyrics)
}

/// Covers into the downloads' own folder (best effort).
async fn fetch_art(dir: String, urls: Vec<String>) {
    for url in urls {
        if saved_artwork_in(&dir, &url).is_some() {
            continue;
        }
        if let Ok(bytes) = yutu_player::fetch_bytes(&url).await {
            if bytes.len() > 512 {
                save_artwork_in(&dir, &url, &bytes);
            }
        }
    }
}

async fn fetch_lyrics(track: Track, providers: Vec<LyricsProvider>) -> FoundLyrics {
    let mut found = Vec::new();
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    for provider in providers {
        let read = AppState::read_lyrics(&track, provider);
        if let Ok(Ok(lyrics)) = tokio::time::timeout(LYRICS_WAIT, read).await {
            found.push((provider, lyrics));
        }
    }
    #[cfg(not(any(feature = "lyrics", feature = "innertube")))]
    let _ = (&mut found, track, providers, LYRICS_WAIT);
    found
}

impl AppState {
    /// Virtual Downloaded playlist id (never stored, like Favorites).
    pub(crate) const DOWNLOADED_ID: &'static str = "__downloaded";
    pub(crate) const DOWNLOADED_TITLE: &'static str = "Downloaded";

    /// A built-in list: no rename, delete, sync or manual adds.
    pub(crate) fn is_builtin_playlist(id: &str) -> bool {
        id == Self::FAVORITES_ID || id == Self::DOWNLOADED_ID
    }

    pub(crate) fn update_downloads(&mut self, msg: DownloadMsg) -> iced::Task<Message> {
        match msg {
            DownloadMsg::Song(id) => {
                self.close_menu();
                self.download_song(&id)
            }
            DownloadMsg::RemoveSong(id) => {
                self.close_menu();
                self.remove_song_download(&id);
                iced::Task::none()
            }
            DownloadMsg::RemoveCollection(id) => {
                self.close_menu();
                self.remove_collection_download(&id);
                iced::Task::none()
            }
            DownloadMsg::ShowPlaylist(on) => {
                self.downloads.show_playlist = on;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref(SHOW_PREF, if on { "1" } else { "0" });
                }
                iced::Task::none()
            }
            DownloadMsg::Landed { id, audio, lyrics } => self.download_landed(id, audio, lyrics),
        }
    }

    /// Read what is saved (startup, after the catalog seed). Rows whose
    /// file is gone download again; files no row knows are deleted.
    pub(crate) fn load_downloads(&mut self) {
        let Ok(store) = LibraryStore::open(&self.library_path) else {
            return;
        };
        self.downloads.show_playlist =
            store.get_pref(SHOW_PREF).unwrap_or(None).as_deref() != Some("0");
        let (Ok(rows), Ok(collections)) = (store.offline_tracks(), store.offline_collections())
        else {
            return;
        };
        let dir = self.downloads.audio_dir();
        let mut on_disk: HashSet<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .collect();
        let d = &mut self.downloads;
        for mut row in rows {
            if !row.file.is_empty() && !on_disk.remove(&row.file) {
                row.file.clear();
                row.bytes = 0;
            }
            if !row.file.is_empty() {
                d.saved.push(row.id.clone());
            }
            d.rows.insert(row.id.clone(), row);
        }
        d.collections = collections;
        d.settled = false;
        for orphan in on_disk {
            let _ = std::fs::remove_file(dir.join(orphan));
        }
        self.drop_unwanted_downloads();
        for c in self.downloads.collections.clone() {
            self.register_saved_collection(&c);
        }
    }

    /// Albums and public playlists open from their saved details.
    fn register_saved_collection(&mut self, c: &OfflineCollection) {
        match c.kind {
            OfflineKind::Album => {
                self.album_meta.entry(c.id.clone()).or_insert(Album {
                    id: c.id.clone(),
                    title: c.title.clone(),
                    artist: c.subtitle.clone(),
                    year: None,
                    thumbnail_url: c.art_url.clone(),
                });
            }
            OfflineKind::Playlist | OfflineKind::Public => {
                if self.find_playlist(&c.id).is_none() {
                    self.remote_playlist_meta
                        .entry(c.id.clone())
                        .or_insert(PlaylistHit {
                            id: c.id.clone(),
                            title: c.title.clone(),
                            author: c.subtitle.clone(),
                            detail: String::new(),
                            thumbnail_url: c.art_url.clone(),
                        });
                }
            }
        }
    }

    /// The saved songs of an album page, before any fetch.
    pub(crate) fn seed_saved_album(&mut self, route: &str) {
        let Some(browse) = self.album_browse_id(route) else {
            return;
        };
        if self.album_live.contains_key(&browse) {
            return;
        }
        if let Some(ids) = self.downloads.collection(&browse).map(|c| &c.track_ids) {
            let ids = ids.clone();
            let _ = Self::capped_detail_insert(
                &mut self.album_live,
                &mut self.album_live_order,
                browse,
                ids,
            );
        }
    }

    /// The saved songs of a public playlist page. The page still fetches
    /// the live list, which then takes over.
    pub(crate) fn seed_saved_playlist(&mut self, id: &str) {
        let key = yutu_core::canonical_playlist_id(id);
        let Some(c) = self.downloads.collection(&key).cloned() else {
            return;
        };
        self.register_saved_collection(&c);
        if !self.remote_playlist_live.contains_key(id) {
            let _ = Self::capped_detail_insert(
                &mut self.remote_playlist_live,
                &mut self.remote_playlist_live_order,
                id.to_string(),
                c.track_ids,
            );
        }
    }

    /// Every saved song, oldest first (the Downloaded playlist's rows).
    pub(crate) fn downloaded_tracks(&self) -> Vec<Track> {
        self.downloads
            .saved
            .iter()
            .filter_map(|id| self.find_track(id))
            .collect()
    }

    /// The Downloaded playlist shows in lists: switched on, not empty.
    pub(crate) fn downloaded_listed(&self) -> bool {
        self.downloads.show_playlist && !self.downloads.saved.is_empty()
    }

    fn download_song(&mut self, id: &str) -> iced::Task<Message> {
        let Some(track) = self.find_track(id) else {
            return self.unknown_track_task(id);
        };
        self.cache_tracks(std::slice::from_ref(&track));
        let row = self
            .downloads
            .rows
            .entry(id.to_string())
            .or_insert(OfflineTrack {
                id: id.to_string(),
                file: String::new(),
                bytes: 0,
                saved_at: now_unix(),
                single: true,
            });
        row.single = true;
        let row = row.clone();
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.save_offline_track(&row);
        }
        self.downloads.failed.remove(id);
        self.downloads.settled = false;
        self.downloads_pump(Instant::now())
    }

    /// Save a playlist or album: its songs download, and it opens
    /// without a connection.
    pub(crate) fn download_collection(
        &mut self,
        id: String,
        kind: OfflineKind,
        (title, subtitle, art_url): (String, String, Option<String>),
        tracks: &[Track],
    ) -> iced::Task<Message> {
        self.cache_tracks(tracks);
        let c = OfflineCollection {
            id,
            kind,
            title,
            subtitle,
            art_url: art_url.clone(),
            track_ids: tracks.iter().map(|t| t.id.clone()).collect(),
            saved_at: now_unix(),
        };
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.save_offline_collection(&c);
        }
        for id in &c.track_ids {
            self.downloads.failed.remove(id);
        }
        match self
            .downloads
            .collections
            .iter_mut()
            .find(|old| old.id == c.id)
        {
            Some(old) => *old = c.clone(),
            None => self.downloads.collections.push(c.clone()),
        }
        self.register_saved_collection(&c);
        self.downloads.settled = false;
        let mut tasks = vec![self.downloads_pump(Instant::now())];
        if let Some(url) = art_url {
            let urls = vec![yutu_core::hires_thumb_url(&url, 544), url];
            tasks.push(iced::Task::perform(
                fetch_art(offline_art_dir(), urls),
                |()| Message::NoOp,
            ));
        }
        iced::Task::batch(tasks)
    }

    /// Save an own or public playlist whose songs are known.
    pub(crate) fn download_playlist(
        &mut self,
        id: &str,
        title: String,
        tracks: &[Track],
    ) -> iced::Task<Message> {
        let own = if id == Self::FAVORITES_ID {
            Some(id.to_string())
        } else {
            self.library_playlist_id(id)
        };
        let (kind, sub, art) = match &own {
            Some(_) => (OfflineKind::Playlist, String::new(), None),
            None => {
                let hit = self.remote_playlist_hit(id);
                (
                    OfflineKind::Public,
                    hit.as_ref().map(|h| h.author.clone()).unwrap_or_default(),
                    hit.and_then(|h| h.thumbnail_url),
                )
            }
        };
        let id = own.unwrap_or_else(|| yutu_core::canonical_playlist_id(id));
        self.download_collection(id, kind, (title, sub, art), tracks)
    }

    /// Save an album whose songs are known.
    pub(crate) fn download_album(&mut self, route: &str, tracks: &[Track]) -> iced::Task<Message> {
        let (title, artist, _) = self.album_menu_info(route);
        let art = self.album_menu_cover(route);
        self.download_collection(
            self.album_download_id(route),
            OfflineKind::Album,
            (title, artist, art),
            tracks,
        )
    }

    /// Collection id of an album route: its browse id once known.
    pub(crate) fn album_download_id(&self, route: &str) -> String {
        self.album_browse_id(route)
            .unwrap_or_else(|| route.to_string())
    }

    /// Collection id of an own or public playlist id.
    pub(crate) fn playlist_download_id(&self, id: &str) -> String {
        if Self::is_builtin_playlist(id) {
            return id.to_string();
        }
        yutu_core::canonical_playlist_id(id)
    }

    fn remove_song_download(&mut self, id: &str) {
        let owner = self
            .downloads
            .collections
            .iter()
            .find(|c| c.track_ids.iter().any(|t| t == id))
            .map(|c| c.title.clone());
        if let Some(row) = self.downloads.rows.get_mut(id) {
            row.single = false;
            let row = row.clone();
            if let Ok(store) = LibraryStore::open(&self.library_path) {
                let _ = store.save_offline_track(&row);
            }
        }
        // A saved playlist still needs it: say so instead of deleting a
        // file the next step would fetch again.
        if let Some(title) = owner {
            self.status = self.language.fail_remove_download(&title);
            self.publish_mpris();
        }
        self.drop_unwanted_downloads();
    }

    pub(crate) fn remove_collection_download(&mut self, id: &str) {
        let before = self.downloads.collections.len();
        let art: Vec<String> = self
            .downloads
            .collection(id)
            .and_then(|c| c.art_url.clone())
            .into_iter()
            .collect();
        self.downloads.collections.retain(|c| c.id != id);
        if self.downloads.collections.len() == before {
            return;
        }
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.forget_offline_collection(id);
        }
        self.drop_unwanted_downloads();
        self.drop_saved_art(art);
    }

    /// Delete the rows and files nothing wants anymore.
    fn drop_unwanted_downloads(&mut self) {
        let wanted: HashSet<String> = self
            .downloads
            .wanted()
            .into_iter()
            .map(str::to_string)
            .collect();
        let gone: Vec<String> = self
            .downloads
            .rows
            .keys()
            .filter(|id| !wanted.contains(*id))
            .cloned()
            .collect();
        self.downloads.failed.retain(|id, _| wanted.contains(id));
        if gone.is_empty() {
            return;
        }
        let dir = self.downloads.audio_dir();
        for id in &gone {
            if let Some(row) = self.downloads.rows.remove(id) {
                if !row.file.is_empty() {
                    // A file still open (Windows) goes at next launch.
                    let _ = std::fs::remove_file(dir.join(row.file));
                }
            }
        }
        let rows = &self.downloads.rows;
        self.downloads.saved.retain(|id| rows.contains_key(id));
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.forget_offline_tracks(&gone);
        }
        let art = gone
            .iter()
            .filter_map(|id| self.find_track(id))
            .flat_map(|t| self.saved_art_urls(&t))
            .collect();
        self.drop_saved_art(art);
    }

    /// Covers a saved song renders: its row raster and its large art.
    fn saved_art_urls(&self, t: &Track) -> Vec<String> {
        [self.art_url_for(t, ROW_ART), self.hero_art_for(t)]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Delete covers no other saved song or collection shows.
    fn drop_saved_art(&self, urls: Vec<String>) {
        if urls.is_empty() {
            return;
        }
        let mut kept: HashSet<String> = HashSet::new();
        for id in self.downloads.rows.keys() {
            if let Some(t) = self.find_track(id) {
                kept.extend(self.saved_art_urls(&t));
            }
        }
        for url in self
            .downloads
            .collections
            .iter()
            .filter_map(|c| c.art_url.as_deref())
        {
            kept.insert(yutu_core::hires_thumb_url(url, 544));
            kept.insert(url.to_string());
        }
        let dir = offline_art_dir();
        for url in urls {
            for url in [yutu_core::hires_thumb_url(&url, 544), url] {
                if !kept.contains(&url) {
                    if let Some(path) = saved_artwork_in(&dir, &url) {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
        }
    }

    /// Every Tick: saved playlists follow their live lists, then the
    /// next songs start.
    pub(crate) fn downloads_tick(&mut self, now: Instant) -> iced::Task<Message> {
        self.follow_live_playlists();
        self.downloads_pump(now)
    }

    fn follow_live_playlists(&mut self) {
        // Lists are half-read while an import runs.
        #[cfg(feature = "innertube")]
        if self.import_active || self.sync_active {
            return;
        }
        let mut changed: Vec<(usize, String, Vec<String>)> = Vec::new();
        for (i, c) in self.downloads.collections.iter().enumerate() {
            let (title, live): (&str, Vec<&String>) = if c.id == Self::FAVORITES_ID {
                let known = self.liked_order.iter();
                (
                    c.title.as_str(),
                    known.filter(|id| self.catalog.contains_key(*id)).collect(),
                )
            } else if let Some(p) = self
                .user_playlists
                .iter()
                .find(|p| c.kind != OfflineKind::Album && p.id == c.id)
            {
                (p.title.as_str(), p.tracks.iter().map(|t| &t.id).collect())
            } else {
                continue;
            };
            if live.is_empty() || (title == c.title && live.iter().copied().eq(&c.track_ids)) {
                continue;
            }
            let live = live.into_iter().cloned().collect();
            changed.push((i, title.to_string(), live));
        }
        if changed.is_empty() {
            return;
        }
        for (i, title, ids) in changed {
            self.downloads.collections[i].title = title;
            self.set_collection_songs(i, ids);
        }
        self.drop_unwanted_downloads();
    }

    fn set_collection_songs(&mut self, i: usize, ids: Vec<String>) {
        self.downloads.collections[i].track_ids = ids;
        self.downloads.settled = false;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.save_offline_collection(&self.downloads.collections[i]);
        }
    }

    /// A saved public playlist's page fetched its live list.
    pub(crate) fn refresh_saved_playlist(&mut self, id: &str, ids: &[String]) {
        let key = yutu_core::canonical_playlist_id(id);
        let at = self
            .downloads
            .collections
            .iter()
            .position(|c| c.id == key && c.kind == OfflineKind::Public);
        if let Some(i) = at {
            if !ids.is_empty() && self.downloads.collections[i].track_ids != ids {
                self.set_collection_songs(i, ids.to_vec());
                self.drop_unwanted_downloads();
            }
        }
    }

    /// A playlist changed id: its download follows it.
    #[cfg(feature = "innertube")]
    pub(crate) fn repoint_download(&mut self, old: &str, new: &str) {
        if self.downloads.collection(old).is_none() {
            return;
        }
        self.downloads.collections.retain(|c| c.id != new);
        for c in &mut self.downloads.collections {
            if c.id == old {
                c.id = new.to_string();
            }
        }
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.repoint_offline_collection(old, new);
        }
    }

    /// The device-only playlists were wiped (fresh import): so are
    /// their downloads. Local ids are reused, so none may stay behind.
    #[cfg(feature = "innertube")]
    pub(crate) fn drop_local_playlist_downloads(&mut self) {
        let local: Vec<String> = self
            .downloads
            .collections
            .iter()
            .filter(|c| c.kind == OfflineKind::Playlist)
            .filter(|c| !Self::is_builtin_playlist(&c.id) && !Self::is_server_playlist(&c.id))
            .map(|c| c.id.clone())
            .collect();
        for id in local {
            self.remove_collection_download(&id);
        }
    }

    /// Start the next missing songs, up to [`PARALLEL`] at once.
    fn downloads_pump(&mut self, now: Instant) -> iced::Task<Message> {
        if self.downloads.settled {
            return iced::Task::none();
        }
        let d = &self.downloads;
        let missing: Vec<String> = d
            .wanted()
            .into_iter()
            .filter(|id| !d.is_saved(id))
            .map(str::to_string)
            .collect();
        if missing.is_empty() {
            self.downloads.settled = true;
            return iced::Task::none();
        }
        let mut tasks = Vec::new();
        for id in missing {
            if self.downloads.active.len() >= PARALLEL {
                break;
            }
            if self.downloads.active.contains(&id) || self.downloads.cooling(&id, now) {
                continue;
            }
            let Some(track) = self.find_track(&id) else {
                continue;
            };
            self.downloads.active.insert(id);
            tasks.push(self.download_task(track));
        }
        iced::Task::batch(tasks)
    }

    fn download_task(&self, track: Track) -> iced::Task<Message> {
        let store = LibraryStore::open(&self.library_path).ok();
        let providers = LyricsProvider::all()
            .into_iter()
            .filter(|p| {
                !store
                    .as_ref()
                    .is_some_and(|s| s.cached_lyrics(&track.id, p.as_pref()).is_some())
            })
            .collect();
        let id = track.id.clone();
        let urls = self.saved_art_urls(&track);
        iced::Task::perform(
            fetch_song(
                self.downloads.audio_dir(),
                offline_art_dir(),
                track,
                urls,
                providers,
            ),
            move |(audio, lyrics)| {
                Message::Downloads(DownloadMsg::Landed {
                    id: id.clone(),
                    audio,
                    lyrics,
                })
            },
        )
    }

    fn download_landed(
        &mut self,
        id: String,
        audio: Result<(String, u64), String>,
        lyrics: FoundLyrics,
    ) -> iced::Task<Message> {
        let now = Instant::now();
        self.downloads.active.remove(&id);
        let wanted = self.downloads.wanted().contains(&id.as_str());
        match audio {
            // Removed while it was on its way.
            Ok((file, _)) if !wanted => {
                let _ = std::fs::remove_file(self.downloads.audio_dir().join(file));
            }
            Ok((file, bytes)) => {
                let single = self.downloads.rows.get(&id).is_some_and(|r| r.single);
                let row = OfflineTrack {
                    id: id.clone(),
                    file,
                    bytes,
                    saved_at: now_unix(),
                    single,
                };
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.save_offline_track(&row);
                }
                for (provider, found) in &lyrics {
                    self.save_lyrics_to_disk(&id, *provider, found);
                }
                self.downloads.failed.remove(&id);
                self.downloads.rows.insert(id.clone(), row);
                self.downloads.saved.retain(|s| *s != id);
                self.downloads.saved.push(id);
            }
            Err(_) if !wanted => {}
            Err(e) => {
                yutu_core::app_log::warn("downloads", format_args!("{id}: {e}"));
                let tries = self.downloads.failed.get(&id).map_or(0, |(n, _)| *n) + 1;
                // One line per song, not one per retry.
                if tries == 1 {
                    let title = self
                        .find_track(&id)
                        .map_or_else(|| id.clone(), |t| t.title.clone());
                    self.status = self.failure_line(self.language.fail_download(&title), &e);
                    self.publish_mpris();
                }
                self.downloads.failed.insert(id, (tries, now));
            }
        }
        self.downloads_pump(now)
    }

    /// The saved file of a song, when it is really there.
    fn saved_file(&self, id: &str) -> Option<PathBuf> {
        let row = self.downloads.rows.get(id).filter(|r| !r.file.is_empty())?;
        let path = self.downloads.audio_dir().join(&row.file);
        path.is_file().then_some(path)
    }

    /// Play a saved song from its file. False: stream it instead.
    pub(crate) fn try_play_saved(&mut self, t: &Track) -> bool {
        let (Some(path), Some(audio)) = (self.saved_file(&t.id), &self.audio) else {
            return false;
        };
        if let Err(e) = audio.play_saved_file(&path, &self.downloads.dir, t) {
            yutu_core::app_log::warn("downloads", format_args!("playing {}: {e}", t.id));
            return false;
        }
        self.land_playback(t);
        true
    }

    /// Small mark for a collection's header: filled once everything is
    /// saved, outline with a count while songs are on their way.
    pub(crate) fn saved_badge(&self, collection: &str) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{container, row, text, tooltip};
        let (saved, label) = match self.downloads.state(collection) {
            SavedState::No => return None,
            SavedState::Saved => (true, self.language.downloads_saved()),
            SavedState::Saving { done, total } => {
                (false, self.language.downloads_progress(done, total))
            }
        };
        let color = if saved { tk().accent } else { tk().text_muted };
        let mut mark = row![saved_icon(saved, 14.0, color)]
            .spacing(5)
            .align_y(iced::alignment::Vertical::Center);
        if let SavedState::Saving { done, total } = self.downloads.state(collection) {
            mark = mark.push(
                text(format!("{done}/{total}"))
                    .size(12)
                    .color(tk().text_muted),
            );
        }
        Some(
            tooltip(
                mark,
                container(text(label).size(12).color(tk().text))
                    .style(floating_panel_bg)
                    .padding([8, 10]),
                tooltip::Position::Bottom,
            )
            .gap(6)
            .into(),
        )
    }

    /// `line` with the saved mark after it, when there is one.
    pub(crate) fn with_saved_badge<'a>(
        &'a self,
        line: iced::Element<'a, Message>,
        collection: &str,
    ) -> iced::Element<'a, Message> {
        match self.saved_badge(collection) {
            Some(badge) => iced::widget::row![line, badge]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
            None => line,
        }
    }

    /// Download, or Remove download once a collection is saved.
    pub(crate) fn download_collection_item(
        &self,
        collection: &str,
        download: Message,
    ) -> iced::Element<'static, Message> {
        if self.downloads.collection(collection).is_some() {
            menu_item(
                "trash",
                self.language.remove_download(),
                Message::Downloads(DownloadMsg::RemoveCollection(collection.to_string())),
            )
        } else {
            menu_item("download", self.language.download(), download)
        }
    }

    /// The same entry for one song.
    pub(crate) fn download_song_item(&self, id: &str) -> iced::Element<'static, Message> {
        if self.downloads.has_song(id) {
            menu_item(
                "trash",
                self.language.remove_download(),
                Message::Downloads(DownloadMsg::RemoveSong(id.to_string())),
            )
        } else {
            menu_item(
                "download",
                self.language.download(),
                Message::Downloads(DownloadMsg::Song(id.to_string())),
            )
        }
    }

    /// Cover of the Downloaded playlist: the download glyph on a tile.
    pub(crate) fn downloaded_art(&self, size: f32) -> iced::Element<'static, Message> {
        iced::widget::container(icon("download", size * 0.42, tk().accent))
            .style(art_bg)
            .padding(0)
            .center_x(iced::Length::Fixed(size))
            .center_y(iced::Length::Fixed(size))
            .into()
    }

    /// The Downloaded playlist itself.
    pub(crate) fn downloaded_playlist(&self) -> Playlist {
        Playlist {
            id: Self::DOWNLOADED_ID.into(),
            title: Self::DOWNLOADED_TITLE.into(),
            tracks: self.downloaded_tracks(),
        }
    }

    /// A saved playlist with its first `done` songs on disk (layout
    /// snapshots).
    #[cfg(test)]
    pub(crate) fn fake_downloads(&mut self, id: &str, done: usize) {
        let p = self.find_playlist(id).unwrap();
        let _ = self.download_playlist(id, p.title, &p.tracks);
        for t in p.tracks.iter().take(done) {
            let row = OfflineTrack {
                id: t.id.clone(),
                file: format!("{}.m4a", t.id),
                bytes: 1,
                saved_at: 1,
                single: false,
            };
            self.downloads.rows.insert(t.id.clone(), row);
            self.downloads.saved.push(t.id.clone());
        }
    }

    /// Settings row: the Downloaded playlist switch.
    pub(crate) fn downloaded_playlist_setting(&self) -> iced::Element<'_, Message> {
        iced::widget::toggler(self.downloads.show_playlist)
            .label(self.language.downloaded_playlist_label())
            .on_toggle(|on| Message::Downloads(DownloadMsg::ShowPlaylist(on)))
            .style(red_toggle)
            .into()
    }
}

#[cfg(test)]
#[path = "downloads_tests.rs"]
mod tests;
