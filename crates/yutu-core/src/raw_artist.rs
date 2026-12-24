//! Raw Innertube artist page: every carousel the web shows (Albums,
//! Singles & EPs, Videos, Live performances, Featured on, Playlists by
//! the artist, Fans might also like, ...), in server order, plus the
//! discography grids behind the "More" buttons. The typed `ytmapi-rs`
//! parse only keeps four shelves and no "More" links, so this module
//! POSTs `youtubei/v1/browse` itself (same endpoint and tolerant
//! philosophy as [`crate::raw_browse`]). Cards the app cannot open
//! (podcasts, episodes, user channels) are skipped, shelves left empty
//! drop out, and nothing unknown is ever fatal. Requests carry the
//! signed-in session when there is one: shelves like "Fans might also
//! like" are personalized (anonymous ones rotate between requests),
//! and a rejected session retries anonymously.

use serde_json::Value;

use crate::models::{
    ArtistActions, ArtistPage, ArtistRecs, ArtistShelf, ShelfItem, ShelfItemKind, ShelfMore,
};
use crate::raw_browse::{post_browse_session, post_json_as};
use crate::raw_search::SearchAuth;

const ARTIST_TIMEOUT_SECS: u64 = 25;

const FEEDBACK_URL: &str =
    "https://music.youtube.com/youtubei/v1/feedback?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

const SECTIONS: &str =
    "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents";

/// Client context with the UI language (`hl`), so shelf titles and
/// subtitles ("Singles & EPs", "Sencillos y EP") match the app.
pub(crate) fn context(hl: &str) -> Value {
    let mut ctx = crate::innertube::web_context();
    if let Some(client) = ctx.get_mut("client") {
        client["hl"] = Value::String(hl.to_string());
    }
    ctx
}

/// Every shelf of an artist channel page (`hl` = UI language code).
pub async fn raw_artist_page(
    channel_id: &str,
    hl: &str,
    auth: &SearchAuth,
) -> Result<ArtistPage, String> {
    let body = serde_json::json!({
        "context": context(hl),
        "browseId": channel_id,
    });
    let text = post_browse_session(&body, auth, ARTIST_TIMEOUT_SECS).await?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("artist page json: {e}"))?;
    Ok(parse_artist_page(&root))
}

/// Send one feedback token (the artist header's hide or unhide
/// recommendations toggle) as the signed-in session. Never retried
/// anonymously: feedback only means something on the account.
pub async fn raw_feedback(token: &str, auth: &SearchAuth) -> Result<(), String> {
    if !auth.authed() {
        return Err("feedback needs a signed-in session".into());
    }
    let body = serde_json::json!({
        "context": crate::innertube::web_context(),
        "feedbackTokens": [token],
        "isFeedbackTokenUnencrypted": false,
        "shouldMerge": false,
    });
    let text = post_json_as(FEEDBACK_URL, &body, auth, ARTIST_TIMEOUT_SECS)
        .await
        .map_err(|e| e.message())?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("feedback json: {e}"))?;
    if feedback_processed(&root) {
        Ok(())
    } else {
        Err("feedback was not processed".into())
    }
}

/// True unless the server marks a feedback response unprocessed (an
/// answer without the list still counts: the request was accepted).
pub(crate) fn feedback_processed(root: &Value) -> bool {
    root.get("feedbackResponses")
        .and_then(Value::as_array)
        .is_none_or(|list| {
            list.iter()
                .all(|r| r.get("isProcessed").and_then(Value::as_bool) != Some(false))
        })
}

/// A "More" grid (the full discography behind Albums or Singles &
/// EPs). Empty when the grid has no parseable cards.
pub async fn raw_artist_grid(
    browse_id: &str,
    params: &str,
    hl: &str,
    auth: &SearchAuth,
) -> Result<Vec<ShelfItem>, String> {
    let body = serde_json::json!({
        "context": context(hl),
        "browseId": browse_id,
        "params": params,
    });
    let text = post_browse_session(&body, auth, ARTIST_TIMEOUT_SECS).await?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("artist grid json: {e}"))?;
    Ok(parse_artist_grid(&root))
}

/// Parse a saved artist page response (fixtures, tests).
pub fn parse_artist_page_json(json: &str) -> ArtistPage {
    serde_json::from_str::<Value>(json)
        .map(|root| parse_artist_page(&root))
        .unwrap_or_default()
}

/// Parse a saved "More" grid response (fixtures, tests).
pub fn parse_artist_grid_json(json: &str) -> Vec<ShelfItem> {
    serde_json::from_str::<Value>(json)
        .map(|root| parse_artist_grid(&root))
        .unwrap_or_default()
}

