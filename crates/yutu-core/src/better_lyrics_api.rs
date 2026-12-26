//! The Better Lyrics API (`lyrics.api.dacubeking.com`), the full
//! catalog behind the Better Lyrics extension: Apple-style word-timed
//! TTML (its own "golyrics", Spicy Lyrics and BiniLyrics), QQ Music's
//! word timing (QRC), KuGou and LRCLIB, streamed in one answer.
//!
//! Access: the API gives a 24 h session (a JWT, bound to the caller's
//! IP) to a browser that passed Cloudflare Turnstile on its own
//! `/challenge` page, which is how its extension works too. The
//! `yutu-mux-login --lyrics-check` helper runs that page in the system
//! web view, in a window that is never shown; the widget is set to
//! "interaction-only", so a trusted browser passes by itself. Nothing
//! solves, fakes or disguises the check: when it wants a person the
//! helper says so and the app keeps using the open Unison catalog
//! (`better_lyrics.rs`), retrying the check later with a backoff.
//!
//! The session is kept in one file of the data folder (`0600`), renewed
//! an hour before it expires, and dropped when the API refuses it. One
//! request per song.

use std::path::Path;
#[cfg(feature = "lyrics")]
use std::path::PathBuf;

use crate::better_lyrics::unison_to_result;
use crate::lyrics_providers::{LyricLine, LyricWord, LyricsResult};

/// The API's base URL.
pub const API_URL: &str = "https://lyrics.api.dacubeking.com/";
/// Renew a session this long before it expires.
const RENEW_BEFORE_SECS: u64 = 60 * 60;
/// Cap on one lyrics answer (every provider's lyrics, a few hundred KB).
#[cfg(feature = "lyrics")]
const MAX_STREAM_BYTES: usize = 8 * 1024 * 1024;
/// Cap on the check helper's answer (a token is about 1 KB).
const MAX_CHECK_OUTPUT: u64 = 64 * 1024;
/// The helper gives up by itself after 90 s; past this it is killed.
const CHECK_KILL_AFTER: std::time::Duration = std::time::Duration::from_secs(120);

#[cfg(feature = "lyrics")]
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ------------------------------------------------------------ session

/// A lyrics session (the API's JWT). Debug never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiSession {
    jwt: String,
    expires_at: u64,
}

impl std::fmt::Debug for ApiSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiSession")
            .field("jwt", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl ApiSession {
    /// Read a JWT: three base64url parts, the middle one JSON with a
    /// numeric `exp`. `None` for anything else.
    pub fn from_jwt(jwt: &str) -> Option<Self> {
        let jwt = jwt.trim();
        let ok_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if jwt.len() > 8 * 1024 || !jwt.chars().all(ok_char) {
            return None;
        }
        let parts: Vec<&str> = jwt.split('.').collect();
        if parts.len() != 3 || parts.iter().any(|p| p.is_empty()) {
            return None;
        }
        let payload = base64url(parts[1])?;
        let claims: serde_json::Value = serde_json::from_slice(&payload).ok()?;
        let exp = claims.get("exp")?.as_f64()?;
        (exp.is_finite() && exp > 0.0).then(|| ApiSession {
            jwt: jwt.to_string(),
            expires_at: exp as u64,
        })
    }

    /// The token sent with each request.
    pub fn jwt(&self) -> &str {
        &self.jwt
    }

    /// Expiry, in Unix seconds.
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    /// Still good for a request at `now` (a minute of margin).
    pub fn usable_at(&self, now: u64) -> bool {
        self.expires_at > now + 60
    }

    /// Time to fetch the next one (an hour before expiry).
    pub fn renew_due_at(&self, now: u64) -> bool {
        self.expires_at <= now + RENEW_BEFORE_SECS
    }
}

/// Decode unpadded (or padded) base64url.
fn base64url(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ------------------------------------------------------- the check

/// How a browser check ended.
#[derive(Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// Passed: the Turnstile token to trade for a session.
    Token(String),
    /// Cloudflare wanted a person: nobody is asked, the open catalog
    /// stays in use.
    Interactive,
    /// The helper could not run or the check failed.
    Failed(String),
}

impl std::fmt::Debug for CheckOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CheckOutcome::Token(_) => f.write_str("Token([redacted])"),
            CheckOutcome::Interactive => f.write_str("Interactive"),
            CheckOutcome::Failed(e) => f.debug_tuple("Failed").field(e).finish(),
        }
    }
}

