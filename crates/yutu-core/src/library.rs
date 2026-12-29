//! Local library: likes + play history + user playlists, persisted in SQLite.
//! Schema v2: playlists + playlist_tracks added (migrate is additive).
//! Rusqlite (system sqlite, no bundled build).

use crate::models::{HistoryEntry, Playlist, QueueSnapshot, Track};
use rusqlite::{params, Connection};

/// Canonical stored playlist id (edit form, no browse `VL` prefix).
///
/// Library browse returns `VL`-prefixed ids (`VLPL...`, `VLLM`) while the
/// `browse/edit_playlist`, `playlist/create|delete` and `like/*` endpoints
/// want the raw id (`PL...`, `LM`). Stored ids use this form so imports
/// (browse) and creates (edit) never duplicate the same list.
pub fn canonical_playlist_id(id: &str) -> String {
    id.strip_prefix("VL").unwrap_or(id).to_string()
}

/// Browse-endpoint id (`browse` with `browseId`): `VL`-prefixed.
/// Accepts either form, so freshly created (`PL...`) and imported
/// (`VLPL...`) ids both read.
pub fn browse_playlist_id(id: &str) -> String {
    if id.starts_with("VL") {
        id.to_string()
    } else {
        format!("VL{id}")
    }
}

/// Edit-endpoint id (`browse/edit_playlist`, `playlist/delete`, `like/*`
/// playlist target): raw id without the browse `VL` prefix. Accepts
/// either form, so sending a `VL...` browse id to an edit endpoint (HTTP
/// 400 `invalid argument`) cannot recur.
pub fn edit_playlist_id(id: &str) -> String {
    canonical_playlist_id(id)
}

/// Playlist id from a pasted YouTube / YouTube Music link, in canonical
/// (edit) form, or `None` when the text names no playlist.
///
/// Accepts `...?list=ID` links (playlist pages, and watch links that
/// carry a list), `music.youtube.com/browse/VLID` links, and bare ids
/// with a known playlist prefix (`PL`, `OLAK5uy_`, `RDCLAK`, `VL`).
/// A plain song link (`watch?v=` without `list=`) is not a playlist.
pub fn parse_playlist_link(input: &str) -> Option<String> {
    fn id_ok(id: &str) -> bool {
        id.len() >= 2
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }
    fn cut(rest: &str) -> &str {
        let end = rest.find(['&', '#', '?', '/']).unwrap_or(rest.len());
        &rest[..end]
    }
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    // `list=` only as a real query key (`?list=` / `&list=`), so a
    // `playlist=` style key never matches by accident.
    for key in ["?list=", "&list="] {
        if let Some(at) = s.find(key) {
            let id = cut(&s[at + key.len()..]);
            return id_ok(id).then(|| canonical_playlist_id(id));
        }
    }
    if let Some(at) = s.find("/browse/") {
        let id = cut(&s[at + "/browse/".len()..]);
        // Only playlist browse pages (`VL...`): albums/artists browse
        // under other prefixes.
        return (id.starts_with("VL") && id_ok(id)).then(|| canonical_playlist_id(id));
    }
    let bare = ["PL", "OLAK5uy_", "RDCLAK", "VL"]
        .iter()
        .any(|p| s.starts_with(p));
    (bare && s.len() >= 12 && id_ok(s)).then(|| canonical_playlist_id(s))
}

/// A song/video named by the search field: a pasted YouTube or YouTube
/// Music link, or a bare 11-character video id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoRef {
    /// The 11-character video id.
    pub id: String,
    /// True for a link (the text is clearly not a search query); false
    /// for a bare id, which could also be a word someone searches for.
    pub link: bool,
}

/// Video id from a pasted link or bare id, or `None` when the text
/// names no video.
///
/// Links: `watch?v=` (youtube.com, m., music.), `youtu.be/ID`, and the
/// `/shorts/`, `/embed/`, `/live/`, `/v/` paths. Bare ids are exactly 11
/// of `[A-Za-z0-9_-]` with at least one uppercase letter, digit, `_` or
/// `-` (a plain lowercase word is a query, not an id).
pub fn parse_video_link(input: &str) -> Option<VideoRef> {
    fn id_ok(id: &str) -> bool {
        id.len() == 11
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }
    fn cut(rest: &str) -> &str {
        let end = rest.find(['&', '#', '?', '/']).unwrap_or(rest.len());
        &rest[..end]
    }
    let s = input.trim();
    if s.is_empty() || s.contains(char::is_whitespace) {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let host_ok = ["youtube.com/", "youtu.be/", "youtube-nocookie.com/"]
        .iter()
        .any(|h| lower.contains(h));
    if host_ok {
        let link = |id: &str| {
            id_ok(id).then(|| VideoRef {
                id: id.to_string(),
                link: true,
            })
        };
        for key in ["?v=", "&v="] {
            if let Some(at) = s.find(key) {
                return link(cut(&s[at + key.len()..]));
            }
        }
        if let Some(at) = lower.find("youtu.be/") {
            return link(cut(&s[at + "youtu.be/".len()..]));
        }
        for key in ["/shorts/", "/embed/", "/live/", "/v/"] {
            if let Some(at) = s.find(key) {
                return link(cut(&s[at + key.len()..]));
            }
        }
        return None;
    }
    let mixed = s
        .chars()
        .any(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '-');
    (id_ok(s) && mixed).then(|| VideoRef {
        id: s.to_string(),
        link: false,
    })
}

/// What a pasted link (or bare id) in the search field names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// Song or video (`watch?v=`, `youtu.be`, ...).
    Video,
    /// Album page (`MPREb_...` browse id).
    Album,
    /// An album's audio playlist (`OLAK5uy_...`): YouTube Music opens
    /// these as the album page.
    AlbumPlaylist,
    /// Artist channel (`UC...`).
    Artist,
    /// Any other playlist (canonical id).
    Playlist,
    /// Channel handle from a link (`youtube.com/@name`): id is `@name`.
    Handle,
    /// Text typed after `@` (`@static x`): an artist search; id is the
    /// text without the `@`.
    ArtistSearch,
}

/// A valid channel handle body (no `@`): 3 to 30 of `[A-Za-z0-9._-]`.
pub fn is_handle(name: &str) -> bool {
    (3..=30).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// A song, album, artist or playlist named by the search field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicLink {
    pub kind: LinkKind,
    pub id: String,
    /// True for a link (never a useful text query); false for a bare
    /// id, which could also be a word someone searches for.
    pub link: bool,
}

