//! Report plays to YouTube Music, so the account's watch history,
//! recommendations and yearly recap see what is played in the app.
//!
//! The web player reports a play with two pings whose URLs come back in
//! the signed-in `player` response (`playbackTracking`):
//! `videostatsPlaybackUrl` (the play itself: this is what adds the song
//! to the account's history) and `videostatsWatchtimeUrl` (how long it
//! was heard). Both are GETs with the session cookie, plus a few
//! client params (`ver`, `c`, `cver`, `cpn`: a random 16-char client
//! playback nonce shared by the pings of one play). Same scheme as
//! ytmusicapi's `add_history_item`.
//!
//! Rules:
//! - On by default (the user can turn it off), signed-in only: anonymous sessions have no history to add
//!   to, so nothing is sent (see [`report_play`]).
//! - A play counts once per load, after [`should_report`] (real
//!   listening, not a skip): skipped songs never pollute the history.
//! - Only YouTube video ids are reported ([`is_video_id`]): local files
//!   never leave the machine.
//! - Best-effort: a failure is logged and dropped, never retried and
//!   never surfaced as a playback error.

/// Seconds of real listening before a play is reported (or half of a
/// shorter song).
pub const REPORT_AFTER_SECS: f64 = 30.0;

/// True once `listened_secs` of real playback (not seek jumps) is
/// enough to count as a play: [`REPORT_AFTER_SECS`], or half of a
/// shorter song. An unknown length (0) waits for the full threshold.
#[must_use]
pub fn should_report(listened_secs: f64, duration_secs: f64) -> bool {
    let threshold = if duration_secs > 0.0 {
        REPORT_AFTER_SECS.min(duration_secs / 2.0)
    } else {
        REPORT_AFTER_SECS
    };
    listened_secs >= threshold.max(1.0)
}

/// True for a YouTube video id (11 chars of `[A-Za-z0-9_-]`). Local
/// files and anything else never reach YouTube.
#[must_use]
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Tracking URLs from a `player` response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackTracking {
    /// `videostatsPlaybackUrl`: the play ping (adds to history).
    pub playback_url: String,
    /// `videostatsWatchtimeUrl`: the listening-time ping.
    pub watchtime_url: Option<String>,
}