/// The helper's answer: its last non-empty stdout line is
/// `token <t>`, `interactive` or `failed <reason>`.
pub fn parse_check_output(out: &[u8]) -> Option<CheckOutcome> {
    if out.len() as u64 >= MAX_CHECK_OUTPUT {
        return None;
    }
    let text = std::str::from_utf8(out).ok()?;
    let line = text.lines().rev().find(|l| !l.trim().is_empty())?.trim();
    if let Some(t) = line.strip_prefix("token ") {
        let t = t.trim();
        return (!t.is_empty() && !t.contains(char::is_whitespace))
            .then(|| CheckOutcome::Token(t.to_string()));
    }
    if line == "interactive" {
        return Some(CheckOutcome::Interactive);
    }
    line.strip_prefix("failed ")
        .map(|e| CheckOutcome::Failed(e.trim().to_string()))
}

/// Run the helper's hidden check and wait for it (blocking; the helper
/// is killed if it outlives [`CHECK_KILL_AFTER`]). Its stderr is
/// dropped: a web engine's log can quote page state.
pub fn run_check(helper: &Path) -> CheckOutcome {
    use std::io::Read as _;
    use std::process::Stdio;
    let mut cmd = crate::ytdlp::sidecar_command(&helper.to_string_lossy());
    cmd.arg("--lyrics-check")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return CheckOutcome::Failed(format!("could not start the check: {e}")),
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return CheckOutcome::Failed("could not read the check".to_string());
    };
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.take(MAX_CHECK_OUTPUT).read_to_end(&mut out);
        out
    });
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < CHECK_KILL_AFTER => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    match (parse_check_output(&out), status) {
        (Some(outcome), _) => outcome,
        (None, None) => CheckOutcome::Failed("the check did not finish".to_string()),
        (None, Some(s)) if cfg!(target_os = "linux") && s.code() == Some(127) => {
            CheckOutcome::Failed("the check needs WebKitGTK 4.1".to_string())
        }
        (None, Some(s)) => CheckOutcome::Failed(format!("the check closed unexpectedly ({s})")),
    }
}

// ------------------------------------------------------- the answer

/// Server-sent events of a body: `(event, data)` per block, `data:`
/// lines joined. Blocks without data are skipped.
pub fn sse_events(body: &str) -> Vec<(String, String)> {
    let body = body.replace("\r\n", "\n");
    let mut out = Vec::new();
    for block in body.split("\n\n") {
        let mut event = String::new();
        let mut data = String::new();
        for line in block.lines() {
            if let Some(v) = line.strip_prefix("event:") {
                event = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("data:") {
                data.push_str(v.trim());
            }
        }
        if !data.is_empty() {
            out.push((event, data));
        }
    }
    out
}

/// Whether a parsed answer has word timing.
fn has_words(r: &LyricsResult) -> bool {
    r.synced.iter().any(|l| !l.words.is_empty())
}

/// `lyrics` that is either the payload itself or JSON carrying it under
/// `key` (the API wraps some providers' answers).
fn unwrap_json<'a>(raw: &'a str, key: &str) -> std::borrow::Cow<'a, str> {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(v) => match v.get(key).and_then(|t| t.as_str()) {
            Some(t) => std::borrow::Cow::Owned(t.to_string()),
            None => std::borrow::Cow::Borrowed(raw),
        },
        Err(_) => std::borrow::Cow::Borrowed(raw),
    }
}

/// The best lyrics in one API answer: word timing first (the API's own
/// TTML, then Spicy Lyrics, BiniLyrics, QQ), then line timing (same
/// TTML order, LRCLIB, KuGou, QQ), then LRCLIB's plain text. Spicy sits
/// where the Better Lyrics extension ranks it.
pub fn stream_to_result(body: &str) -> Result<LyricsResult, String> {
    let mut best: Option<(u8, LyricsResult)> = None;
    let mut offer = |rank: u8, result: Result<LyricsResult, String>| {
        let Ok(r) = result else { return };
        if best.as_ref().is_none_or(|(b, _)| rank < *b) {
            best = Some((rank, r));
        }
    };
    // Synced answers rank by word timing; plain ones go last.
    let timed = |r: &Result<LyricsResult, String>, word: u8, line: u8| match r {
        Ok(r) if has_words(r) => word,
        Ok(r) if !r.synced.is_empty() => line,
        _ => 11,
    };
    for (event, data) in sse_events(body) {
        if event != "provider" {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&data) else {
            continue;
        };
        let results = &v["results"];
        let field = |k: &str| results[k].as_str().filter(|s| !s.trim().is_empty());
        match v["provider"].as_str().unwrap_or_default() {
            "golyrics" => {
                if let Some(raw) = field("lyrics") {
                    let r = unison_to_result("ttml", &unwrap_json(raw, "ttml"));
                    let rank = timed(&r, 0, 4);
                    offer(rank, r);
                }
            }
            "spicy" => {
                if let Some(raw) = field("lyrics") {
                    let r = unison_to_result("ttml", raw);
                    let rank = timed(&r, 1, 5);
                    offer(rank, r);
                }
            }
            "binimum" => {
                if let Some(raw) = field("lyrics") {
                    let r = unison_to_result("ttml", raw);
                    let rank = timed(&r, 2, 6);
                    offer(rank, r);
                }
            }
            "qq" => {
                if let Some(raw) = field("lyrics") {
                    let r = qrc_result(&unwrap_json(raw, "lyrics"));
                    let rank = timed(&r, 3, 9);
                    offer(rank, r);
                }
            }
            "lrclib" => {
                if let Some(raw) = field("synced") {
                    offer(7, unison_to_result("lrc", raw).and_then(require_synced));
                }
                if let Some(raw) = field("plain") {
                    offer(10, unison_to_result("plain", raw));
                }
            }
            "kugou" => {
                if let Some(raw) = field("lyrics") {
                    let lrc = unwrap_json(raw, "lyrics");
                    offer(8, unison_to_result("lrc", &lrc).and_then(require_synced));
                }
            }
            _ => {}
        }
    }
    best.map(|(_, r)| r)
        .ok_or_else(|| "better lyrics: no lyrics found".to_string())
}

