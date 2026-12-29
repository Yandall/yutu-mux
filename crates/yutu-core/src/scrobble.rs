//! ListenBrainz scrobbling: payload builders plus optional network
//! submission.
//!
//! `submit-listens` takes `single` listens (after real listening) and
//! `playing_now` announcements; the latter asks for the recording's
//! `recording_msid`, which love/hate feedback can use directly. Other
//! songs are matched by artist and title (`metadata/lookup`) to a
//! MusicBrainz recording id. Every request names the app in its
//! User-Agent, as ListenBrainz asks. All constructors are pure and always
//! available. Network submission lives behind the `submit` cargo feature
//! so unit tests never touch the network unless explicitly run as ignored
//! live tests with a token.

use serde_json::{json, Value};

/// ListenBrainz `submit-listens` endpoint.
pub const LISTENBRAINZ_SUBMIT_URL: &str = "https://api.listenbrainz.org/1/submit-listens";

/// ListenBrainz love/hate endpoint.
pub const LISTENBRAINZ_FEEDBACK_URL: &str =
    "https://api.listenbrainz.org/1/feedback/recording-feedback";

/// ListenBrainz artist + title to MusicBrainz recording lookup.
pub const LISTENBRAINZ_LOOKUP_URL: &str = "https://api.listenbrainz.org/1/metadata/lookup/";

/// User-Agent for every ListenBrainz request (generic, no contact data).
pub const LISTENBRAINZ_USER_AGENT: &str = concat!("yutu-mux/", env!("CARGO_PKG_VERSION"));

/// Which recording a love/hate applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LbRecording {
    /// ListenBrainz's own id (from a `playing_now` reply).
    Msid(String),
    /// MusicBrainz recording id (from `metadata/lookup`).
    Mbid(String),
}

/// Love/hate body: `score` is 1 (love), -1 (hate) or 0 (clear).
pub fn build_feedback_payload(recording: &LbRecording, score: i8) -> Value {
    let score = score.clamp(-1, 1);
    match recording {
        LbRecording::Msid(id) => json!({ "recording_msid": id, "score": score }),
        LbRecording::Mbid(id) => json!({ "recording_mbid": id, "score": score }),
    }
}

/// The `recording_msid` in a `playing_now` reply, wherever it sits (the
/// docs name the field but not its place).
pub fn find_recording_msid(reply: &Value) -> Option<String> {
    match reply {
        Value::Object(map) => {
            if let Some(Value::String(id)) = map.get("recording_msid") {
                if !id.is_empty() {
                    return Some(id.clone());
                }
            }
            map.values().find_map(find_recording_msid)
        }
        Value::Array(items) => items.iter().find_map(find_recording_msid),
        _ => None,
    }
}

