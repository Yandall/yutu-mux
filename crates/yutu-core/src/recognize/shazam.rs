//! Asks Shazam's (unofficial, unauthenticated) recognition endpoint
//! what a signature is. Sent: the signature (peaks only), two random
//! ids and a fixed placeholder location. Nothing that identifies the
//! user.

use super::signature::Signature;
use serde::Deserialize;
use std::time::Duration;

const ENDPOINT: &str = "https://amp.shazam.com/discovery/v5/en/US/android/-/tag";
const QUERY: &str =
    "sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&video=v3";
const USER_AGENT: &str = "Dalvik/2.1.0 (Linux; U; Android 14; Pixel 8 Build/AP2A.240805.005)";
/// The answer of a no-match without a hint: a short wait before the
/// next try with more audio.
const DEFAULT_RETRY: Duration = Duration::from_secs(3);

/// What Shazam said the song is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// Cover art (Shazam's), shown until the YouTube Music match lands.
    pub cover_url: Option<String>,
}

/// One answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Found(Heard),
    /// No match yet: more audio may help.
    NoMatch,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AskError {
    #[error("network: {0}")]
    Network(String),
    #[error("too many requests, wait {0:?}")]
    RateLimited(Duration),
    #[error("unexpected answer: {0}")]
    Unexpected(String),
}

/// A random version 4 UUID, lowercase.
fn uuid_v4() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        // Ids only keep the service's own bookkeeping apart.
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        b.copy_from_slice(&t.to_le_bytes());
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// The request body.
pub fn request_body(sig: &Signature, now_ms: u64) -> serde_json::Value {
    serde_json::json!({
        "geolocation": { "altitude": 0, "latitude": 0, "longitude": 0 },
        "signature": {
            "samplems": sig.duration_ms(),
            "timestamp": now_ms,
            "uri": sig.data_uri(),
        },
        "timestamp": now_ms,
        "timezone": "UTC",
    })
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    matches: Vec<serde_json::Value>,
    track: Option<Track>,
    /// Milliseconds to wait before asking again.
    retryms: Option<u64>,
}

#[derive(Deserialize)]
struct Track {
    title: Option<String>,
    subtitle: Option<String>,
    #[serde(default)]
    sections: Vec<Section>,
    images: Option<Images>,
}

#[derive(Deserialize)]
struct Section {
    #[serde(default)]
    metadata: Vec<Meta>,
}

#[derive(Deserialize)]
struct Meta {
    title: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct Images {
    coverarthq: Option<String>,
    coverart: Option<String>,
}

/// Reads an answer body. `Ok((answer, retry))`: `retry` is the wait the
/// service asks for before the next try.
pub fn parse_answer(body: &str) -> Result<(Answer, Duration), AskError> {
    let reply: Reply =
        serde_json::from_str(body).map_err(|e| AskError::Unexpected(format!("{e}")))?;
    let retry = reply
        .retryms
        .map(Duration::from_millis)
        .unwrap_or(DEFAULT_RETRY);
    let Some(track) = reply.track.filter(|_| !reply.matches.is_empty()) else {
        return Ok((Answer::NoMatch, retry));
    };
    let title = track.title.unwrap_or_default().trim().to_string();
    let artist = track.subtitle.unwrap_or_default().trim().to_string();
    if title.is_empty() {
        return Ok((Answer::NoMatch, retry));
    }
    let album = track
        .sections
        .iter()
        .flat_map(|s| &s.metadata)
        .find(|m| m.title.as_deref() == Some("Album"))
        .and_then(|m| m.text.clone())
        .filter(|t| !t.trim().is_empty());
    let cover_url = track
        .images
        .and_then(|i| i.coverarthq.or(i.coverart))
        .filter(|u| u.starts_with("https://"));
    Ok((
        Answer::Found(Heard {
            title,
            artist,
            album,
            cover_url,
        }),
        retry,
    ))
}

fn client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        crate::static_client_builder()
            .timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| crate::net::plain_client())
    })
}

/// Asks once. `Ok((answer, retry))` as in `parse_answer`.
pub async fn ask(sig: &Signature) -> Result<(Answer, Duration), AskError> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let url = format!("{ENDPOINT}/{}/{}?{QUERY}", uuid_v4(), uuid_v4());
    let resp = client()
        .post(url)
        .header("User-Agent", USER_AGENT)
        .header("Content-Language", "en_US")
        .json(&request_body(sig, now_ms))
        .send()
        .await
        .map_err(|e| AskError::Network(format!("{}", e.without_url())))?;
    let status = resp.status();
    if status.as_u16() == 429 {
        let wait = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs)
            .unwrap_or(Duration::from_secs(60));
        return Err(AskError::RateLimited(wait));
    }
    if !status.is_success() {
        return Err(AskError::Unexpected(format!("HTTP {}", status.as_u16())));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| AskError::Network(format!("{}", e.without_url())))?;
    parse_answer(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuids_are_version_4() {
        let a = uuid_v4();
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert!(matches!(&a[19..20], "8" | "9" | "a" | "b"));
        assert_ne!(a, uuid_v4());
    }

    #[test]
    fn a_match_names_the_song() {
        let body = r#"{"matches":[{"id":"1"}],"track":{"title":"Song ","subtitle":"Band",
            "sections":[{"metadata":[{"title":"Album","text":"Record"},{"title":"Released","text":"1999"}]}],
            "images":{"coverart":"https://img/x.jpg"}}}"#;
        let (answer, _) = parse_answer(body).unwrap();
        assert_eq!(
            answer,
            Answer::Found(Heard {
                title: "Song".into(),
                artist: "Band".into(),
                album: Some("Record".into()),
                cover_url: Some("https://img/x.jpg".into()),
            })
        );
    }

    #[test]
    fn no_match_keeps_the_retry_hint() {
        let (answer, retry) = parse_answer(r#"{"matches":[],"retryms":4000}"#).unwrap();
        assert_eq!(answer, Answer::NoMatch);
        assert_eq!(retry, Duration::from_secs(4));
        let (answer, retry) = parse_answer(r#"{"matches":[]}"#).unwrap();
        assert_eq!(answer, Answer::NoMatch);
        assert_eq!(retry, DEFAULT_RETRY);
    }

    #[test]
    fn garbage_is_unexpected() {
        assert!(matches!(
            parse_answer("<html>"),
            Err(AskError::Unexpected(_))
        ));
    }

    #[test]
    fn the_body_carries_no_location_and_the_signature() {
        let sig = Signature {
            samples: 16_000 * 4,
            bands: Default::default(),
        };
        let body = request_body(&sig, 1);
        assert_eq!(body["signature"]["samplems"], 4000);
        assert_eq!(body["geolocation"]["latitude"], 0);
        assert!(body["signature"]["uri"]
            .as_str()
            .unwrap()
            .starts_with("data:audio/vnd.shazam.sig;base64,"));
    }
}
