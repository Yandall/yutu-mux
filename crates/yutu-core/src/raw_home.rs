//! Raw Innertube home feed (`FEmusic_home`): the shelves YouTube Music
//! builds for the session (Quick picks, Listen again, Mixed for you,
//! New releases, ...), in server order, plus the mood chips above
//! them. `ytmapi-rs` has no home query, so this POSTs
//! `youtubei/v1/browse` itself (same tolerant philosophy as
//! [`crate::raw_artist`]): cards the app cannot open are skipped,
//! shelves left empty drop out, nothing unknown is fatal.
//!
//! The server sends a few shelves per page; the rest come through
//! continuation tokens, which only answer when the request carries the
//! visitor id of the first page (`context.client.visitorData`).
//! Signed-in sessions get their personalized feed (a rejected session
//! retries anonymously, like every raw browse).

use serde_json::Value;

use crate::models::{HomeChip, HomePage, HomeShelf, Track};
use crate::raw_artist::{largest_thumb, parse_item, runs_text};
use crate::raw_browse::post_browse_session;
use crate::raw_search::{flex_runs, music_video_type, thumbs, token_kind, SearchAuth};

const HOME_TIMEOUT_SECS: u64 = 25;

/// Song rows per column when the server names none.
const DEFAULT_ROWS: u8 = 4;

const SECTIONS: &str =
    "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer";

/// Client context with the UI language and, for continuations, the
/// first page's visitor id.
fn context(hl: &str, visitor: Option<&str>) -> Value {
    let mut ctx = crate::innertube::web_context();
    if let Some(client) = ctx.get_mut("client") {
        client["hl"] = Value::String(hl.to_string());
        if let Some(v) = visitor {
            client["visitorData"] = Value::String(v.to_string());
        }
    }
    ctx
}

/// First page of the home feed (`params` = a mood chip's, `None` for
/// the plain feed; `hl` = UI language code).
pub async fn raw_home(
    params: Option<&str>,
    hl: &str,
    auth: &SearchAuth,
) -> Result<HomePage, String> {
    let mut body = serde_json::json!({
        "context": context(hl, None),
        "browseId": "FEmusic_home",
    });
    if let Some(p) = params {
        body["params"] = Value::String(p.to_string());
    }
    let text = post_browse_session(&body, auth, HOME_TIMEOUT_SECS).await?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("home json: {e}"))?;
    Ok(parse_home(&root))
}

/// The next page behind a continuation token. The returned page keeps
/// `visitor` (continuation answers carry none of their own).
pub async fn raw_home_more(
    token: &str,
    visitor: Option<&str>,
    hl: &str,
    auth: &SearchAuth,
) -> Result<HomePage, String> {
    let body = serde_json::json!({
        "context": context(hl, visitor),
        "continuation": token,
    });
    let text = post_browse_session(&body, auth, HOME_TIMEOUT_SECS).await?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("home json: {e}"))?;
    let mut page = parse_home(&root);
    if page.visitor.is_none() {
        page.visitor = visitor.map(str::to_string);
    }
    Ok(page)
}

/// Parse a saved home response, first page or continuation (fixtures,
/// tests). Unparseable JSON gives an empty page.
pub fn parse_home_json(json: &str) -> HomePage {
    serde_json::from_str::<Value>(json)
        .map(|root| parse_home(&root))
        .unwrap_or_default()
}

fn parse_home(root: &Value) -> HomePage {
    // First pages nest the list under the tab; continuation answers
    // hold it directly.
    let list = root
        .pointer(SECTIONS)
        .or_else(|| root.pointer("/continuationContents/sectionListContinuation"));
    let Some(list) = list else {
        return HomePage::default();
    };
    let shelves = list
        .get("contents")
        .and_then(Value::as_array)
        .map(|sections| sections.iter().filter_map(parse_section).collect())
        .unwrap_or_default();
    let chips = list
        .pointer("/header/chipCloudRenderer/chips")
        .and_then(Value::as_array)
        .map(|chips| chips.iter().filter_map(parse_chip).collect())
        .unwrap_or_default();
    let continuation = list
        .pointer("/continuations/0/nextContinuationData/continuation")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_string);
    let visitor = root
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    HomePage {
        chips,
        shelves,
        continuation,
        visitor,
    }
}

/// A mood chip that reloads the home feed. Chips leading anywhere
/// else are skipped.
fn parse_chip(chip: &Value) -> Option<HomeChip> {
    let chip = chip.get("chipCloudChipRenderer")?;
    let title = chip.pointer("/text/runs").map(runs_text)?;
    let browse = chip.pointer("/navigationEndpoint/browseEndpoint")?;
    if browse.get("browseId")?.as_str()? != "FEmusic_home" || title.is_empty() {
        return None;
    }
    // The web sends the params URL-encoded (`%3D`); the API wants the
    // raw base64.
    let params = browse.get("params")?.as_str()?.replace("%3D", "=");
    Some(HomeChip { title, params })
}

