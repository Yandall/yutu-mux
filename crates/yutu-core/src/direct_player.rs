//! Direct stream resolution: one InnerTube `player` POST as the
//! `visionOS` client. Per yt-dlp's client table that client needs no
//! player JS, no signature decipher and no PO token, so its audio URLs
//! come back plain: one request (~0.3s) instead of a yt-dlp run
//! (~2.5s, mostly its watch-page download and interpreter start).
//!
//! Anonymous only. A `visitorData` token, read once from the YouTube
//! Music page and reused for [`VISITOR_TTL`], keeps the server's bot
//! check quiet (without it the answer is "Sign in to confirm you're not
//! a bot"). Signed-in Premium audio stays on the yt-dlp path.
//!
//! Rules: any failure here is only the caller's cue to fall back to
//! the yt-dlp sidecar, which stays the maintained path. Failures that
//! are about the client rather than one video (network, bot check that
//! a fresh token does not clear, ciphered URLs, a stream cut off past
//! 1 MiB reported by the caller via [`back_off`]) pause this path for
//! [`BACKOFF`], so a broken client costs one wasted request per window,
//! not one per song. The client definition mirrors yt-dlp's `visionos`
//! entry (`yt_dlp/extractor/youtube/_base.py`, Unlicense); update the
//! two together when YouTube changes it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::stream::StreamError;

const PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const CLIENT_NAME: &str = "VISIONOS";
/// `INNERTUBE_CONTEXT_CLIENT_NAME`, sent as `X-YouTube-Client-Name`.
const CLIENT_ID: &str = "101";
const CLIENT_VERSION: &str = "1.02";
const DEVICE_MAKE: &str = "Apple";
const DEVICE_MODEL: &str = "RealityDevice17,1";
const OS_NAME: &str = "visionOS";
const OS_VERSION: &str = "26.5.23O471";
/// The client's own user agent (yt-dlp's `visionos` entry).
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

/// How long one `visitorData` token is reused. A bot-check answer
/// refreshes it early.
pub const VISITOR_TTL: Duration = Duration::from_secs(6 * 3600);
/// How long the path rests after a client-level failure.
pub const BACKOFF: Duration = Duration::from_secs(10 * 60);
/// One `player` POST: well under the UI's resolve budget, so a stalled
/// request still leaves the yt-dlp fallback time to run.
const PLAYER_TIMEOUT: Duration = Duration::from_secs(6);

/// A resolved audio stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectStream {
    pub url: String,
    /// Bytes in the file, when the server said (`contentLength`).
    pub content_length: Option<u64>,
    pub itag: u64,
}

static VISITOR: Mutex<Option<(String, Instant)>> = Mutex::new(None);
static BACKED_OFF_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// True while the path rests after a client-level failure.
pub fn backed_off() -> bool {
    BACKED_OFF_AT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|at| at.elapsed() < BACKOFF)
}

/// Pause the path for [`BACKOFF`] (callers report failures found after
/// the resolve, e.g. a stream refused past 1 MiB or one mpv never
/// opened). `reason` is logged, never shown.
pub fn back_off(reason: &str) {
    let mut at = BACKED_OFF_AT.lock().unwrap_or_else(|e| e.into_inner());
    if at.is_none_or(|t| t.elapsed() >= BACKOFF) {
        crate::app_log::warn(
            "yutu-stream",
            format_args!(
                "direct resolver paused for {} min: {reason}",
                BACKOFF.as_secs() / 60
            ),
        );
    }
    *at = Some(Instant::now());
}

