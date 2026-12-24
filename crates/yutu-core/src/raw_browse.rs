//! Raw Innertube browse for shelf playlists (artist "top songs" full
//! list): the typed `ytmapi-rs` playlist parse drops the per-row play
//! counts, but the web renders them, so they ride the same response.
//! This module POSTs `youtubei/v1/browse` directly (same endpoint,
//! client, and tolerant philosophy as [`crate::raw_search`]) and
//! parses `musicResponsiveListItemRenderer` rows: title + video id,
//! artist, album, duration, and the plays text. Unknown rows are
//! skipped, never fatal. Counts are global, so the call is always
//! anonymous (no personalization involved).

use serde_json::Value;

use crate::innertube::{is_play_count, parse_duration_secs};
use crate::models::{ArtistSongList, Track};
use crate::raw_search::{SearchAuth, ORIGIN};

const BROWSE_URL: &str =
    "https://music.youtube.com/youtubei/v1/browse?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

/// Full top-songs shelf: ordered rows with counts where the server
/// sent them. Empty (never an error) when the shelf has no parseable
/// rows: callers fall back to the typed 5-song shelf.
///
/// Anonymous POST (counts are global, not personalized). 25s cap: a
/// hung shelf must fall back, never wedge the page on "Loading…"
/// (the once-per-id guard would otherwise skip every refetch).
const SHELF_TIMEOUT_SECS: u64 = 25;

///
/// The server sends the shelf 100 rows at a time: every continuation
/// page is followed (`page_with_retries`, same token rules and retries
/// as playlist reads), so an artist with 356 songs shows all 356. A
/// page that still fails after its retries ends the read with the rows
/// so far (a long head beats the 5-song fallback); only a failed first
/// page is an error.
pub async fn raw_shelf_tracklist(browse_id: &str) -> Result<ArtistSongList, String> {
    let mut out: Vec<Track> = Vec::new();
    let mut total: Option<u32> = None;
    let fetch = |token: Option<String>| async move {
        let body = match token {
            None => serde_json::json!({
                "context": crate::innertube::web_context(),
                "browseId": browse_id,
            }),
            Some(token) => serde_json::json!({
                "context": crate::innertube::web_context(),
                "continuation": token,
            }),
        };
        post_browse(&body, SHELF_TIMEOUT_SECS).await
    };
    let read = crate::innertube::page_with_retries(fetch, "artist songs", 300, |json| {
        if total.is_none() {
            total = shelf_song_count(json);
        }
        for t in parse_shelf_tracklist(json) {
            if !out.iter().any(|x| x.id == t.id) {
                out.push(t);
            }
        }
    })
    .await;
    match read {
        Err(e) if out.is_empty() => Err(e),
        Err(e) => {
            crate::app_log::warn(
                "live-detail",
                format_args!("artist songs cut short at {} rows: {e}", out.len()),
            );
            Ok(ArtistSongList { tracks: out, total })
        }
        Ok(()) => Ok(ArtistSongList { tracks: out, total }),
    }
}

/// Song count a shelf playlist's header states (`"150 songs"`, `"1
/// song"`, `"1,204 songs"`): the first second-subtitle run that is a
/// number followed by "song(s)". The request is always `hl=en`, so the
/// English word is stable. `None` on continuation pages, headers
/// without a count and garbage.
pub(crate) fn shelf_song_count(text: &str) -> Option<u32> {
    let root: Value = serde_json::from_str(text).ok()?;
    let header = [
        "/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicResponsiveHeaderRenderer",
        "/header/musicResponsiveHeaderRenderer",
    ]
    .iter()
    .find_map(|p| root.pointer(p))?;
    header
        .pointer("/secondSubtitle/runs")?
        .as_array()?
        .iter()
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .find_map(|t| {
            let (num, word) = t.trim().split_once(' ')?;
            if word != "songs" && word != "song" {
                return None;
            }
            num.replace(',', "").parse().ok()
        })
}

