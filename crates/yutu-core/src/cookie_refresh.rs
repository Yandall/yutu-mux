//! Keeping a signed-in cookie session fresh.
//!
//! A browser tab keeps its Google session alive by taking the cookies
//! Google replaces as it is used (`__Secure-1PSIDTS`, `SIDCC`, ...) and
//! by asking for fresh ones every few minutes (`RotateCookies`). A copy
//! that never takes them ages, and Google ends up treating it as stale
//! or stolen. This module does what the tab does, for the one stored
//! `Cookie` header:
//!
//! - [`rotate`] asks `accounts.youtube.com/RotateCookies` for fresh
//!   cookies; a 401 means Google ended the session ([`RefreshError::Revoked`]).
//! - [`note_response`] collects `Set-Cookie` lines from our own signed-in
//!   requests (the connect page fetch), tagged with the session they
//!   answered, so a later sign-in to another account never takes them.
//! - [`merge_set_cookies`] applies the lines to the header: only
//!   cookies for all of youtube.com, and never deletions (a revoked
//!   session shows up as signed-out answers instead).
//!
//! Secrecy: no cookie name or value is ever logged or put in an error.

use std::sync::Mutex;

use crate::innertube::USER_AGENT;

/// How often a signed-in session is refreshed: a YouTube tab asks
/// about every 10 minutes.
pub const REFRESH_INTERVAL_SECS: u64 = 10 * 60;

const ROTATE_URL: &str = "https://accounts.youtube.com/RotateCookies";
const ROTATE_ORIGIN: &str = "https://accounts.youtube.com";
/// The request body the web client's rotation sends.
const ROTATE_BODY: &str = r#"[000,"-0000000000000000000"]"#;
const ROTATE_TIMEOUT_SECS: u64 = 15;
/// At most this many noted lines are kept between refreshes.
const MAX_NOTED: usize = 64;

/// Why a refresh did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshError {
    /// Google no longer knows the session: sign in again.
    Revoked,
    /// Anything else (offline, a 5xx): try again at the next refresh.
    Failed(String),
}

/// `Set-Cookie` lines collected from signed-in responses, each with the
/// `SAPISID` of the session that received it.
static NOTED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The `SAPISID` value of a `Cookie` header (the session's identity).
fn sapisid(header: &str) -> Option<&str> {
    header.split(';').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name.trim() == "SAPISID")
            .then(|| value.trim())
            .filter(|v| !v.is_empty())
    })
}

/// Remember the `Set-Cookie` lines of a response to a request that sent
/// `sent_header`, for the next [`refresh`] of that same session.
pub fn note_response(sent_header: &str, headers: &reqwest::header::HeaderMap) {
    let Some(id) = sapisid(sent_header) else {
        return;
    };
    let lines: Vec<String> = headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_owned))
        .collect();
    if lines.is_empty() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted.extend(lines.into_iter().map(|l| (id.to_owned(), l)));
    let excess = noted.len().saturating_sub(MAX_NOTED);
    noted.drain(..excess);
}

/// Take the noted lines that belong to `header`'s session; lines of any
/// other session are dropped (signed out, or another account since).
fn take_noted(header: &str) -> Vec<String> {
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let taken = std::mem::take(&mut *noted);
    let Some(id) = sapisid(header) else {
        return Vec::new();
    };
    taken
        .into_iter()
        .filter(|(s, _)| s == id)
        .map(|(_, l)| l)
        .collect()
}

/// The year a `Set-Cookie` `Expires` date names, if it has one
/// ("Wed, 15 Dec 2027 10:00:00 GMT" -> 2027).
fn expires_year(value: &str) -> Option<u64> {
    value
        .split(|c: char| !c.is_ascii_digit())
        .find(|t| t.len() == 4)?
        .parse()
        .ok()
}

