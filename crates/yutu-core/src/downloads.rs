//! Songs saved on this device (tables in the library database). The
//! audio and cover files live beside the database, written by the UI
//! crate; lyrics stay in `lyrics_cache`.
//!
//! Rules:
//! - A song is wanted while it is downloaded by itself (`single`) or
//!   listed by a saved collection (playlist, album). Its row exists from
//!   the moment it is wanted by itself; `file` is empty until the audio
//!   landed, so an unfinished download resumes on the next launch.
//! - A collection keeps its title, art and song ids, so albums and
//!   public playlists open without a connection.
//! - Lyrics of a song with a saved file never expire and are never
//!   pruned (see `lyric_cache`).

use crate::library::LibraryStore;
use rusqlite::params;

/// One song row: saved (`file` set) or still to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineTrack {
    pub id: String,
    /// File name inside the audio folder, empty until saved.
    pub file: String,
    pub bytes: u64,
    pub saved_at: i64,
    /// Downloaded by itself (not only through a collection).
    pub single: bool,
}

/// What a saved collection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflineKind {
    /// One of the user's playlists (Favorites included): follows edits.
    Playlist,
    /// An album, keyed by its browse id.
    Album,
    /// A public playlist, as it was when saved.
    Public,
}

impl OfflineKind {
    fn word(self) -> &'static str {
        match self {
            Self::Playlist => "playlist",
            Self::Album => "album",
            Self::Public => "public",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "playlist" => Some(Self::Playlist),
            "album" => Some(Self::Album),
            "public" => Some(Self::Public),
            _ => None,
        }
    }
}

/// A playlist or album saved on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineCollection {
    pub id: String,
    pub kind: OfflineKind,
    pub title: String,
    /// Artist (albums) or author (public playlists).
    pub subtitle: String,
    pub art_url: Option<String>,
    pub track_ids: Vec<String>,
    pub saved_at: i64,
}

impl LibraryStore {
    pub(crate) fn migrate_downloads(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS offline_tracks(
                     track_id TEXT PRIMARY KEY,
                     file TEXT NOT NULL DEFAULT '',
                     bytes INTEGER NOT NULL DEFAULT 0,
                     saved_at INTEGER NOT NULL DEFAULT 0,
                     single INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE IF NOT EXISTS offline_collections(
                     id TEXT PRIMARY KEY,
                     kind TEXT NOT NULL,
                     title TEXT NOT NULL,
                     subtitle TEXT NOT NULL DEFAULT '',
                     art_url TEXT,
                     track_ids TEXT NOT NULL,
                     saved_at INTEGER NOT NULL);",
            )
            .map_err(|e| e.to_string())
    }