fn parse_artist_page(root: &Value) -> ArtistPage {
    let header = root
        .get("header")
        .and_then(Value::as_object)
        .and_then(|h| h.values().next());
    let name = header
        .and_then(|h| h.pointer("/title/runs"))
        .map(runs_text)
        .unwrap_or_default();
    let thumbnail_url = header.and_then(|h| {
        h.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
            .and_then(largest_thumb)
    });
    let shelves = root
        .pointer(SECTIONS)
        .and_then(Value::as_array)
        .map(|sections| {
            sections
                .iter()
                .filter_map(|s| s.get("musicCarouselShelfRenderer"))
                .filter_map(parse_shelf)
                .collect()
        })
        .unwrap_or_default();
    ArtistPage {
        name,
        thumbnail_url,
        shelves,
        actions: header.map(parse_actions).unwrap_or_default(),
        about: crate::raw_info::parse_artist_about(root),
    }
}

/// Subscribe button and hide-recommendations toggle of the header.
/// Missing pieces stay `None` (anonymous pages carry the button but
/// the UI only offers it to signed-in users).
fn parse_actions(header: &Value) -> ArtistActions {
    let sub = header.pointer("/subscriptionButton/subscribeButtonRenderer");
    let subscribed = sub
        .and_then(|b| b.get("subscribed"))
        .and_then(Value::as_bool);
    let subscribers = sub
        .and_then(|b| {
            b.pointer("/shortSubscriberCountText/runs")
                .or_else(|| b.pointer("/subscriberCountText/runs"))
        })
        .map(runs_text)
        .filter(|t| !t.is_empty());
    let recs = header
        .pointer("/menu/menuRenderer/items")
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find_map(|item| {
                let toggle = item.get("toggleMenuServiceItemRenderer")?;
                let token = |key: &str| {
                    toggle
                        .pointer(&format!("/{key}/feedbackEndpoint/feedbackToken"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                };
                Some(ArtistRecs {
                    hide_token: token("defaultServiceEndpoint")?,
                    unhide_token: token("toggledServiceEndpoint")?,
                    hidden: toggle
                        .get("isToggled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
            })
        });
    ArtistActions {
        subscribed,
        subscribers,
        recs,
    }
}

fn parse_artist_grid(root: &Value) -> Vec<ShelfItem> {
    let Some(sections) = root.pointer(SECTIONS).and_then(Value::as_array) else {
        return Vec::new();
    };
    sections
        .iter()
        .filter_map(|s| s.pointer("/gridRenderer/items").and_then(Value::as_array))
        .flatten()
        .filter_map(|i| i.get("musicTwoRowItemRenderer"))
        .filter_map(parse_item)
        .collect()
}

/// One carousel: title, cards, and the "More" target when the app
/// can open it. Carousels with no usable card return `None`.
fn parse_shelf(shelf: &Value) -> Option<ArtistShelf> {
    let header = shelf.pointer("/header/musicCarouselShelfBasicHeaderRenderer")?;
    let title = header.pointer("/title/runs").map(runs_text)?;
    if title.trim().is_empty() {
        return None;
    }
    let items: Vec<ShelfItem> = shelf
        .get("contents")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|i| i.get("musicTwoRowItemRenderer"))
        .filter_map(parse_item)
        .collect();
    if items.is_empty() {
        return None;
    }
    let more = header
        .pointer("/moreContentButton/buttonRenderer/navigationEndpoint/browseEndpoint")
        .or_else(|| header.pointer("/title/runs/0/navigationEndpoint/browseEndpoint"))
        .and_then(parse_more);
    Some(ArtistShelf { title, items, more })
}

/// "More" targets that work anonymously: the discography grid
/// (`MPAD...`) and plain playlists (`VL...`). Channel tabs with
/// params (Live performances, Playlists by ...) answer empty without
/// a session, so those shelves get no "More" button.
fn parse_more(endpoint: &Value) -> Option<ShelfMore> {
    let browse_id = endpoint.get("browseId")?.as_str()?;
    if let Some(list) = browse_id.strip_prefix("VL") {
        return Some(ShelfMore::Playlist(list.to_string()));
    }
    if browse_id.starts_with("MPAD") {
        let params = endpoint.get("params")?.as_str()?;
        // The web sends the params URL-encoded (`%3D`); the API wants
        // the raw base64.
        return Some(ShelfMore::Grid {
            browse_id: browse_id.to_string(),
            params: params.replace("%3D", "="),
        });
    }
    None
}

/// One card. The navigation endpoint decides the kind: a watch
/// endpoint is a video, a browse endpoint's page type an album,
/// playlist or artist. Everything else is skipped.
pub(crate) fn parse_item(item: &Value) -> Option<ShelfItem> {
    let title = item.pointer("/title/runs").map(runs_text)?;
    if title.trim().is_empty() {
        return None;
    }
    let subtitle = item
        .pointer("/subtitle/runs")
        .map(runs_text)
        .unwrap_or_default()
        .replace('\u{2022}', "\u{b7}");
    let thumbnail_url = item.get("thumbnailRenderer").and_then(card_thumb);
    let nav = item
        .get("navigationEndpoint")
        .or_else(|| item.pointer("/title/runs/0/navigationEndpoint"))?;
    let (kind, id) = if let Some(video) = nav.pointer("/watchEndpoint/videoId") {
        (ShelfItemKind::Video, video.as_str()?.to_string())
    } else {
        let browse = nav.get("browseEndpoint")?;
        let id = browse.get("browseId")?.as_str()?;
        let page = browse
            .pointer(
                "/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType",
            )
            .and_then(Value::as_str)
            .unwrap_or("");
        match page {
            "MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK" => {
                (ShelfItemKind::Album, id.to_string())
            }
            "MUSIC_PAGE_TYPE_PLAYLIST" => (
                ShelfItemKind::Playlist,
                id.strip_prefix("VL").unwrap_or(id).to_string(),
            ),
            "MUSIC_PAGE_TYPE_ARTIST" => (ShelfItemKind::Artist, id.to_string()),
            _ => return None,
        }
    };
    if id.is_empty() {
        return None;
    }
    let year = match kind {
        ShelfItemKind::Album => year_of(&subtitle),
        _ => None,
    };
    let artist = item.pointer("/subtitle/runs").and_then(subtitle_artists);
    Some(ShelfItem {
        kind,
        id,
        title,
        subtitle,
        year,
        thumbnail_url,
        artist,
    })
}

/// Artist names linked in a subtitle (runs whose browse endpoint is
/// an artist page), joined like the server lists them. `None` when no
/// run links an artist.
fn subtitle_artists(runs: &Value) -> Option<String> {
    let names: Vec<&str> = runs
        .as_array()?
        .iter()
        .filter(|r| {
            r.pointer(
                "/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType",
            )
            .and_then(Value::as_str)
                == Some("MUSIC_PAGE_TYPE_ARTIST")
        })
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// Concatenated text of a `runs` array.
pub(crate) fn runs_text(runs: &Value) -> String {
    runs.as_array()
        .map(|runs| {
            runs.iter()
                .filter_map(|r| r.get("text").and_then(Value::as_str))
                .collect::<String>()
        })
        .unwrap_or_default()
        .replace('\u{a0}', " ")
        .trim()
        .to_string()
}

/// Widest thumbnail URL of a `thumbnails` array.
/// Card art from a `thumbnailRenderer`: the plain still first, then an
/// animated card's still backup (Recaps and some "Made for you" cards
/// use `musicAnimatedThumbnailRenderer`, whose animated frames iced
/// cannot play), then any thumbnail list inside it (shapes the server
/// adds later still get art).
pub(crate) fn card_thumb(renderer: &Value) -> Option<String> {
    const STILLS: [&str; 3] = [
        "/musicThumbnailRenderer/thumbnail/thumbnails",
        "/musicAnimatedThumbnailRenderer/backupRenderer/musicThumbnailRenderer/thumbnail/thumbnails",
        "/croppedSquareThumbnailRenderer/thumbnail/thumbnails",
    ];
    STILLS
        .iter()
        .find_map(|p| renderer.pointer(p).and_then(largest_thumb))
        .or_else(|| any_thumbs(renderer, 0))
}

/// First `thumbnails` list with a still image anywhere under `v`
/// (depth capped; animated `.webp` frames skipped when a still exists).
fn any_thumbs(v: &Value, depth: u8) -> Option<String> {
    if depth > 6 {
        return None;
    }
    match v {
        Value::Object(map) => {
            let mut animated = None;
            for (key, child) in map {
                if key == "thumbnails" {
                    if let Some(url) = largest_thumb(child) {
                        return Some(url);
                    }
                }
                if key.starts_with("animated") {
                    animated = animated.or_else(|| any_thumbs(child, depth + 1));
                    continue;
                }
                if let Some(url) = any_thumbs(child, depth + 1) {
                    return Some(url);
                }
            }
            animated
        }
        Value::Array(items) => items.iter().find_map(|c| any_thumbs(c, depth + 1)),
        _ => None,
    }
}

pub(crate) fn largest_thumb(thumbs: &Value) -> Option<String> {
    thumbs
        .as_array()?
        .iter()
        .filter_map(|t| {
            let url = t.get("url")?.as_str()?;
            let width = t.get("width").and_then(Value::as_u64).unwrap_or(0);
            Some((width, url))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, url)| url.to_string())
}

/// Release year in a card subtitle: the last 4-digit token in a
/// plausible range ("EP · 2026" -> 2026, "2025" -> 2025).
pub(crate) fn year_of(subtitle: &str) -> Option<u16> {
    subtitle
        .split(|c: char| !c.is_ascii_digit())
        .rev()
        .filter(|tok| tok.len() == 4)
        .filter_map(|tok| tok.parse::<u16>().ok())
        .find(|y| (1900..=2100).contains(y))
}