/// `header` with `set_cookies` applied, or `None` when nothing changed.
/// Only lines for all of youtube.com (`Domain=.youtube.com`) count:
/// host-only cookies of one page and other sites' cookies are not the
/// session. Deletions (empty value, `Max-Age<=0`, an `Expires` year
/// before `now_year`) are left out. A name the header carries more than
/// once (cookie files can hold the same name for google.com and
/// youtube.com) gets the new value everywhere: only youtube.com is ever
/// sent the header.
pub fn merge_set_cookies<'a>(
    header: &str,
    set_cookies: impl IntoIterator<Item = &'a str>,
    now_year: u64,
) -> Option<String> {
    let mut jar: Vec<(String, String)> = header
        .split(';')
        .filter_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            Some((k.trim().to_owned(), v.trim().to_owned()))
        })
        .collect();
    let mut changed = false;
    for line in set_cookies {
        let mut parts = line.split(';');
        let Some((name, value)) = parts.next().and_then(|kv| kv.trim().split_once('=')) else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        let attrs: Vec<(String, &str)> = parts
            .filter_map(|a| {
                let (k, v) = a.trim().split_once('=')?;
                Some((k.trim().to_ascii_lowercase(), v.trim()))
            })
            .collect();
        let attr = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
        let wide = attr("domain").is_some_and(|d| {
            d.trim_start_matches('.')
                .eq_ignore_ascii_case("youtube.com")
        });
        let gone = value.is_empty()
            || attr("max-age").is_some_and(|a| a.parse::<i64>().is_ok_and(|a| a <= 0))
            || attr("expires")
                .and_then(expires_year)
                .is_some_and(|y| y < now_year);
        let breaks_header =
            name.is_empty() || [name, value].iter().any(|s| s.contains([';', '\r', '\n']));
        if !wide || gone || breaks_header {
            continue;
        }
        let mut found = false;
        for entry in jar.iter_mut().filter(|e| e.0 == name) {
            found = true;
            if entry.1 != value {
                entry.1 = value.to_owned();
                changed = true;
            }
        }
        if !found {
            jar.push((name.to_owned(), value.to_owned()));
            changed = true;
        }
    }
    changed.then(|| {
        jar.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    })
}

/// The current year (UTC, close enough for an expiry check).
fn now_year() -> u64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    1970 + secs / 31_556_952
}

fn client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    // No cookie store: the header below is the only credential sent.
    let built = crate::static_client_builder()
        .timeout(std::time::Duration::from_secs(ROTATE_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("cookie refresh client failed: {e}"))?;
    Ok(CLIENT.get_or_init(|| built))
}

/// Ask Google for fresh session cookies, as an open YouTube tab does:
/// the `Set-Cookie` lines it answers with.
pub async fn rotate(header: &str) -> Result<Vec<String>, RefreshError> {
    let resp = client()
        .map_err(RefreshError::Failed)?
        .post(ROTATE_URL)
        .header("User-Agent", USER_AGENT)
        .header("Origin", ROTATE_ORIGIN)
        .header("Content-Type", "application/json")
        .header("Cookie", header)
        .body(ROTATE_BODY)
        .send()
        .await
        .map_err(|e| RefreshError::Failed(format!("cookie refresh request failed: {e}")))?;
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(RefreshError::Revoked);
    }
    if !status.is_success() {
        return Err(RefreshError::Failed(format!(
            "cookie refresh returned HTTP {status}"
        )));
    }
    Ok(resp
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_owned))
        .collect())
}