fn clear_backoff() {
    *BACKED_OFF_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Fetch the `visitorData` token ahead of the first song (startup), so
/// the first resolve is one request. Failures are fine: the resolve
/// retries the fetch.
pub async fn warm() {
    if let Err(e) = visitor_data(false).await {
        crate::app_log::info("yutu-stream", format_args!("visitor data warm-up: {e}"));
    }
}

/// The cached token, fetched when missing, stale, or `fresh` is asked.
async fn visitor_data(fresh: bool) -> Result<String, StreamError> {
    if !fresh {
        let cached = VISITOR.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some((v, at)) = cached {
            if at.elapsed() < VISITOR_TTL {
                return Ok(v);
            }
        }
    }
    let page = crate::ytm_token::fetch_login_page(None)
        .await
        .map_err(StreamError::Network)?;
    let v = crate::ytm_token::parse_visitor_id(&page)
        .ok_or_else(|| StreamError::Network("no visitor data on the page".into()))?;
    *VISITOR.lock().unwrap_or_else(|e| e.into_inner()) = Some((v.clone(), Instant::now()));
    Ok(v)
}

/// Resolve `video_id` to a plain audio URL with one `player` POST.
/// A bot-check answer refreshes the token and asks once more.
pub async fn resolve(video_id: &str) -> Result<DirectStream, StreamError> {
    if !crate::security::is_valid_video_id(video_id) {
        return Err(StreamError::NotFound {
            video_id: crate::security::truncate_for_log(video_id, 64),
        });
    }
    if backed_off() {
        return Err(StreamError::Network("direct resolver resting".into()));
    }
    let result = resolve_once(video_id, false).await;
    let result = match result {
        Err(Refusal::BotCheck) => resolve_once(video_id, true).await,
        other => other,
    };
    match result {
        Ok(stream) => {
            clear_backoff();
            Ok(stream)
        }
        Err(Refusal::Video(e)) => Err(e),
        Err(Refusal::BotCheck) => {
            back_off("bot check with a fresh visitor token");
            Err(StreamError::Network("bot check".into()))
        }
        Err(Refusal::Client(e)) => {
            back_off(&e.to_string());
            Err(e)
        }
    }
}

/// Why a resolve failed, which decides retry and backoff.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// "Sign in to confirm you're not a bot": a fresh token may help.
    BotCheck,
    /// This video only (unavailable, age-gated, ...): no backoff, yt-dlp
    /// may still find it with another client.
    Video(StreamError),
    /// The client or network: back off.
    Client(StreamError),
}

async fn resolve_once(video_id: &str, fresh_visitor: bool) -> Result<DirectStream, Refusal> {
    let visitor = visitor_data(fresh_visitor).await.map_err(Refusal::Client)?;
    let resp = crate::shared_client()
        .post(PLAYER_URL)
        .timeout(PLAYER_TIMEOUT)
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT)
        .header("Origin", "https://www.youtube.com")
        .header("X-YouTube-Client-Name", CLIENT_ID)
        .header("X-YouTube-Client-Version", CLIENT_VERSION)
        .header("X-Goog-Visitor-Id", &visitor)
        .body(player_body(video_id, &visitor).to_string())
        .send()
        .await
        .map_err(|e| Refusal::Client(StreamError::Network(format!("player request: {e}"))))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(Refusal::Client(StreamError::Network(format!(
            "player returned HTTP {status}"
        ))));
    }
    let value: Value = resp
        .json()
        .await
        .map_err(|e| Refusal::Client(StreamError::Network(format!("player JSON: {e}"))))?;
    pick_audio(&value, video_id)
}

/// The `player` request body for `video_id`.
fn player_body(video_id: &str, visitor: &str) -> Value {
    json!({
        "context": {
            "client": {
                "clientName": CLIENT_NAME,
                "clientVersion": CLIENT_VERSION,
                "deviceMake": DEVICE_MAKE,
                "deviceModel": DEVICE_MODEL,
                "userAgent": USER_AGENT,
                "osName": OS_NAME,
                "osVersion": OS_VERSION,
                "hl": "en",
                "visitorData": visitor,
            }
        },
        "videoId": video_id,
        "playbackContext": {
            "contentPlaybackContext": { "html5Preference": "HTML5_PREF_WANTS" }
        },
        "contentCheckOk": true,
        "racyCheckOk": true,
    })
}