/// The recording MBID in a `metadata/lookup` reply; `None` when nothing
/// matched (an empty object, or a missing/empty/null id).
pub fn parse_lookup_mbid(reply: &Value) -> Option<String> {
    reply
        .get("recording_mbid")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// Artist name as ListenBrainz knows it: YouTube's auto-generated
/// `Artist - Topic` channels lose the suffix.
pub fn clean_artist(artist: &str) -> String {
    let a = artist.trim();
    a.strip_suffix(" - Topic").unwrap_or(a).trim().to_owned()
}

/// Scrobble eligibility (the common scrobbling rule ListenBrainz
/// recommends): the track is longer than 30 s and was heard for half its
/// length or 4 minutes, whichever comes first. An unknown length (0)
/// waits the full 4 minutes.
pub fn should_scrobble(duration_secs: f64, listened_secs: f64) -> bool {
    if duration_secs > 0.0 && duration_secs <= 30.0 {
        return false;
    }
    let threshold = if duration_secs > 0.0 {
        (duration_secs / 2.0).min(240.0)
    } else {
        240.0
    };
    listened_secs >= threshold
}

fn listen_metadata(artist: &str, track: &str, album: Option<&str>) -> Value {
    let artist = clean_artist(artist);
    let mut metadata = serde_json::Map::new();
    metadata.insert("artist_name".to_owned(), json!(artist));
    metadata.insert("artist_names".to_owned(), json!([artist]));
    metadata.insert("track_name".to_owned(), json!(track.trim()));
    if let Some(album) = album {
        if !album.trim().is_empty() {
            metadata.insert("release_name".to_owned(), json!(album.trim()));
        }
    }
    metadata.insert(
        "additional_info".to_owned(),
        json!({ "submission_client": "yutu-mux" }),
    );
    Value::Object(metadata)
}

/// Build a ListenBrainz `submit-listens` body with `listen_type: single`.
///
/// Shape:
/// ```json
/// {"listen_type":"single","payload":[{"listened_at":123,
///   "track_metadata":{"artist_name":"a","track_name":"t","release_name":"r"}}]}
/// ```
/// `release_name` is omitted when `album` is `None`/empty. An `artist_names`
/// array is also emitted alongside the canonical singular `artist_name` for
/// forward compatibility with newer validators.
pub fn build_listen_payload(
    artist: &str,
    track: &str,
    album: Option<&str>,
    listened_at: i64,
) -> Value {
    json!({
        "listen_type": "single",
        "payload": [
            {
                "listened_at": listened_at,
                "track_metadata": listen_metadata(artist, track, album),
            }
        ]
    })
}

/// Build a ListenBrainz `playing_now` body (no `listened_at`).
pub fn build_playing_now_payload(artist: &str, track: &str, album: Option<&str>) -> Value {
    json!({
        "listen_type": "playing_now",
        "payload": [ { "track_metadata": listen_metadata(artist, track, album) } ]
    })
}

#[cfg(feature = "submit")]
fn lb_client() -> Result<reqwest::Client, String> {
    crate::net::client_builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(LISTENBRAINZ_USER_AGENT)
        .build()
        .map_err(|e| format!("listenbrainz client build failed: {e}"))
}

/// Send one authorized ListenBrainz request and return the reply JSON
/// (`Null` for an empty body). The token never reaches error messages.
#[cfg(feature = "submit")]
async fn lb_send(request: reqwest::RequestBuilder, token: &str) -> Result<Value, String> {
    let response = request
        .header("Authorization", format!("Token {}", token.trim()))
        .send()
        .await
        .map_err(|e| format!("listenbrainz request failed: {e}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = body.chars().take(300).collect();
        return Err(format!("listenbrainz http {status}: {snippet}"));
    }
    Ok(serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// POST a `single` listen to ListenBrainz.
#[cfg(feature = "submit")]
pub async fn submit_listenbrainz_listen(payload: &Value, token: &str) -> Result<(), String> {
    let client = lb_client()?;
    lb_send(client.post(LISTENBRAINZ_SUBMIT_URL).json(payload), token)
        .await
        .map(|_| ())
}

/// POST a `playing_now` announcement, asking for the recording's
/// `recording_msid` (returned when ListenBrainz sends one).
#[cfg(feature = "submit")]
pub async fn submit_listenbrainz_playing_now(
    payload: &Value,
    token: &str,
) -> Result<Option<String>, String> {
    let client = lb_client()?;
    let reply = lb_send(
        client
            .post(LISTENBRAINZ_SUBMIT_URL)
            .query(&[("return_msid", "true")])
            .json(payload),
        token,
    )
    .await?;
    Ok(find_recording_msid(&reply))
}

/// Match a song to its MusicBrainz recording id by artist and title.
#[cfg(feature = "submit")]
pub async fn listenbrainz_lookup(
    artist: &str,
    track: &str,
    album: Option<&str>,
    token: &str,
) -> Result<Option<String>, String> {
    let client = lb_client()?;
    let artist = clean_artist(artist);
    let mut query = vec![
        ("artist_name", artist.as_str()),
        ("recording_name", track.trim()),
    ];
    if let Some(album) = album.map(str::trim).filter(|a| !a.is_empty()) {
        query.push(("release_name", album));
    }
    let reply = lb_send(client.get(LISTENBRAINZ_LOOKUP_URL).query(&query), token).await?;
    Ok(parse_lookup_mbid(&reply))
}

/// Love (1), hate (-1) or clear (0) one song. Uses `msid` when known,
/// otherwise looks the song up first (pausing a second between the two
/// requests, per the rate limit). `Ok(false)`: ListenBrainz knows no
/// such recording, nothing was sent.
#[cfg(feature = "submit")]
pub async fn submit_listenbrainz_feedback(
    msid: Option<String>,
    artist: &str,
    track: &str,
    album: Option<&str>,
    score: i8,
    token: &str,
) -> Result<bool, String> {
    let recording = match msid {
        Some(id) => LbRecording::Msid(id),
        None => match listenbrainz_lookup(artist, track, album, token).await? {
            Some(id) => {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                LbRecording::Mbid(id)
            }
            None => return Ok(false),
        },
    };
    let client = lb_client()?;
    let payload = build_feedback_payload(&recording, score);
    lb_send(client.post(LISTENBRAINZ_FEEDBACK_URL).json(&payload), token).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrobble_rule_half_or_240_cap() {
        // Short track: half of 200 = 100.
        assert!(should_scrobble(200.0, 100.0));
        assert!(!should_scrobble(200.0, 99.0));
        // Long track: min(240, 300) = 240.
        assert!(should_scrobble(600.0, 240.0));
        assert!(!should_scrobble(600.0, 239.0));
        // 30 s or shorter never scrobbles, however long it plays.
        assert!(!should_scrobble(30.0, 30.0));
        assert!(should_scrobble(31.0, 15.5));
        // Unknown length waits the full 4 minutes.
        assert!(!should_scrobble(0.0, 239.0));
        assert!(should_scrobble(0.0, 240.0));
    }

    #[test]
    fn topic_channels_lose_the_suffix() {
        assert_eq!(clean_artist("Daft Punk - Topic"), "Daft Punk");
        assert_eq!(clean_artist(" Simon & Garfunkel "), "Simon & Garfunkel");
    }

    #[test]
    fn playing_now_payload_shape() {
        let v = build_playing_now_payload("X - Topic", "T", None);
        assert_eq!(v["listen_type"], json!("playing_now"));
        assert!(v["payload"][0].get("listened_at").is_none());
        assert_eq!(v["payload"][0]["track_metadata"]["artist_name"], json!("X"));
    }

    #[test]
    fn listen_payload_shape() {
        let v = build_listen_payload("The Beatles", "Yesterday", Some("Help!"), 123);
        assert_eq!(v["listen_type"], json!("single"));
        let p = &v["payload"][0];
        assert_eq!(p["listened_at"], json!(123));
        assert_eq!(p["track_metadata"]["track_name"], json!("Yesterday"));
        assert_eq!(p["track_metadata"]["artist_name"], json!("The Beatles"));
        assert_eq!(p["track_metadata"]["release_name"], json!("Help!"));
    }

    #[test]
    fn listen_payload_omits_empty_release() {
        let v = build_listen_payload("A", "T", None, 7);
        assert!(v["payload"][0]["track_metadata"]
            .get("release_name")
            .is_none());
        // artist_names array present for newer validators.
        assert_eq!(
            v["payload"][0]["track_metadata"]["artist_names"],
            json!(["A"])
        );
    }

    #[test]
    fn feedback_payloads_and_replies() {
        let love = build_feedback_payload(&LbRecording::Msid("m1".into()), 1);
        assert_eq!(love, json!({ "recording_msid": "m1", "score": 1 }));
        let hate = build_feedback_payload(&LbRecording::Mbid("b1".into()), -1);
        assert_eq!(hate, json!({ "recording_mbid": "b1", "score": -1 }));
        // Out-of-range scores clamp.
        let clamped = build_feedback_payload(&LbRecording::Mbid("b1".into()), 5);
        assert_eq!(clamped["score"], json!(1));
        // msid found at the top level or nested; absent or empty is none.
        assert_eq!(
            find_recording_msid(&json!({"status":"ok","recording_msid":"x"})).as_deref(),
            Some("x")
        );
        assert_eq!(
            find_recording_msid(&json!({"payload":[{"recording_msid":"y"}]})).as_deref(),
            Some("y")
        );
        assert_eq!(find_recording_msid(&json!({"status":"ok"})), None);
        assert_eq!(find_recording_msid(&json!({"recording_msid":""})), None);
        // Lookup: a match, then every no-match shape.
        assert_eq!(
            parse_lookup_mbid(&json!({"recording_mbid":"r1","recording_name":"T"})).as_deref(),
            Some("r1")
        );
        assert_eq!(parse_lookup_mbid(&json!({})), None);
        assert_eq!(parse_lookup_mbid(&json!({"recording_mbid": null})), None);
        assert_eq!(parse_lookup_mbid(&json!({"recording_mbid": ""})), None);
        assert_eq!(parse_lookup_mbid(&Value::Null), None);
        assert!(LISTENBRAINZ_USER_AGENT.starts_with("yutu-mux/"));
    }

    #[test]
    fn scrobble_endpoint_url() {
        assert_eq!(
            LISTENBRAINZ_SUBMIT_URL,
            "https://api.listenbrainz.org/1/submit-listens"
        );
    }

    #[cfg(feature = "submit")]
    #[tokio::test]
    #[ignore]
    async fn live_listenbrainz_submit_sends_single() {
        let token = std::env::var("LISTENBRAINZ_TEST_TOKEN").unwrap_or_default();
        if token.is_empty() {
            println!("SKIP: LISTENBRAINZ_TEST_TOKEN not set");
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1_700_000_000);
        let payload = build_listen_payload(
            "yutu-mux test artist",
            "yutu-mux test track",
            None,
            now - 60,
        );
        if let Err(e) = submit_listenbrainz_listen(&payload, &token).await {
            panic!("live ListenBrainz submit failed: {e}");
        }
    }
}
