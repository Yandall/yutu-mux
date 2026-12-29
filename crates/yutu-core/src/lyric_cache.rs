//! Lyrics, translations and romaji kept on disk (tables in the library
//! database), so a song heard again needs no request and no dictionary.
//!
//! Rules:
//! - Lyrics: one row per (track id, provider pref value), the whole
//!   `LyricsResult` as JSON. Only found lyrics are kept (a miss may be
//!   filled later by the provider). Rows older than
//!   [`LYRICS_CACHE_TTL_SECS`] read as missing, so edits upstream land.
//!   Songs saved on this device (`downloads.rs`) keep theirs for good.
//! - Translations: one row per (target language, line text), `NULL`
//!   for "no translation" (already in the target), so those lines are
//!   never asked again either. Line keyed, like the memory maps.
//! - Romaji: one row per (dictionary version, line text), the romaji
//!   and its word ranges as JSON, `NULL` for "no Japanese". A new
//!   dictionary or new joining rules bump the version
//!   (`romaji::ROMAJI_CACHE_VERSION`) and old rows are dropped.
//! - [`LibraryStore::prune_lyric_caches`] runs once per launch: expired
//!   rows go, then each table keeps its newest [`LYRIC_CACHE_MAX_ROWS`].

use crate::library::LibraryStore;
use crate::lyrics_providers::LyricsResult;
use rusqlite::params;
use std::collections::HashMap;

/// Lyrics rows older than this (30 days) read as missing.
pub const LYRICS_CACHE_TTL_SECS: i64 = 30 * 24 * 3600;
/// Translation and romaji rows older than this (180 days) are pruned.
pub const LINE_CACHE_TTL_SECS: i64 = 180 * 24 * 3600;
/// Most rows kept per table (newest first).
pub const LYRIC_CACHE_MAX_ROWS: i64 = 50_000;

/// One cached romaji line: its text and word ranges, `None` for a line
/// with no Japanese.
pub type CachedRomaji = Option<(String, Vec<crate::romaji::RomajiWord>)>;

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// SQLite caps bound parameters; lookups go in chunks below it.
const LOOKUP_CHUNK: usize = 400;

