//! yutu-ui downloads: songs, playlists and albums saved on this device.
//!
//! Rules:
//! - Rows live in the library database (`yutu_core::downloads`), files
//!   in the downloads folder (`download_files.rs` lays it out; the user
//!   can move it). Lyrics of every provider go to `lyrics_cache`, where
//!   a saved song's rows never expire.
//! - While the folder moves, or its disk is not there, nothing is
//!   fetched, deleted or forgotten; songs stream meanwhile.
//! - A song is wanted while it was downloaded by itself or is listed by
//!   a saved collection. One reconcile step does everything: wanted but
//!   missing songs download (two at a time), saved but unwanted ones
//!   are deleted. Unfinished work resumes on the next launch.
//! - A saved playlist follows its live list (new songs download, removed
//!   ones go), except to an empty one: a failed sync never wipes files.
//!   A list that left the library keeps its last known songs.
//! - A saved song always plays from its file, on every output. A missing
//!   or broken file falls back to streaming.
//! - "Downloads" is a virtual playlist like Favorites: every saved
//!   song, shown while the setting is on and something is saved.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;
use crate::download_files::{self, Slot, INCOMING};
use crate::download_videos;
use yutu_core::{
    Album, LibraryStore, LyricsProvider, LyricsResult, OfflineCollection, OfflineKind,
    OfflineTrack, OfflineVideo, Playlist, PlaylistHit, Track,
};

/// Songs downloading at once.
const PARALLEL: usize = 2;
/// Wait after the 1st, 2nd, 3rd... failure of a song; the last repeats.
const RETRY_SECS: [u64; 4] = [30, 120, 900, 3600];
/// Lyrics never hold a finished song back longer than this.
const LYRICS_WAIT: Duration = Duration::from_secs(45);
/// How long a removal button is held before it acts.
const HOLD_MS: f32 = 1200.0;
/// Pref of the picked folder (empty: the default one).
const DIR_PREF: &str = "downloads_dir";
/// Pref of the Downloads playlist switch (on unless "0").
const SHOW_PREF: &str = "downloaded_playlist";

/// Lyrics found for a song, by provider.
type FoundLyrics = Vec<(LyricsProvider, LyricsResult)>;

#[derive(Debug, Clone)]
pub enum DownloadMsg {
    /// Save one song.
    Song(String),
    /// Forget a song saved by itself.
    RemoveSong(String),
    /// Forget every song saved by itself.
    RemoveSongs,
    /// Forget a saved playlist or album (its collection id).
    RemoveCollection(String),
    /// The Downloads playlist switch.
    ShowPlaylist(bool),
    /// Show the downloads folder in the file manager.
    OpenFolder,
    /// The system folder picker.
    PickFolder,
    /// A folder was picked (`None`: cancelled).
    FolderPicked(Option<PathBuf>),
    /// Back to the default folder.
    ResetFolder,
    /// The move to a new folder ended: new paths by old ones.
    Moved {
        to: PathBuf,
        result: Result<Vec<(String, String)>, String>,
    },
    /// Save music videos too.
    Videos(bool),
    VideoLanded {
        id: String,
        result: Result<Option<OfflineVideo>, String>,
    },
    /// Quality music videos are saved at (stream height).
    VideoQuality(u32),
    /// A removal button is held down (`None`: let go).
    Hold(Option<DownloadGroup>),
    RemoveAll(DownloadGroup),
    /// Show the list of downloads in Settings, and more of it.
    List(bool),
    ListMore,
    /// Open or close the songs in that list.
    ListSongs(bool),
    /// A song's download ended: its file name and size.
    Landed {
        id: String,
        audio: Result<(String, u64), String>,
        lyrics: FoundLyrics,
    },
}

/// Downloads removed together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadGroup {
    Videos,
    Everything,
}

/// How much of a collection is on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SavedState {
    No,
    Saving { done: usize, total: usize },
    Saved,
}