fn require_synced(r: LyricsResult) -> Result<LyricsResult, String> {
    if r.synced.is_empty() {
        Err("better lyrics: no lyrics found".to_string())
    } else {
        Ok(r)
    }
}

// ------------------------------------------------------------- QRC

/// QQ Music's QRC as lyrics (see [`parse_qrc`]).
fn qrc_result(text: &str) -> Result<LyricsResult, String> {
    let synced = parse_qrc(text);
    if synced.iter().all(|l| l.text.trim().is_empty()) {
        return Err("better lyrics: no lyrics found".to_string());
    }
    let plain = synced
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(LyricsResult {
        plain,
        synced,
        instrumental: false,
    })
}

/// The QRC text, out of its XML wrapper when it has one
/// (`<Lyric_1 LyricContent="...">`).
fn qrc_content(text: &str) -> String {
    let Some(at) = text.find("LyricContent=\"") else {
        return text.to_string();
    };
    let rest = &text[at + "LyricContent=\"".len()..];
    // The attribute ends at the quote followed by `/>`, `>` or another
    // attribute; lyrics can hold bare quotes.
    let end = rest
        .match_indices('"')
        .map(|(i, _)| i)
        .find(|&i| {
            let after = rest[i + 1..].trim_start();
            after.starts_with("/>")
                || after.starts_with('>')
                || after.split_once('=').is_some_and(|(k, _)| {
                    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
        })
        .unwrap_or(rest.len());
    rest[..end]
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// `[start,duration]rest` at the head of a QRC line.
fn qrc_head(line: &str) -> Option<(u64, &str)> {
    let inner = line.strip_prefix('[')?;
    let close = inner.find(']')?;
    let (start, dur) = inner[..close].split_once(',')?;
    let num = |s: &str| s.trim().parse::<u64>().ok();
    num(dur)?;
    Some((num(start)?, &inner[close + 1..]))
}

/// `text(start,duration)` syllables of a QRC line, plus any text after
/// the last one.
fn qrc_syllables(rest: &str) -> (Vec<(String, u64, u64)>, String) {
    let mut out = Vec::new();
    let mut from = 0;
    let mut search = 0;
    while let Some(open) = rest[search..].find('(').map(|i| search + i) {
        let timing = rest[open + 1..].find(')').and_then(|close| {
            let (a, b) = rest[open + 1..open + 1 + close].split_once(',')?;
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
            (digits(a) && digits(b)).then(|| (a.parse().ok(), b.parse().ok(), open + 2 + close))
        });
        match timing {
            Some((Some(start), Some(dur), end)) => {
                out.push((rest[from..open].to_string(), start, dur));
                from = end;
                search = end;
            }
            // A literal parenthesis in the lyric.
            _ => search = open + 1,
        }
    }
    (out, rest[from..].to_string())
}

/// Lines that only credit people ("Lyrics by: ...", "作词：...") or name
/// the song ("Title - Artist"): QRC opens with them.
fn is_credit(text: &str) -> bool {
    let t = text.trim();
    let label = t.split([':', '：']).next().unwrap_or(t);
    let labeled = (t.contains(':') || t.contains('：')) && label.chars().count() <= 24;
    labeled || t.contains(" - ")
}

/// QQ Music's syllable format: `[start,duration]` lines whose syllables
/// are `text(start,duration)`. Tag lines (`[ti:...]`, `[kana:...]`) are
/// skipped and so is the opening title/credit block. Separators ride on
/// the previous word, so the words always spell the line.
pub fn parse_qrc(text: &str) -> Vec<LyricLine> {
    let content = qrc_content(text);
    let mut lines: Vec<LyricLine> = Vec::new();
    let mut opening = true;
    for raw in content.lines() {
        let raw = raw.trim();
        let Some((start, rest)) = qrc_head(raw) else {
            continue;
        };
        let (syllables, tail) = qrc_syllables(rest);
        let mut words: Vec<LyricWord> = Vec::new();
        for (text, s, d) in syllables {
            if text.trim().is_empty() {
                // A timed space: it belongs to the word before it.
                if let Some(prev) = words.last_mut() {
                    prev.text.push_str(&text);
                }
                continue;
            }
            words.push(LyricWord {
                start_ms: s,
                end_ms: s + d,
                text,
            });
        }
        if let Some(last) = words.last_mut() {
            last.text.push_str(&tail);
        }
        if let Some(first) = words.first_mut() {
            first.text = first.text.trim_start().to_string();
        }
        if let Some(last) = words.last_mut() {
            last.text = last.text.trim_end().to_string();
        }
        words.retain(|w| !w.text.is_empty());
        let line_text: String = words.iter().map(|w| w.text.as_str()).collect();
        let plain = if words.is_empty() {
            rest.trim().to_string()
        } else {
            line_text
        };
        if opening {
            if plain.is_empty() || is_credit(&plain) {
                continue;
            }
            opening = false;
        }
        lines.push(LyricLine {
            start_ms: start,
            text: plain,
            words,
            ..Default::default()
        });
    }
    lines.sort_by_key(|l| l.start_ms);
    lines
}

// --------------------------------------------------------- network

/// Why the API gave no lyrics.
#[cfg(feature = "lyrics")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// The session was refused (expired, or the IP changed).
    Rejected,
    /// Anything else (no lyrics, network, a server error).
    Failed(String),
}

/// Trade a Turnstile token for a session.
#[cfg(feature = "lyrics")]
pub async fn verify_token(token: &str) -> Result<ApiSession, String> {
    let client = crate::lyrics_providers::lyrics_client()?;
    let response = client
        .post(format!("{API_URL}verify-turnstile"))
        .json(&serde_json::json!({ "token": token }))
        .send()
        .await
        .map_err(|_| "better lyrics verification failed: transport error".to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "better lyrics verification failed: http {}",
            status.as_u16()
        ));
    }
    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|_| "better lyrics verification parse failed".to_string())?;
    body.get("jwt")
        .and_then(|j| j.as_str())
        .and_then(ApiSession::from_jwt)
        .ok_or_else(|| "better lyrics verification returned no session".to_string())
}