impl LibraryStore {
    pub(crate) fn migrate_lyric_caches(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS lyrics_cache(
                     track_id TEXT NOT NULL,
                     provider TEXT NOT NULL,
                     json TEXT NOT NULL,
                     saved_at INTEGER NOT NULL,
                     PRIMARY KEY (track_id, provider));
                 CREATE TABLE IF NOT EXISTS lyric_translations(
                     lang TEXT NOT NULL,
                     line TEXT NOT NULL,
                     translation TEXT,
                     saved_at INTEGER NOT NULL,
                     PRIMARY KEY (lang, line));
                 CREATE TABLE IF NOT EXISTS lyric_romaji(
                     version TEXT NOT NULL,
                     line TEXT NOT NULL,
                     romaji TEXT,
                     words TEXT,
                     saved_at INTEGER NOT NULL,
                     PRIMARY KEY (version, line));",
            )
            .map_err(|e| e.to_string())
    }

    /// Saved lyrics for `track_id` from `provider`, when fresh.
    pub fn cached_lyrics(&self, track_id: &str, provider: &str) -> Option<LyricsResult> {
        self.cached_lyrics_at(track_id, provider, now_unix())
    }

    /// [`Self::cached_lyrics`] as of `now` (tests).
    pub fn cached_lyrics_at(
        &self,
        track_id: &str,
        provider: &str,
        now: i64,
    ) -> Option<LyricsResult> {
        let (json, saved_at): (String, i64) = self
            .conn
            .query_row(
                "SELECT json, saved_at FROM lyrics_cache WHERE track_id = ?1 AND provider = ?2",
                params![track_id, provider],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()?;
        if now.saturating_sub(saved_at) > LYRICS_CACHE_TTL_SECS && !self.is_saved_offline(track_id)
        {
            return None;
        }
        serde_json::from_str(&json).ok()
    }

    fn is_saved_offline(&self, track_id: &str) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM offline_tracks WHERE track_id = ?1 AND file != ''",
                params![track_id],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Keep found lyrics for `track_id` from `provider`.
    pub fn save_lyrics(
        &self,
        track_id: &str,
        provider: &str,
        lyrics: &LyricsResult,
    ) -> Result<(), String> {
        self.save_lyrics_at(track_id, provider, lyrics, now_unix())
    }

    /// [`Self::save_lyrics`] stamped `now` (tests).
    pub fn save_lyrics_at(
        &self,
        track_id: &str,
        provider: &str,
        lyrics: &LyricsResult,
        now: i64,
    ) -> Result<(), String> {
        let json = serde_json::to_string(lyrics).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO lyrics_cache(track_id, provider, json, saved_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![track_id, provider, json, now],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Saved translations into `lang` for those of `lines` known (a
    /// `None` value = known to need none).
    pub fn cached_translations(
        &self,
        lang: &str,
        lines: &[String],
    ) -> HashMap<String, Option<String>> {
        let mut out = HashMap::new();
        for chunk in lines.chunks(LOOKUP_CHUNK) {
            let marks = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT line, translation FROM lyric_translations
                 WHERE lang = ? AND line IN ({marks})"
            );
            let Ok(mut stmt) = self.conn.prepare(&sql) else {
                return out;
            };
            let args = std::iter::once(&lang as &dyn rusqlite::ToSql)
                .chain(chunk.iter().map(|l| l as &dyn rusqlite::ToSql));
            let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            });
            if let Ok(rows) = rows {
                out.extend(rows.flatten());
            }
        }
        out
    }

    /// Keep translations into `lang` (`None` = the line needs none).
    pub fn save_translations(
        &self,
        lang: &str,
        rows: &[(String, Option<String>)],
    ) -> Result<(), String> {
        let now = now_unix();
        self.with_tx(|| {
            let mut stmt = self
                .conn
                .prepare(
                    "INSERT OR REPLACE INTO lyric_translations(lang, line, translation, saved_at)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(|e| e.to_string())?;
            for (line, tr) in rows {
                stmt.execute(params![lang, line, tr, now])
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    /// Saved romaji of dictionary `version` for those of `lines` known.
    pub fn cached_romaji(&self, version: &str, lines: &[String]) -> HashMap<String, CachedRomaji> {
        let mut out = HashMap::new();
        for chunk in lines.chunks(LOOKUP_CHUNK) {
            let marks = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT line, romaji, words FROM lyric_romaji
                 WHERE version = ? AND line IN ({marks})"
            );
            let Ok(mut stmt) = self.conn.prepare(&sql) else {
                return out;
            };
            let args = std::iter::once(&version as &dyn rusqlite::ToSql)
                .chain(chunk.iter().map(|l| l as &dyn rusqlite::ToSql));
            let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            });
            if let Ok(rows) = rows {
                for (line, romaji, words) in rows.flatten() {
                    let entry = match romaji {
                        None => None,
                        Some(text) => {
                            // Unreadable word ranges: the row is a miss.
                            let Ok(words) = serde_json::from_str(words.as_deref().unwrap_or("[]"))
                            else {
                                continue;
                            };
                            Some((text, words))
                        }
                    };
                    out.insert(line, entry);
                }
            }
        }
        out
    }

    /// Keep romaji of dictionary `version` (`None` = no Japanese).
    pub fn save_romaji(
        &self,
        version: &str,
        rows: &[(String, CachedRomaji)],
    ) -> Result<(), String> {
        let now = now_unix();
        self.with_tx(|| {
            let mut stmt = self
                .conn
                .prepare(
                    "INSERT OR REPLACE INTO lyric_romaji(version, line, romaji, words, saved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|e| e.to_string())?;
            for (line, entry) in rows {
                let (romaji, words) = match entry {
                    None => (None, None),
                    Some((text, words)) => (
                        Some(text.as_str()),
                        Some(serde_json::to_string(words).map_err(|e| e.to_string())?),
                    ),
                };
                stmt.execute(params![version, line, romaji, words, now])
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    /// Drop expired rows, romaji of other dictionary versions, and all
    /// but the newest [`LYRIC_CACHE_MAX_ROWS`] of each table.
    pub fn prune_lyric_caches(&self, romaji_version: &str) -> Result<(), String> {
        self.prune_lyric_caches_at(romaji_version, now_unix())
    }

    /// [`Self::prune_lyric_caches`] as of `now` (tests).
    pub fn prune_lyric_caches_at(&self, romaji_version: &str, now: i64) -> Result<(), String> {
        let lyrics_cut = now - LYRICS_CACHE_TTL_SECS;
        let line_cut = now - LINE_CACHE_TTL_SECS;
        let run = |sql: &str, p: &[&dyn rusqlite::ToSql]| {
            self.conn
                .execute(sql, p)
                .map(|_| ())
                .map_err(|e| e.to_string())
        };
        run(
            "DELETE FROM lyrics_cache WHERE saved_at < ?1 AND track_id NOT IN
             (SELECT track_id FROM offline_tracks WHERE file != '')",
            &[&lyrics_cut],
        )?;
        run(
            "DELETE FROM lyric_translations WHERE saved_at < ?1",
            &[&line_cut],
        )?;
        run(
            "DELETE FROM lyric_romaji WHERE saved_at < ?1 OR version != ?2",
            &[&line_cut, &romaji_version],
        )?;
        let saved = " AND track_id NOT IN (SELECT track_id FROM offline_tracks WHERE file != '')";
        for (table, keep) in [
            ("lyrics_cache", saved),
            ("lyric_translations", ""),
            ("lyric_romaji", ""),
        ] {
            run(
                &format!(
                    "DELETE FROM {table} WHERE rowid NOT IN
                     (SELECT rowid FROM {table} ORDER BY saved_at DESC LIMIT ?1){keep}"
                ),
                &[&LYRIC_CACHE_MAX_ROWS],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics_providers::LyricLine;
    use crate::romaji::RomajiWord;

    fn lyrics() -> LyricsResult {
        let mut line = LyricLine {
            start_ms: 1_000,
            text: "Ciao".into(),
            ..Default::default()
        };
        line.translations.insert("en".into(), "Hello".into());
        LyricsResult {
            plain: "Ciao".into(),
            synced: vec![line],
            instrumental: false,
        }
    }

    #[test]
    fn lyrics_round_trip_per_provider_and_expire() {
        let store = LibraryStore::in_memory().unwrap();
        store
            .save_lyrics_at("v1", "lrclib", &lyrics(), 1_000)
            .unwrap();
        assert_eq!(
            store.cached_lyrics_at("v1", "lrclib", 2_000),
            Some(lyrics())
        );
        assert_eq!(store.cached_lyrics_at("v1", "betterlyrics", 2_000), None);
        let late = 1_000 + LYRICS_CACHE_TTL_SECS + 1;
        assert_eq!(store.cached_lyrics_at("v1", "lrclib", late), None);
        store.prune_lyric_caches_at("r", late).unwrap();
        assert_eq!(store.cached_lyrics_at("v1", "lrclib", 2_000), None);
    }

    #[test]
    fn translations_keep_known_misses_per_language() {
        let store = LibraryStore::in_memory().unwrap();
        store
            .save_translations(
                "en",
                &[("Ciao".into(), Some("Hello".into())), ("OK".into(), None)],
            )
            .unwrap();
        let lines = vec!["Ciao".to_string(), "OK".to_string(), "Nuovo".to_string()];
        let got = store.cached_translations("en", &lines);
        assert_eq!(got.len(), 2);
        assert_eq!(got["Ciao"], Some("Hello".into()));
        assert_eq!(got["OK"], None);
        assert!(store.cached_translations("es", &lines).is_empty());
        // Many lines go in chunks.
        let many: Vec<String> = (0..1000).map(|i| format!("l{i}")).collect();
        let rows: Vec<_> = many.iter().map(|l| (l.clone(), None)).collect();
        store.save_translations("en", &rows).unwrap();
        assert_eq!(store.cached_translations("en", &many).len(), 1000);
    }

    #[test]
    fn romaji_round_trip_and_version_prune() {
        let store = LibraryStore::in_memory().unwrap();
        let words = vec![RomajiWord {
            text: "kimi".into(),
            from: 0,
            to: 1,
        }];
        store
            .save_romaji(
                "v1",
                &[
                    ("君".into(), Some(("kimi".into(), words.clone()))),
                    ("Hello".into(), None),
                ],
            )
            .unwrap();
        let lines = vec!["君".to_string(), "Hello".to_string()];
        let got = store.cached_romaji("v1", &lines);
        assert_eq!(got["君"], Some(("kimi".into(), words)));
        assert_eq!(got["Hello"], None);
        assert!(store.cached_romaji("v2", &lines).is_empty());
        store.prune_lyric_caches("v2").unwrap();
        assert!(store.cached_romaji("v1", &lines).is_empty());
    }
}