/// Tracking URLs out of a raw `player` response body. `None` when the
/// response has no playback URL (anonymous, unplayable or a changed
/// format).
#[must_use]
pub fn parse_tracking(player: &serde_json::Value) -> Option<PlaybackTracking> {
    let url = |key: &str| {
        player
            .pointer(&format!("/playbackTracking/{key}/baseUrl"))
            .and_then(serde_json::Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .map(str::to_string)
    };
    Some(PlaybackTracking {
        playback_url: url("videostatsPlaybackUrl")?,
        watchtime_url: url("videostatsWatchtimeUrl"),
    })
}

/// Alphabet of the client playback nonce (same as the web player).
const CPN_ALPHABET: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";

/// Client playback nonce from 12 random bytes (16 chars, 6 bits each).
#[must_use]
pub fn cpn_from_bytes(bytes: [u8; 12]) -> String {
    let mut bits: u128 = 0;
    for b in bytes {
        bits = (bits << 8) | u128::from(b);
    }
    (0..16)
        .map(|i| CPN_ALPHABET[((bits >> (90 - 6 * i)) & 63) as usize] as char)
        .collect()
}

/// `url` plus extra query params (`&` or `?` as needed, values
/// percent-encoded only where they need it: ours are plain).
#[must_use]
pub fn with_params(url: &str, params: &[(&str, String)]) -> String {
    let mut out = url.to_string();
    for (key, value) in params {
        out.push(if out.contains('?') { '&' } else { '?' });
        out.push_str(key);
        out.push('=');
        out.push_str(value);
    }
    out
}

/// The play ping URL: the tracking URL plus the client params.
#[must_use]
pub fn playback_ping_url(tracking: &PlaybackTracking, cpn: &str, cver: &str) -> String {
    with_params(
        &tracking.playback_url,
        &[
            ("ver", "2".into()),
            ("c", "WEB_REMIX".into()),
            ("cver", cver.into()),
            ("cpn", cpn.into()),
        ],
    )
}

/// The watch-time ping URL for one stretch really heard, `from..to`
/// seconds into the song. The pings of one play (same `cpn`) add up:
/// YouTube Music resumes the song elsewhere at that sum.
#[must_use]
pub fn segment_ping_url(
    base: &str,
    cpn: &str,
    cver: &str,
    (from, to): (f64, f64),
    length_secs: f64,
) -> String {
    let from = from.max(0.0);
    let end = format!("{:.3}", to.max(from));
    with_params(
        base,
        &[
            ("ver", "2".into()),
            ("c", "WEB_REMIX".into()),
            ("cver", cver.into()),
            ("cpn", cpn.into()),
            ("st", format!("{from:.3}")),
            ("et", end.clone()),
            ("cmt", end),
            ("len", format!("{:.3}", length_secs.max(0.0))),
            ("state", "playing".into()),
        ],
    )
}

#[cfg(feature = "innertube")]
pub use net::{report_play, start_play, PlaySession};

#[cfg(feature = "innertube")]
mod net {
    use sha1::{Digest, Sha1};

    use super::{
        cpn_from_bytes, parse_tracking, playback_ping_url, segment_ping_url, PlaybackTracking,
    };
    use crate::innertube::{player_request_body, web_remix_version, USER_AGENT};
    use crate::raw_search::{with_auth, SearchAuth, ORIGIN};

    const PLAYER_URL: &str = "https://music.youtube.com/youtubei/v1/player?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

    /// One cap per request: a stalled report must never pile up.
    const REPORT_TIMEOUT_SECS: u64 = 20;

    /// Fresh nonce: SHA-1 of the clock, a process counter and the id
    /// (no RNG dependency; the nonce only has to differ per play).
    fn fresh_cpn(video_id: &str) -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut hasher = Sha1::new();
        hasher.update(nanos.to_le_bytes());
        hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
        hasher.update(video_id.as_bytes());
        let digest = hasher.finalize();
        let mut bytes = [0u8; 12];
        bytes.copy_from_slice(&digest[..12]);
        cpn_from_bytes(bytes)
    }

    async fn with_timeout<T>(
        what: &str,
        fut: impl std::future::Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        tokio::time::timeout(std::time::Duration::from_secs(REPORT_TIMEOUT_SECS), fut)
            .await
            .map_err(|_| format!("{what} timed out"))?
    }

    /// One GET to the stats endpoint (it answers 204 No Content).
    async fn ping(url: String, auth: &SearchAuth) -> Result<(), String> {
        let request = crate::shared_client()
            .get(url)
            .header("User-Agent", USER_AGENT)
            .header("X-Origin", ORIGIN)
            .header("Origin", ORIGIN)
            .header("Referer", "https://music.youtube.com/");
        let response = with_auth(request, auth)
            .send()
            .await
            .map_err(|e| format!("ping request: {e}"))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!("ping: HTTP {}", response.status()))
        }
    }

    /// One reported play: more listening adds to it ([`Self::heard`])
    /// without counting as another play.
    #[derive(Clone)]
    pub struct PlaySession {
        tracking: PlaybackTracking,
        cpn: String,
    }

    /// The tracking URLs are signed for the account: never printed.
    impl std::fmt::Debug for PlaySession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("PlaySession(..)")
        }
    }

    impl PlaySession {
        /// Report the stretch `from..to` (seconds into the song) of a
        /// `length_secs` song as heard. No-op without a watch-time URL.
        pub async fn heard(
            &self,
            from: f64,
            to: f64,
            length_secs: f64,
            auth: &SearchAuth,
        ) -> Result<(), String> {
            let Some(base) = &self.tracking.watchtime_url else {
                return Ok(());
            };
            let cver = web_remix_version();
            let url = segment_ping_url(base, &self.cpn, &cver, (from, to), length_secs);
            with_timeout("watch-time ping", ping(url, auth)).await
        }
    }

    /// Count one play of `video_id`: adds it to the account's history.
    /// `list` names the account queue it plays from (`cloud_queue.rs`),
    /// which makes that queue the one other devices continue. Needs a
    /// signed-in `auth`; an anonymous one returns an error without any
    /// request. Errors never carry cookie material.
    pub async fn start_play(
        video_id: &str,
        list: Option<&str>,
        auth: &SearchAuth,
    ) -> Result<PlaySession, String> {
        if !auth.authed() {
            return Err("not signed in".into());
        }
        if !super::is_video_id(video_id) {
            return Err("not a YouTube song".into());
        }
        let mut body = player_request_body(video_id, None);
        if let Some(list) = list {
            body["playlistId"] = list.into();
        }
        let request = crate::shared_client()
            .post(PLAYER_URL)
            .header("User-Agent", USER_AGENT)
            .header("X-Origin", ORIGIN)
            .header("Origin", ORIGIN)
            .header("Referer", "https://music.youtube.com/")
            .header("Content-Type", "application/json")
            .json(&body);
        let player: serde_json::Value = with_timeout("player", async {
            let response = with_auth(request, auth)
                .send()
                .await
                .map_err(|e| format!("player request: {e}"))?;
            if !response.status().is_success() {
                return Err(format!("player: HTTP {}", response.status()));
            }
            response
                .json()
                .await
                .map_err(|e| format!("player body: {e}"))
        })
        .await?;
        let tracking = parse_tracking(&player).ok_or("no playback tracking in the player reply")?;
        let cpn = fresh_cpn(video_id);
        let url = playback_ping_url(&tracking, &cpn, &web_remix_version());
        with_timeout("play ping", ping(url, auth)).await?;
        Ok(PlaySession { tracking, cpn })
    }

    /// Report one play of `video_id`, heard for `heard_secs` of a
    /// `length_secs` song (see [`start_play`]).
    pub async fn report_play(
        video_id: &str,
        auth: &SearchAuth,
        heard_secs: f64,
        length_secs: f64,
    ) -> Result<(), String> {
        let play = start_play(video_id, None, auth).await?;
        // Listening time is extra signal: the play already counts, so
        // a failure here is only logged.
        if let Err(e) = play.heard(0.0, heard_secs, length_secs, auth).await {
            crate::app_log::warn("yutu-report", format!("watch-time ping failed: {e}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_after_thirty_seconds_or_half_a_short_song() {
        assert!(!should_report(29.0, 200.0));
        assert!(should_report(30.0, 200.0));
        // Short song: half of it is enough.
        assert!(!should_report(9.0, 20.0));
        assert!(should_report(10.0, 20.0));
        // Unknown length waits for the full threshold.
        assert!(!should_report(29.9, 0.0));
        assert!(should_report(30.0, 0.0));
        // Never on nothing heard, even for a tiny clip.
        assert!(!should_report(0.0, 0.5));
    }

    #[test]
    fn a_later_stretch_pings_its_own_bounds() {
        let url = segment_ping_url("https://s/w?a=1", "n", "1", (30.0, 45.5), 200.0);
        assert!(url.contains("&st=30.000&et=45.500&cmt=45.500&len=200.000"));
        // Never backwards.
        let url = segment_ping_url("https://s/w?a=1", "n", "1", (30.0, 10.0), 200.0);
        assert!(url.contains("&st=30.000&et=30.000"));
    }

    #[test]
    fn only_youtube_ids_are_reported() {
        assert!(is_video_id("dQw4w9WgXcQ"));
        assert!(is_video_id("a-b_c1234XY"));
        assert!(!is_video_id("file:///home/me/song.mp3"));
        assert!(!is_video_id("dQw4w9WgXc"));
        assert!(!is_video_id("dQw4w9WgXc!"));
        assert!(!is_video_id(""));
    }

    #[test]
    fn tracking_urls_parse_from_the_player_reply() {
        let player = serde_json::json!({
            "playbackTracking": {
                "videostatsPlaybackUrl": {
                    "baseUrl": "https://s.youtube.com/api/stats/playback?cl=1&docid=dQw4w9WgXcQ"
                },
                "videostatsWatchtimeUrl": {
                    "baseUrl": "https://s.youtube.com/api/stats/watchtime?cl=1&docid=dQw4w9WgXcQ"
                }
            }
        });
        let tracking = parse_tracking(&player).unwrap();
        assert!(tracking.playback_url.contains("/stats/playback?"));
        assert!(tracking
            .watchtime_url
            .unwrap()
            .contains("/stats/watchtime?"));
    }

    #[test]
    fn missing_or_odd_tracking_is_none() {
        assert_eq!(parse_tracking(&serde_json::json!({})), None);
        let plain_http = serde_json::json!({
            "playbackTracking": {"videostatsPlaybackUrl": {"baseUrl": "http://x/y"}}
        });
        assert_eq!(parse_tracking(&plain_http), None);
        // Watch time is optional.
        let only_play = serde_json::json!({
            "playbackTracking": {"videostatsPlaybackUrl": {"baseUrl": "https://s.youtube.com/p?a=1"}}
        });
        assert_eq!(parse_tracking(&only_play).unwrap().watchtime_url, None);
    }

    #[test]
    fn cpn_is_sixteen_web_safe_chars() {
        let a = cpn_from_bytes([0; 12]);
        assert_eq!(a, "aaaaaaaaaaaaaaaa");
        let b = cpn_from_bytes([0xff; 12]);
        assert_eq!(b, "________________");
        let c = cpn_from_bytes([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(c.len(), 16);
        assert!(c.bytes().all(|ch| CPN_ALPHABET.contains(&ch)));
    }

    #[test]
    fn ping_urls_carry_the_client_params() {
        let tracking = PlaybackTracking {
            playback_url: "https://s.youtube.com/api/stats/playback?cl=1".into(),
            watchtime_url: None,
        };
        let url = playback_ping_url(&tracking, "abcdabcdabcdabcd", "1.20261208.01.00");
        assert_eq!(
            url,
            "https://s.youtube.com/api/stats/playback?cl=1&ver=2&c=WEB_REMIX\
             &cver=1.20261208.01.00&cpn=abcdabcdabcdabcd"
        );
        let wt = segment_ping_url(
            "https://s.youtube.com/api/stats/watchtime?cl=1",
            "abcdabcdabcdabcd",
            "1.0",
            (0.0, 31.5),
            200.0,
        );
        assert!(wt.contains("&st=0.000&et=31.500&cmt=31.500&len=200.000&state=playing"));
        assert_eq!(
            with_params("https://x/y", &[("a", "1".into())]),
            "https://x/y?a=1"
        );
    }

    /// Live: reports one play of `YUTU_TEST_VIDEO_ID` to the account in
    /// `YUTU_TEST_COOKIE_FILE` (check its YouTube Music history after).
    #[cfg(feature = "innertube")]
    #[tokio::test]
    #[ignore = "network + a signed-in cookie file; adds a real history entry"]
    async fn report_play_live() {
        let path = std::env::var("YUTU_TEST_COOKIE_FILE").expect("YUTU_TEST_COOKIE_FILE");
        let auth = crate::CookieAuth::from_file(std::path::Path::new(&path)).unwrap();
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "dQw4w9WgXcQ".into());
        let auth = crate::SearchAuth::from_cookie(&auth);
        report_play(&id, &auth, 30.0, 212.0).await.unwrap();
    }
}