/// One carousel (plain or immersive) as a card strip or song grid.
/// Other sections (taste builder, podcasts) and carousels with nothing
/// playable drop out.
pub(crate) fn parse_section(section: &Value) -> Option<HomeShelf> {
    let shelf = section
        .get("musicCarouselShelfRenderer")
        .or_else(|| section.get("musicImmersiveCarouselShelfRenderer"))?;
    let header = shelf
        .get("header")
        .and_then(Value::as_object)
        .and_then(|h| h.values().next())?;
    let title = header.pointer("/title/runs").map(runs_text)?;
    if title.is_empty() {
        return None;
    }
    let strapline = header
        .pointer("/strapline/runs")
        .map(runs_text)
        .filter(|s| !s.is_empty());
    let thumbnail_url = header
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(largest_thumb);
    let more = header
        .pointer("/moreContentButton/buttonRenderer/navigationEndpoint/browseEndpoint")
        .and_then(crate::raw_explore::parse_more);
    let items = shelf.get("contents").and_then(Value::as_array)?;
    let cards: Vec<_> = items
        .iter()
        .filter_map(|i| i.get("musicTwoRowItemRenderer"))
        .filter_map(parse_item)
        .collect();
    let songs: Vec<Track> = items
        .iter()
        .filter_map(|i| i.get("musicResponsiveListItemRenderer"))
        .filter_map(parse_song_row)
        .collect();
    if cards.is_empty() && songs.is_empty() {
        return None;
    }
    let rows = rows_per_column(shelf);
    // A shelf is one kind: songs win when a carousel somehow mixes
    // both (the grid layout is the row one).
    let (cards, songs) = if songs.is_empty() {
        (cards, songs)
    } else {
        (Vec::new(), songs)
    };
    Some(HomeShelf {
        title,
        strapline,
        thumbnail_url,
        cards,
        songs,
        rows,
        more,
    })
}

/// Rows per column of a carousel, the server's own count.
pub(crate) fn rows_per_column(shelf: &Value) -> u8 {
    shelf
        .get("numItemsPerColumn")
        .and_then(|n| {
            n.as_u64()
                .or_else(|| n.as_str().and_then(|s| s.parse().ok()))
        })
        .and_then(|n| u8::try_from(n).ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_ROWS)
}

/// One song grid row: title (column 0), then `[type,] artist · plays`
/// (column 1) and the album (column 2, when present). Rows that only
/// browse (artists, playlists listed as rows) and podcast episodes are
/// skipped.
pub(crate) fn parse_song_row(item: &Value) -> Option<Track> {
    if music_video_type(item).is_some_and(|t| t.contains("PODCAST")) {
        return None;
    }
    let id = item
        .pointer("/playlistItemData/videoId")
        .or_else(|| {
            item.pointer(
                "/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId",
            )
        })
        .or_else(|| {
            item.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
        })
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?
        .to_string();
    let title = flex_runs(item, 0).concat().trim().to_string();
    if title.is_empty() {
        return None;
    }
    // Split on the bullet runs only: the server's own spacing inside
    // a segment ("A, B & C") survives as is.
    let segs: Vec<String> = flex_runs(item, 1)
        .concat()
        .split('\u{2022}')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let rest: &[String] = match segs.first() {
        Some(first) if token_kind(first).is_some() => &segs[1..],
        _ => &segs[..],
    };
    let artist = rest.first().cloned().unwrap_or_default();
    // "2.6B plays" / "1.2M views": a counted segment past the artist.
    let plays = rest
        .iter()
        .skip(1)
        .find(|s| crate::innertube::is_play_count(s) && s.bytes().any(|b| b.is_ascii_digit()))
        .cloned();
    let album = Some(flex_runs(item, 2).concat().trim().to_string()).filter(|a| !a.is_empty());
    let album_id = album
        .as_ref()
        .and_then(|_| crate::innertube::row_album_id(item));
    let is_video = music_video_type(item).is_some_and(|t| t != "MUSIC_VIDEO_TYPE_ATV");
    let (thumbnail_url, thumbnail_large_url) = thumbs(item);
    Some(Track {
        id,
        title,
        artist,
        album,
        album_id,
        duration_secs: 0,
        thumbnail_url,
        thumbnail_large_url,
        plays,
        is_video,
        explicit: crate::innertube::has_explicit_badge(item),
    })
}