pub(crate) struct Downloads {
    /// The downloads folder.
    pub(crate) dir: PathBuf,
    default_dir: PathBuf,
    /// The folder is there (its disk may be unplugged).
    pub(crate) available: bool,
    /// Moving to this folder.
    pub(crate) moving: Option<PathBuf>,
    /// Picked while songs were on their way: moves once they landed.
    move_next: Option<PathBuf>,
    /// Save music videos too (`download_videos.rs`).
    pub(crate) videos_on: bool,
    /// Picked quality (`None`: the player's).
    pub(crate) video_quality: Option<u32>,
    pub(crate) video_active: Option<String>,
    pub(crate) lyrics_bytes: u64,
    /// Free space on the folder's disk, as last read.
    pub(crate) free_bytes: Option<u64>,
    /// Settings: the removal button held down and how far it filled (0 to
    /// 1), whether one was let go early, the list of downloads and how
    /// much of it shows.
    pub(crate) holding: Option<(DownloadGroup, f32)>,
    pub(crate) hold_hint: bool,
    pub(crate) songs_open: bool,
    pub(crate) listed: bool,
    pub(crate) list_pages: usize,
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
        let dir = download_files::default_dir(library_path);
        Self {
            default_dir: dir.clone(),
            dir,
            available: true,
            moving: None,
            move_next: None,
            videos_on: false,
            video_quality: None,
            video_active: None,
            lyrics_bytes: 0,
            free_bytes: None,
            holding: None,
            hold_hint: false,
            songs_open: false,
            listed: false,
            list_pages: 1,
            rows: HashMap::new(),
            saved: Vec::new(),
            collections: Vec::new(),
            active: HashSet::new(),
            failed: HashMap::new(),
            show_playlist: true,
            settled: true,
        }
    }

    /// Drop the waits after failed songs.
    pub(crate) fn retry_now(&mut self) {
        self.failed.clear();
        self.settled = false;
    }

    /// Settings opens with nothing asked and the list closed.
    pub(crate) fn close_settings(&mut self) {
        self.listed = false;
        self.songs_open = false;
        self.holding = None;
        self.hold_hint = false;
    }

    fn incoming(&self) -> PathBuf {
        self.dir.join(INCOMING)
    }

    pub(crate) fn is_default_dir(&self) -> bool {
        self.dir == self.default_dir
    }

    /// The folder can be used: the default one is made on demand, a
    /// picked one must be there (never recreated on an empty mount).
    fn there(&self) -> bool {
        self.is_default_dir() || self.dir.is_dir()
    }

    /// Moving, or about to.
    pub(crate) fn is_moving(&self) -> bool {
        self.moving.is_some() || self.move_next.is_some()
    }

    /// Files must stay as they are for now.
    pub(crate) fn busy(&self) -> bool {
        self.moving.is_some() || !self.available
    }

    pub(crate) fn lacks_video(&self, id: &str) -> bool {
        self.rows
            .get(id)
            .is_some_and(|r| !r.file.is_empty() && r.video.is_none() && !r.video_checked)
    }

    pub(crate) fn video(&self, id: &str) -> Option<&OfflineVideo> {
        self.rows.get(id)?.video.as_ref()
    }

    pub(crate) fn set_video(&mut self, id: &str, video: Option<OfflineVideo>) {
        if let Some(row) = self.rows.get_mut(id) {
            row.video = video;
            row.video_checked = true;
        }
        self.failed.remove(&download_videos::fail_key(id));
    }

    /// Songs known to have no video, to be asked again.
    pub(crate) fn forget_missing_videos(&mut self) -> Vec<String> {
        self.settled = false;
        self.failed.retain(|key, _| !key.starts_with("video:"));
        self.rows
            .values_mut()
            .filter(|r| r.video_checked && r.video.is_none())
            .map(|r| {
                r.video_checked = false;
                r.id.clone()
            })
            .collect()
    }

    /// Forget every video: the songs that had one and the files.
    pub(crate) fn take_videos(&mut self) -> (Vec<String>, Vec<String>) {
        self.rows
            .values_mut()
            .filter_map(|r| {
                r.video_checked = false;
                r.video.take().map(|v| (r.id.clone(), v.file))
            })
            .unzip()
    }

    pub(crate) fn fail(&mut self, key: String, now: Instant) -> usize {
        let tries = self.failed.get(&key).map_or(0, |(n, _)| *n) + 1;
        self.failed.insert(key, (tries, now));
        tries
    }

    /// Bytes of songs and of videos.
    pub(crate) fn used(&self) -> (u64, u64) {
        self.rows.values().fold((0, 0), |(songs, videos), r| {
            let video = r.video.as_ref().map_or(0, |v| v.bytes);
            (songs + r.bytes, videos + video)
        })
    }

    /// Bytes of these songs, videos included.
    pub(crate) fn used_by<'a>(&self, ids: impl IntoIterator<Item = &'a String>) -> u64 {
        let ids: HashSet<&String> = ids.into_iter().collect();
        ids.into_iter()
            .filter_map(|id| self.rows.get(id))
            .map(|r| r.bytes + r.video.as_ref().map_or(0, |v| v.bytes))
            .sum()
    }

    /// Songs downloaded by themselves, newest first.
    pub(crate) fn singles(&self) -> Vec<&OfflineTrack> {
        let mut out: Vec<&OfflineTrack> = self.rows.values().filter(|r| r.single).collect();
        out.sort_by(|a, b| (b.saved_at, &b.id).cmp(&(a.saved_at, &a.id)));
        out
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

    pub(crate) fn cooling(&self, id: &str, now: Instant) -> bool {
        self.failed.get(id).is_some_and(|(tries, at)| {
            let wait = RETRY_SECS[tries.saturating_sub(1).min(RETRY_SECS.len() - 1)];
            now.saturating_duration_since(*at).as_secs() < wait
        })
    }
}

