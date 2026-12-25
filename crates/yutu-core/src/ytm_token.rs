//! Modern-User-Agent auth tokens for `ytmapi-rs`.
//!
//! `ytmapi-rs` 0.3 hardcodes a Firefox/88 `USER_AGENT` on the initial
//! HTML page fetch. YouTube's edge now resets the HTTP/2 stream for
//! that UA, so `YtMusic::from_cookie` and `new_unauthenticated` fail
//! with a transport error even for valid cookies (API POSTs still
//! accept the old UA, so only the page fetch needs replacing). These
//! tokens do that fetch with our own reqwest client and the current
//! Chromium UA (see [`USER_AGENT`](crate::innertube::USER_AGENT)) and
//! otherwise mirror upstream header/auth behavior exactly (same
//! `SAPISIDHASH` scheme as [`raw_search`](crate::raw_search), same
//! `ytcfg` visitor parsing). They implement the public
//! [`AuthToken`](ytmapi_rs::auth::AuthToken) trait (plus
//! [`LoggedIn`](ytmapi_rs::auth::LoggedIn) for cookies, which upstream
//! leaves implementable), so every generic query keeps working with no
//! per-query changes.
//!
//! One known deviation: upstream's `deserialize_response` also rejects
//! responses whose JSON body carries an `/error.code`, but the accessor
//! it uses is crate-private upstream, so these tokens return the
//! parsed body directly. A server-side error body therefore surfaces
//! later as a downstream parse failure instead of a discriminated
//! 401/403, and genuinely expired cookies fail at the first query
//! rather than at connect (same connect-then-fail shape as upstream,
//! with a less specific message).
//!
//! Page reads are rare on purpose: every live page (playlist, album,
//! mix, suggestions, lyrics, stream resolve) used to read
//! music.youtube.com afresh as a brand-new visitor, and Google answered
//! the bursts with its "sorry" bot check. The anonymous identity
//! (visitor ID + client version) is kept for [`WEB_TTL_SECS`] in memory
//! and on disk (`ytm_web.json` in [`crate::set_cache_dir`]), so the app
//! shows up as one returning visitor; cookie sessions reuse the cached
//! client version the same way (no page read per rotated cookie
//! header). One read at a time: a burst of connects waits for it. After
//! Google's "unusual traffic" answer, reads rest [`BLOCKED_REST_SECS`]
//! and the last known identity is served meanwhile; plain network
//! errors are not kept (the next connect reads again). Rate limits
//! carry [`RATE_LIMITED`] so the UI can say so in words.
//!
//! Secrecy: cookie material is never logged. `ModernBrowserToken`'s
//! `Debug` prints only a redacted marker (same discipline as
//! upstream's token).

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use sha1::{Digest, Sha1};
use ytmapi_rs::auth::{AuthToken, LoggedIn, RawResult};
use ytmapi_rs::parse::ProcessedResult;

use crate::innertube::USER_AGENT;

const YTM_URL: &str = "https://music.youtube.com";

/// Network timeout for the initial login-page fetch: connect must fail
/// fast and explicitly instead of hanging the import task.
const PAGE_TIMEOUT_SECS: u64 = 30;

/// Marker for a "browser not supported" page (parity with the upstream
/// check; unreachable with [`USER_AGENT`], kept so a future UA rot
/// fails with words instead of a missing-marker error).
const BLOCK_PAGE_MARKER: &str = "Sorry, YouTube Music is not optimised for your browser";

/// Error text for Google's "unusual traffic" answer (a redirect to
/// `google.com/sorry`, or HTTP 429). Callers match it with
/// [`is_rate_limited`]; the redirect URL itself is never echoed (its
/// `q=` token encodes the user's IP address).
pub const RATE_LIMITED: &str = "YouTube is rate-limiting this network";

/// How long a page-read identity (visitor ID, client version) is
/// reused before reading the page again (same as ytm-rs).
pub const WEB_TTL_SECS: u64 = 24 * 3600;

/// How long page reads rest after Google's "unusual traffic" answer:
/// asking again at once only extends the block.
pub const BLOCKED_REST_SECS: u64 = 60;

/// Accepts YouTube's cookie consent, so the anonymous page read gets
/// the real page instead of the consent interstitial (same value
/// ytm-rs and yt-dlp send).
const CONSENT_COOKIE: &str = "SOCS=CAISAiAD";

