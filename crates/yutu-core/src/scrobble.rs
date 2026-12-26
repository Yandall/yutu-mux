//! Scrobbling payload builders plus optional network submission.
//!
//! Covers two targets:
//! - Last.fm Audioscrobbler 2.0: `track.scrobble`, `track.updateNowPlaying`
//!   and the desktop auth flow (`auth.getToken`, browser approval,
//!   `auth.getSession`). Every call is signed via `api_sig` (md5 of sorted
//!   `key+value` concat + shared secret) and asks for JSON replies.
//! - ListenBrainz `submit-listens`: `single` listens and `playing_now`.
//!
//! All constructors are pure and always available. Network submission lives
//! behind the `submit` cargo feature so unit tests never touch the network
//! unless explicitly run as ignored live tests with credentials.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Last.fm Audioscrobbler 2.0 endpoint.
pub const LASTFM_API_URL: &str = "https://ws.audioscrobbler.com/2.0/";

/// Last.fm page where the user approves a desktop auth token.
pub const LASTFM_AUTH_URL: &str = "https://www.last.fm/api/auth/";

/// ListenBrainz `submit-listens` endpoint.
pub const LISTENBRAINZ_SUBMIT_URL: &str = "https://api.listenbrainz.org/1/submit-listens";

/// Last.fm error code for a token the user has not approved yet.
pub const LASTFM_ERR_UNAUTHORIZED_TOKEN: i64 = 14;

/// One play to scrobble (or announce as now playing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scrobble {
    pub artist: String,
    pub track: String,
    pub timestamp_unix: i64,
    pub album: Option<String>,
    /// Track length in seconds, 0 when unknown (then not sent).
    #[serde(default)]
    pub duration_secs: u32,
}

impl Scrobble {
    pub fn new(artist: &str, track: &str, timestamp_unix: i64, album: Option<&str>) -> Self {
        Self {
            artist: clean_artist(artist),
            track: track.trim().to_owned(),
            timestamp_unix,
            album: album
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(str::to_owned),
            duration_secs: 0,
        }
    }

    /// Same play with its length known.
    #[must_use]
    pub fn with_duration(mut self, duration_secs: u32) -> Self {
        self.duration_secs = duration_secs;
        self
    }
}

/// Artist name as Last.fm and ListenBrainz know it: YouTube's
/// auto-generated `Artist - Topic` channels lose the suffix.
pub fn clean_artist(artist: &str) -> String {
    let a = artist.trim();
    a.strip_suffix(" - Topic").unwrap_or(a).trim().to_owned()
}

/// A Last.fm session from `auth.getSession`. `Debug` hides the key.
#[derive(Clone, PartialEq, Eq)]
pub struct LastfmSession {
    /// Last.fm username.
    pub name: String,
    /// Session key (`sk`): lets the app scrobble to this account.
    pub key: String,
}

impl std::fmt::Debug for LastfmSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LastfmSession")
            .field("name", &self.name)
            .field("key", &"<redacted>")
            .finish()
    }
}

/// Last.fm `api_sig`: md5 hex (lowercase) of the concatenation of every
/// `key + value` in byte-sorted key order, with the shared `secret` appended.
///
/// `params` must NOT already contain `api_sig` or `format`; callers pass the
/// exact map that will be sent (minus the signature itself).
/// `BTreeMap` iteration is already sorted, which is what makes the signature
/// deterministic regardless of insertion order.
pub fn api_sig(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut buf = String::new();
    for (k, v) in params.iter() {
        buf.push_str(k);
        buf.push_str(v);
    }
    buf.push_str(secret);
    format!("{:x}", md5::compute(buf.as_bytes()))
}

/// Sign `params` (adds `api_sig`), then ask for a JSON reply (`format` is
/// never part of the signature).
fn sign(mut params: BTreeMap<String, String>, secret: &str) -> BTreeMap<String, String> {
    let sig = api_sig(&params, secret);
    params.insert("api_sig".to_owned(), sig);
    params.insert("format".to_owned(), "json".to_owned());
    params
}

