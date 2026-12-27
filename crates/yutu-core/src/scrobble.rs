//! ListenBrainz scrobbling: payload builders plus optional network
//! submission.
//!
//! `submit-listens` takes `single` listens (after real listening) and
//! `playing_now` announcements. All constructors are pure and always
//! available. Network submission lives behind the `submit` cargo feature
//! so unit tests never touch the network unless explicitly run as ignored
//! live tests with a token.

use serde_json::{json, Value};

/// ListenBrainz `submit-listens` endpoint.
pub const LISTENBRAINZ_SUBMIT_URL: &str = "https://api.listenbrainz.org/1/submit-listens";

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

/// POST a `submit-listens` payload (`single` or `playing_now`) to
/// ListenBrainz.
///
/// Requires the `submit` cargo feature. Sends `payload` as JSON with
/// `Authorization: Token {token}` and a 15 s timeout. Returns `Ok(())` on
/// HTTP 2xx. The token itself is never included in error messages.
#[cfg(feature = "submit")]
pub async fn submit_listenbrainz_listen(payload: &Value, token: &str) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("listenbrainz client build failed: {e}"))?;
    let response = client
        .post(LISTENBRAINZ_SUBMIT_URL)
        .header("Authorization", format!("Token {}", token.trim()))
        .json(payload)
        .send()
        .await
        .map_err(|e| format!("listenbrainz request failed: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(500).collect();
        return Err(format!(
            "listenbrainz submit failed: http {status}: {snippet}"
        ));
    }
    Ok(())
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