/// Cache file name inside [`crate::set_cache_dir`].
const CACHE_FILE: &str = "ytm_web.json";

/// Whether an error string (from any layer that wrapped it) is
/// Google's "unusual traffic" answer.
pub fn is_rate_limited(error: &str) -> bool {
    error.contains(RATE_LIMITED)
}

/// Cookie-authed token (mirrors upstream `BrowserToken`).
#[derive(Clone)]
pub struct ModernBrowserToken {
    sapisid: String,
    client_version: String,
    cookies: String,
}

/// Anonymous token (mirrors upstream `NoAuthToken`, with the real page
/// client version instead of a date-derived fallback).
#[derive(Clone, Debug)]
pub struct ModernAnonymousToken {
    visitor_id: String,
    client_version: String,
}

impl ModernBrowserToken {
    /// Same shape as upstream `BrowserToken::from_str`, but the login
    /// page fetch uses [`USER_AGENT`]. `header` is the normalised
    /// `Cookie` value from
    /// [`CookieAuth::header_value`](crate::auth::CookieAuth::header_value).
    /// The cheap local checks run before any network I/O so a header
    /// without `SAPISID` fails fast even offline.
    pub async fn from_cookie_header(header: &str) -> Result<Self, String> {
        let cookies = header.trim().to_string();
        let sapisid =
            parse_sapisid(&cookies).ok_or_else(|| "cookie header has no SAPISID".to_string())?;
        let client_version = cookie_client_version(&cookies).await?;
        Ok(Self {
            sapisid,
            client_version,
            cookies,
        })
    }
}

impl ModernAnonymousToken {
    /// Same shape as upstream `NoAuthToken::new`, but the visitor-data
    /// fetch uses [`USER_AGENT`].
    ///
    /// Served from the cache while it is fresh (see the module docs);
    /// only one task reads the page at a time, the others wait for its
    /// answer instead of reading it again.
    pub async fn fetch() -> Result<Self, String> {
        WEB.anonymous(false, read_anonymous_page).await
    }
}

impl std::fmt::Debug for ModernBrowserToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModernBrowserToken")
            .field("token", &"[cookie-redacted]")
            .finish()
    }
}

/// Fresh anonymous identity straight from the page (no cache).
async fn read_anonymous_page() -> Result<ModernAnonymousToken, String> {
    let page = fetch_login_page(None).await?;
    reject_block_page(&page)?;
    let client_version = parse_client_version(&page)
        .ok_or_else(|| "login page changed (no client version found)".to_string())?;
    let visitor_id = parse_visitor_id(&page)
        .ok_or_else(|| "login page changed (no visitor data found)".to_string())?;
    Ok(ModernAnonymousToken {
        visitor_id,
        client_version,
    })
}

/// The anonymous visitor ID (`visitorData`) shared with the direct
/// stream resolver, so it rides the same cache and rest as connects.
/// `fresh` reads the page even while the cached one is fresh (a bot
/// check refused it), still respecting a rate-limit rest.
pub(crate) async fn anonymous_visitor(fresh: bool) -> Result<String, String> {
    WEB.anonymous(fresh, read_anonymous_page)
        .await
        .map(|t| t.visitor_id)
}

/// Client version for a cookie session: the cached one while fresh,
/// else read from the page as that session (the version is the same
/// for everyone, so the anonymous read can supply it too).
async fn cookie_client_version(cookies: &str) -> Result<String, String> {
    WEB.client_version(|| async {
        let page = fetch_login_page(Some(cookies)).await?;
        reject_block_page(&page)?;
        parse_client_version(&page)
            .ok_or_else(|| "login page changed (no client version found)".to_string())
    })
    .await
}

/// The page-read identity kept between connects (and runs). The
/// visitor ID only ever comes from the anonymous read: a signed-in
/// page's visitor belongs to the account.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct WebCache {
    client_version: String,
    version_at: u64,
    visitor_id: String,
    visitor_at: u64,
}

impl WebCache {
    fn fresh(at: u64, now: u64) -> bool {
        at != 0 && now.saturating_sub(at) < WEB_TTL_SECS
    }

    fn fresh_version(&self, now: u64) -> Option<String> {
        (!self.client_version.is_empty() && Self::fresh(self.version_at, now))
            .then(|| self.client_version.clone())
    }