/// Album browse id (`MPREb_...`) behind an album's audio playlist
/// (`OLAK5uy_...`): the playlist's browse page links its album, which
/// is what YouTube Music opens for these links.
pub async fn raw_album_browse_id(playlist_id: &str) -> Result<String, String> {
    let body = serde_json::json!({
        "context": crate::innertube::web_context(),
        "browseId": crate::library::browse_playlist_id(playlist_id),
    });
    let text = post_browse(&body, SHELF_TIMEOUT_SECS).await?;
    first_album_browse_id(&text).ok_or_else(|| "album playlist: no album link".to_string())
}

const RESOLVE_URL: &str =
    "https://music.youtube.com/youtubei/v1/navigation/resolve_url?prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

/// Channel id (`UC...`) behind a handle (`@name`), resolved the way
/// music.youtube.com opens `/@name`; `None` when the handle names no
/// channel (the server then answers with the home page).
pub async fn raw_resolve_handle(handle: &str) -> Result<Option<String>, String> {
    let name = handle.trim_start_matches('@');
    if !crate::library::is_handle(name) {
        return Ok(None);
    }
    let body = serde_json::json!({
        "context": crate::innertube::web_context(),
        "url": format!("https://music.youtube.com/@{name}"),
    });
    let text = post_json_as(
        RESOLVE_URL,
        &body,
        &SearchAuth::anonymous(),
        SHELF_TIMEOUT_SECS,
    )
    .await
    .map_err(BrowseFail::message)?;
    Ok(handle_channel_in(&text))
}

/// The `UC...` browse id a `resolve_url` answer points at (pure).
pub fn handle_channel_in(text: &str) -> Option<String> {
    let root: Value = serde_json::from_str(text).ok()?;
    let id = root
        .pointer("/endpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    (id.starts_with("UC") && id.len() == 24).then(|| id.to_string())
}

/// First `MPREb_...` id in a browse response (pure, for tests).
pub fn first_album_browse_id(text: &str) -> Option<String> {
    let at = text.find("\"MPREb_")? + 1;
    let rest = &text[at..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(rest.len());
    (end > "MPREb_".len()).then(|| rest[..end].to_string())
}

/// Anonymous `youtubei/v1/browse` POST returning the raw body. One
/// cap for connect + headers + body: a stall anywhere fails fast
/// instead of wedging a page on "Loading..." (the once-per-id guards
/// would otherwise skip every refetch).
pub(crate) async fn post_browse(body: &Value, timeout_secs: u64) -> Result<String, String> {
    post_browse_as(body, &SearchAuth::anonymous(), timeout_secs)
        .await
        .map_err(BrowseFail::message)
}

/// Browse as the signed-in session (personalized like the logged-in
/// web client), retrying anonymously when the server rejects the
/// session (a stale login must never blank the page).
pub(crate) async fn post_browse_session(
    body: &Value,
    auth: &SearchAuth,
    timeout_secs: u64,
) -> Result<String, String> {
    match post_browse_as(body, auth, timeout_secs).await {
        Ok(text) => Ok(text),
        Err(BrowseFail::Auth) if auth.authed() => {
            crate::app_log::warn("yutu-browse", "authed browse rejected: retrying anonymous");
            post_browse(body, timeout_secs).await
        }
        Err(e) => Err(e.message()),
    }
}

pub(crate) enum BrowseFail {
    /// 401/403: the session was refused.
    Auth,
    Other(String),
}

impl BrowseFail {
    pub(crate) fn message(self) -> String {
        match self {
            BrowseFail::Auth => "browse: session rejected".into(),
            BrowseFail::Other(m) => m,
        }
    }
}

pub(crate) async fn post_browse_as(
    body: &Value,
    auth: &SearchAuth,
    timeout_secs: u64,
) -> Result<String, BrowseFail> {
    post_json_as(BROWSE_URL, body, auth, timeout_secs).await
}

/// One Innertube JSON POST (browse, resolve_url, feedback) with the
/// web client's headers.
pub(crate) async fn post_json_as(
    url: &str,
    body: &Value,
    auth: &SearchAuth,
    timeout_secs: u64,
) -> Result<String, BrowseFail> {
    let request = crate::shared_client()
        .post(url)
        .header("User-Agent", crate::innertube::USER_AGENT)
        .header("X-Origin", ORIGIN)
        .header("Origin", ORIGIN)
        .header("Referer", "https://music.youtube.com/")
        .header("Content-Type", "application/json")
        .json(body);
    let send = crate::raw_search::with_auth(request, auth).send();
    let fetch = async {
        let response = send
            .await
            .map_err(|e| BrowseFail::Other(format!("browse request: {e}")))?;
        let status = response.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(BrowseFail::Auth);
        }
        if !status.is_success() {
            return Err(BrowseFail::Other(format!("browse: HTTP {status}")));
        }
        response
            .text()
            .await
            .map_err(|e| BrowseFail::Other(format!("browse body: {e}")))
    };
    tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), fetch)
        .await
        .map_err(|_| BrowseFail::Other("browse timed out".into()))?
}