/// Song, album, artist or playlist from a pasted link or bare id, or
/// `None` when the text names none. A watch link that also carries a
/// playlist names the song.
///
/// Albums: `/browse/MPREb_...`, `list=OLAK5uy_...`. Artists:
/// `/channel/UC...`, `/browse/UC...`, `/@handle`. Playlists:
/// everything [`parse_playlist_link`] accepts. Bare ids with those
/// prefixes count too (as non-links). Text starting with `@` is an
/// artist search (never a plain query, so it counts as a link).
pub fn parse_music_link(input: &str) -> Option<MusicLink> {
    fn id_ok(id: &str) -> bool {
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }
    fn cut(rest: &str) -> &str {
        let end = rest.find(['&', '#', '?', '/']).unwrap_or(rest.len());
        &rest[..end]
    }
    fn classify(id: &str, link: bool) -> Option<MusicLink> {
        let kind = if id.starts_with("MPREb_") && id.len() > 8 {
            LinkKind::Album
        } else if id.starts_with("UC") && id.len() == 24 {
            LinkKind::Artist
        } else {
            return None;
        };
        id_ok(id).then(|| MusicLink {
            kind,
            id: id.to_string(),
            link,
        })
    }
    if let Some(v) = parse_video_link(input) {
        return Some(MusicLink {
            kind: LinkKind::Video,
            id: v.id,
            link: v.link,
        });
    }
    let s = input.trim();
    if let Some(name) = s.strip_prefix('@') {
        let name = name.trim();
        return (!name.is_empty()).then(|| MusicLink {
            kind: LinkKind::ArtistSearch,
            id: name.to_string(),
            link: true,
        });
    }
    if s.is_empty() || s.contains(char::is_whitespace) {
        return None;
    }
    let link = s.contains('/') || s.contains('?');
    if link {
        let lower = s.to_ascii_lowercase();
        if !lower.contains("youtube.com/") && !lower.contains("youtu.be/") {
            return None;
        }
        if let Some(at) = s.find("/@") {
            let name = cut(&s[at + 2..]);
            return is_handle(name).then(|| MusicLink {
                kind: LinkKind::Handle,
                id: format!("@{name}"),
                link: true,
            });
        }
        for key in ["/browse/", "/channel/"] {
            if let Some(at) = s.find(key) {
                if let Some(hit) = classify(cut(&s[at + key.len()..]), true) {
                    return Some(hit);
                }
            }
        }
    } else if let Some(hit) = classify(s, false) {
        return Some(hit);
    }
    let id = parse_playlist_link(s)?;
    let kind = if id.starts_with("OLAK5uy_") {
        LinkKind::AlbumPlaylist
    } else {
        LinkKind::Playlist
    };
    Some(MusicLink { kind, id, link })
}

/// Playlist add times (Unix seconds) by track id, one per row in
/// row order: a song listed twice has two, each copy its own.
pub type AddedTimes = std::collections::HashMap<String, Vec<i64>>;

/// One not-yet-confirmed server write, recorded at action time and
/// cleared when its push succeeds. Sync replays leftovers before
/// pulling, so web changes reconcile without dropping local intent.
/// Op names: `like`, `unlike`, `dislike`, `undislike` (track_id),
/// `add`, `remove` (playlist_id + track_id; a title `occurrence/keep`
/// removes one copy of a song the list holds twice, see
/// `PlaylistKeep`), `create` (playlist_id is
/// the local shell id, title set), `rename` (playlist_id + new title),
/// `order` (playlist_id, title = the order to push, one id per line),
/// `delete` (playlist_id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingOp {
    pub op: String,
    pub playlist_id: Option<String>,
    pub track_id: Option<String>,
    pub title: Option<String>,
}

pub struct LibraryStore {
    pub(crate) conn: Connection,
}

/// Pref key behind [`LibraryStore::unsynced_playlists`].
const UNSYNCED_PLAYLISTS_PREF: &str = "unsynced_playlists";