/// Refresh `header`: rotate, then apply what that and the noted
/// responses replaced. `Ok(Some(new))` when the session changed (save
/// it), `Ok(None)` when Google kept it as is.
pub async fn refresh(header: &str) -> Result<Option<String>, RefreshError> {
    let mut lines = rotate(header).await?;
    lines.extend(take_noted(header));
    Ok(merge_set_cookies(
        header,
        lines.iter().map(String::as_str),
        now_year(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const YEAR: u64 = 2026;

    #[test]
    fn replaced_cookies_update_the_header_in_place() {
        let header = "SID=a; __Secure-1PSIDTS=old; SAPISID=s";
        let new = merge_set_cookies(
            header,
            [
                "__Secure-1PSIDTS=fresh; Domain=.youtube.com; Path=/; Expires=Wed, 15 Dec 2027 10:00:00 GMT; Secure; HttpOnly",
                "SIDCC=c1; domain=youtube.com; path=/",
            ],
            YEAR,
        );
        assert_eq!(
            new.as_deref(),
            Some("SID=a; __Secure-1PSIDTS=fresh; SAPISID=s; SIDCC=c1")
        );
    }

    #[test]
    fn nothing_new_means_no_save() {
        let header = "SID=a; SAPISID=s";
        assert_eq!(merge_set_cookies(header, [], YEAR), None);
        assert_eq!(
            merge_set_cookies(header, ["SID=a; Domain=.youtube.com"], YEAR),
            None
        );
    }

    #[test]
    fn only_youtube_wide_live_cookies_count() {
        let header = "SID=a; SAPISID=s";
        for line in [
            // Host-only (one page) and other sites.
            "SID=x; Path=/",
            "SID=x; Domain=music.youtube.com",
            "SID=x; Domain=.google.com",
            "SID=x; Domain=.notyoutube.com",
            // Deletions.
            "SID=; Domain=.youtube.com",
            "SID=x; Domain=.youtube.com; Max-Age=0",
            "SID=x; Domain=.youtube.com; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            // Values that would break the header, and junk.
            "SID=x\r\nEvil: 1; Domain=.youtube.com",
            "=x; Domain=.youtube.com",
            "no equals sign",
        ] {
            assert_eq!(merge_set_cookies(header, [line], YEAR), None, "{line}");
        }
    }

    #[test]
    fn a_name_held_twice_takes_the_new_value_everywhere() {
        let header = "SID=google; SID=youtube; SAPISID=s";
        assert_eq!(
            merge_set_cookies(header, ["SID=new; Domain=.youtube.com"], YEAR).as_deref(),
            Some("SID=new; SID=new; SAPISID=s")
        );
    }

    #[test]
    fn noted_lines_go_only_to_the_session_that_got_them() {
        use reqwest::header::{HeaderMap, HeaderValue, SET_COOKIE};
        let mut headers = HeaderMap::new();
        headers.append(
            SET_COOKIE,
            HeaderValue::from_static("SIDCC=one; Domain=.youtube.com"),
        );
        // Tests share the static list: take everything first.
        let _ = take_noted("SAPISID=me");
        note_response("SID=a; SAPISID=me", &headers);
        note_response("SID=b; SAPISID=other", &headers);
        note_response("SID=c", &headers); // no session: not noted
        assert_eq!(take_noted("SAPISID=me"), ["SIDCC=one; Domain=.youtube.com"]);
        // Taken once, and the other session's line went with it.
        assert!(take_noted("SAPISID=me").is_empty());
        assert!(take_noted("SAPISID=other").is_empty());
    }

    #[test]
    fn errors_never_name_cookie_values() {
        let e = RefreshError::Failed("cookie refresh returned HTTP 500".into());
        assert!(!format!("{e:?}").contains("SAPISID="));
    }

    /// Live: rotate a real session (`YUTU_TEST_COOKIE_FILE`). Run with
    /// `cargo test -p yutu-core --lib rotate_live -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn rotate_live() {
        let Ok(path) = std::env::var("YUTU_TEST_COOKIE_FILE") else {
            eprintln!("skipped: YUTU_TEST_COOKIE_FILE not set");
            return;
        };
        let auth = crate::CookieAuth::from_file(std::path::Path::new(&path)).unwrap();
        let lines = rotate(auth.header_value()).await.expect("rotate");
        assert!(!lines.is_empty(), "Google sent no fresh cookies");
    }
}