/// Parse a saved shelf-playlist browse response (see
/// `fixtures/shelf_songs.json`) with the same tolerant mapping as
/// [`raw_shelf_tracklist`]. Unparseable JSON → empty vec.
pub fn parse_shelf_tracklist_fixture(json: &str) -> Vec<Track> {
    serde_json::from_str::<Value>(json)
        .map(|root| shelf_rows(&root))
        .unwrap_or_default()
}

/// Tolerant row parse: title/artist/album/duration/count by column
/// role (not position), so reordered shelves still map. Rows without
/// a video id or title are skipped (footers, continuations).
fn parse_shelf_tracklist(text: &str) -> Vec<Track> {
    serde_json::from_str::<Value>(text)
        .map(|root| shelf_rows(&root))
        .unwrap_or_default()
}

/// All `musicResponsiveListItemRenderer` rows under the shelf (first
/// page) or of a continuation page.
/// Tries the two-column layout first, then the single-column one:
/// the endpoint serves either shape and only a missing shelf (not a
/// moved one) should fall back.
fn shelf_rows(root: &Value) -> Vec<Track> {
    const POINTERS: &[&str] = &[
        "/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/contents",
        "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/contents",
        // Continuation pages (rows 101 and on).
        "/onResponseReceivedActions/0/appendContinuationItemsAction/continuationItems",
    ];
    let mut out = Vec::new();
    for pointer in POINTERS {
        if let Some(items) = root.pointer(pointer).and_then(Value::as_array) {
            for item in items {
                if let Some(row) = item.get("musicResponsiveListItemRenderer") {
                    if let Some(track) = parse_shelf_row(row) {
                        out.push(track);
                    }
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    out
}

/// One shelf row: title (+ video id) from the watch-endpoint column,
/// artist/album from their browse-endpoint columns, plays from the
/// bare-text column, duration from the fixed column, thumbs from the
/// row thumbnail.
fn parse_shelf_row(row: &Value) -> Option<Track> {
    let columns = row.get("flexColumns")?.as_array()?;
    let mut title: Option<&str> = None;
    let mut video_id: Option<&str> = None;
    let mut artist: Option<&str> = None;
    let mut album: Option<&str> = None;
    let mut album_id: Option<String> = None;
    let mut plays: Option<&str> = None;
    for column in columns {
        let renderer = column.get("musicResponsiveListItemFlexColumnRenderer")?;
        let runs = renderer.pointer("/text/runs")?.as_array()?;
        let first = runs.first()?;
        let text = first.get("text")?.as_str()?;
        if let Some(watch) = first.pointer("/navigationEndpoint/watchEndpoint") {
            title = Some(text);
            video_id = watch.get("videoId")?.as_str();
        } else if let Some(browse) = first.pointer("/navigationEndpoint/browseEndpoint") {
            let page = browse
                .pointer("/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                .and_then(Value::as_str)
                .unwrap_or("");
            if page.contains("ARTIST") {
                artist = Some(text);
            } else if page.contains("ALBUM") {
                album = Some(text);
                album_id = browse
                    .get("browseId")
                    .and_then(Value::as_str)
                    .and_then(crate::share::album_browse_id);
            }
        } else if is_play_count(text) && text.bytes().any(|b| b.is_ascii_digit()) {
            // Bare-text plays column. The digit gate keeps "Coldplay"
            // (keyword but no digits) landing as an artist below.
            plays = Some(text);
        } else if artist.is_none() {
            // Bare-text artist column (no navigation endpoint).
            artist = Some(text);
        }
    }
    let duration = row
        .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text/runs/0/text")
        .and_then(Value::as_str)
        .unwrap_or("");
    let thumbs = row
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(Value::as_array);
    let (thumb, large) = match thumbs {
        Some(list) => (
            pick_thumb_url_from(list).map(str::to_string),
            pick_large_thumb_url_from(list).map(str::to_string),
        ),
        None => (None, None),
    };
    Some(Track {
        id: video_id?.to_string(),
        title: title?.to_string(),
        artist: artist.unwrap_or("").to_string(),
        album: album.map(str::to_string).filter(|name| !name.is_empty()),
        album_id,
        duration_secs: parse_duration_secs(duration),
        thumbnail_url: thumb,
        thumbnail_large_url: large,
        plays: plays.map(str::to_string),
        is_video: false,
        explicit: crate::innertube::has_explicit_badge(row),
    })
}

/// Smallest-width thumbnail URL (row raster), mirroring the catalog
/// pickers over a raw JSON array.
fn pick_thumb_url_from(list: &[Value]) -> Option<&str> {
    list.iter()
        .filter_map(|t| {
            let width = t.get("width")?.as_u64()?;
            let url = t.get("url")?.as_str()?;
            (!url.is_empty()).then_some((width, url))
        })
        .min_by_key(|(w, _)| *w)
        .map(|(_, url)| url)
}

/// Largest-width thumbnail URL (hero art), mirroring the catalog
/// pickers over a raw JSON array.
fn pick_large_thumb_url_from(list: &[Value]) -> Option<&str> {
    list.iter()
        .filter_map(|t| {
            let width = t.get("width")?.as_u64()?;
            let url = t.get("url")?.as_str()?;
            (!url.is_empty()).then_some((width, url))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, url)| url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_fixture_maps_rows_by_role_not_position() {
        let tracks = parse_shelf_tracklist_fixture(include_str!("../fixtures/shelf_songs.json"));
        assert_eq!(tracks.len(), 2);
        // Rank, counts, album, and duration survive; thumbs pick the
        // small raster plus the hero.
        assert_eq!(tracks[0].title, "Bohemian Rhapsody");
        assert_eq!(tracks[0].artist, "Queen");
        assert_eq!(tracks[0].plays.as_deref(), Some("2.7B plays"));
        assert_eq!(tracks[0].album.as_deref(), Some("A Night At The Opera"));
        // The album run's browse id rides along (no title lookup later).
        assert_eq!(tracks[0].album_id.as_deref(), Some("MPREb_opera0001"));
        assert_eq!(tracks[1].album_id, None);
        assert_eq!(tracks[0].duration_secs, 355);
        assert!(tracks[0].thumbnail_url.is_some());
        assert!(tracks[0].thumbnail_large_url.is_some());
        // Bare-text artist column (no browse endpoint) still maps,
        // and "Coldplay" stays an artist (keyword, no digits).
        assert_eq!(tracks[1].artist, "Coldplay");
        assert_eq!(tracks[1].plays.as_deref(), Some("875M plays"));
        // Date-like columns never pose as counts.
        assert_eq!(tracks[1].duration_secs, 215);
    }

    #[test]
    fn shelf_parse_is_tolerant() {
        // Garbage → empty, never an error.
        assert!(parse_shelf_tracklist("not json").is_empty());
        assert!(parse_shelf_tracklist("{}").is_empty());
        // Rows without video id or title are skipped (footers).
        let rows = serde_json::json!({
            "contents": { "twoColumnBrowseResultsRenderer": { "secondaryContents": {
                "sectionListRenderer": { "contents": [{ "musicPlaylistShelfRenderer": { "contents": [
                    { "musicResponsiveListItemRenderer": { "flexColumns": [] } },
                    { "musicContinuationItemRenderer": {} },
                ] } }] }
            } } }
        });
        assert!(shelf_rows(&rows).is_empty());
    }

    #[test]
    fn shelf_song_count_reads_the_header() {
        let page = |runs: Value| {
            serde_json::json!({"contents": {"twoColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content":
                {"sectionListRenderer": {"contents": [{"musicResponsiveHeaderRenderer":
                    {"secondSubtitle": {"runs": runs}}}]}}}}]}}})
            .to_string()
        };
        let count = |texts: &[&str]| {
            let runs: Vec<Value> = texts
                .iter()
                .map(|t| serde_json::json!({"text": t}))
                .collect();
            shelf_song_count(&page(Value::Array(runs)))
        };
        assert_eq!(count(&["150 songs", " • ", "20 hours"]), Some(150));
        assert_eq!(count(&["1,204 songs", " • ", "3 days"]), Some(1204));
        assert_eq!(count(&["1 song", " • ", "4 minutes"]), Some(1));
        // Durations and other runs never pose as counts.
        assert_eq!(count(&["2026", " • ", "20 hours"]), None);
        assert_eq!(shelf_song_count("{}"), None);
        assert_eq!(shelf_song_count("not json"), None);
    }

    /// Rows 101 and on arrive as continuation pages: their rows map
    /// like the first page's, and both the first page and a
    /// continuation page hand over the next token, so the read walks
    /// past the first 100 songs.
    #[test]
    fn shelf_continuation_pages_parse_and_chain() {
        let mut first: Value =
            serde_json::from_str(include_str!("../fixtures/shelf_songs.json")).unwrap();
        let more = serde_json::json!({"continuationItemRenderer": {"continuationEndpoint":
            {"continuationCommand": {"token": "T2"}}}});
        let shelf = first
            .pointer_mut("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/contents")
            .and_then(Value::as_array_mut)
            .unwrap();
        let rows: Vec<Value> = shelf.clone();
        shelf.push(more.clone());
        let first = first.to_string();
        assert_eq!(parse_shelf_tracklist(&first).len(), 2);
        assert_eq!(
            crate::innertube::playlist_continuation_token(&first).as_deref(),
            Some("T2")
        );
        let mut items = rows;
        items.push(more);
        let next =
            serde_json::json!({"onResponseReceivedActions": [{"appendContinuationItemsAction":
            {"continuationItems": items}}]})
            .to_string();
        let tracks = parse_shelf_tracklist(&next);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].title, "Bohemian Rhapsody");
        assert_eq!(
            crate::innertube::playlist_continuation_token(&next).as_deref(),
            Some("T2")
        );
    }
}