/// The shared `track.*` fields of one play.
fn track_params(
    method: &str,
    scrobble: &Scrobble,
    api_key: &str,
    sk: &str,
) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    params.insert("method".to_owned(), method.to_owned());
    params.insert("api_key".to_owned(), api_key.trim().to_owned());
    params.insert("sk".to_owned(), sk.trim().to_owned());
    params.insert("artist".to_owned(), scrobble.artist.clone());
    params.insert("track".to_owned(), scrobble.track.clone());
    if let Some(album) = scrobble.album.as_deref() {
        if !album.is_empty() {
            params.insert("album".to_owned(), album.to_owned());
        }
    }
    if scrobble.duration_secs > 0 {
        params.insert("duration".to_owned(), scrobble.duration_secs.to_string());
    }
    params
}

/// Build the signed `track.scrobble` parameter map (ready to POST as
/// `application/x-www-form-urlencoded`).
///
/// Includes `method=track.scrobble`, `api_key`, `sk` (session key), `artist`,
/// `track`, `timestamp` (when the play started), plus `album` and
/// `duration` when known, then `api_sig` and `format=json`.
pub fn build_scrobble_params(
    scrobble: &Scrobble,
    api_key: &str,
    sk: &str,
    secret: &str,
) -> BTreeMap<String, String> {
    let mut params = track_params("track.scrobble", scrobble, api_key, sk);
    params.insert("timestamp".to_owned(), scrobble.timestamp_unix.to_string());
    sign(params, secret.trim())
}

/// Build the signed `track.updateNowPlaying` map: the same fields as a
/// scrobble without the timestamp.
pub fn build_now_playing_params(
    scrobble: &Scrobble,
    api_key: &str,
    sk: &str,
    secret: &str,
) -> BTreeMap<String, String> {
    sign(
        track_params("track.updateNowPlaying", scrobble, api_key, sk),
        secret.trim(),
    )
}

/// Build the signed `auth.getToken` map (desktop auth, step 1).
pub fn build_get_token_params(api_key: &str, secret: &str) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    params.insert("method".to_owned(), "auth.getToken".to_owned());
    params.insert("api_key".to_owned(), api_key.trim().to_owned());
    sign(params, secret.trim())
}

/// Build the signed `auth.getSession` map (desktop auth, step 3).
pub fn build_get_session_params(
    api_key: &str,
    secret: &str,
    token: &str,
) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    params.insert("method".to_owned(), "auth.getSession".to_owned());
    params.insert("api_key".to_owned(), api_key.trim().to_owned());
    params.insert("token".to_owned(), token.to_owned());
    sign(params, secret.trim())
}

/// The page where the user approves `token` (desktop auth, step 2).
pub fn lastfm_auth_url(api_key: &str, token: &str) -> String {
    let mut url = LASTFM_AUTH_URL.to_owned();
    url.push_str("?api_key=");
    url.push_str(&percent_encode(api_key.trim()));
    url.push_str("&token=");
    url.push_str(&percent_encode(token));
    url
}

/// Percent-encode everything outside the URL-safe unreserved set.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A Last.fm error reply (`{"error": 9, "message": "..."}`), if `body` is one.
pub fn lastfm_error(body: &str) -> Option<(i64, String)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let code = v.get("error")?;
    let code = code
        .as_i64()
        .or_else(|| code.as_str().and_then(|s| s.parse().ok()))?;
    let message = v
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Some((code, message))
}

/// Why Last.fm accepted the request but dropped the scrobble, if it did
/// (`@attr.accepted == 0`, reason from `ignoredMessage.code`).
pub fn lastfm_ignored_reason(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let scrobbles = v.get("scrobbles")?;
    let as_num = |x: &Value| {
        x.as_i64()
            .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
    };
    let accepted = scrobbles
        .get("@attr")
        .and_then(|a| a.get("accepted"))
        .and_then(as_num)?;
    if accepted > 0 {
        return None;
    }
    let scrobble = scrobbles.get("scrobble")?;
    let scrobble = scrobble
        .as_array()
        .and_then(|a| a.first())
        .unwrap_or(scrobble);
    let code = scrobble
        .get("ignoredMessage")
        .and_then(|m| m.get("code"))
        .and_then(as_num)
        .unwrap_or(0);
    Some(
        match code {
            1 => "artist ignored",
            2 => "track ignored",
            3 => "timestamp too old",
            4 => "timestamp too new",
            5 => "daily scrobble limit reached",
            _ => "scrobble ignored",
        }
        .to_owned(),
    )
}