/// The audio format to play, from a `player` response. Same order as
/// the yt-dlp path (`bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio`):
/// AAC in MP4 first, highest bitrate, then any audio. Only formats with
/// a plain `url` count (a `signatureCipher` one would need the player
/// JS). The default audio track wins over dubs, and the loudness-
/// compressed (`isDrc`) copies only play when nothing else is there.
fn pick_audio(resp: &Value, video_id: &str) -> Result<DirectStream, Refusal> {
    let status = resp
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    if status != "OK" {
        let reason = resp
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        if status == "LOGIN_REQUIRED" && reason.contains("bot") {
            return Err(Refusal::BotCheck);
        }
        return Err(Refusal::Video(StreamError::NotFound {
            video_id: video_id.to_string(),
        }));
    }
    let formats = resp
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let audio: Vec<&Value> = formats
        .iter()
        .filter(|f| {
            f.get("mimeType")
                .and_then(Value::as_str)
                .is_some_and(|m| m.starts_with("audio/"))
        })
        .collect();
    if audio.is_empty() {
        return Err(Refusal::Video(StreamError::NotFound {
            video_id: video_id.to_string(),
        }));
    }
    let rank = |f: &&&Value| {
        let mime = f.get("mimeType").and_then(Value::as_str).unwrap_or("");
        let default_track = f
            .pointer("/audioTrack/audioIsDefault")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let drc = f.get("isDrc").and_then(Value::as_bool).unwrap_or(false);
        let bitrate = f.get("bitrate").and_then(Value::as_u64).unwrap_or(0);
        (default_track, !drc, mime.starts_with("audio/mp4"), bitrate)
    };
    let best = audio
        .iter()
        .filter(|f| f.get("url").and_then(Value::as_str).is_some())
        .max_by_key(rank)
        .ok_or_else(|| {
            // Every audio format ciphered: the client changed under us.
            Refusal::Client(StreamError::Network(
                "player returned only ciphered audio".into(),
            ))
        })?;
    let url = best
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !crate::security::is_allowed_stream_url(&url) {
        return Err(Refusal::Client(StreamError::Network(
            "player returned untrusted URL".into(),
        )));
    }
    Ok(DirectStream {
        url,
        content_length: best
            .get("contentLength")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok()),
        itag: best.get("itag").and_then(Value::as_u64).unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(itag: u64, mime: &str, bitrate: u64, url: bool) -> Value {
        let mut f = json!({
            "itag": itag,
            "mimeType": mime,
            "bitrate": bitrate,
            "contentLength": "4172542",
        });
        if url {
            f["url"] = json!(format!(
                "https://rr1.googlevideo.com/videoplayback?itag={itag}"
            ));
        } else {
            f["signatureCipher"] = json!("s=abc&url=https%3A%2F%2Frr1.googlevideo.com");
        }
        f
    }

    fn ok(formats: Vec<Value>) -> Value {
        json!({
            "playabilityStatus": {"status": "OK"},
            "streamingData": {"adaptiveFormats": formats},
        })
    }

    #[test]
    fn body_is_the_visionos_client_with_visitor_data() {
        let b = player_body("JWW8KK8kd1I", "Cgt4eXo%3D");
        assert_eq!(b["videoId"], "JWW8KK8kd1I");
        assert_eq!(b["context"]["client"]["clientName"], "VISIONOS");
        assert_eq!(b["context"]["client"]["clientVersion"], CLIENT_VERSION);
        assert_eq!(b["context"]["client"]["visitorData"], "Cgt4eXo%3D");
        assert_eq!(b["contentCheckOk"], true);
        assert_eq!(b["racyCheckOk"], true);
    }

    #[test]
    fn picks_the_best_aac_like_the_ytdlp_path() {
        let resp = ok(vec![
            fmt(137, "video/mp4; codecs=\"avc1\"", 4_000_000, true),
            fmt(251, "audio/webm; codecs=\"opus\"", 160_000, true),
            fmt(139, "audio/mp4; codecs=\"mp4a.40.5\"", 48_000, true),
            fmt(140, "audio/mp4; codecs=\"mp4a.40.2\"", 130_000, true),
        ]);
        let s = pick_audio(&resp, "x").unwrap();
        assert_eq!(s.itag, 140);
        assert_eq!(s.content_length, Some(4_172_542));
        assert!(s.url.contains("itag=140"));
    }

    #[test]
    fn falls_back_to_any_audio_without_aac() {
        let resp = ok(vec![
            fmt(250, "audio/webm; codecs=\"opus\"", 70_000, true),
            fmt(251, "audio/webm; codecs=\"opus\"", 160_000, true),
        ]);
        assert_eq!(pick_audio(&resp, "x").unwrap().itag, 251);
    }

    #[test]
    fn skips_ciphered_drc_and_dubbed_formats() {
        let mut drc = fmt(141, "audio/mp4; codecs=\"mp4a.40.2\"", 260_000, true);
        drc["isDrc"] = json!(true);
        let mut dub = fmt(142, "audio/mp4; codecs=\"mp4a.40.2\"", 250_000, true);
        dub["audioTrack"] = json!({"audioIsDefault": false});
        let mut main = fmt(140, "audio/mp4; codecs=\"mp4a.40.2\"", 130_000, true);
        main["audioTrack"] = json!({"audioIsDefault": true});
        let resp = ok(vec![
            fmt(143, "audio/mp4; codecs=\"mp4a.40.2\"", 300_000, false),
            drc,
            dub,
            main,
        ]);
        assert_eq!(pick_audio(&resp, "x").unwrap().itag, 140);
    }

    #[test]
    fn only_ciphered_audio_is_a_client_failure() {
        let resp = ok(vec![fmt(140, "audio/mp4", 130_000, false)]);
        assert!(matches!(pick_audio(&resp, "x"), Err(Refusal::Client(_))));
    }

    #[test]
    fn bot_check_is_told_apart_from_an_unplayable_video() {
        let bot = json!({"playabilityStatus": {
            "status": "LOGIN_REQUIRED",
            "reason": "Sign in to confirm you\u{2019}re not a bot"
        }});
        assert_eq!(pick_audio(&bot, "x"), Err(Refusal::BotCheck));
        let age = json!({"playabilityStatus": {
            "status": "LOGIN_REQUIRED",
            "reason": "Sign in to confirm your age"
        }});
        assert!(matches!(pick_audio(&age, "x"), Err(Refusal::Video(_))));
        let gone = json!({"playabilityStatus": {"status": "UNPLAYABLE"}});
        assert!(matches!(pick_audio(&gone, "x"), Err(Refusal::Video(_))));
    }

    #[test]
    fn off_domain_urls_are_refused() {
        let mut f = fmt(140, "audio/mp4", 130_000, true);
        f["url"] = json!("https://evil.example/videoplayback");
        assert!(matches!(
            pick_audio(&ok(vec![f]), "x"),
            Err(Refusal::Client(_))
        ));
    }

    #[test]
    fn backoff_rests_the_path_until_a_success() {
        back_off("test");
        assert!(backed_off());
        clear_backoff();
        assert!(!backed_off());
    }

    /// Live: resolves a real song and checks googlevideo serves its last
    /// byte (the 1 MiB cutoff experiment some networks get would refuse
    /// it). Needs network. `YUTU_TEST_VIDEO_ID` overrides the song.
    #[tokio::test]
    #[ignore]
    async fn direct_resolve_plays_past_one_mib_live() {
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "JWW8KK8kd1I".into());
        let started = Instant::now();
        let s = resolve(&id).await.expect("direct resolve");
        eprintln!("resolved itag {} in {:?}", s.itag, started.elapsed());
        let len = s.content_length.expect("content length");
        assert!(len > 1024 * 1024, "song shorter than the cutoff");
        let resp = reqwest::Client::new()
            .get(&s.url)
            .header("User-Agent", USER_AGENT)
            .header("Range", format!("bytes={}-{}", len - 1, len - 1))
            .send()
            .await
            .expect("range request");
        assert_eq!(resp.status().as_u16(), 206, "last byte refused");
    }
}