    fn stale_version(&self) -> Option<String> {
        (!self.client_version.is_empty()).then(|| self.client_version.clone())
    }

    fn fresh_anonymous(&self, now: u64) -> Option<ModernAnonymousToken> {
        Self::fresh(self.visitor_at, now)
            .then(|| self.stale_anonymous())
            .flatten()
    }

    fn stale_anonymous(&self) -> Option<ModernAnonymousToken> {
        (!self.visitor_id.is_empty() && !self.client_version.is_empty()).then(|| {
            ModernAnonymousToken {
                visitor_id: self.visitor_id.clone(),
                client_version: self.client_version.clone(),
            }
        })
    }

    fn store_anonymous(&mut self, token: &ModernAnonymousToken, now: u64) {
        self.visitor_id = token.visitor_id.clone();
        self.visitor_at = now;
        self.store_version(&token.client_version, now);
    }

    fn store_version(&mut self, version: &str, now: u64) {
        self.client_version = version.to_string();
        self.version_at = now;
    }
}

/// A rate-limited page read: no new read until `until` (unix seconds).
#[derive(Clone, Debug, PartialEq)]
struct Failure {
    until: u64,
    error: String,
}

struct WebState {
    cache: WebCache,
    /// The disk copy was read (once per process, lazily).
    loaded: bool,
    failure: Option<Failure>,
    /// Anonymous page reads stored this run (a forced read checks it
    /// to see whether another task read the page while it waited).
    reads: u64,
}

impl WebState {
    const fn new() -> Self {
        Self {
            cache: WebCache {
                client_version: String::new(),
                version_at: 0,
                visitor_id: String::new(),
                visitor_at: 0,
            },
            loaded: false,
            failure: None,
            reads: 0,
        }
    }

    /// The error to answer with while a back-off runs.
    fn backing_off(&self, now: u64) -> Option<String> {
        self.failure
            .as_ref()
            .filter(|f| now < f.until)
            .map(|f| f.error.clone())
    }

    /// Only rate limits start a rest: a plain network error is not
    /// kept, so the next connect reads again.
    fn record_failure(&mut self, error: &str, now: u64) {
        if !is_rate_limited(error) {
            return;
        }
        crate::app_log::warn(
            "yutu-connect",
            format_args!("YouTube Music rate limited the page read, resting {BLOCKED_REST_SECS}s"),
        );
        self.failure = Some(Failure {
            until: now + BLOCKED_REST_SECS,
            error: error.to_string(),
        });
    }

    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        if let Some(cache) = cache_path().and_then(|p| read_cache(&p)) {
            self.cache = cache;
        }
    }

    fn save(&self) {
        if let Some(path) = cache_path() {
            write_cache(&path, &self.cache);
        }
    }
}

/// The shared identity plus its single-flight lock. One process-wide
/// [`WEB`]; tests build their own so they never touch it.
struct WebCell {
    state: Mutex<WebState>,
    /// One page read at a time: a burst of connects waits for it and
    /// then takes its answer from the cache.
    refresh: tokio::sync::Mutex<()>,
}

static WEB: WebCell = WebCell::new();

impl WebCell {
    const fn new() -> Self {
        Self {
            state: Mutex::new(WebState::new()),
            refresh: tokio::sync::Mutex::const_new(()),
        }
    }

    /// Run `f` on the state, disk copy loaded. Never held across an
    /// await.
    fn with<T>(&self, f: impl FnOnce(&mut WebState) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.load();
        f(&mut state)
    }

    /// The anonymous identity: cached while fresh (unless `force`),
    /// else read once by `read`. During a rest, or when the read fails,
    /// the last known identity stands in when there is one.
    async fn anonymous<F, Fut>(&self, force: bool, read: F) -> Result<ModernAnonymousToken, String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<ModernAnonymousToken, String>>,
    {
        if !force {
            if let Some(token) = self.with(|s| s.cache.fresh_anonymous(now_secs())) {
                return Ok(token);
            }
        }
        let reads_before = self.with(|s| s.reads);
        let _one = self.refresh.lock().await;
        let now = now_secs();
        // A forced read is satisfied only by a read made while it
        // waited (the cached identity is the refused one).
        if let Some(token) = self.with(|s| {
            if force && s.reads == reads_before {
                None
            } else {
                s.cache.fresh_anonymous(now)
            }
        }) {
            return Ok(token);
        }
        if let Some(error) = self.with(|s| s.backing_off(now)) {
            return self.with(|s| s.cache.stale_anonymous()).ok_or(error);
        }
        match read().await {
            Ok(token) => {
                self.with(|s| {
                    s.cache.store_anonymous(&token, now_secs());
                    s.reads += 1;
                    s.failure = None;
                    s.save();
                });
                Ok(token)
            }
            Err(error) => self.with(|s| {
                s.record_failure(&error, now_secs());
                s.cache.stale_anonymous().ok_or(error)
            }),
        }
    }