/// One lyrics request: every provider's answer, the best kept
/// ([`stream_to_result`]).
#[cfg(feature = "lyrics")]
pub async fn fetch_api_lyrics(
    session: &ApiSession,
    video_id: &str,
    artist: &str,
    title: &str,
    album: Option<&str>,
    duration_secs: u32,
) -> Result<LyricsResult, ApiError> {
    let client = crate::lyrics_providers::lyrics_client().map_err(ApiError::Failed)?;
    let mut form: Vec<(&str, String)> = vec![("videoId", video_id.to_string())];
    if !title.trim().is_empty() {
        form.push(("song", title.to_string()));
    }
    if !artist.trim().is_empty() {
        form.push(("artist", artist.to_string()));
    }
    if duration_secs > 0 {
        form.push(("duration", duration_secs.to_string()));
    }
    if let Some(album) = album.filter(|a| !a.trim().is_empty()) {
        form.push(("album", album.to_string()));
    }
    form.push(("alwaysFetchMetadata", "false".to_string()));
    form.push(("token", session.jwt().to_string()));
    let mut response = client
        .post(format!("{API_URL}v2/lyrics"))
        .timeout(std::time::Duration::from_secs(20))
        .form(&form)
        .send()
        .await
        .map_err(|e| {
            ApiError::Failed(if e.is_timeout() {
                "better lyrics request failed: timeout".to_string()
            } else {
                "better lyrics request failed: transport error".to_string()
            })
        })?;
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err(ApiError::Rejected);
    }
    if !response.status().is_success() {
        return Err(ApiError::Failed(format!(
            "better lyrics request failed: http {status}"
        )));
    }
    let mut body: Vec<u8> = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                body.extend_from_slice(&chunk);
                if body.len() > MAX_STREAM_BYTES {
                    return Err(ApiError::Failed(
                        "better lyrics: answer too large".to_string(),
                    ));
                }
                // Every provider has answered: no need to wait for the
                // stream to close.
                let tail = &body[body.len().saturating_sub(chunk.len() + 64)..];
                if tail.windows(11).any(|w| w == b"event: done") {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) if !body.is_empty() => break,
            Err(_) => {
                return Err(ApiError::Failed(
                    "better lyrics request failed: transport error".to_string(),
                ))
            }
        }
    }
    stream_to_result(&String::from_utf8_lossy(&body)).map_err(ApiError::Failed)
}

