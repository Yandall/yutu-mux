//! A song's music video version (the Song / Video switch on Now
//! Playing). YouTube Music links an audio track to its official video
//! in the watch queue (`playlistPanelVideoWrapperRenderer.counterpart`,
//! signed-in sessions), with a segment map that says which song time
//! matches which video time. Without one (anonymous, or no link), a
//! filtered video search finds the official video and the player lines
//! the two up by ear (`yutu_player::align`).
//!
//! The song keeps playing its own audio either way: the video is a
//! picture that follows the song clock through [`VideoVersion::video_time`].

use crate::models::Track;

/// One stretch where song time and video time run together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSegment {
    pub song_ms: u64,
    pub video_ms: u64,
    pub len_ms: u64,
}

/// Where the link came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSource {
    /// YouTube Music's own counterpart (segment map included when the
    /// server sent one).
    Server,
    /// Matched by a video search: the clocks still need lining up.
    Search,
    /// The track is a video itself: its own picture, same clock.
    Itself,
}

/// The video version of one song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoVersion {
    pub song_id: String,
    pub video_id: String,
    /// Empty: the clocks run together from 0 (or alignment is pending).
    pub segments: Vec<VideoSegment>,
    pub source: VersionSource,
}

impl VideoVersion {
    /// A video track's own picture: same id, clocks already together
    /// (no lookup, no alignment). `None` for songs and bad ids.
    #[must_use]
    pub fn of_video_track(track: &Track) -> Option<Self> {
        if !track.is_video || !crate::security::is_valid_video_id(&track.id) {
            return None;
        }
        let mut v = Self {
            song_id: track.id.clone(),
            video_id: track.id.clone(),
            segments: Vec::new(),
            source: VersionSource::Itself,
        };
        v.set_offset(0.0);
        Some(v)
    }

    /// True when the clocks still need lining up by ear.
    #[must_use]
    pub fn needs_alignment(&self) -> bool {
        self.segments.is_empty()
    }

    /// Line the clocks up by one offset (seconds to add to song time;
    /// positive when the video has an intro).
    pub fn set_offset(&mut self, offset_secs: f64) {
        let off_ms = (offset_secs * 1000.0).round() as i64;
        self.segments = vec![if off_ms >= 0 {
            VideoSegment {
                song_ms: 0,
                video_ms: off_ms as u64,
                len_ms: u64::MAX / 4,
            }
        } else {
            VideoSegment {
                song_ms: off_ms.unsigned_abs(),
                video_ms: 0,
                len_ms: u64::MAX / 4,
            }
        }];
    }

    /// The video time (seconds) that shows song time `song_secs`.
    /// With no segments the clocks run together. Song time outside
    /// every segment (a stretch the video leaves out) has no picture:
    /// `None`, the video holds its frame.
    #[must_use]
    pub fn video_time(&self, song_secs: f64) -> Option<f64> {
        if !song_secs.is_finite() || song_secs < 0.0 {
            return None;
        }
        if self.segments.is_empty() {
            return Some(song_secs);
        }
        let t = (song_secs * 1000.0) as u64;
        self.segments
            .iter()
            .find(|s| t >= s.song_ms && t < s.song_ms.saturating_add(s.len_ms))
            .map(|s| (s.video_ms + (t - s.song_ms)) as f64 / 1000.0)
    }
}

/// Words that make a video something other than the music video (a
/// still cover, the lyrics on screen, a live take, ...): never picked
/// by the search fallback unless the song carries the word too.
const NOT_THE_VIDEO: [&str; 10] = [
    "lyric",
    "lyrics",
    "visualizer",
    "visualiser",
    "audio",
    "live",
    "cover",
    "karaoke",
    "reaction",
    "teaser",
];