    /// The client version: cached while fresh, else read once by
    /// `read`, with the same rest and stand-in rules as
    /// [`Self::anonymous`].
    async fn client_version<F, Fut>(&self, read: F) -> Result<String, String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<String, String>>,
    {
        if let Some(version) = self.with(|s| s.cache.fresh_version(now_secs())) {
            return Ok(version);
        }
        let _one = self.refresh.lock().await;
        let now = now_secs();
        if let Some(version) = self.with(|s| s.cache.fresh_version(now)) {
            return Ok(version);
        }
        if let Some(error) = self.with(|s| s.backing_off(now)) {
            return self.with(|s| s.cache.stale_version()).ok_or(error);
        }
        match read().await {
            Ok(version) => {
                self.with(|s| {
                    s.cache.store_version(&version, now_secs());
                    s.failure = None;
                    s.save();
                });
                Ok(version)
            }
            Err(error) => self.with(|s| {
                s.record_failure(&error, now_secs());
                s.cache.stale_version().ok_or(error)
            }),
        }
    }
}

fn cache_path() -> Option<PathBuf> {
    crate::cache_dir().map(|dir| dir.join(CACHE_FILE))
}

fn read_cache(path: &Path) -> Option<WebCache> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Best effort (a cache): temp file + rename, so a crash mid-write
/// never leaves a torn file behind.
fn write_cache(path: &Path, cache: &WebCache) {
    let Ok(json) = serde_json::to_vec(cache) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Google's "unusual traffic" page (`www.google.com/sorry/...`).
fn is_sorry_url(url: &reqwest::Url) -> bool {
    url.host_str()
        .is_some_and(|h| h == "google.com" || h.ends_with(".google.com"))
        && url.path().starts_with("/sorry")
}

/// Redirect policy for the page read: follow as usual, but stop at
/// the "unusual traffic" page so the answer is recognized (and its
/// URL, which encodes the user's IP, is never requested or logged).
fn page_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if is_sorry_url(attempt.url()) {
            attempt.stop()
        } else if attempt.previous().len() >= 10 {
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    })
}

/// [`RATE_LIMITED`] error for a page answer that is Google's
/// "unusual traffic" response: HTTP 429, or a redirect to its page.
fn rate_limit_answer(status: reqwest::StatusCode, location: Option<&str>) -> Option<String> {
    let sorry_redirect = status.is_redirection()
        && location
            .and_then(|l| reqwest::Url::parse(l).ok())
            .is_some_and(|u| is_sorry_url(&u));
    (status == reqwest::StatusCode::TOO_MANY_REQUESTS || sorry_redirect)
        .then(|| format!("{RATE_LIMITED} (HTTP {})", status.as_u16()))
}

/// Fetch the YouTube Music homepage (the same document upstream parses
/// for client version / visitor data). Errors name the failure, never
/// cookie material. Anonymous reads carry the consent cookie.
pub(crate) async fn fetch_login_page(cookies: Option<&str>) -> Result<String, String> {
    // One client for the process: each connect used to build its own
    // (root-cert parse plus a fresh TLS handshake). No cookie store, so
    // the per-request header below is the only credential sent.
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = match CLIENT.get() {
        Some(c) => c,
        None => {
            let built = crate::static_client_builder()
                .timeout(std::time::Duration::from_secs(PAGE_TIMEOUT_SECS))
                .redirect(page_redirects())
                .build()
                .map_err(|e| format!("login http client failed: {e}"))?;
            CLIENT.get_or_init(|| built)
        }
    };
    let req = client
        .get(YTM_URL)
        .header("User-Agent", USER_AGENT)
        .header("Cookie", cookies.unwrap_or(CONSENT_COOKIE));
    let resp = req
        .send()
        .await
        .map_err(|e| format!("login page request failed: {}", e.without_url()))?;
    let status = resp.status();
    // Google replaces session cookies on signed-in page loads: keep
    // them for the next refresh of this session.
    if let Some(cookies) = cookies {
        crate::cookie_refresh::note_response(cookies, resp.headers());
    }
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok());
    if let Some(error) = rate_limit_answer(status, location) {
        return Err(error);
    }
    if !status.is_success() {
        return Err(format!("login page returned HTTP {status}"));
    }
    resp.text()
        .await
        .map_err(|e| format!("login page read failed: {e}"))
}