/// The session in an `auth.getSession` reply.
pub fn parse_lastfm_session(body: &str) -> Option<LastfmSession> {
    let v: Value = serde_json::from_str(body).ok()?;
    let session = v.get("session")?;
    let name = session.get("name")?.as_str()?.to_owned();
    let key = session.get("key")?.as_str()?.to_owned();
    (!key.is_empty()).then_some(LastfmSession { name, key })
}

/// The token in an `auth.getToken` reply.
pub fn parse_lastfm_token(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let token = v.get("token")?.as_str()?;
    (!token.is_empty()).then(|| token.to_owned())
}

/// Scrobble eligibility, per the Last.fm rules: the track is longer than
/// 30 s and was heard for half its length or 4 minutes, whichever comes
/// first. An unknown length (0) waits the full 4 minutes.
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

/// POST a signed Last.fm map and return the reply body, or the Last.fm
/// error. Never logs `params`: they carry the session key and signature.
#[cfg(feature = "submit")]
async fn lastfm_post(params: &BTreeMap<String, String>) -> Result<String, LastfmFailure> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| LastfmFailure::other(format!("last.fm client build failed: {e}")))?;
    let response = client
        .post(LASTFM_API_URL)
        .form(params)
        .send()
        .await
        .map_err(|e| LastfmFailure::other(format!("last.fm request failed: {e}")))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| LastfmFailure::other(format!("last.fm read body failed: {e}")))?;
    if let Some((code, message)) = lastfm_error(&body) {
        return Err(LastfmFailure {
            code: Some(code),
            message: format!("last.fm error {code}: {message}"),
        });
    }
    if !status.is_success() {
        let snippet: String = body.chars().take(300).collect();
        return Err(LastfmFailure::other(format!(
            "last.fm http {status}: {snippet}"
        )));
    }
    Ok(body)
}

#[cfg(feature = "submit")]
struct LastfmFailure {
    code: Option<i64>,
    message: String,
}

#[cfg(feature = "submit")]
impl LastfmFailure {
    fn other(message: String) -> Self {
        Self {
            code: None,
            message,
        }
    }
}

/// POST a signed `track.scrobble` map to Last.fm. A reply that accepts
/// the request but ignores the scrobble is an error too.
#[cfg(feature = "submit")]
pub async fn submit_lastfm_scrobble(params: &BTreeMap<String, String>) -> Result<(), String> {
    let body = lastfm_post(params).await.map_err(|f| f.message)?;
    match lastfm_ignored_reason(&body) {
        Some(reason) => Err(format!("last.fm: {reason}")),
        None => Ok(()),
    }
}

/// POST a signed `track.updateNowPlaying` map to Last.fm.
#[cfg(feature = "submit")]
pub async fn submit_lastfm_now_playing(params: &BTreeMap<String, String>) -> Result<(), String> {
    lastfm_post(params).await.map(|_| ()).map_err(|f| f.message)
}

/// Desktop auth step 1: a fresh token for the user to approve.
#[cfg(feature = "submit")]
pub async fn lastfm_get_token(api_key: &str, secret: &str) -> Result<String, String> {
    let body = lastfm_post(&build_get_token_params(api_key, secret))
        .await
        .map_err(|f| f.message)?;
    parse_lastfm_token(&body).ok_or_else(|| "last.fm sent no token".to_owned())
}