/// Best music video among `candidates` for `song` (search fallback).
/// Videos only, read as `Artist - Song`; title and artist must match
/// like a playlist swap; lyric videos, visualizers, live takes and the
/// like never count; the video must be about as long as the song or
/// longer (an intro), never much shorter.
#[must_use]
pub fn best_video_match<'a>(song: &Track, candidates: &'a [Track]) -> Option<&'a Track> {
    let want = format!("{} {}", song.title, song.artist).to_lowercase();
    let pool: Vec<Track> = candidates
        .iter()
        .filter(|c| c.is_video && c.id != song.id)
        .filter(|c| {
            let got = c.title.to_lowercase();
            !NOT_THE_VIDEO
                .iter()
                .any(|w| has_word(&got, w) && !has_word(&want, w))
        })
        .filter(|c| {
            song.duration_secs == 0
                || c.duration_secs == 0
                || (c.duration_secs + 10 >= song.duration_secs
                    && c.duration_secs <= song.duration_secs + 240)
        })
        // Lengths differ by intros: leave duration out of the score.
        .map(|c| Track {
            duration_secs: 0,
            ..c.clone()
        })
        .collect();
    let row = crate::playlist_sources::ForeignTrack {
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: None,
        duration_secs: 0,
    };
    let hit = crate::song_match::best_foreign_match(&row, &pool, true)?;
    candidates.iter().find(|c| c.id == hit.id)
}