impl LibraryStore {
    pub fn in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let s = Self { conn };
        s.migrate()?;
        Ok(s)
    }

    pub fn open(path: &str) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        // GUI-thread writes (likes, playlist edits) share the file with
        // background import tasks: wait briefly on a locked database
        // instead of failing the write silently.
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let s = Self { conn };
        s.migrate()?;
        Ok(s)
    }

    /// Run `f` inside a single write transaction: one journal flush
    /// instead of one per statement. Multi-row playlist writes ran one
    /// transaction per row on the event thread, stalling it long enough
    /// on large lists that the app looked frozen. Rolls back on error.
    pub(crate) fn with_tx(&self, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| e.to_string())?;
        match f() {
            Ok(()) => match self.conn.execute_batch("COMMIT") {
                Ok(()) => Ok(()),
                Err(e) => {
                    let _ = self.conn.execute_batch("ROLLBACK");
                    Err(e.to_string())
                }
            },
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    pub(crate) fn migrate(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS likes(track_id TEXT PRIMARY KEY, liked_at INTEGER);
                 CREATE TABLE IF NOT EXISTS dislikes(track_id TEXT PRIMARY KEY, disliked_at INTEGER);
                 CREATE TABLE IF NOT EXISTS prefs(key TEXT PRIMARY KEY, value TEXT);
                 CREATE TABLE IF NOT EXISTS pending_ops(
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     op TEXT NOT NULL,
                     playlist_id TEXT,
                     track_id TEXT,
                     title TEXT,
                     created_at INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS history(track_id TEXT NOT NULL, played_at_unix INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS playlists(id TEXT PRIMARY KEY, title TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS tracks(
                     track_id TEXT PRIMARY KEY,
                     title TEXT NOT NULL,
                     artist TEXT NOT NULL,
                     album TEXT,
                     album_id TEXT,
                     duration_secs INTEGER NOT NULL,
                     thumbnail_url TEXT,
                     thumbnail_large_url TEXT,
                     is_video INTEGER NOT NULL DEFAULT 0,
                     explicit INTEGER NOT NULL DEFAULT 0,
                     updated_at INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS playlist_tracks(
                     playlist_id TEXT NOT NULL,
                     position INTEGER NOT NULL,
                     track_id TEXT NOT NULL,
                     title TEXT NOT NULL,
                     artist TEXT NOT NULL,
                     album TEXT,
                     album_id TEXT,
                     duration_secs INTEGER NOT NULL,
                     thumbnail_url TEXT,
                     thumbnail_large_url TEXT,
                     is_video INTEGER NOT NULL DEFAULT 0,
                     explicit INTEGER NOT NULL DEFAULT 0,
                     added_at INTEGER NOT NULL DEFAULT 0,
                     PRIMARY KEY (playlist_id, position));
                 CREATE INDEX IF NOT EXISTS idx_ptracks_pid ON playlist_tracks(playlist_id);",
            )
            .map_err(|e| e.to_string())?;
        // One-time cleanup: pre-release installs may hold the first
        // `downloads` table (its files are gone; see `downloads.rs`).
        let _ = self.conn.execute_batch("DROP TABLE IF EXISTS downloads");
        self.migrate_lyric_caches()?;
        self.migrate_downloads()?;
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS queue_items(
                     position INTEGER PRIMARY KEY,
                     track_id TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS queue_meta(
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL);",
            )
            .map_err(|e| e.to_string())?;
        // Additive migration for pre-art databases (no version table).
        for col in ["thumbnail_url", "thumbnail_large_url"] {
            let mut has = false;
            let mut pragma = self
                .conn
                .prepare("PRAGMA table_info(playlist_tracks)")
                .map_err(|e| e.to_string())?;
            let names = pragma
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?;
            for name in names.flatten() {
                if name == col {
                    has = true;
                }
            }
            if !has {
                self.conn
                    .execute_batch(&format!(
                        "ALTER TABLE playlist_tracks ADD COLUMN {col} TEXT"
                    ))
                    .map_err(|e| e.to_string())?;
            }
        }
        // Album id migration: old rows have none (the UI falls back to a
        // title lookup for those until the song is seen again).
        for table in ["tracks", "playlist_tracks"] {
            let mut pragma = self
                .conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(|e| e.to_string())?;
            let has = pragma
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?
                .flatten()
                .any(|name| name == "album_id");
            if !has {
                self.conn
                    .execute_batch(&format!("ALTER TABLE {table} ADD COLUMN album_id TEXT"))
                    .map_err(|e| e.to_string())?;
            }
        }
        // Song/video flag migration: old rows default to songs.
        for table in ["tracks", "playlist_tracks"] {
            let mut has = false;
            let mut pragma = self
                .conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(|e| e.to_string())?;
            let names = pragma
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?;
            for name in names.flatten() {
                if name == "is_video" {
                    has = true;
                }
            }
            if !has {
                self.conn
                    .execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN is_video INTEGER NOT NULL DEFAULT 0"
                    ))
                    .map_err(|e| e.to_string())?;
            }
        }
        // Explicit flag migration: old rows read as not explicit until
        // the song is seen again with its badge.
        for table in ["tracks", "playlist_tracks"] {
            let mut pragma = self
                .conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(|e| e.to_string())?;
            let has = pragma
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?
                .flatten()
                .any(|name| name == "explicit");
            if !has {
                self.conn
                    .execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN explicit INTEGER NOT NULL DEFAULT 0"
                    ))
                    .map_err(|e| e.to_string())?;
            }
        }
        // Playlist add-time migration: added_at keeps insertion order
        // apart from the manual position, so oldest/newest sorts survive
        // manual reorders. Old rows backfill from position (no reorder
        // existed before, so position was insertion order).
        {
            let mut has = false;
            let mut pragma = self
                .conn
                .prepare("PRAGMA table_info(playlist_tracks)")
                .map_err(|e| e.to_string())?;
            let names = pragma
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?;
            for name in names.flatten() {
                if name == "added_at" {
                    has = true;
                }
            }
            if !has {
                self.conn
                    .execute_batch(
                        "ALTER TABLE playlist_tracks ADD COLUMN added_at INTEGER NOT NULL DEFAULT 0",
                    )
                    .map_err(|e| e.to_string())?;
            }
            self.conn
                .execute_batch("UPDATE playlist_tracks SET added_at = position WHERE added_at = 0")
                .map_err(|e| e.to_string())?;
        }
        // Likes add-order migration: liked_at timestamps new likes; old
        // rows backfill from rowid order so existing installs keep a
        // stable order and new likes append after.
        {
            let mut has = false;
            let mut pragma = self
                .conn
                .prepare("PRAGMA table_info(likes)")
                .map_err(|e| e.to_string())?;
            let names = pragma
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?;
            for name in names.flatten() {
                if name == "liked_at" {
                    has = true;
                }
            }
            if !has {
                self.conn
                    .execute_batch("ALTER TABLE likes ADD COLUMN liked_at INTEGER")
                    .map_err(|e| e.to_string())?;
            }
            self.conn
                .execute_batch("UPDATE likes SET liked_at = rowid WHERE liked_at IS NULL")
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn like(&self, track_id: &str) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.conn
            .execute(
                "INSERT OR IGNORE INTO likes(track_id, liked_at) VALUES (?1, ?2)",
                params![track_id, now],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn unlike(&self, track_id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM likes WHERE track_id = ?1", params![track_id])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn is_liked(&self, track_id: &str) -> Result<bool, String> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM likes WHERE track_id = ?1",
                params![track_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }

    /// Every liked track id in add order (no catalog probe needed).
    pub fn liked_ids(&self) -> Result<Vec<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id FROM likes ORDER BY liked_at, rowid")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    /// Dislike ("don't recommend"): mirrors the likes table so the state
    /// survives restarts. Like and dislike are mutually exclusive
    /// server-side; callers clear the other side when setting one.
    pub fn dislike(&self, track_id: &str) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.conn
            .execute(
                "INSERT OR IGNORE INTO dislikes(track_id, disliked_at) VALUES (?1, ?2)",
                params![track_id, now],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn undislike(&self, track_id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM dislikes WHERE track_id = ?1",
                params![track_id],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn is_disliked(&self, track_id: &str) -> Result<bool, String> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM dislikes WHERE track_id = ?1",
                params![track_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }

    /// Every disliked track id in add order (no catalog probe needed).
    pub fn disliked_ids(&self) -> Result<Vec<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id FROM dislikes ORDER BY disliked_at, rowid")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    /// Replace the whole liked set with the server set (sync pull):
    /// rows the server no longer likes disappear, new ones append.
    /// Runs in one transaction.
    pub fn sync_likes(&self, liked_ids: &[String]) -> Result<(), String> {
        self.with_tx(|| self.sync_likes_in_tx(liked_ids))
    }

    /// Replace the whole disliked set with the server set (sync pull).
    /// Same single-transaction contract as [`Self::sync_likes`].
    pub fn sync_dislikes(&self, disliked_ids: &[String]) -> Result<(), String> {
        self.with_tx(|| self.sync_dislikes_in_tx(disliked_ids))
    }

    /// Small string preference (sync settings, last-sync time).
    pub fn get_pref(&self, key: &str) -> Result<Option<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM prefs WHERE key = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query_map(params![key], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        match rows.next() {
            None => Ok(None),
            Some(r) => r.map(Some).map_err(|e| e.to_string()),
        }
    }

    pub fn set_pref(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO prefs(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Record a pending server write (see [`PendingOp`]). Latest intent
    /// wins: recording a track rate drops older rate rows for that
    /// track, recording add/remove drops the older row for that pair,
    /// and recording a delete drops add/remove rows for that playlist
    /// (the list is gone locally either way).
    pub fn record_pending(
        &self,
        op: &str,
        playlist_id: Option<&str>,
        track_id: Option<&str>,
        title: Option<&str>,
    ) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.with_tx(|| {
            match op {
                "like" | "unlike" | "dislike" | "undislike" => {
                    self.conn
                        .execute(
                            "DELETE FROM pending_ops WHERE op IN ('like','unlike','dislike','undislike')
                             AND IFNULL(track_id,'') = IFNULL(?1,'')",
                            params![track_id],
                        )
                        .map_err(|e| e.to_string())?;
                }
                // One-copy removes (titled) all stay queued: each keeps
                // its own `keep` count, so replaying them in order lands
                // on the right number of copies.
                "remove" if title.is_some() => {}
                "add" | "remove" => {
                    self.conn
                        .execute(
                            "DELETE FROM pending_ops WHERE op IN ('add','remove')
                             AND IFNULL(playlist_id,'') = IFNULL(?1,'')
                             AND IFNULL(track_id,'') = IFNULL(?2,'')",
                            params![playlist_id, track_id],
                        )
                        .map_err(|e| e.to_string())?;
                }
                "create" => {
                    self.conn
                        .execute(
                            "DELETE FROM pending_ops WHERE op = 'create'
                             AND IFNULL(playlist_id,'') = IFNULL(?1,'')",
                            params![playlist_id],
                        )
                        .map_err(|e| e.to_string())?;
                }
                "rename" | "order" => {
                    self.conn
                        .execute(
                            "DELETE FROM pending_ops WHERE op = ?2
                             AND IFNULL(playlist_id,'') = IFNULL(?1,'')",
                            params![playlist_id, op],
                        )
                        .map_err(|e| e.to_string())?;
                }
                "delete" => {
                    self.conn
                        .execute(
                            "DELETE FROM pending_ops WHERE op IN ('add','remove','rename','order','delete')
                             AND IFNULL(playlist_id,'') = IFNULL(?1,'')",
                            params![playlist_id],
                        )
                        .map_err(|e| e.to_string())?;
                }
                _ => {}
            }
            self.conn
                .execute(
                    "INSERT INTO pending_ops(op, playlist_id, track_id, title, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![op, playlist_id, track_id, title, now],
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    /// Drop the pending row for one confirmed push (exact-op match, so a
    /// stale in-flight task cannot clear a newer intent).
    pub fn clear_pending(
        &self,
        op: &str,
        playlist_id: Option<&str>,
        track_id: Option<&str>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM pending_ops WHERE op = ?1
                 AND IFNULL(playlist_id,'') = IFNULL(?2,'')
                 AND IFNULL(track_id,'') = IFNULL(?3,'')",
                params![op, playlist_id, track_id],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Drop the pending row for one confirmed push whose title carries
    /// its detail too (a one-copy `remove`, title `occurrence/keep`):
    /// a newer push for the same song stays queued.
    pub fn clear_pending_exact(
        &self,
        op: &str,
        playlist_id: Option<&str>,
        track_id: Option<&str>,
        title: Option<&str>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM pending_ops WHERE op = ?1
                 AND IFNULL(playlist_id,'') = IFNULL(?2,'')
                 AND IFNULL(track_id,'') = IFNULL(?3,'')
                 AND IFNULL(title,'') = IFNULL(?4,'')",
                params![op, playlist_id, track_id, title],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Drop a confirmed `op` row (e.g. `order`, whose title is the order
    /// pushed) only when its title still matches: a newer intent for
    /// the same playlist stays queued.
    pub fn clear_pending_titled(
        &self,
        op: &str,
        playlist_id: &str,
        title: &str,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM pending_ops WHERE op = ?1
                 AND IFNULL(playlist_id,'') = ?2
                 AND IFNULL(title,'') = ?3",
                params![op, playlist_id, title],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Drop a confirmed rename only when the pending title still matches
    /// (a stale in-flight rename must never clear a newer rename intent
    /// for the same playlist).
    pub fn clear_pending_rename(&self, playlist_id: &str, title: &str) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM pending_ops WHERE op = 'rename'
                 AND IFNULL(playlist_id,'') = ?1
                 AND IFNULL(title,'') = ?2",
                params![playlist_id, title],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Every pending write in record order.
    pub fn pending_ops(&self) -> Result<Vec<PendingOp>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT op, playlist_id, track_id, title FROM pending_ops ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PendingOp {
                    op: r.get(0)?,
                    playlist_id: r.get(1).unwrap_or(None),
                    track_id: r.get(2).unwrap_or(None),
                    title: r.get(3).unwrap_or(None),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    /// Move pending rows from a local shell id to its server id (after a
    /// playlist create migrates the shell).
    pub fn repoint_pending(
        &self,
        old_playlist_id: &str,
        new_playlist_id: &str,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE pending_ops SET playlist_id = ?1 WHERE IFNULL(playlist_id,'') = ?2",
                params![new_playlist_id, old_playlist_id],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// True when a playlist has pending add/remove/order rows (sync
    /// skips replacing its contents until the pushes land).
    pub fn has_playlist_pending(&self, playlist_id: &str) -> Result<bool, String> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pending_ops WHERE op IN ('add','remove','order')
                 AND IFNULL(playlist_id,'') = ?1",
                params![playlist_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }

    /// Apply one sync pull to the stored sets (single transaction):
    /// replace likes/dislikes when `apply_ratings`, re-apply still
    /// pending rate rows so unpushed intent survives the replace, and
    /// delete `prune_ids` playlists outright. Callers compute
    /// `prune_ids` (server lists absent from clean headers); local
    /// `u{seq}` shells are never pruned here.
    pub fn apply_sync_pull(
        &self,
        liked_ids: &[String],
        disliked_ids: &[String],
        apply_ratings: bool,
        prune_ids: &[String],
    ) -> Result<(), String> {
        self.with_tx(|| {
            if apply_ratings {
                self.sync_likes_in_tx(liked_ids)?;
                self.sync_dislikes_in_tx(disliked_ids)?;
                // Still-pending rates ride over the server sets.
                let pendings = self.pending_ops_in_tx()?;
                for p in &pendings {
                    match p.op.as_str() {
                        "like" => {
                            if let Some(id) = p.track_id.as_deref() {
                                self.like_in_tx(id)?;
                            }
                        }
                        "unlike" => {
                            if let Some(id) = p.track_id.as_deref() {
                                self.unlike_in_tx(id)?;
                            }
                        }
                        "dislike" => {
                            if let Some(id) = p.track_id.as_deref() {
                                self.dislike_in_tx(id)?;
                            }
                        }
                        "undislike" => {
                            if let Some(id) = p.track_id.as_deref() {
                                self.undislike_in_tx(id)?;
                            }
                        }
                        _ => {}
                    }
                }
            }
            for id in prune_ids {
                self.delete_playlist_in_tx(id)?;
            }
            Ok(())
        })
    }

    /// Transaction-free variants for use inside [`Self::apply_sync_pull`]
    /// (a nested `BEGIN` would fail).
    fn pending_ops_in_tx(&self) -> Result<Vec<PendingOp>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT op, playlist_id, track_id, title FROM pending_ops ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PendingOp {
                    op: r.get(0)?,
                    playlist_id: r.get(1).unwrap_or(None),
                    track_id: r.get(2).unwrap_or(None),
                    title: r.get(3).unwrap_or(None),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    fn like_in_tx(&self, track_id: &str) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.conn
            .execute(
                "INSERT OR IGNORE INTO likes(track_id, liked_at) VALUES (?1, ?2)",
                params![track_id, now],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn unlike_in_tx(&self, track_id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM likes WHERE track_id = ?1", params![track_id])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn dislike_in_tx(&self, track_id: &str) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.conn
            .execute(
                "INSERT OR IGNORE INTO dislikes(track_id, disliked_at) VALUES (?1, ?2)",
                params![track_id, now],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn undislike_in_tx(&self, track_id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM dislikes WHERE track_id = ?1",
                params![track_id],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn sync_likes_in_tx(&self, liked_ids: &[String]) -> Result<(), String> {
        if liked_ids.is_empty() {
            self.conn
                .execute("DELETE FROM likes", [])
                .map_err(|e| e.to_string())?;
        } else {
            let placeholders = liked_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            self.conn
                .execute(
                    &format!("DELETE FROM likes WHERE track_id NOT IN ({placeholders})"),
                    rusqlite::params_from_iter(liked_ids.iter()),
                )
                .map_err(|e| e.to_string())?;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        for id in liked_ids {
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO likes(track_id, liked_at) VALUES (?1, ?2)",
                    params![id, now],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn sync_dislikes_in_tx(&self, disliked_ids: &[String]) -> Result<(), String> {
        if disliked_ids.is_empty() {
            self.conn
                .execute("DELETE FROM dislikes", [])
                .map_err(|e| e.to_string())?;
        } else {
            let placeholders = disliked_ids
                .iter()
                .map(|_| "?")
                .collect::<Vec<_>>()
                .join(",");
            self.conn
                .execute(
                    &format!("DELETE FROM dislikes WHERE track_id NOT IN ({placeholders})"),
                    rusqlite::params_from_iter(disliked_ids.iter()),
                )
                .map_err(|e| e.to_string())?;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        for id in disliked_ids {
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO dislikes(track_id, disliked_at) VALUES (?1, ?2)",
                    params![id, now],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn delete_playlist_in_tx(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        self.conn
            .execute("DELETE FROM playlists WHERE id = ?1", params![id])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn record_play(&self, track_id: &str, played_at_unix: i64) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO history(track_id, played_at_unix) VALUES (?1, ?2)",
                params![track_id, played_at_unix],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn history(&self, limit: usize) -> Result<Vec<HistoryEntry>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id, played_at_unix FROM history ORDER BY played_at_unix DESC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(HistoryEntry {
                    track_id: r.get(0)?,
                    played_at_unix: r.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn create_playlist(&self, id: &str, title: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO playlists(id, title) VALUES (?1, ?2)",
                params![id, title],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Rename a local playlist (title only, tracks untouched). Empty
    /// titles are rejected by the caller; unknown ids are a no-op that
    /// still reports success so offline retries stay idempotent.
    pub fn rename_playlist(&self, id: &str, title: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE playlists SET title = ?1 WHERE id = ?2",
                params![title, id],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Mirror a server playlist exactly: upsert the title (re-imports
    /// refresh renames instead of keeping the stale one) and replace the
    /// track rows, so server-side removals disappear locally too. Order
    /// follows `tracks`. Existing tracks keep their `added_at` so
    /// oldest/newest sorts stay stable across syncs; brand-new tracks
    /// append after the previous max in server order.
    pub fn sync_server_playlist(
        &self,
        id: &str,
        title: &str,
        tracks: &[Track],
    ) -> Result<(), String> {
        self.with_tx(|| {
            self.conn
                .execute(
                    "INSERT INTO playlists(id, title) VALUES (?1, ?2)
                     ON CONFLICT(id) DO UPDATE SET title = excluded.title",
                    params![id, title],
                )
                .map_err(|e| e.to_string())?;
            // Per row: a song listed twice keeps each copy's own time
            // (its n-th copy takes the n-th stored time).
            let existing = self.playlist_added_map(id)?;
            let mut max_added = existing.values().flatten().copied().max().unwrap_or(-1);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if max_added < now {
                max_added = now - 1;
            }
            self.conn
                .execute(
                    "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
                    params![id],
                )
                .map_err(|e| e.to_string())?;
            let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
            for (i, t) in tracks.iter().enumerate() {
                let nth = seen.entry(t.id.as_str()).or_default();
                let stored = existing.get(&t.id).and_then(|v| v.get(*nth)).copied();
                *nth += 1;
                let added = match stored {
                    Some(v) => v,
                    None => {
                        max_added += 1;
                        max_added
                    }
                };
                self.conn
                    .execute(
                        "INSERT OR IGNORE INTO playlist_tracks
                         (playlist_id, position, track_id, title, artist, album, duration_secs, thumbnail_url, thumbnail_large_url, is_video, added_at, album_id, explicit)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                        params![
                            id,
                            i as i64,
                            t.id,
                            t.title,
                            t.artist,
                            t.album,
                            t.duration_secs as i64,
                            t.thumbnail_url,
                            t.thumbnail_large_url,
                            i64::from(t.is_video),
                            added,
                            t.album_id,
                            i64::from(t.explicit)
                        ],
                    )
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    /// Take YouTube Music's own add times (Unix seconds per row, by
    /// track id in row order, see `InnertubeBackend::playlist_read_live`)
    /// for a synced playlist, so Newest/Oldest first match the website
    /// instead of the time this app first saw each song. A song listed
    /// twice gives its n-th row the n-th time (each copy has its own).
    /// Rows without a server time keep theirs; ids not on the playlist
    /// are ignored. Positions are untouched.
    pub fn apply_server_added_times(
        &self,
        playlist_id: &str,
        added: &std::collections::HashMap<String, Vec<Option<i64>>>,
    ) -> Result<(), String> {
        if added.is_empty() {
            return Ok(());
        }
        self.with_tx(|| {
            let rows = self.playlist_rows(playlist_id)?;
            let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
            for (position, track_id) in &rows {
                let nth = seen.entry(track_id.as_str()).or_default();
                let at = added.get(track_id).and_then(|v| v.get(*nth)).copied().flatten();
                *nth += 1;
                if let Some(at) = at {
                    self.conn
                        .execute(
                            "UPDATE playlist_tracks SET added_at = ?1 WHERE playlist_id = ?2 AND position = ?3",
                            params![at, playlist_id, position],
                        )
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })
    }

    /// `(position, track_id)` of every row of one playlist, by position.
    fn playlist_rows(&self, playlist_id: &str) -> Result<Vec<(i64, String)>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT position, track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![playlist_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    /// Persist a manual reorder: positions follow `ordered_ids` order,
    /// `added_at` untouched so oldest/newest stay on insertion time.
    /// Rows move one by one: a song listed twice moves its n-th stored
    /// row to its n-th place in `ordered_ids` (moving by id would give
    /// both copies one position and roll the whole reorder back).
    /// Unknown ids are ignored; rows `ordered_ids` leaves out follow
    /// after, in their old order. Two passes via negative temporaries:
    /// positions share a `(playlist_id, position)` primary key, so
    /// direct rewrites collide mid-flight (t1 1->0 while t0 still 0).
    pub fn reorder_playlist(
        &self,
        playlist_id: &str,
        ordered_ids: &[String],
    ) -> Result<(), String> {
        self.with_tx(|| {
            let rows = self.playlist_rows(playlist_id)?;
            let mut by_id: std::collections::HashMap<&str, std::collections::VecDeque<i64>> =
                std::collections::HashMap::new();
            for (position, track_id) in &rows {
                by_id.entry(track_id.as_str()).or_default().push_back(*position);
            }
            let mut order: Vec<i64> = ordered_ids
                .iter()
                .filter_map(|id| by_id.get_mut(id.as_str())?.pop_front())
                .collect();
            let placed: std::collections::HashSet<i64> = order.iter().copied().collect();
            order.extend(rows.iter().map(|r| r.0).filter(|p| !placed.contains(p)));
            for (i, old) in order.iter().enumerate() {
                self.conn
                    .execute(
                        "UPDATE playlist_tracks SET position = ?1 WHERE playlist_id = ?2 AND position = ?3",
                        params![-(i as i64) - 1, playlist_id, old],
                    )
                    .map_err(|e| e.to_string())?;
            }
            self.conn
                .execute(
                    "UPDATE playlist_tracks SET position = -position - 1 WHERE playlist_id = ?1 AND position < 0",
                    params![playlist_id],
                )
                .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    /// Insertion times per track for one playlist, one per row in
    /// position order (see [`AddedTimes`]; manual reorders keep
    /// positions but never touch these, so oldest/newest sorts are stable).
    pub fn playlist_added_map(&self, playlist_id: &str) -> Result<AddedTimes, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT track_id, added_at FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![playlist_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = AddedTimes::new();
        for (tid, added) in rows.flatten() {
            out.entry(tid).or_default().push(added);
        }
        Ok(out)
    }

    /// Insertion times for every playlist (one query for startup warming).
    pub fn playlist_added_all(
        &self,
    ) -> Result<std::collections::HashMap<String, AddedTimes>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT playlist_id, track_id, added_at FROM playlist_tracks ORDER BY playlist_id, position",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out: std::collections::HashMap<String, AddedTimes> =
            std::collections::HashMap::new();
        for (pid, tid, added) in rows.flatten() {
            out.entry(pid)
                .or_default()
                .entry(tid)
                .or_default()
                .push(added);
        }
        Ok(out)
    }

    /// Clear the account-shaped state before a fresh sign-in import
    /// (single transaction): favorites, dislikes, the local favorites
    /// order and every pending push go (stale intent from an older
    /// session must never replay against the new import). Playlists go
    /// too unless `keep_playlists`. History, the track cache and the
    /// saved queue always stay.
    pub fn reset_library(&self, keep_playlists: bool) -> Result<(), String> {
        self.with_tx(|| {
            for sql in [
                "DELETE FROM likes",
                "DELETE FROM dislikes",
                "DELETE FROM pending_ops",
                "DELETE FROM prefs WHERE key = 'favorites_manual_order'",
            ] {
                self.conn.execute(sql, []).map_err(|e| e.to_string())?;
            }
            if !keep_playlists {
                for sql in ["DELETE FROM playlist_tracks", "DELETE FROM playlists"] {
                    self.conn.execute(sql, []).map_err(|e| e.to_string())?;
                }
                // The skip list guards device-only copies against twins;
                // with the copies gone it would only hide those lists
                // from the fresh import.
                self.conn
                    .execute(
                        "DELETE FROM prefs WHERE key = ?1",
                        params![UNSYNCED_PLAYLISTS_PREF],
                    )
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    /// Turn a synced playlist into a device-only copy under `local_id`
    /// (single transaction): its rows move to the new id unchanged and
    /// its pending pushes are dropped (nothing syncs for it anymore).
    /// The server list itself is untouched.
    pub fn detach_playlist(&self, server_id: &str, local_id: &str) -> Result<(), String> {
        self.with_tx(|| {
            self.conn
                .execute(
                    "UPDATE playlists SET id = ?2 WHERE id = ?1",
                    params![server_id, local_id],
                )
                .map_err(|e| e.to_string())?;
            self.conn
                .execute(
                    "UPDATE playlist_tracks SET playlist_id = ?2 WHERE playlist_id = ?1",
                    params![server_id, local_id],
                )
                .map_err(|e| e.to_string())?;
            self.conn
                .execute(
                    "DELETE FROM pending_ops WHERE IFNULL(playlist_id,'') = ?1",
                    params![server_id],
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    /// Stopped-syncing records, `(server id, local copy id)`, one
    /// `server\tlocal` line each in the `unsynced_playlists` pref
    /// (older lines carry no copy id: empty).
    fn unsynced_links(&self) -> Result<Vec<(String, String)>, String> {
        Ok(self
            .get_pref(UNSYNCED_PLAYLISTS_PREF)?
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (server, local) = l.split_once('\t').unwrap_or((l, ""));
                let server = server.trim();
                (!server.is_empty()).then(|| (server.to_string(), local.trim().to_string()))
            })
            .collect())
    }

    fn set_unsynced_links(&self, links: &[(String, String)]) -> Result<(), String> {
        let text: Vec<String> = links
            .iter()
            .map(|(server, local)| format!("{server}\t{local}"))
            .collect();
        self.set_pref(UNSYNCED_PLAYLISTS_PREF, &text.join("\n"))
    }

    /// Server playlists the user stopped syncing: imports and syncs
    /// skip them so they never come back as duplicates of the local
    /// copy. Each is linked to its copy (see [`Self::forget_playlist`]).
    pub fn unsynced_playlists(&self) -> Result<Vec<String>, String> {
        Ok(self.unsynced_links()?.into_iter().map(|(s, _)| s).collect())
    }

    /// Record that `server_id` stopped syncing, its device copy now
    /// living under `local_id` (idempotent per server id; relinks).
    pub fn mark_playlist_unsynced(&self, server_id: &str, local_id: &str) -> Result<(), String> {
        let mut links = self.unsynced_links()?;
        links.retain(|(s, _)| s != server_id);
        links.push((server_id.to_string(), local_id.to_string()));
        self.set_unsynced_links(&links)
    }

    /// The copy moved from `old_id` to `new_id` (its upload got a server
    /// id): its stopped-syncing records follow it.
    pub fn relink_unsynced(&self, old_id: &str, new_id: &str) -> Result<(), String> {
        let mut links = self.unsynced_links()?;
        let mut moved = false;
        for (_, local) in links.iter_mut().filter(|(_, l)| l == old_id) {
            *local = new_id.to_string();
            moved = true;
        }
        if moved {
            self.set_unsynced_links(&links)?;
        }
        Ok(())
    }

    /// Drop what a deleted playlist leaves behind: its queued pushes and
    /// the stopped-syncing records of the server lists it was a copy of
    /// (those import again). Returns the server ids no longer skipped.
    pub fn forget_playlist(&self, id: &str) -> Result<Vec<String>, String> {
        let mut freed = Vec::new();
        self.with_tx(|| {
            self.conn
                .execute(
                    "DELETE FROM pending_ops WHERE IFNULL(playlist_id,'') = ?1",
                    params![id],
                )
                .map_err(|e| e.to_string())?;
            let mut links = self.unsynced_links()?;
            freed = links
                .iter()
                .filter(|(_, l)| l == id)
                .map(|(s, _)| s.clone())
                .collect();
            if !freed.is_empty() {
                links.retain(|(_, l)| l != id);
                self.set_unsynced_links(&links)?;
            }
            Ok(())
        })?;
        Ok(freed)
    }

    pub fn delete_playlist(&self, id: &str) -> Result<(), String> {
        self.with_tx(|| {
            self.conn
                .execute(
                    "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
                    params![id],
                )
                .map_err(|e| e.to_string())?;
            self.conn
                .execute("DELETE FROM playlists WHERE id = ?1", params![id])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    /// Persist the playback session: queue ids in order plus the current
    /// index, position, shuffle/repeat/volume. One shot replaces the
    /// previous snapshot (ids only: rows resolve via the track cache).
    pub fn save_queue(&self, snap: &QueueSnapshot) -> Result<(), String> {
        self.with_tx(|| {
            self.conn
                .execute("DELETE FROM queue_items", [])
                .map_err(|e| e.to_string())?;
            for (i, id) in snap.ids.iter().enumerate() {
                self.conn
                    .execute(
                        "INSERT INTO queue_items(position, track_id) VALUES (?1, ?2)",
                        params![i as i64, id],
                    )
                    .map_err(|e| e.to_string())?;
            }
            let meta = [
                (
                    "index",
                    snap.index.map(|i| i.to_string()).unwrap_or_default(),
                ),
                ("position_secs", snap.position_secs.to_string()),
                ("shuffle", (snap.shuffle as u8).to_string()),
                ("repeat", snap.repeat.clone()),
                ("volume", snap.volume.to_string()),
                ("muted", (snap.muted as u8).to_string()),
                (
                    "playing_from",
                    snap.playing_from.clone().unwrap_or_default(),
                ),
                (
                    "playing_from_playlist",
                    (snap.playing_from_playlist as u8).to_string(),
                ),
            ];
            for (k, v) in meta {
                self.conn
                    .execute(
                        "INSERT INTO queue_meta(key, value) VALUES (?1, ?2)
                         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                        params![k, v],
                    )
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    /// Load the persisted session (`None` when nothing was ever saved).
    /// Parsing is lenient: a bad value falls back, never errors.
    pub fn load_queue(&self) -> Result<Option<QueueSnapshot>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id FROM queue_items ORDER BY position")
            .map_err(|e| e.to_string())?;
        let ids: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        if ids.is_empty() {
            return Ok(None);
        }
        let meta = |key: &str| -> String {
            self.conn
                .query_row(
                    "SELECT value FROM queue_meta WHERE key = ?1",
                    params![key],
                    |r| r.get(0),
                )
                .unwrap_or_default()
        };
        Ok(Some(QueueSnapshot {
            ids,
            index: meta("index").parse().ok(),
            position_secs: {
                let pos: f64 = meta("position_secs").parse().unwrap_or(0.0);
                if pos.is_finite() {
                    pos.max(0.0)
                } else {
                    0.0
                }
            },
            shuffle: meta("shuffle") == "1",
            repeat: {
                let r = meta("repeat");
                if ["off", "all", "one"].contains(&r.as_str()) {
                    r
                } else {
                    "off".into()
                }
            },
            volume: meta("volume").parse::<f32>().unwrap_or(0.8).clamp(0.0, 1.0),
            // Missing on pre-mute snapshots: restarts unmuted.
            muted: meta("muted") == "1",
            // Empty (or missing on older snapshots): no context label.
            playing_from: Some(meta("playing_from")).filter(|s| !s.is_empty()),
            // Missing on older snapshots: not a playlist.
            playing_from_playlist: meta("playing_from_playlist") == "1",
        }))
    }

    /// Drop the persisted session (empty queue stays empty on restart).
    pub fn clear_queue(&self) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM queue_items", [])
            .map_err(|e| e.to_string())?;
        self.conn
            .execute("DELETE FROM queue_meta", [])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn user_playlists(&self) -> Result<Vec<Playlist>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title FROM playlists ORDER BY rowid")
            .map_err(|e| e.to_string())?;
        let metas = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        metas
            .into_iter()
            .map(|(id, title)| {
                Ok(Playlist {
                    id: id.clone(),
                    title,
                    tracks: self.playlist_tracks(&id)?,
                })
            })
            .collect()
    }

    fn playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT track_id, title, artist, album, duration_secs, thumbnail_url, thumbnail_large_url, is_video, album_id, explicit
                 FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![playlist_id], |r| {
                Ok(Track {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    album: r.get(3)?,
                    album_id: r.get(8).unwrap_or(None),
                    duration_secs: r.get::<_, i64>(4)? as u32,
                    thumbnail_url: r.get(5).unwrap_or(None),
                    thumbnail_large_url: r.get(6).unwrap_or(None),
                    // Play counts are search-only metadata, never persisted.
                    plays: None,
                    is_video: r.get::<_, i64>(7).unwrap_or(0) != 0,
                    explicit: r.get::<_, i64>(9).unwrap_or(0) != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn add_to_playlist(&self, playlist_id: &str, track: &Track) -> Result<(), String> {
        self.with_tx(|| {
            let existing: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                    params![playlist_id, track.id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if existing > 0 {
                return Ok(());
            }
            let pos: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
                    params![playlist_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let max_added: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(added_at), -1) FROM playlist_tracks WHERE playlist_id = ?1",
                    params![playlist_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let added = now.max(max_added + 1);
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO playlist_tracks
                     (playlist_id, position, track_id, title, artist, album, duration_secs, thumbnail_url, thumbnail_large_url, is_video, added_at, album_id, explicit)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        playlist_id,
                        pos,
                        track.id,
                        track.title,
                        track.artist,
                        track.album,
                        track.duration_secs as i64,
                        track.thumbnail_url,
                        track.thumbnail_large_url,
                        i64::from(track.is_video),
                        added,
                        track.album_id,
                        i64::from(track.explicit)
                    ],
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    /// Remove one copy of a song that a playlist holds more than once:
    /// the `occurrence`-th row of `track_id` in position order (clamped
    /// to the last copy). Other copies keep their rows; later positions
    /// shift down by one. A song not on the list is a no-op.
    pub fn remove_playlist_entry(
        &self,
        playlist_id: &str,
        track_id: &str,
        occurrence: usize,
    ) -> Result<(), String> {
        self.with_tx(|| {
            let positions: Vec<i64> = {
                let mut stmt = self
                    .conn
                    .prepare(
                        "SELECT position FROM playlist_tracks
                         WHERE playlist_id = ?1 AND track_id = ?2 ORDER BY position",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![playlist_id, track_id], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())?;
                rows.flatten().collect()
            };
            let Some(&pos) = positions.get(occurrence).or(positions.last()) else {
                return Ok(());
            };
            self.conn
                .execute(
                    "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND position = ?2",
                    params![playlist_id, pos],
                )
                .map_err(|e| e.to_string())?;
            // Two passes through negative temporaries: positions are part
            // of the primary key, so an in-place shift can collide.
            self.conn
                .execute(
                    "UPDATE playlist_tracks SET position = -position
                     WHERE playlist_id = ?1 AND position > ?2",
                    params![playlist_id, pos],
                )
                .map_err(|e| e.to_string())?;
            self.conn
                .execute(
                    "UPDATE playlist_tracks SET position = -position - 1
                     WHERE playlist_id = ?1 AND position < 0",
                    params![playlist_id],
                )
                .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    pub fn remove_from_playlist(&self, playlist_id: &str, track_id: &str) -> Result<(), String> {
        self.with_tx(|| {
            // Lowest position of a removed row, if any: rows after it
            // shift down by one in a single UPDATE instead of one per
            // track (the old per-row loop stalled the event thread on
            // large playlists, freezing the app).
            let pos: Option<i64> = self
                .conn
                .query_row(
                    "SELECT MIN(position) FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                    params![playlist_id, track_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            self.conn
                .execute(
                    "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                    params![playlist_id, track_id],
                )
                .map_err(|e| e.to_string())?;
            if let Some(p) = pos {
                self.conn
                    .execute(
                        "UPDATE playlist_tracks SET position = position - 1 WHERE playlist_id = ?1 AND position > ?2",
                        params![playlist_id, p],
                    )
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    /// Upsert one track into the metadata cache, preserving existing art
    /// when the incoming row has none. Called whenever the app sees a
    /// full Track (search, radio, import, hydration, like, play) so a
    /// restart can rebuild the catalog without a network round trip.
    pub fn upsert_track(&self, track: &Track) -> Result<(), String> {
        self.upsert_tracks(std::slice::from_ref(track))
    }

    /// Batch version of [`Self::upsert_track`]: merges each incoming row
    /// with its cached row (incoming wins, but `None` art never clobbers
    /// cached art, and empty titles never clobber cached titles; the
    /// video and explicit flags are sticky once true, so a default-false
    /// source never clears them).
    pub fn upsert_tracks(&self, tracks: &[Track]) -> Result<(), String> {
        self.with_tx(|| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            for t in tracks {
            let cached = self.cached_track(&t.id).unwrap_or(None);
            let (title, artist, album, album_id, duration_secs, thumb, large, is_video, explicit) = match cached {
                Some(c) => {
                    let title = if t.title.is_empty() {
                        c.title
                    } else {
                        t.title.clone()
                    };
                    let artist = if t.artist.is_empty() {
                        c.artist
                    } else {
                        t.artist.clone()
                    };
                    // A known album id survives sources without one,
                    // unless the album itself changed under it.
                    let album_id = t.album_id.clone().or_else(|| {
                        (t.album.is_none() || t.album == c.album)
                            .then_some(c.album_id)
                            .flatten()
                    });
                    let album = t.album.clone().or(c.album);
                    let duration_secs = if t.duration_secs == 0 {
                        c.duration_secs
                    } else {
                        t.duration_secs
                    };
                    let thumb = t.thumbnail_url.clone().or(c.thumbnail_url);
                    let large = t.thumbnail_large_url.clone().or(c.thumbnail_large_url);
                    let is_video = t.is_video || c.is_video;
                    let explicit = t.explicit || c.explicit;
                    (title, artist, album, album_id, duration_secs, thumb, large, is_video, explicit)
                }
                None => (
                    t.title.clone(),
                    t.artist.clone(),
                    t.album.clone(),
                    t.album_id.clone(),
                    t.duration_secs,
                    t.thumbnail_url.clone(),
                    t.thumbnail_large_url.clone(),
                    t.is_video,
                    t.explicit,
                ),
            };
            // Skip bare-id rows with no usable metadata: they would poison
            // the cache and hide later hydration (empty title + no art).
            if title.is_empty() && thumb.is_none() && large.is_none() {
                continue;
            }
            self.conn
                .execute(
                    "INSERT INTO tracks
                     (track_id, title, artist, album, duration_secs, thumbnail_url, thumbnail_large_url, is_video, updated_at, album_id, explicit)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(track_id) DO UPDATE SET
                       title = excluded.title,
                       artist = excluded.artist,
                       album = excluded.album,
                       duration_secs = excluded.duration_secs,
                       thumbnail_url = excluded.thumbnail_url,
                       thumbnail_large_url = excluded.thumbnail_large_url,
                       is_video = excluded.is_video,
                       updated_at = excluded.updated_at,
                       album_id = excluded.album_id,
                       explicit = excluded.explicit",
                    params![
                        t.id,
                        title,
                        artist,
                        album,
                        duration_secs as i64,
                        thumb,
                        large,
                        i64::from(is_video),
                        now,
                        album_id,
                        i64::from(explicit)
                    ],
                )
                .map_err(|e| e.to_string())?;
        }
            // Heal playlist rows that predate the art columns (or were stored
            // before art arrived): fill missing thumbs from the fresh rows so
            // old installs regain covers without re-adding songs.
            self.heal_playlist_art(tracks)?;
            Ok(())
        })
    }

    /// Like plus metadata cache in one call: the liked row stays an id,
    /// but the track cache keeps the title/art so Favorites survives a
    /// restart even before any search runs.
    pub fn like_track(&self, track: &Track) -> Result<(), String> {
        self.upsert_track(track)?;
        self.like(&track.id)
    }

    pub fn cached_track(&self, track_id: &str) -> Result<Option<Track>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT track_id, title, artist, album, duration_secs, thumbnail_url, thumbnail_large_url, is_video, album_id, explicit
                 FROM tracks WHERE track_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query_map(params![track_id], |r| {
                Ok(Track {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    album: r.get(3)?,
                    album_id: r.get(8).unwrap_or(None),
                    duration_secs: r.get::<_, i64>(4)? as u32,
                    thumbnail_url: r.get(5).unwrap_or(None),
                    thumbnail_large_url: r.get(6).unwrap_or(None),
                    // Play counts are search-only metadata, never persisted.
                    plays: None,
                    is_video: r.get::<_, i64>(7).unwrap_or(0) != 0,
                    explicit: r.get::<_, i64>(9).unwrap_or(0) != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        match rows.next() {
            None => Ok(None),
            Some(r) => r.map(Some).map_err(|e| e.to_string()),
        }
    }

    /// Cached rows for `ids` in request order (unknown ids skipped).
    pub fn cached_tracks(&self, ids: &[String]) -> Result<Vec<Track>, String> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(t) = self.cached_track(id)? {
                out.push(t);
            }
        }
        Ok(out)
    }

    /// Every cached track (catalog seed at startup).
    pub fn all_cached_tracks(&self) -> Result<Vec<Track>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT track_id, title, artist, album, duration_secs, thumbnail_url, thumbnail_large_url, is_video, album_id, explicit
                 FROM tracks",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Track {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    album: r.get(3)?,
                    album_id: r.get(8).unwrap_or(None),
                    duration_secs: r.get::<_, i64>(4)? as u32,
                    thumbnail_url: r.get(5).unwrap_or(None),
                    thumbnail_large_url: r.get(6).unwrap_or(None),
                    // Play counts are search-only metadata, never persisted.
                    plays: None,
                    is_video: r.get::<_, i64>(7).unwrap_or(0) != 0,
                    explicit: r.get::<_, i64>(9).unwrap_or(0) != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    /// Fill `NULL` art columns (and album ids) on stored playlist rows
    /// from fresh tracks.
    /// Only touches rows that lack art the fresh row provides; titles and
    /// durations are left alone (playlist rows are already authoritative).
    fn heal_playlist_art(&self, tracks: &[Track]) -> Result<(), String> {
        for t in tracks {
            // A song seen with its explicit badge marks stored rows too.
            if t.explicit {
                self.conn
                    .execute(
                        "UPDATE playlist_tracks SET explicit = 1
                         WHERE track_id = ?1 AND explicit = 0",
                        params![t.id],
                    )
                    .map_err(|e| e.to_string())?;
            }
            // Album ids heal the same way, on rows naming the same album.
            if let (Some(album_id), Some(album)) = (t.album_id.as_deref(), t.album.as_deref()) {
                self.conn
                    .execute(
                        "UPDATE playlist_tracks SET album_id = ?1
                         WHERE track_id = ?2 AND album_id IS NULL AND album = ?3",
                        params![album_id, t.id, album],
                    )
                    .map_err(|e| e.to_string())?;
            }
            if t.thumbnail_url.is_none() && t.thumbnail_large_url.is_none() {
                continue;
            }
            if t.thumbnail_url.is_some() && t.thumbnail_large_url.is_some() {
                self.conn
                    .execute(
                        "UPDATE playlist_tracks SET thumbnail_url = COALESCE(thumbnail_url, ?1),
                         thumbnail_large_url = COALESCE(thumbnail_large_url, ?2)
                         WHERE track_id = ?3
                         AND (thumbnail_url IS NULL OR thumbnail_large_url IS NULL)",
                        params![t.thumbnail_url, t.thumbnail_large_url, t.id],
                    )
                    .map_err(|e| e.to_string())?;
            } else if let Some(u) = t.thumbnail_url.as_deref() {
                self.conn
                    .execute(
                        "UPDATE playlist_tracks SET thumbnail_url = COALESCE(thumbnail_url, ?1)
                         WHERE track_id = ?2 AND thumbnail_url IS NULL",
                        params![u, t.id],
                    )
                    .map_err(|e| e.to_string())?;
            } else if let Some(u) = t.thumbnail_large_url.as_deref() {
                self.conn
                    .execute(
                        "UPDATE playlist_tracks SET thumbnail_large_url = COALESCE(thumbnail_large_url, ?1)
                         WHERE track_id = ?2 AND thumbnail_large_url IS NULL",
                        params![u, t.id],
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}