/// Desktop auth step 3: trade an approved token for a session.
/// `Ok(None)` while the user has not approved it yet.
#[cfg(feature = "submit")]
pub async fn lastfm_get_session(
    api_key: &str,
    secret: &str,
    token: &str,
) -> Result<Option<LastfmSession>, String> {
    match lastfm_post(&build_get_session_params(api_key, secret, token)).await {
        Ok(body) => parse_lastfm_session(&body)
            .map(Some)
            .ok_or_else(|| "last.fm sent no session".to_owned()),
        Err(f) if f.code == Some(LASTFM_ERR_UNAUTHORIZED_TOKEN) => Ok(None),
        Err(f) => Err(f.message),
    }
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

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn sig_empty_params_is_md5_of_secret() {
        // md5("secret"): pins the algorithm + hex encoding.
        let sig = api_sig(&BTreeMap::new(), "secret");
        assert_eq!(sig, "5ebe2294ecd0e0f08eab7690d2a6ee69");
    }

    #[test]
    fn sig_is_insertion_order_independent() {
        let a = map(&[("b", "2"), ("a", "1")]);
        let b = map(&[("a", "1"), ("b", "2")]);
        assert_eq!(api_sig(&a, "s"), api_sig(&b, "s"));
    }

    #[test]
    fn sig_changes_when_a_value_changes() {
        let a = map(&[("artist", "Cher"), ("track", "Believe")]);
        let b = map(&[("artist", "Cher"), ("track", "Believe!")]);
        assert_ne!(api_sig(&a, "s"), api_sig(&b, "s"));
    }

    #[test]
    fn sig_keys_sort_bytewise() {
        // "B" (0x42) sorts before "a" (0x61) bytewise.
        let params = map(&[("a", "1"), ("B", "2")]);
        // concat "B2a1" + "s"
        let expect = format!("{:x}", md5::compute("B2a1s".as_bytes()));
        assert_eq!(api_sig(&params, "s"), expect);
    }

    #[test]
    fn scrobble_params_include_signature() {
        let s = Scrobble::new("The Beatles", "Yesterday", 1_700_000_000, Some("Help!"));
        let params = build_scrobble_params(&s, "APIKEY", "SK", "SECRET");
        assert_eq!(params["method"], "track.scrobble");
        assert_eq!(params["artist"], "The Beatles");
        assert_eq!(params["track"], "Yesterday");
        assert_eq!(params["timestamp"], "1700000000");
        assert_eq!(params["album"], "Help!");
        assert_eq!(params["format"], "json");
        let mut unsigned = params.clone();
        let sig = unsigned.remove("api_sig").unwrap();
        unsigned.remove("format");
        assert_eq!(sig, api_sig(&unsigned, "SECRET"));
    }

    #[test]
    fn scrobble_params_omit_empty_album() {
        let s = Scrobble::new("A", "T", 42, None);
        let params = build_scrobble_params(&s, "K", "SK", "S");
        assert!(!params.contains_key("album"));
        assert!(params.contains_key("api_sig"));
    }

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
    fn now_playing_params_sign_without_timestamp() {
        let s = Scrobble::new("A", "T", 99, Some("R")).with_duration(201);
        let params = build_now_playing_params(&s, "K", "SK", "S");
        assert_eq!(params["method"], "track.updateNowPlaying");
        assert_eq!(params["duration"], "201");
        assert!(!params.contains_key("timestamp"));
        let mut unsigned = params.clone();
        let sig = unsigned.remove("api_sig").unwrap();
        unsigned.remove("format");
        assert_eq!(sig, api_sig(&unsigned, "S"));
    }

    #[test]
    fn auth_params_and_url() {
        let token = build_get_token_params("K", "S");
        assert_eq!(token["method"], "auth.getToken");
        assert!(!token.contains_key("sk"));
        let session = build_get_session_params("K", "S", "TOK");
        assert_eq!(session["method"], "auth.getSession");
        assert_eq!(session["token"], "TOK");
        let mut unsigned = session.clone();
        let sig = unsigned.remove("api_sig").unwrap();
        unsigned.remove("format");
        assert_eq!(sig, api_sig(&unsigned, "S"));
        assert_eq!(
            lastfm_auth_url(" key ", "a b"),
            "https://www.last.fm/api/auth/?api_key=key&token=a%20b"
        );
    }

    #[test]
    fn topic_channels_lose_the_suffix() {
        assert_eq!(clean_artist("Daft Punk - Topic"), "Daft Punk");
        assert_eq!(clean_artist(" Simon & Garfunkel "), "Simon & Garfunkel");
        let s = Scrobble::new("Queen - Topic", " Bohemian Rhapsody ", 1, Some(" "));
        assert_eq!(s.artist, "Queen");
        assert_eq!(s.track, "Bohemian Rhapsody");
        assert_eq!(s.album, None);
    }

    #[test]
    fn lastfm_replies_parse() {
        assert_eq!(
            lastfm_error(r#"{"error":9,"message":"Invalid session key"}"#),
            Some((9, "Invalid session key".into()))
        );
        assert_eq!(lastfm_error(r#"{"token":"t"}"#), None);
        assert_eq!(
            parse_lastfm_token(r#"{"token":"abc"}"#).as_deref(),
            Some("abc")
        );
        let session =
            parse_lastfm_session(r#"{"session":{"name":"alice","key":"k1","subscriber":0}}"#)
                .unwrap();
        assert_eq!(session.name, "alice");
        assert_eq!(session.key, "k1");
        assert!(
            !format!("{session:?}").contains("k1"),
            "Debug hides the key"
        );
        let ok = r##"{"scrobbles":{"scrobble":{"ignoredMessage":{"code":"0","#text":""}},"@attr":{"accepted":1,"ignored":0}}}"##;
        assert_eq!(lastfm_ignored_reason(ok), None);
        let old = r##"{"scrobbles":{"scrobble":{"ignoredMessage":{"code":"3","#text":"Timestamp failed filter"}},"@attr":{"accepted":0,"ignored":1}}}"##;
        assert_eq!(
            lastfm_ignored_reason(old).as_deref(),
            Some("timestamp too old")
        );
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
    fn scrobble_endpoint_urls() {
        assert_eq!(LASTFM_API_URL, "https://ws.audioscrobbler.com/2.0/");
        assert_eq!(
            LISTENBRAINZ_SUBMIT_URL,
            "https://api.listenbrainz.org/1/submit-listens"
        );
        assert!(LASTFM_API_URL.starts_with("https://"));
        assert!(LISTENBRAINZ_SUBMIT_URL.starts_with("https://"));
    }

    #[test]
    fn built_params_still_sign_correctly() {
        let s = Scrobble::new("A", "T", 1, Some("R"));
        let params = build_scrobble_params(&s, "K", "SK", "S");
        let mut unsigned = params.clone();
        let sig = unsigned.remove("api_sig").expect("api_sig present");
        unsigned.remove("format");
        assert_eq!(sig, api_sig(&unsigned, "S"));
        // Same inputs sign identically; a different secret signs differently.
        let again = build_scrobble_params(&s, "K", "SK", "S");
        assert_eq!(again["api_sig"], sig);
        let other = build_scrobble_params(&s, "K", "SK", "OTHER");
        assert_ne!(other["api_sig"], sig);
    }

    #[cfg(feature = "submit")]
    #[tokio::test]
    #[ignore]
    async fn live_lastfm_scrobble_submits() {
        let api_key = std::env::var("LASTFM_TEST_API_KEY").unwrap_or_default();
        if api_key.is_empty() {
            println!("SKIP: LASTFM_TEST_API_KEY not set");
            return;
        }
        let sk = std::env::var("LASTFM_TEST_SK").unwrap_or_default();
        if sk.is_empty() {
            println!("SKIP: LASTFM_TEST_SK not set");
            return;
        }
        let secret = std::env::var("LASTFM_TEST_SECRET").unwrap_or_default();
        if secret.is_empty() {
            println!("SKIP: LASTFM_TEST_SECRET not set");
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1_700_000_000);
        let scrobble = Scrobble::new(
            "yutu-mux test artist",
            "yutu-mux test track",
            now - 60,
            None,
        );
        let params = build_scrobble_params(&scrobble, &api_key, &sk, &secret);
        if let Err(e) = submit_lastfm_scrobble(&params).await {
            panic!("live Last.fm scrobble failed: {e}");
        }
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