fn reject_block_page(page: &str) -> Result<(), String> {
    if page.contains(BLOCK_PAGE_MARKER) {
        return Err("login page says the browser is not supported (user agent changed?)".into());
    }
    Ok(())
}

/// `INNERTUBE_CLIENT_VERSION":"..."` from the login page (same marker
/// upstream scans for).
fn parse_client_version(page: &str) -> Option<String> {
    page.split_once("INNERTUBE_CLIENT_VERSION\":\"")?
        .1
        .split_once('"')
        .map(|(v, _)| v.to_string())
        .filter(|v| !v.is_empty())
}

/// `SAPISID` value out of a normalised `Cookie` header (pair-based, so
/// a trailing `__Secure-*-PAPISID` or a last-position `SAPISID` with
/// no trailing `;` cannot confuse it).
fn parse_sapisid(header: &str) -> Option<String> {
    header.split(';').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name.trim() == "SAPISID")
            .then(|| value.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

/// `VISITOR_DATA` out of the login page `ytcfg` blob (same markers
/// upstream scans for).
pub(crate) fn parse_visitor_id(page: &str) -> Option<String> {
    let raw = page.split_once("ytcfg.set({")?.1.split_once("})")?.0.trim();
    let mut map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&format!("{{{raw}}}")).ok()?;
    map.remove("VISITOR_DATA")
        .and_then(|v| serde_json::from_value(v).ok())
        .filter(|v: &String| !v.is_empty())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `SAPISIDHASH {ts}_{sha1(ts + " " + SAPISID + " " + origin)}`: the
/// browser auth scheme for cookie Innertube calls (same formula as
/// [`raw_search`](crate::raw_search) and upstream).
fn sapisid_hash(timestamp_secs: u64, sapisid: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("{timestamp_secs} {sapisid} {YTM_URL}").into_bytes());
    format!("{timestamp_secs}_{:x}", hasher.finalize())
}

impl AuthToken for ModernBrowserToken {
    fn headers(&self) -> ytmapi_rs::error::Result<impl IntoIterator<Item = (&str, Cow<'_, str>)>> {
        let hash = sapisid_hash(now_secs(), &self.sapisid);
        Ok([
            ("User-Agent", USER_AGENT.into()),
            ("X-Origin", YTM_URL.into()),
            ("Origin", YTM_URL.into()),
            ("Content-Type", "application/json".into()),
            ("Authorization", format!("SAPISIDHASH {hash}").into()),
            ("Cookie", self.cookies.as_str().into()),
            ("Accept", "*/*".into()),
            ("Accept-Encoding", "gzip, deflate".into()),
        ])
    }

    fn client_version(&self) -> Cow<'_, str> {
        (&self.client_version).into()
    }

    fn deserialize_response<Q>(
        raw: RawResult<Q, Self>,
    ) -> ytmapi_rs::error::Result<ProcessedResult<Q>> {
        ProcessedResult::try_from(raw)
    }
}

impl LoggedIn for ModernBrowserToken {}

impl AuthToken for ModernAnonymousToken {
    fn headers(&self) -> ytmapi_rs::error::Result<impl IntoIterator<Item = (&str, Cow<'_, str>)>> {
        Ok([
            ("User-Agent", USER_AGENT.into()),
            ("X-Origin", YTM_URL.into()),
            ("X-Goog-Visitor-Id", (&self.visitor_id).into()),
            ("Content-Type", "application/json".into()),
        ])
    }