    /// Every song row, oldest first.
    pub fn offline_tracks(&self) -> Result<Vec<OfflineTrack>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT track_id, file, bytes, saved_at, single FROM offline_tracks
                 ORDER BY saved_at, rowid",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OfflineTrack {
                    id: r.get(0)?,
                    file: r.get(1)?,
                    bytes: r.get::<_, i64>(2)?.max(0) as u64,
                    saved_at: r.get(3)?,
                    single: r.get::<_, i64>(4)? != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    pub fn save_offline_track(&self, t: &OfflineTrack) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO offline_tracks(track_id, file, bytes, saved_at, single)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(track_id) DO UPDATE SET file = excluded.file,
                     bytes = excluded.bytes, saved_at = excluded.saved_at,
                     single = excluded.single",
                params![
                    t.id,
                    t.file,
                    t.bytes as i64,
                    t.saved_at,
                    i64::from(t.single)
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn forget_offline_tracks(&self, ids: &[String]) -> Result<(), String> {
        self.with_tx(|| {
            for id in ids {
                self.conn
                    .execute(
                        "DELETE FROM offline_tracks WHERE track_id = ?1",
                        params![id],
                    )
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    /// Every saved collection, oldest first. Rows of an unknown kind
    /// (a newer version's) are skipped.
    pub fn offline_collections(&self) -> Result<Vec<OfflineCollection>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, kind, title, subtitle, art_url, track_ids, saved_at
                 FROM offline_collections ORDER BY saved_at, rowid",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(5)?,
                    OfflineCollection {
                        id: r.get(0)?,
                        kind: OfflineKind::Playlist,
                        title: r.get(2)?,
                        subtitle: r.get(3)?,
                        art_url: r.get(4)?,
                        track_ids: Vec::new(),
                        saved_at: r.get(6)?,
                    },
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (kind, ids, mut c) = row.map_err(|e| e.to_string())?;
            let Some(kind) = OfflineKind::parse(&kind) else {
                continue;
            };
            c.kind = kind;
            c.track_ids = serde_json::from_str(&ids).unwrap_or_default();
            out.push(c);
        }
        Ok(out)
    }

    pub fn save_offline_collection(&self, c: &OfflineCollection) -> Result<(), String> {
        let ids = serde_json::to_string(&c.track_ids).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO offline_collections(id, kind, title, subtitle, art_url, track_ids, saved_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET kind = excluded.kind,
                     title = excluded.title, subtitle = excluded.subtitle,
                     art_url = excluded.art_url, track_ids = excluded.track_ids",
                params![
                    c.id,
                    c.kind.word(),
                    c.title,
                    c.subtitle,
                    c.art_url,
                    ids,
                    c.saved_at
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn forget_offline_collection(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM offline_collections WHERE id = ?1", params![id])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// A playlist changed id (its upload got a server id, or its sync
    /// stopped): what was saved follows it.
    pub fn repoint_offline_collection(&self, old: &str, new: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE OR REPLACE offline_collections SET id = ?2 WHERE id = ?1",
                params![old, new],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyric_cache::LYRICS_CACHE_TTL_SECS;
    use crate::lyrics_providers::LyricsResult;

    fn row(id: &str, file: &str) -> OfflineTrack {
        OfflineTrack {
            id: id.into(),
            file: file.into(),
            bytes: 10,
            saved_at: 5,
            single: true,
        }
    }

    #[test]
    fn tracks_and_collections_round_trip() {
        let s = LibraryStore::in_memory().unwrap();
        s.save_offline_track(&row("a", "")).unwrap();
        s.save_offline_track(&row("a", "a.m4a")).unwrap();
        assert_eq!(s.offline_tracks().unwrap(), vec![row("a", "a.m4a")]);
        let c = OfflineCollection {
            id: "u1".into(),
            kind: OfflineKind::Playlist,
            title: "Mix".into(),
            subtitle: String::new(),
            art_url: None,
            track_ids: vec!["a".into(), "b".into()],
            saved_at: 1,
        };
        s.save_offline_collection(&c).unwrap();
        s.repoint_offline_collection("u1", "PLx").unwrap();
        let got = s.offline_collections().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "PLx");
        assert_eq!(got[0].track_ids, c.track_ids);
        s.forget_offline_collection("PLx").unwrap();
        s.forget_offline_tracks(&["a".into()]).unwrap();
        assert!(s.offline_collections().unwrap().is_empty());
        assert!(s.offline_tracks().unwrap().is_empty());
    }

    #[test]
    fn lyrics_of_saved_songs_never_expire() {
        let s = LibraryStore::in_memory().unwrap();
        let lyrics = LyricsResult {
            plain: "la".into(),
            synced: Vec::new(),
            instrumental: false,
        };
        for id in ["saved", "wanted", "other"] {
            s.save_lyrics_at(id, "lrclib", &lyrics, 0).unwrap();
        }
        s.save_offline_track(&row("saved", "saved.m4a")).unwrap();
        s.save_offline_track(&row("wanted", "")).unwrap();
        let late = LYRICS_CACHE_TTL_SECS + 10;
        s.prune_lyric_caches_at("v", late).unwrap();
        assert!(s.cached_lyrics_at("saved", "lrclib", late).is_some());
        assert!(s.cached_lyrics_at("wanted", "lrclib", late).is_none());
        assert!(s.cached_lyrics_at("other", "lrclib", 0).is_none());
    }
}