// ------------------------------------------------- shared session

#[cfg(feature = "lyrics")]
struct Shared {
    enabled: bool,
    helper: Option<PathBuf>,
    store: Option<PathBuf>,
    loaded: bool,
    session: Option<ApiSession>,
    obtained: Option<std::time::Instant>,
    checking: bool,
    retry_at: Option<std::time::Instant>,
    failures: u32,
}

#[cfg(feature = "lyrics")]
static SHARED: std::sync::Mutex<Shared> = std::sync::Mutex::new(Shared {
    enabled: false,
    helper: None,
    store: None,
    loaded: false,
    session: None,
    obtained: None,
    checking: false,
    retry_at: None,
    failures: 0,
});

#[cfg(feature = "lyrics")]
fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Wait before the next check after `failures` failed ones in a row.
pub fn check_backoff(failures: u32) -> std::time::Duration {
    let mins = match failures {
        0 | 1 => 10,
        2 => 30,
        3 => 120,
        _ => 360,
    };
    std::time::Duration::from_secs(mins * 60)
}

/// What the full catalog is doing, for Settings and `ctl state`.
#[cfg(feature = "lyrics")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiStatus {
    /// Switched off: the open catalog only.
    Off,
    /// No helper beside the app (the check cannot run).
    NoHelper,
    /// A session is ready.
    Ready,
    /// A check is running.
    Checking,
    /// The last check failed; the open catalog is in use until the next.
    Waiting,
}

/// Set the switch, the helper and the session file. Off forgets the
/// session (memory and file).
#[cfg(feature = "lyrics")]
pub fn configure(enabled: bool, helper: Option<PathBuf>, store: Option<PathBuf>) {
    let mut g = shared();
    if !enabled {
        g.session = None;
        g.obtained = None;
        if let Some(path) = g.store.as_ref().or(store.as_ref()) {
            let _ = std::fs::remove_file(path);
        }
    }
    if g.store != store {
        g.loaded = false;
    }
    g.enabled = enabled;
    g.helper = helper;
    g.store = store;
}

/// See [`ApiStatus`].
#[cfg(feature = "lyrics")]
pub fn status() -> ApiStatus {
    let g = shared();
    if !g.enabled {
        ApiStatus::Off
    } else if g.helper.is_none() {
        ApiStatus::NoHelper
    } else if g.session.as_ref().is_some_and(|s| s.usable_at(now_secs())) {
        ApiStatus::Ready
    } else if g.checking {
        ApiStatus::Checking
    } else {
        ApiStatus::Waiting
    }
}

#[cfg(feature = "lyrics")]
fn load_store(path: &Path) -> Option<ApiSession> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 16 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    ApiSession::from_jwt(&text).filter(|s| s.usable_at(now_secs()))
}