    fn client_version(&self) -> Cow<'_, str> {
        (&self.client_version).into()
    }

    fn deserialize_response<Q>(
        raw: RawResult<Q, Self>,
    ) -> ytmapi_rs::error::Result<ProcessedResult<Q>> {
        ProcessedResult::try_from(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ytmapi_rs::YtMusic;

    const SAMPLE_PAGE: &str = r#"<html><head><script>ytcfg.set({"VISITOR_DATA":"CgtqZ3h4eHl6eQ%3D%3D","OTHER":1})</script></head><body data="INNERTUBE_CLIENT_VERSION":"1.20261104.00.00",done></body></html>"#;

    #[test]
    fn sorry_redirect_and_429_read_as_rate_limited() {
        let found = reqwest::StatusCode::FOUND;
        let sorry =
            "https://www.google.com/sorry/index?continue=https://music.youtube.com/&q=EhAoAAD";
        let error = rate_limit_answer(found, Some(sorry)).unwrap();
        assert!(is_rate_limited(&error));
        // The redirect URL (its `q=` token encodes the IP) never lands
        // in the error.
        assert!(!error.contains("q="), "{error}");
        assert!(!error.contains("google.com"), "{error}");
        assert!(rate_limit_answer(reqwest::StatusCode::TOO_MANY_REQUESTS, None).is_some());
        // Ordinary redirects and answers are not the block.
        assert_eq!(
            rate_limit_answer(found, Some("https://music.youtube.com/")),
            None
        );
        assert_eq!(rate_limit_answer(found, None), None);
        assert_eq!(
            rate_limit_answer(reqwest::StatusCode::OK, Some(sorry)),
            None
        );
    }

    #[test]
    fn sorry_url_is_matched_by_host_and_path() {
        let url = |s: &str| reqwest::Url::parse(s).unwrap();
        assert!(is_sorry_url(&url("https://www.google.com/sorry/index?q=x")));
        assert!(is_sorry_url(&url("https://google.com/sorry")));
        assert!(!is_sorry_url(&url("https://music.youtube.com/sorry")));
        assert!(!is_sorry_url(&url("https://google.com.example/sorry")));
        assert!(!is_sorry_url(&url("https://www.google.com/search")));
    }

    #[test]
    fn rate_limited_marker_survives_wrapping() {
        let inner = format!("{RATE_LIMITED} (HTTP 302)");
        let wrapped = format!("connect failed: innertube anonymous connect failed: {inner}");
        assert!(is_rate_limited(&wrapped));
        assert!(!is_rate_limited("login page request failed: timed out"));
    }

    fn token(visitor: &str, version: &str) -> ModernAnonymousToken {
        ModernAnonymousToken {
            visitor_id: visitor.into(),
            client_version: version.into(),
        }
    }

    #[test]
    fn cached_identity_is_reused_for_a_day() {
        let mut cache = WebCache::default();
        assert!(cache.fresh_anonymous(1_000).is_none());
        assert!(cache.fresh_version(1_000).is_none());
        cache.store_anonymous(&token("visitor", "1.2026"), 1_000);
        let hit = cache.fresh_anonymous(1_000 + WEB_TTL_SECS - 1).unwrap();
        assert_eq!(hit.visitor_id, "visitor");
        assert_eq!(hit.client_version, "1.2026");
        assert_eq!(
            cache.fresh_version(1_000 + WEB_TTL_SECS - 1).as_deref(),
            Some("1.2026")
        );
        // A day on, it is read again, but the old one is still there
        // to fall back on.
        assert!(cache.fresh_anonymous(1_000 + WEB_TTL_SECS).is_none());
        assert!(cache.fresh_version(1_000 + WEB_TTL_SECS).is_none());
        assert_eq!(cache.stale_anonymous().unwrap().visitor_id, "visitor");
        assert_eq!(cache.stale_version().as_deref(), Some("1.2026"));
    }

    #[test]
    fn cookie_version_never_supplies_an_anonymous_visitor() {
        let mut cache = WebCache::default();
        cache.store_version("1.2026", 1_000);
        assert_eq!(cache.fresh_version(1_001).as_deref(), Some("1.2026"));
        assert!(cache.fresh_anonymous(1_001).is_none());
        assert!(cache.stale_anonymous().is_none());
    }

    #[test]
    fn only_rate_limits_start_a_rest() {
        let mut state = WebState::new();
        assert_eq!(state.backing_off(0), None);
        // A plain network error is not kept: the next connect reads.
        state.record_failure("login page request failed: timed out", 100);
        assert_eq!(state.backing_off(100), None);
        let blocked = format!("{RATE_LIMITED} (HTTP 302)");
        state.record_failure(&blocked, 100);
        assert_eq!(
            state.backing_off(100 + BLOCKED_REST_SECS - 1).as_deref(),
            Some(blocked.as_str())
        );
        assert_eq!(state.backing_off(100 + BLOCKED_REST_SECS), None);
    }

    fn test_cell() -> WebCell {
        let cell = WebCell::new();
        // Never read the real disk copy.
        cell.state.lock().unwrap().loaded = true;
        cell
    }

    #[tokio::test]
    async fn a_burst_of_connects_reads_the_page_once() {
        let cell = test_cell();
        let reads = std::sync::atomic::AtomicU32::new(0);
        let read = || async {
            tokio::task::yield_now().await;
            reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(token("visitor", "1.2026"))
        };
        let (a, b, c) = tokio::join!(
            cell.anonymous(false, read),
            cell.anonymous(false, read),
            cell.anonymous(false, read)
        );
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
        for t in [a, b, c] {
            assert_eq!(t.unwrap().visitor_id, "visitor");
        }
        // The client version for a cookie session comes from that same
        // read: no page load per cookie connect.
        let version = cell
            .client_version(|| async { panic!("read the page again") })
            .await;
        assert_eq!(version.as_deref(), Ok("1.2026"));
    }

    #[tokio::test]
    async fn a_rate_limit_rests_and_serves_the_last_identity() {
        let cell = test_cell();
        let blocked = format!("{RATE_LIMITED} (HTTP 302)");
        // No identity yet: the block answer comes back, and repeats
        // during the rest without asking again.
        let first = cell
            .anonymous(false, || async { Err(blocked.clone()) })
            .await;
        assert_eq!(first.unwrap_err(), blocked);
        let again = cell
            .anonymous(false, || async { panic!("asked during the rest") })
            .await;
        assert_eq!(again.unwrap_err(), blocked);

        // With an old identity, the block is bridged by it.
        let cell = test_cell();
        cell.with(|s| s.cache.store_anonymous(&token("old", "1.2025"), 1));
        let bridged = cell
            .anonymous(false, || async { Err(blocked.clone()) })
            .await;
        assert_eq!(bridged.unwrap().visitor_id, "old");
        let resting = cell
            .anonymous(true, || async { panic!("asked during the rest") })
            .await;
        assert_eq!(resting.unwrap().visitor_id, "old");
    }

    #[tokio::test]
    async fn a_forced_read_replaces_a_fresh_identity() {
        let cell = test_cell();
        cell.with(|s| {
            s.cache
                .store_anonymous(&token("refused", "1.2026"), now_secs())
        });
        let fresh = cell
            .anonymous(true, || async { Ok(token("new", "1.2026")) })
            .await;
        assert_eq!(fresh.unwrap().visitor_id, "new");
        let cached = cell
            .anonymous(false, || async { panic!("read the page again") })
            .await;
        assert_eq!(cached.unwrap().visitor_id, "new");

        // Two songs refused at once: one fresh read serves both, even
        // within the same second as the refused identity.
        let cell = test_cell();
        cell.with(|s| {
            s.cache
                .store_anonymous(&token("refused", "1.2026"), now_secs())
        });
        let reads = std::sync::atomic::AtomicU32::new(0);
        let read = || async {
            // Let the other refusal arrive while this read is out.
            tokio::task::yield_now().await;
            reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(token("new", "1.2026"))
        };
        let (a, b) = tokio::join!(cell.anonymous(true, read), cell.anonymous(true, read));
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(a.unwrap().visitor_id, "new");
        assert_eq!(b.unwrap().visitor_id, "new");
    }

    #[test]
    fn cache_file_round_trips() {
        let dir = std::env::temp_dir().join(format!(
            "yutu-ytm-web-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let path = dir.join(CACHE_FILE);
        assert_eq!(read_cache(&path), None);
        let mut cache = WebCache::default();
        cache.store_anonymous(&token("visitor", "1.2026"), 42);
        write_cache(&path, &cache);
        assert_eq!(read_cache(&path), Some(cache));
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(read_cache(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn client_version_parses() {
        assert_eq!(
            parse_client_version(SAMPLE_PAGE).as_deref(),
            Some("1.20261104.00.00")
        );
        assert_eq!(parse_client_version("<html>no marker</html>"), None);
    }

    #[test]
    fn sapisid_parses_middle_and_last() {
        assert_eq!(
            parse_sapisid("SID=abc; SAPISID=secret; HSID=x").as_deref(),
            Some("secret")
        );
        assert_eq!(
            parse_sapisid("SID=abc; SAPISID=last-one").as_deref(),
            Some("last-one")
        );
        // Lookalike names must not match.
        assert_eq!(
            parse_sapisid("SID=abc; __Secure-1PAPISID=nope; HSID=x"),
            None
        );
        assert_eq!(parse_sapisid("SID=abc; HSID=x"), None);
        assert_eq!(parse_sapisid("SID=abc; SAPISID=; HSID=x"), None);
    }

    #[test]
    fn visitor_id_parses() {
        assert_eq!(
            parse_visitor_id(SAMPLE_PAGE).as_deref(),
            Some("CgtqZ3h4eHl6eQ%3D%3D")
        );
        assert_eq!(parse_visitor_id("<html>no ytcfg</html>"), None);
    }

    #[test]
    fn block_page_rejects() {
        assert!(reject_block_page("all good").is_ok());
        assert!(reject_block_page(
            "Sorry, YouTube Music is not optimised for your browser. Try Chrome."
        )
        .is_err());
    }

    #[test]
    fn hash_shape_matches_browser_scheme() {
        // Precomputed: sha1("0 test https://music.youtube.com").
        assert_eq!(
            sapisid_hash(0, "test"),
            "0_4d0d6459fb1015b4986bdfabf76113f41741d918"
        );
    }

    #[test]
    fn cookie_headers_carry_modern_ua_and_sapisidhash() {
        let token = ModernBrowserToken {
            sapisid: "secret".into(),
            client_version: "1.20261104.00.00".into(),
            cookies: "SID=abc; SAPISID=secret".into(),
        };
        let headers: Vec<_> = token.headers().unwrap().into_iter().collect();
        let ua = headers
            .iter()
            .find(|(k, _)| *k == "User-Agent")
            .map(|(_, v)| v.clone());
        assert_eq!(ua.as_deref(), Some(USER_AGENT));
        assert!(!ua.unwrap().contains("Firefox/88"));
        let auth = headers
            .iter()
            .find(|(k, _)| *k == "Authorization")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert!(auth.starts_with("SAPISIDHASH "));
        assert!(auth.contains('_'));
        assert_eq!(token.client_version(), "1.20261104.00.00");
    }

    #[test]
    fn anon_headers_carry_visitor_id_and_modern_ua() {
        let token = ModernAnonymousToken {
            visitor_id: "visitor-123".into(),
            client_version: "1.20261104.00.00".into(),
        };
        let headers: Vec<_> = token.headers().unwrap().into_iter().collect();
        let ua = headers
            .iter()
            .find(|(k, _)| *k == "User-Agent")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert_eq!(ua.as_ref(), USER_AGENT);
        let visitor = headers
            .iter()
            .find(|(k, _)| *k == "X-Goog-Visitor-Id")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert_eq!(visitor.as_ref(), "visitor-123");
        assert_eq!(token.client_version(), "1.20261104.00.00");
    }

    #[test]
    fn debug_never_leaks_cookie_material() {
        let token = ModernBrowserToken {
            sapisid: "secret".into(),
            client_version: "v".into(),
            cookies: "SID=abc; SAPISID=secret".into(),
        };
        let debug = format!("{token:?}");
        assert!(!debug.contains("secret"), "SAPISID leaked: {debug}");
        assert!(!debug.contains("abc"), "SID leaked: {debug}");
    }

    #[test]
    fn cookie_token_counts_as_logged_in() {
        fn needs_logged_in<A: LoggedIn>(_: &YtMusic<A>) {}
        let token = ModernBrowserToken {
            sapisid: "s".into(),
            client_version: "v".into(),
            cookies: "SID=x; SAPISID=s".into(),
        };
        needs_logged_in(&YtMusic::from_auth_token(token));
    }
}