fn has_word(hay: &str, needle: &str) -> bool {
    hay.match_indices(needle).any(|(i, _)| {
        let before = hay[..i].chars().next_back();
        let after = hay[i + needle.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The counterpart of `song_id` in a `next` (watch queue) response:
/// the video id plus its segment map. `None` when the song has none.
#[must_use]
pub fn parse_counterpart(text: &str, song_id: &str) -> Option<VideoVersion> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut found = None;
    find_wrappers(&root, &mut |wrapper| {
        if found.is_some() {
            return;
        }
        let primary = wrapper
            .pointer("/primaryRenderer/playlistPanelVideoRenderer/videoId")
            .and_then(serde_json::Value::as_str);
        if primary != Some(song_id) {
            return;
        }
        let Some(cp) = wrapper
            .get("counterpart")
            .and_then(serde_json::Value::as_array)
            .and_then(|a| a.first())
        else {
            return;
        };
        let Some(video_id) = cp
            .pointer("/counterpartRenderer/playlistPanelVideoRenderer/videoId")
            .and_then(serde_json::Value::as_str)
            .filter(|id| crate::security::is_valid_video_id(id) && *id != song_id)
        else {
            return;
        };
        found = Some(VideoVersion {
            song_id: song_id.to_string(),
            video_id: video_id.to_string(),
            segments: parse_segments(cp.get("segmentMap")),
            source: VersionSource::Server,
        });
    });
    found
}

fn find_wrappers(v: &serde_json::Value, f: &mut impl FnMut(&serde_json::Value)) {
    match v {
        serde_json::Value::Object(map) => {
            if let Some(w) = map.get("playlistPanelVideoWrapperRenderer") {
                f(w);
            }
            for child in map.values() {
                find_wrappers(child, f);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                find_wrappers(child, f);
            }
        }
        _ => {}
    }
}

/// `segmentMap.segment[]`: song start, video start and length in ms
/// (numbers or numeric strings). Malformed rows are skipped.
fn parse_segments(map: Option<&serde_json::Value>) -> Vec<VideoSegment> {
    let num = |v: Option<&serde_json::Value>| -> Option<u64> {
        let v = v?;
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    };
    let mut out: Vec<VideoSegment> = map
        .and_then(|m| m.get("segment"))
        .and_then(serde_json::Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some(VideoSegment {
                        song_ms: num(r.get("primaryVideoStartTimeMilliseconds"))?,
                        video_ms: num(r.get("counterpartVideoStartTimeMilliseconds"))?,
                        len_ms: num(r.get("durationMilliseconds")).filter(|l| *l > 0)?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|s| s.song_ms);
    out
}

#[cfg(feature = "innertube")]
mod net {
    use super::*;
    use crate::raw_search::{
        lookup_search_filtered, with_auth, SearchAuth, SearchFilterKind, ORIGIN,
    };

    const NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
    const NEXT_TIMEOUT_SECS: u64 = 15;

    /// The video version of `song`: YouTube Music's own counterpart
    /// first (signed-in sessions get one, segment map included), then an
    /// anonymous filtered video search (never in the account's search
    /// history). `Ok(None)` when the song has no video.
    /// A video track is its own video version (no request).
    pub async fn find_video_version(
        song: &Track,
        auth: &SearchAuth,
    ) -> Result<Option<VideoVersion>, String> {
        if song.is_video {
            return Ok(VideoVersion::of_video_track(song));
        }
        if !crate::security::is_valid_video_id(&song.id) {
            return Ok(None);
        }
        if let Ok(Some(v)) = counterpart(&song.id, auth).await {
            return Ok(Some(v));
        }
        let query = format!(
            "{} {}",
            crate::song_match::primary_artist(&song.artist),
            song.title
        );
        let found = lookup_search_filtered(query.trim(), SearchFilterKind::Videos).await?;
        Ok(best_video_match(song, &found.tracks).map(|v| VideoVersion {
            song_id: song.id.clone(),
            video_id: v.id.clone(),
            segments: Vec::new(),
            source: VersionSource::Search,
        }))
    }

    async fn counterpart(song_id: &str, auth: &SearchAuth) -> Result<Option<VideoVersion>, String> {
        let body = serde_json::json!({
            "context": crate::innertube::web_context(),
            "videoId": song_id,
            "playlistId": format!("RDAMVM{song_id}"),
            "isAudioOnly": true,
            "enablePersistentPlaylistPanel": true,
        });
        let request = crate::shared_client()
            .post(NEXT_URL)
            .header("User-Agent", crate::innertube::USER_AGENT)
            .header("X-Origin", ORIGIN)
            .header("Origin", ORIGIN)
            .header("Referer", "https://music.youtube.com/")
            .header("Content-Type", "application/json")
            .json(&body);
        let fetch = async {
            let response = with_auth(request, auth)
                .send()
                .await
                .map_err(|e| format!("next request: {e}"))?;
            if !response.status().is_success() {
                return Err(format!("next: HTTP {}", response.status()));
            }
            response.text().await.map_err(|e| format!("next body: {e}"))
        };
        let text = tokio::time::timeout(std::time::Duration::from_secs(NEXT_TIMEOUT_SECS), fetch)
            .await
            .map_err(|_| "next timed out".to_string())??;
        Ok(parse_counterpart(&text, song_id))
    }
}

#[cfg(feature = "innertube")]
pub use net::find_video_version;

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, title: &str, artist: &str, secs: u32, video: bool) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: None,
            duration_secs: secs,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: video,
            album_id: None,
            explicit: false,
        }
    }

    fn version(segments: Vec<VideoSegment>) -> VideoVersion {
        VideoVersion {
            song_id: "songsongson".into(),
            video_id: "videovideov".into(),
            segments,
            source: VersionSource::Server,
        }
    }

    #[test]
    fn a_video_track_is_its_own_aligned_video() {
        let v = VideoVersion::of_video_track(&track("fJ9rUzIMcZQ", "S", "A", 360, true))
            .expect("video track");
        assert_eq!(v.video_id, "fJ9rUzIMcZQ");
        assert_eq!(v.source, VersionSource::Itself);
        assert!(!v.needs_alignment());
        assert_eq!(v.video_time(42.0), Some(42.0));
        assert!(
            VideoVersion::of_video_track(&track("fJ9rUzIMcZQ", "S", "A", 360, false)).is_none()
        );
    }

    #[test]
    fn no_segments_runs_the_clocks_together() {
        let v = version(vec![]);
        assert!(v.needs_alignment());
        assert_eq!(v.video_time(42.5), Some(42.5));
        assert_eq!(v.video_time(-1.0), None);
        assert_eq!(v.video_time(f64::NAN), None);
    }

    #[test]
    fn segments_map_song_time_and_gaps_hold() {
        let v = version(vec![
            VideoSegment {
                song_ms: 0,
                video_ms: 9_000,
                len_ms: 60_000,
            },
            VideoSegment {
                song_ms: 70_000,
                video_ms: 80_000,
                len_ms: 100_000,
            },
        ]);
        assert_eq!(v.video_time(10.0), Some(19.0));
        assert_eq!(v.video_time(65.0), None);
        assert_eq!(v.video_time(75.0), Some(85.0));
        assert_eq!(v.video_time(500.0), None);
    }

    #[test]
    fn offsets_cover_intros_and_cut_intros() {
        let mut v = version(vec![]);
        v.set_offset(12.5);
        assert_eq!(v.video_time(0.0), Some(12.5));
        assert_eq!(v.video_time(100.0), Some(112.5));
        v.set_offset(-4.0);
        assert_eq!(v.video_time(2.0), None);
        assert_eq!(v.video_time(10.0), Some(6.0));
        assert!(!v.needs_alignment());
    }

    #[test]
    fn parses_the_counterpart_of_the_song_only() {
        let body = r#"{"contents":{"x":[
          {"playlistPanelVideoWrapperRenderer":{
            "primaryRenderer":{"playlistPanelVideoRenderer":{"videoId":"otherother1"}},
            "counterpart":[{"counterpartRenderer":{"playlistPanelVideoRenderer":{"videoId":"wrongwrong1"}}}]}},
          {"playlistPanelVideoWrapperRenderer":{
            "primaryRenderer":{"playlistPanelVideoRenderer":{"videoId":"lYBUbBu4W08"}},
            "counterpart":[{"counterpartRenderer":{"playlistPanelVideoRenderer":{"videoId":"dQw4w9WgXcQ"}},
              "segmentMap":{"segment":[
                {"primaryVideoStartTimeMilliseconds":"0","counterpartVideoStartTimeMilliseconds":"1000","durationMilliseconds":"211000"},
                {"primaryVideoStartTimeMilliseconds":"bad"}]}}]}}
        ]}}"#;
        let v = parse_counterpart(body, "lYBUbBu4W08").expect("counterpart");
        assert_eq!(v.video_id, "dQw4w9WgXcQ");
        assert_eq!(v.source, VersionSource::Server);
        assert_eq!(
            v.segments,
            vec![VideoSegment {
                song_ms: 0,
                video_ms: 1000,
                len_ms: 211_000
            }]
        );
        assert!(parse_counterpart(body, "notthereXX1").is_none());
        assert!(parse_counterpart("not json", "lYBUbBu4W08").is_none());
    }

    #[test]
    fn search_picks_the_official_video_not_lyrics_or_live() {
        let song = track(
            "songsongson",
            "Never Gonna Give You Up",
            "Rick Astley",
            213,
            false,
        );
        let candidates = vec![
            track(
                "lyriclyric1",
                "Rick Astley - Never Gonna Give You Up (Lyrics)",
                "Some Channel",
                213,
                true,
            ),
            track(
                "livelivel11",
                "Rick Astley - Never Gonna Give You Up (Live)",
                "Rick Astley",
                230,
                true,
            ),
            track(
                "songsong222",
                "Never Gonna Give You Up",
                "Rick Astley",
                213,
                false,
            ),
            track(
                "dQw4w9WgXcQ",
                "Rick Astley - Never Gonna Give You Up (Official Video)",
                "Rick Astley",
                213,
                true,
            ),
        ];
        assert_eq!(
            best_video_match(&song, &candidates).map(|t| t.id.as_str()),
            Some("dQw4w9WgXcQ")
        );
    }

    #[test]
    fn search_refuses_strangers_and_clips() {
        let song = track(
            "songsongson",
            "Never Gonna Give You Up",
            "Rick Astley",
            213,
            false,
        );
        let candidates = vec![
            track(
                "otherother1",
                "Some Other Song (Official Video)",
                "Someone Else",
                213,
                true,
            ),
            track(
                "shortshort1",
                "Rick Astley - Never Gonna Give You Up",
                "Rick Astley",
                30,
                true,
            ),
        ];
        assert!(best_video_match(&song, &candidates).is_none());
    }

    /// Live: an anonymous lookup finds Rick Astley's official video
    /// for the song (search fallback). Needs network.
    #[cfg(feature = "innertube")]
    #[tokio::test]
    #[ignore]
    async fn live_finds_the_video_of_a_song() {
        let song = track(
            "lYBUbBu4W08",
            "Never Gonna Give You Up",
            "Rick Astley",
            214,
            false,
        );
        let v = find_video_version(&song, &crate::raw_search::SearchAuth::anonymous())
            .await
            .expect("lookup")
            .expect("a video");
        eprintln!("{v:?}");
        assert_eq!(v.video_id, "dQw4w9WgXcQ");
    }

    /// Live probe for matcher tuning: `YUTU_TEST_SONGS` holds
    /// `title|artist|secs` rows separated by `;`, each looked up and
    /// printed (no assertions).
    #[cfg(feature = "innertube")]
    #[tokio::test]
    #[ignore]
    async fn live_probe_video_lookups() {
        let rows = std::env::var("YUTU_TEST_SONGS").unwrap_or_default();
        for row in rows.split(';').filter(|r| !r.is_empty()) {
            let mut f = row.split('|');
            let (title, artist) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
            let secs = f.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let song = track("aaaaaaaaaaa", title, artist, secs, false);
            let v = find_video_version(&song, &crate::raw_search::SearchAuth::anonymous()).await;
            eprintln!("{title} / {artist}: {:?}", v.map(|v| v.map(|v| v.video_id)));
        }
    }
}