/// Container by its first bytes: only what the resolver hands out.
pub(crate) fn audio_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.get(4..8) == Some(b"ftyp") {
        Some("m4a")
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("webm")
    } else {
        None
    }
}

/// Write a song into the incoming folder: file name and size.
fn store_audio(dir: &Path, id: &str, bytes: &[u8]) -> Result<(String, u64), String> {
    let ext = audio_ext(bytes).ok_or("the server sent no audio")?;
    let name = format!("{}.{ext}", sanitize_filename(id));
    let path = dir.join(&name);
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&path, bytes))
        .map_err(|e| {
            let _ = std::fs::remove_file(&path);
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
    /// Virtual Downloads playlist id (never stored, like Favorites).
    pub(crate) const DOWNLOADED_ID: &'static str = "__downloaded";
    pub(crate) const DOWNLOADED_TITLE: &'static str = "Downloads";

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
                self.count_space();
                iced::Task::none()
            }
            DownloadMsg::RemoveSongs => {
                self.remove_single_songs();
                self.count_space();
                iced::Task::none()
            }
            DownloadMsg::RemoveCollection(id) => {
                self.close_menu();
                self.remove_collection_download(&id);
                self.count_space();
                iced::Task::none()
            }
            DownloadMsg::ShowPlaylist(on) => {
                self.downloads.show_playlist = on;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref(SHOW_PREF, if on { "1" } else { "0" });
                }
                iced::Task::none()
            }
            DownloadMsg::Landed { id, audio, lyrics } => {
                let task = self.download_landed(id, audio, lyrics);
                if self.settings.open {
                    self.count_space();
                }
                iced::Task::batch([task, self.start_queued_move()])
            }
            DownloadMsg::OpenFolder => {
                let dir = &self.downloads.dir;
                let made = if self.downloads.is_default_dir() {
                    std::fs::create_dir_all(dir)
                } else {
                    Ok(())
                };
                if let Err(e) = made.and_then(|()| open::that_detached(dir)) {
                    self.folder_failed(&e.to_string());
                }
                iced::Task::none()
            }
            DownloadMsg::PickFolder => Self::pick_folder_task(),
            DownloadMsg::FolderPicked(picked) => match picked {
                Some(to) => self.move_downloads(to),
                None => iced::Task::none(),
            },
            DownloadMsg::ResetFolder => self.move_downloads(self.downloads.default_dir.clone()),
            DownloadMsg::Moved { to, result } => self.downloads_moved(to, result),
            DownloadMsg::Videos(on) => self.set_download_videos(on),
            DownloadMsg::VideoQuality(height) => {
                self.sort_menu = None;
                self.set_download_quality(height);
                iced::Task::none()
            }
            DownloadMsg::VideoLanded { id, result } => {
                let task = self.video_landed(id, result);
                if self.settings.open {
                    self.count_space();
                }
                iced::Task::batch([task, self.start_queued_move()])
            }
            DownloadMsg::Hold(group) => {
                let d = &mut self.downloads;
                // A click alone does nothing: say what does.
                d.hold_hint |= d.holding.is_some() && group.is_none();
                d.holding = group.filter(|_| !d.busy()).map(|g| (g, 0.0));
                iced::Task::none()
            }
            DownloadMsg::RemoveAll(group) => {
                match group {
                    DownloadGroup::Videos => self.remove_saved_videos(),
                    DownloadGroup::Everything => self.remove_all_downloads(),
                }
                self.count_space();
                iced::Task::none()
            }
            DownloadMsg::List(on) => {
                self.downloads.listed = on;
                self.downloads.list_pages = 1;
                iced::Task::none()
            }
            DownloadMsg::ListMore => {
                self.downloads.list_pages += 1;
                iced::Task::none()
            }
            DownloadMsg::ListSongs(on) => {
                self.downloads.songs_open = on;
                iced::Task::none()
            }
        }
    }

    /// Read what is saved (startup, after the catalog seed).
    pub(crate) fn load_downloads(&mut self) {
        let Ok(store) = LibraryStore::open(&self.library_path) else {
            return;
        };
        let pref = |key: &str| store.get_pref(key).unwrap_or(None);
        let d = &mut self.downloads;
        d.show_playlist = pref(SHOW_PREF).as_deref() != Some("0");
        d.videos_on = download_videos::AVAILABLE
            && pref(download_videos::VIDEOS_PREF).as_deref() == Some("1");
        d.video_quality = pref(download_videos::QUALITY_PREF)
            .and_then(|v| v.parse().ok())
            .filter(|h| yutu_core::ytdlp::VIDEO_HEIGHTS.contains(h));
        if let Some(dir) = pref(DIR_PREF).filter(|dir| !dir.is_empty()) {
            d.dir = PathBuf::from(dir);
        }
        let (Ok(rows), Ok(collections)) = (store.offline_tracks(), store.offline_collections())
        else {
            return;
        };
        d.saved = rows
            .iter()
            .filter(|r| !r.file.is_empty())
            .map(|r| r.id.clone())
            .collect();
        d.rows = rows.into_iter().map(|r| (r.id.clone(), r)).collect();
        d.collections = collections;
        d.available = d.there();
        if d.available {
            self.check_download_files();
        }
        self.count_lyrics();
        for c in self.downloads.collections.clone() {
            self.register_saved_collection(&c);
        }
    }

    /// Compare the rows with the folder (at launch, and when its disk
    /// comes back): songs whose file is gone download again.
    fn check_download_files(&mut self) {
        let d = &mut self.downloads;
        if d.active.is_empty() && d.video_active.is_none() {
            let _ = std::fs::remove_dir_all(d.incoming());
        }
        let root = d.dir.clone();
        let there = |rel: &String| root.join(rel).is_file();
        let mut changed = Vec::new();
        for row in d.rows.values_mut() {
            let before = row.clone();
            // Early downloads were all in one folder.
            if !row.file.is_empty() && !row.file.contains('/') {
                row.file = format!("audio/{}", row.file);
            }
            let mut have: Vec<String> = std::iter::once(row.file.clone())
                .chain(row.links.drain(..))
                .filter(there)
                .collect();
            if have.is_empty() {
                row.file.clear();
                row.bytes = 0;
            } else {
                row.file = have.remove(0);
                row.links = have;
            }
            if row.video.as_ref().is_some_and(|v| !there(&v.file)) {
                row.video = None;
                row.video_checked = false;
            }
            if *row != before {
                changed.push(row.id.clone());
            }
        }
        let rows = &d.rows;
        d.saved
            .retain(|id| rows.get(id).is_some_and(|r| !r.file.is_empty()));
        d.settled = false;
        self.save_download_rows(&changed);
        self.drop_unwanted_downloads();
    }

    pub(crate) fn save_download_rows(&self, ids: &[String]) {
        let rows: Vec<OfflineTrack> = ids
            .iter()
            .filter_map(|id| self.downloads.rows.get(id).cloned())
            .collect();
        if rows.is_empty() {
            return;
        }
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.save_offline_tracks(&rows);
        }
    }

    /// One animation tick of a held removal button. Counted in ticks, not
    /// by the clock: a stalled app never turns a click into a hold.
    pub(crate) fn step_download_hold(&mut self) {
        let d = &mut self.downloads;
        let Some((group, filled)) = d.holding else {
            return;
        };
        if !self.settings.open {
            d.holding = None;
            return;
        }
        let filled = filled + ANIM_TICK_MS as f32 / HOLD_MS;
        if filled < 1.0 {
            d.holding = Some((group, filled));
            return;
        }
        d.holding = None;
        d.hold_hint = false;
        let _ = self.update_downloads(DownloadMsg::RemoveAll(group));
    }

    /// Read the free disk space while Settings shows it.
    pub(crate) fn count_space(&mut self) {
        self.downloads.free_bytes = (self.downloads.available)
            .then(|| download_files::free_space(&self.downloads.dir))
            .flatten();
    }

    fn count_lyrics(&mut self) {
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            self.downloads.lyrics_bytes = store.offline_lyrics_bytes().unwrap_or(0);
        }
    }

    /// Bring files to the folders they belong in: every saved song's, or
    /// one's.
    pub(crate) fn arrange_downloads(&mut self, only: Option<&str>) {
        if self.downloads.busy() {
            return;
        }
        let d = &self.downloads;
        let names = download_files::folder_names(&d.collections);
        let mut folders: HashMap<&str, Vec<&str>> = HashMap::new();
        for (c, name) in d.collections.iter().zip(&names) {
            for id in &c.track_ids {
                let of = folders.entry(id).or_default();
                if !of.contains(&name.as_str()) {
                    of.push(name);
                }
            }
        }
        let mut changed: Vec<OfflineTrack> = Vec::new();
        for id in &d.saved {
            let Some(row) = d.rows.get(id).filter(|_| only.is_none_or(|o| o == id)) else {
                continue;
            };
            let stem = self.find_track(id).map_or_else(
                || download_files::label(id),
                |t| download_files::label(&format!("{} - {}", t.artist, t.title)),
            );
            let mut row = row.clone();
            let slots: Vec<Slot> = row
                .single
                .then_some(download_files::SONGS_DIR)
                .into_iter()
                .chain(folders.get(id.as_str()).into_iter().flatten().copied())
                .map(|folder| Slot::new(folder, &stem, id))
                .collect();
            let have: Vec<String> = std::iter::once(row.file.clone())
                .chain(row.links.drain(..))
                .collect();
            let mut now = download_files::settle(&d.dir, &have, &slots);
            if !now.is_empty() {
                row.file = now.remove(0);
                row.links = now;
            }
            if let Some(v) = &mut row.video {
                let slot = Self::video_slot(&stem, id);
                let have = std::slice::from_ref(&v.file);
                if let Some(at) = download_files::settle(&d.dir, have, &[slot]).pop() {
                    v.file = at;
                }
            }
            if d.rows.get(id) != Some(&row) {
                changed.push(row);
            }
        }
        let ids: Vec<String> = changed.iter().map(|r| r.id.clone()).collect();
        for row in changed {
            self.downloads.rows.insert(row.id.clone(), row);
        }
        self.save_download_rows(&ids);
    }

    fn folder_failed(&mut self, e: &str) {
        yutu_core::app_log::warn("downloads", format_args!("folder: {e}"));
        self.status = self.failure_line(self.language.fail_download_folder(), e);
        self.publish_mpris();
    }

    #[cfg(feature = "file-picker")]
    fn pick_folder_task() -> iced::Task<Message> {
        iced::Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Download folder")
                    .pick_folder()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            |picked| Message::Downloads(DownloadMsg::FolderPicked(picked)),
        )
    }

    #[cfg(not(feature = "file-picker"))]
    fn pick_folder_task() -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Change the downloads folder and take every file along, once no
    /// song is on its way.
    fn move_downloads(&mut self, to: PathBuf) -> iced::Task<Message> {
        if self.downloads.moving.is_some() {
            return iced::Task::none();
        }
        if !to.is_absolute() {
            self.folder_failed("not a full path");
            return iced::Task::none();
        }
        self.downloads.move_next = (to != self.downloads.dir).then_some(to);
        self.start_queued_move()
    }

    fn start_queued_move(&mut self) -> iced::Task<Message> {
        let d = &mut self.downloads;
        if !d.active.is_empty() || d.video_active.is_some() {
            return iced::Task::none();
        }
        let Some(to) = d.move_next.take() else {
            return iced::Task::none();
        };
        d.moving = Some(to.clone());
        // Links are made again at the new place; an unplugged folder has
        // nothing to bring.
        let files: Vec<String> = d
            .rows
            .values()
            .filter(|r| d.available && !r.file.is_empty())
            .flat_map(|r| std::iter::once(&r.file).chain(r.video.as_ref().map(|v| &v.file)))
            .cloned()
            .collect();
        let from = d.dir.clone();
        let target = to.clone();
        iced::Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    download_files::move_all(&from, &target, &files)
                })
                .await
                .map_err(|e| e.to_string())?
            },
            move |result| {
                Message::Downloads(DownloadMsg::Moved {
                    to: to.clone(),
                    result,
                })
            },
        )
    }

    fn downloads_moved(
        &mut self,
        to: PathBuf,
        result: Result<Vec<(String, String)>, String>,
    ) -> iced::Task<Message> {
        self.downloads.moving = None;
        match result {
            Ok(moved) => {
                let moved: HashMap<String, String> = moved.into_iter().collect();
                let d = &mut self.downloads;
                let old = std::mem::replace(&mut d.dir, to);
                let was_there = std::mem::replace(&mut d.available, true);
                for row in d.rows.values_mut() {
                    for link in row.links.drain(..) {
                        if was_there {
                            download_files::remove(&old, &link);
                        }
                    }
                    if let Some(new) = moved.get(&row.file) {
                        row.file.clone_from(new);
                    }
                    if let Some(v) = &mut row.video {
                        if let Some(new) = moved.get(&v.file) {
                            v.file.clone_from(new);
                        }
                    }
                }
                let ids: Vec<String> = d.rows.keys().cloned().collect();
                let dir = if d.is_default_dir() {
                    String::new()
                } else {
                    d.dir.to_string_lossy().into_owned()
                };
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref(DIR_PREF, &dir);
                }
                self.save_download_rows(&ids);
                self.check_download_files();
                self.count_space();
            }
            Err(e) => {
                self.folder_failed(&e);
                // What was removed while it moved.
                self.drop_unwanted_downloads();
            }
        }
        self.downloads.settled = false;
        self.downloads_pump(Instant::now())
    }

    /// Forget the songs saved by themselves; those a saved playlist or
    /// album lists keep their file there.
    fn remove_single_songs(&mut self) {
        if self.downloads.busy() {
            return;
        }
        let ids: Vec<String> = (self.downloads.singles().iter())
            .map(|r| r.id.clone())
            .collect();
        for id in &ids {
            if let Some(row) = self.downloads.rows.get_mut(id) {
                row.single = false;
            }
        }
        self.save_download_rows(&ids);
        self.drop_unwanted_downloads();
        self.arrange_downloads(None);
    }

    /// Forget and delete every download.
    fn remove_all_downloads(&mut self) {
        if self.downloads.busy() {
            return;
        }
        let (ids, art): (Vec<String>, Vec<Option<String>>) = self
            .downloads
            .collections
            .drain(..)
            .map(|c| (c.id, c.art_url))
            .unzip();
        let art = art.into_iter().flatten().collect();
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            for id in &ids {
                let _ = store.forget_offline_collection(id);
            }
        }
        for row in self.downloads.rows.values_mut() {
            row.single = false;
        }
        self.drop_unwanted_downloads();
        self.drop_saved_art(art);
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

    /// Every saved song, oldest first (the Downloads playlist's rows).
    pub(crate) fn downloaded_tracks(&self) -> Vec<Track> {
        self.downloads
            .saved
            .iter()
            .filter_map(|id| self.find_track(id))
            .collect()
    }

    /// The Downloads playlist shows in lists: switched on, not empty.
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
                saved_at: now_unix(),
                single: true,
                ..Default::default()
            });
        row.single = true;
        let row = row.clone();
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.save_offline_track(&row);
        }
        self.arrange_downloads(Some(id));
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
        self.arrange_downloads(None);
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

    /// Delete the rows and files nothing wants anymore, and bring the
    /// rest to their folders.
    fn drop_unwanted_downloads(&mut self) {
        // Later: the folder's return or the move's end comes back here.
        if self.downloads.busy() {
            return;
        }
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
        self.downloads
            .failed
            .retain(|key, _| wanted.contains(key.strip_prefix("video:").unwrap_or(key)));
        if gone.is_empty() {
            self.arrange_downloads(None);
            return;
        }
        let dir = self.downloads.dir.clone();
        for id in &gone {
            if let Some(row) = self.downloads.rows.remove(id) {
                let video = row.video.map(|v| v.file);
                for rel in row.links.iter().chain([&row.file]).chain(video.as_ref()) {
                    if !rel.is_empty() {
                        download_files::remove(&dir, rel);
                    }
                }
            }
        }
        let rows = &self.downloads.rows;
        self.downloads.saved.retain(|id| rows.contains_key(id));
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.forget_offline_tracks(&gone);
        }
        self.count_lyrics();
        self.arrange_downloads(None);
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
        if self.downloads.moving.is_some() {
            return iced::Task::none();
        }
        if !self.downloads.available {
            if !self.downloads.there() {
                return iced::Task::none();
            }
            // The disk is back.
            self.downloads.available = true;
            self.check_download_files();
        }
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
    pub(crate) fn downloads_pump(&mut self, now: Instant) -> iced::Task<Message> {
        let d = &mut self.downloads;
        if self.connection.offline || d.settled || d.move_next.is_some() || d.busy() {
            return iced::Task::none();
        }
        if !d.there() {
            d.available = false;
            return iced::Task::none();
        }
        let d = &self.downloads;
        let missing: Vec<String> = d
            .wanted()
            .into_iter()
            .filter(|id| !d.is_saved(id))
            .map(str::to_string)
            .collect();
        self.downloads.settled =
            missing.is_empty() && (!d.videos_on || !d.saved.iter().any(|id| d.lacks_video(id)));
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
        // Videos follow the songs, one at a time.
        if self.downloads.active.is_empty() {
            if let Some(track) = self.next_saved_video(now) {
                tasks.push(self.video_download_task(track));
            }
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
                self.downloads.incoming(),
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
            // Removed while it was on its way, or here already.
            Ok((file, _)) if !wanted || self.downloads.is_saved(&id) => {
                let _ = std::fs::remove_file(self.downloads.incoming().join(file));
            }
            Ok((file, bytes)) => {
                let single = self.downloads.rows.get(&id).is_some_and(|r| r.single);
                let row = OfflineTrack {
                    id: id.clone(),
                    file: format!("{INCOMING}/{file}"),
                    bytes,
                    saved_at: now_unix(),
                    single,
                    ..Default::default()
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
                self.downloads.saved.push(id.clone());
                self.arrange_downloads(Some(&id));
                self.count_lyrics();
            }
            Err(_) if !wanted => {}
            Err(e) => {
                yutu_core::app_log::warn("downloads", format_args!("{id}: {e}"));
                let tries = self.downloads.fail(id.clone(), now);
                // One line per song, not one per retry.
                if tries == 1 {
                    let title = self
                        .find_track(&id)
                        .map_or_else(|| id.clone(), |t| t.title.clone());
                    self.status = self.failure_line(self.language.fail_download(&title), &e);
                    self.publish_mpris();
                }
            }
        }
        self.downloads_pump(now)
    }

    /// The saved file of a song, when it is really there.
    pub(crate) fn saved_file(&self, id: &str) -> Option<PathBuf> {
        let row = self.downloads.rows.get(id).filter(|r| !r.file.is_empty())?;
        let path = self.downloads.dir.join(&row.file);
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

    /// Cover of the Downloads playlist: the download glyph on a tile.
    pub(crate) fn downloaded_art(&self, size: f32) -> iced::Element<'static, Message> {
        iced::widget::container(icon("download", size * 0.42, tk().accent))
            .style(art_bg)
            .padding(0)
            .center_x(iced::Length::Fixed(size))
            .center_y(iced::Length::Fixed(size))
            .into()
    }

    /// The Downloads playlist itself.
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
                file: format!("Songs/{}.m4a", t.id),
                bytes: 4_200_000,
                saved_at: 1,
                ..Default::default()
            };
            self.downloads.rows.insert(t.id.clone(), row);
            self.downloads.saved.push(t.id.clone());
        }
    }

    /// A song saved by itself, with a video, on a disk with this much
    /// free (layout snapshots).
    #[cfg(test)]
    pub(crate) fn fake_storage(&mut self, id: &str, video: u64, free: u64) {
        let row = self.downloads.rows.get_mut(id).unwrap();
        row.single = true;
        row.video = Some(OfflineVideo {
            file: "Videos/v.mp4".into(),
            bytes: video,
            height: 720,
            video_id: "v".into(),
            segments: Vec::new(),
        });
        self.downloads.free_bytes = Some(free);
    }
}

#[cfg(test)]
#[path = "downloads_tests.rs"]
mod tests;