#[cfg(test)]
mod album_link_tests {
    use super::*;

    #[test]
    fn album_browse_id_is_read_from_the_playlist_page() {
        let page = r#"{"a":{"browseId":"UCxyz"},"b":{"browseEndpoint":{"browseId":"MPREb_LQwx7Jq6u9H","x":1}}}"#;
        assert_eq!(
            first_album_browse_id(page).as_deref(),
            Some("MPREb_LQwx7Jq6u9H")
        );
        assert_eq!(first_album_browse_id(r#"{"browseId":"MPREb_"}"#), None);
        assert_eq!(first_album_browse_id("{}"), None);
    }

    #[test]
    fn handle_channel_is_read_from_resolve_url() {
        let hit = r#"{"endpoint":{"browseEndpoint":{"browseId":"UC78hVSliukmLMdERG-FvwCw","canonicalBaseUrl":"/@staticx"}}}"#;
        assert_eq!(
            handle_channel_in(hit).as_deref(),
            Some("UC78hVSliukmLMdERG-FvwCw")
        );
        // Unknown handles land on the home page.
        let miss = r#"{"endpoint":{"browseEndpoint":{"browseId":"FEmusic_home"}}}"#;
        assert_eq!(handle_channel_in(miss), None);
        assert_eq!(handle_channel_in("nope"), None);
    }

    #[tokio::test]
    #[ignore = "network"]
    async fn handle_resolves_to_its_artist_channel_live() {
        let got = raw_resolve_handle("@staticx").await.expect("resolve");
        assert_eq!(got.as_deref(), Some("UC78hVSliukmLMdERG-FvwCw"));
        let none = raw_resolve_handle("@doesnotexist12345zz")
            .await
            .expect("resolve");
        assert_eq!(none, None);
    }

    #[tokio::test]
    #[ignore = "network"]
    async fn album_playlist_link_resolves_to_its_album_live() {
        // Abbey Road's audio playlist and album page.
        let got = raw_album_browse_id("OLAK5uy_l4Z8njnOK_Q-MOVqKoq9tU98JqO20Mvnw")
            .await
            .expect("browse");
        assert_eq!(got, "MPREb_LQwx7Jq6u9H");
    }
}