#[cfg(feature = "lyrics")]
fn save_store(path: &Path, session: &ApiSession) {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let written = opts
        .open(&tmp)
        .and_then(|mut f| f.write_all(session.jwt().as_bytes()));
    if written.is_ok() {
        let _ = std::fs::rename(&tmp, path);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Start a check when one is due (no usable session, or renewal time)
/// and none is running or resting. Needs a Tokio runtime.
#[cfg(feature = "lyrics")]
fn kick(g: &mut Shared) {
    if !g.enabled {
        return;
    }
    if !g.loaded {
        g.loaded = true;
        if g.session.is_none() {
            g.session = g.store.as_deref().and_then(load_store);
        }
    }
    let now = now_secs();
    let due = g.session.as_ref().is_none_or(|s| s.renew_due_at(now));
    let resting = g.retry_at.is_some_and(|t| std::time::Instant::now() < t);
    let Some(helper) = g.helper.clone() else {
        return;
    };
    if !due || g.checking || resting {
        return;
    }
    let Ok(rt) = tokio::runtime::Handle::try_current() else {
        return;
    };
    g.checking = true;
    rt.spawn(acquire(helper));
}

#[cfg(feature = "lyrics")]
async fn acquire(helper: PathBuf) {
    let outcome = tokio::task::spawn_blocking(move || run_check(&helper))
        .await
        .unwrap_or_else(|_| CheckOutcome::Failed("the check task failed".to_string()));
    let result = match outcome {
        CheckOutcome::Token(token) => verify_token(&token).await,
        CheckOutcome::Interactive => Err("the check wanted a person".to_string()),
        CheckOutcome::Failed(e) => Err(e),
    };
    let mut g = shared();
    g.checking = false;
    match result {
        Ok(session) if g.enabled => {
            if let Some(path) = g.store.clone() {
                save_store(&path, &session);
            }
            g.session = Some(session);
            g.obtained = Some(std::time::Instant::now());
            g.failures = 0;
            g.retry_at = None;
            crate::app_log::info("yutu-lyrics", "better lyrics: full catalog ready");
        }
        Ok(_) => {}
        Err(e) => {
            g.failures += 1;
            let wait = check_backoff(g.failures);
            g.retry_at = Some(std::time::Instant::now() + wait);
            crate::app_log::info(
                "yutu-lyrics",
                format_args!(
                    "better lyrics: {e}; open catalog for {} min",
                    wait.as_secs() / 60
                ),
            );
        }
    }
}

/// Start the check early (at launch) so the first song finds a session.
#[cfg(feature = "lyrics")]
pub fn prewarm() {
    kick(&mut shared());
}

/// A usable session, starting a check when one is due and waiting up to
/// `wait` for a running one. `None`: switched off, no helper, or no
/// session in time (the open catalog answers then).
#[cfg(feature = "lyrics")]
pub async fn session(wait: std::time::Duration) -> Option<ApiSession> {
    let deadline = std::time::Instant::now() + wait;
    {
        let mut g = shared();
        kick(&mut g);
    }
    loop {
        {
            let g = shared();
            if !g.enabled {
                return None;
            }
            if let Some(s) = g.session.as_ref().filter(|s| s.usable_at(now_secs())) {
                return Some(s.clone());
            }
            if !g.checking {
                return None;
            }
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

/// The API refused `session`: forget it so the next request checks
/// again. A session refused soon after it was made means the check is
/// not worth repeating right away: that counts as a failed check.
#[cfg(feature = "lyrics")]
pub fn session_rejected(session: &ApiSession) {
    let mut g = shared();
    if g.session.as_ref() != Some(session) {
        return;
    }
    g.session = None;
    if let Some(path) = g.store.clone() {
        let _ = std::fs::remove_file(path);
    }
    let fresh = g
        .obtained
        .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(10 * 60));
    g.obtained = None;
    if fresh {
        g.failures += 1;
        g.retry_at = Some(std::time::Instant::now() + check_backoff(g.failures));
    }
}

/// How long a lyrics fetch waits for a running check before using the
/// open catalog.
#[cfg(feature = "lyrics")]
pub const SESSION_WAIT: std::time::Duration = std::time::Duration::from_secs(12);

/// Lyrics from the full catalog, or `None` when it has no session or no
/// lyrics for the song (the caller then asks the open catalog). A
/// refused session is checked again once.
#[cfg(feature = "lyrics")]
pub async fn fetch_full_catalog(
    video_id: &str,
    artist: &str,
    title: &str,
    album: Option<&str>,
    duration_secs: u32,
) -> Option<LyricsResult> {
    for _ in 0..2 {
        let s = session(SESSION_WAIT).await?;
        match fetch_api_lyrics(&s, video_id, artist, title, album, duration_secs).await {
            Ok(r) => return Some(r),
            Err(ApiError::Rejected) => session_rejected(&s),
            Err(ApiError::Failed(_)) => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(s: &str) -> String {
        // Tiny encoder for test JWTs.
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let bytes = s.as_bytes();
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n =
                chunk.iter().fold(0u32, |a, &b| (a << 8) | u32::from(b)) << (8 * (3 - chunk.len()));
            for i in 0..=chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
        }
        out
    }

    fn jwt(exp: u64) -> String {
        format!(
            "{}.{}.sig",
            b64(r#"{"alg":"HS256"}"#),
            b64(&format!(r#"{{"iat":1,"exp":{exp},"ip":"x"}}"#))
        )
    }

    #[test]
    fn sessions_read_their_expiry_and_never_print() {
        let s = ApiSession::from_jwt(&jwt(2_000_000_000)).expect("valid");
        assert_eq!(s.expires_at(), 2_000_000_000);
        assert!(s.usable_at(1_999_990_000));
        assert!(!s.usable_at(1_999_999_990));
        assert!(!s.renew_due_at(1_999_990_000 - 3600));
        assert!(s.renew_due_at(1_999_997_000));
        assert!(!format!("{s:?}").contains("sig"));
        for bad in [
            "",
            "a.b",
            "a.b.c.d",
            "a..c",
            "x y.z.w",
            &format!("a.{}.c", b64("{}")),
        ] {
            assert_eq!(ApiSession::from_jwt(bad), None, "{bad}");
        }
    }

    #[test]
    fn check_answers_parse_like_the_sign_in_window() {
        assert_eq!(
            parse_check_output(b"noise\ntoken 0.abc_DEF\n"),
            Some(CheckOutcome::Token("0.abc_DEF".into()))
        );
        assert_eq!(
            parse_check_output(b"interactive\n"),
            Some(CheckOutcome::Interactive)
        );
        assert_eq!(
            parse_check_output(b"failed the check timed out\n"),
            Some(CheckOutcome::Failed("the check timed out".into()))
        );
        assert_eq!(parse_check_output(b"token \n"), None);
        assert_eq!(parse_check_output(b"token a b\n"), None);
        assert_eq!(parse_check_output(b""), None);
        assert!(!format!("{:?}", CheckOutcome::Token("secret".into())).contains("secret"));
    }

    #[cfg(unix)]
    #[test]
    fn runs_the_helpers_check_mode() {
        let dir = std::env::temp_dir().join(format!("yutu-bl-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("helper");
        // Answers only when asked for the check.
        crate::test_exec::write_executable(
            &fake,
            "#!/bin/sh\n[ \"$1\" = --lyrics-check ] && echo 'token t0k' || echo 'failed wrong mode'\n",
        );
        assert_eq!(run_check(&fake), CheckOutcome::Token("t0k".into()));
        let quits = dir.join("quits");
        crate::test_exec::write_executable(&quits, "#!/bin/sh\nexit 3\n");
        assert!(matches!(run_check(&quits), CheckOutcome::Failed(_)));
        assert!(matches!(
            run_check(&dir.join("missing")),
            CheckOutcome::Failed(_)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backoff_grows_and_caps() {
        let mins = |n| check_backoff(n).as_secs() / 60;
        assert_eq!(
            [mins(1), mins(2), mins(3), mins(4), mins(9)],
            [10, 30, 120, 360, 360]
        );
    }

    fn event(provider: &str, results: serde_json::Value) -> String {
        format!(
            "event: provider\ndata: {}\n\n",
            serde_json::json!({ "provider": provider, "results": results })
        )
    }

    const TTML_WORDS: &str = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:lrc="http://lrc.red/lyric-ttml-internal" lrc:timing="Word"><body dur="0:10.000"><div><p begin="1.000" end="3.000" lrc:key="L1"><span begin="1.000" end="1.500">Paper</span> <span begin="1.500" end="3.000">boats</span></p></div></body></tt>"#;
    const TTML_LINES: &str = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1.000" end="3.000">Paper boats</p></div></body></tt>"#;

    #[test]
    fn the_richest_answer_wins() {
        let lrclib = event(
            "lrclib",
            serde_json::json!({"synced": "[00:01.00] Paper boats", "plain": "Paper boats"}),
        );
        let line_only = event(
            "binimum",
            serde_json::json!({"lyrics": TTML_LINES, "timingType": "line"}),
        );
        let words = event(
            "golyrics",
            serde_json::json!({"lyrics": serde_json::json!({"ttml": TTML_WORDS}).to_string()}),
        );
        let head = "event: metadata\ndata: {\"song\":\"s\"}\n\n";
        let done = "event: done\ndata: {}\n\n";

        let all = format!("{head}{lrclib}{line_only}{words}{done}");
        let r = stream_to_result(&all).unwrap();
        assert_eq!(r.synced[0].text, "Paper boats");
        assert_eq!(r.synced[0].words.len(), 2, "word timing beats line timing");

        let r = stream_to_result(&format!("{head}{lrclib}{line_only}{done}")).unwrap();
        assert_eq!(r.synced[0].start_ms, 1000);
        assert!(r.synced[0].words.is_empty());

        let plain_only = event("lrclib", serde_json::json!({"plain": "Paper boats"}));
        let r = stream_to_result(&format!("{plain_only}{done}")).unwrap();
        assert!(r.synced.is_empty());
        assert_eq!(r.plain, "Paper boats");

        assert!(stream_to_result(&format!("{head}{done}")).is_err());
        // Spicy Lyrics' TTML counts, ranked after the API's own and
        // ahead of BiniLyrics.
        let spicy = event("spicy", serde_json::json!({"lyrics": TTML_WORDS}));
        let r = stream_to_result(&format!("{spicy}{done}")).unwrap();
        assert_eq!(r.synced[0].words.len(), 2, "spicy word timing is read");
        let r = stream_to_result(&format!("{line_only}{spicy}{done}")).unwrap();
        assert_eq!(r.synced[0].words.len(), 2, "spicy words beat line timing");
    }

    #[test]
    fn kugou_and_qq_answers_unwrap_their_json() {
        let kugou = event(
            "kugou",
            serde_json::json!({"lyrics": serde_json::json!({"lyrics": "[00:02.00]Hello there"}).to_string()}),
        );
        let r = stream_to_result(&kugou).unwrap();
        assert_eq!(
            (r.synced[0].start_ms, r.synced[0].text.as_str()),
            (2000, "Hello there")
        );

        let qrc = "<Lyric_1 LyricType=\"1\" LyricContent=\"[ti:x]\n[1000,900]Hello (1000,400)there(1400,500)\n\"/>";
        let qq = event(
            "qq",
            serde_json::json!({"lyrics": serde_json::json!({"lyrics": qrc}).to_string()}),
        );
        let r = stream_to_result(&format!("{kugou}{qq}")).unwrap();
        assert_eq!(
            r.synced[0].words.len(),
            2,
            "QQ word timing beats KuGou lines"
        );
    }

    #[test]
    fn sse_blocks_split_and_join() {
        let ev = sse_events(
            "event: a\r\ndata: {\"x\":\r\ndata: 1}\r\n\r\n: comment\n\nevent: b\ndata: 2\n\n",
        );
        assert_eq!(
            ev,
            vec![("a".into(), "{\"x\":1}".into()), ("b".into(), "2".into())]
        );
    }

    #[test]
    fn qrc_reads_syllables_and_drops_the_opening_credits() {
        let xml = "<?xml version=\"1.0\"?><QrcInfos><LyricInfo LyricCount=\"1\">\
<Lyric_1 LyricType=\"1\" LyricContent=\"[ti:Song]\n[ar:Artist]\n[offset:0]\n\
[0,900]Song (0,300)- (300,300)Artist(600,300)\n\
[900,900]Lyrics (900,300)by：(1200,300)Someone(1500,300)\n\
[2000,2000]Say (2000,500)&quot;hi&quot; (2500,500)(now)(3000,500) (3500,10)ok(3510,490)\n\
[kana:1し1き]\n\
[5000,1000]Song - Artist (5000,1000)\n\
\"/></LyricInfo></QrcInfos>";
        let lines = parse_qrc(xml);
        assert_eq!(lines.len(), 2, "{lines:?}");
        let l = &lines[0];
        assert_eq!(l.start_ms, 2000);
        assert_eq!(l.text, "Say \"hi\" (now) ok");
        let joined: String = l.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(joined, l.text, "words spell the line");
        assert_eq!(l.words.len(), 4);
        assert_eq!(
            (l.words[2].text.as_str(), l.words[2].start_ms),
            ("(now) ", 3000)
        );
        assert_eq!((l.words[3].start_ms, l.words[3].end_ms), (3510, 4000));
        // Past the opening block, " - " lines are lyrics like any other.
        assert_eq!(lines[1].text, "Song - Artist");
    }

    #[test]
    fn qrc_without_a_wrapper_and_with_untimed_tails() {
        let lines = parse_qrc("[100,500]la(100,200)la(300,300) la\n[700,10]\n");
        assert_eq!(lines[0].text, "lala la");
        assert_eq!(lines[0].words.last().unwrap().text, "la la");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].text, "");
    }

    /// Live: a real check and a real answer. Needs a display, the
    /// helper built (`cargo build`) and network.
    /// `YUTU_TEST_LOGIN_HELPER=target/debug/yutu-mux-login cargo test -p
    /// yutu-core --lib full_catalog_answers_live -- --ignored`
    #[cfg(feature = "lyrics")]
    #[tokio::test]
    #[ignore]
    async fn full_catalog_answers_live() {
        let helper =
            PathBuf::from(std::env::var("YUTU_TEST_LOGIN_HELPER").expect("YUTU_TEST_LOGIN_HELPER"));
        let token = match tokio::task::spawn_blocking(move || run_check(&helper))
            .await
            .unwrap()
        {
            CheckOutcome::Token(t) => t,
            other => panic!("check: {other:?}"),
        };
        let session = verify_token(&token).await.expect("session");
        let r = fetch_api_lyrics(&session, "Xk_vH2uOb2c", "Slayyyter", "hey boyyy", None, 160)
            .await
            .expect("lyrics");
        assert!(r.synced.iter().any(|l| !l.words.is_empty()), "word timing");
    }
}
