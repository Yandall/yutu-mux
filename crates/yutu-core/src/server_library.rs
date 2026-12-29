//! The account's YouTube Music library page, read from raw browse JSON:
//! the landing grid (everything, most recent activity first), saved
//! albums, artists and songs. Tolerant like [`crate::raw_browse`]:
//! cards the app cannot open (podcasts, profiles, "New playlist") are
//! skipped, an unknown layout reads as empty. Signed-in only: a refused
//! session is an error, never an anonymous retry.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{ShelfItem, ShelfItemKind, Track};
use crate::raw_artist::{context, parse_item};
use crate::raw_browse::{post_browse_as, BrowseFail};
use crate::raw_search::SearchAuth;

const LIBRARY_TIMEOUT_SECS: u64 = 25;
/// Pages read per section at most (25 cards or 100 rows each).
const MAX_PAGES: usize = 60;
/// Tries per page before the section fails.
const PAGE_TRIES: u32 = 3;

/// Each section `None` when its read failed: callers keep what they had.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerLibrary {
    /// Playlists, albums and artists mixed, most recent activity first.
    pub recent: Option<Vec<ShelfItem>>,
    pub albums: Option<Vec<ShelfItem>>,
    pub artists: Option<Vec<ShelfItem>>,
    pub songs: Option<Vec<Track>>,
}

/// Read the whole library page. An error only when every section failed.
pub async fn fetch_server_library(auth: &SearchAuth, hl: &str) -> Result<ServerLibrary, String> {
    if !auth.authed() {
        return Err("the library page needs a signed-in session".into());
    }
    // Subscribed artists, then the ones of saved songs (two lists on
    // the server, one Artists tab here).
    let (recent, albums, subscribed, of_songs, songs) = tokio::join!(
        section(auth, hl, "FEmusic_library_landing", parse_cards),
        section(auth, hl, "FEmusic_liked_albums", parse_cards),
        section(auth, hl, "FEmusic_library_corpus_artists", parse_cards),
        section(
            auth,
            hl,
            "FEmusic_library_corpus_track_artists",
            parse_cards
        ),
        section(auth, "en", "FEmusic_liked_videos", parse_songs),
    );
    // One list missing would read as artists removed: both or neither.
    let artists = subscribed.and_then(|mut all| {
        for a in of_songs? {
            if !all.iter().any(|x| x.id == a.id) {
                all.push(a);
            }
        }
        Ok(all)
    });
    if let (Err(e), Err(_), Err(_), Err(_)) = (&recent, &albums, &artists, &songs) {
        return Err(e.clone());
    }
    let only = |kind: ShelfItemKind, list: Vec<ShelfItem>| -> Vec<ShelfItem> {
        list.into_iter().filter(|i| i.kind == kind).collect()
    };
    Ok(ServerLibrary {
        recent: recent.ok(),
        albums: albums.ok().map(|l| only(ShelfItemKind::Album, l)),
        artists: artists.ok().map(|l| only(ShelfItemKind::Artist, l)),
        songs: songs.ok(),
    })
}

/// Every page of one browse id. A page that still fails after its
/// retries fails the section, so a partial read never replaces a whole.
async fn section<T>(
    auth: &SearchAuth,
    hl: &str,
    browse_id: &str,
    parse: fn(&Value) -> Vec<T>,
) -> Result<Vec<T>, String> {
    let mut out = Vec::new();
    let mut token: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut body = serde_json::json!({ "context": context(hl) });
        match &token {
            None => body["browseId"] = browse_id.into(),
            Some(t) => body["continuation"] = t.as_str().into(),
        }
        let mut tries = 0;
        let text = loop {
            tries += 1;
            match post_browse_as(&body, auth, LIBRARY_TIMEOUT_SECS).await {
                Ok(text) => break text,
                Err(BrowseFail::Other(e)) if tries < PAGE_TRIES => {
                    crate::app_log::warn("yutu-library", format!("{browse_id}: {e}, retrying"));
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                }
                Err(e) => return Err(format!("{browse_id}: {}", e.message())),
            }
        };
        let root: Value =
            serde_json::from_str(&text).map_err(|e| format!("{browse_id} json: {e}"))?;
        out.extend(parse(&root));
        let next = next_token(&root);
        if next.is_none() || next == token {
            break;
        }
        token = next;
    }
    Ok(out)
}

/// Items of the page's grids and shelves, in document order.
fn page_items(root: &Value) -> Vec<&Value> {
    fn walk<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(map) => {
                for (key, child) in map {
                    let list = match key.as_str() {
                        "gridRenderer" | "gridContinuation" => child.get("items"),
                        "musicShelfRenderer" | "musicShelfContinuation" => child.get("contents"),
                        "appendContinuationItemsAction" => child.get("continuationItems"),
                        _ => None,
                    };
                    match list.and_then(Value::as_array) {
                        Some(items) => out.extend(items),
                        None => walk(child, out),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|c| walk(c, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    // Headers and menus carry no library items: only the page body.
    for key in [
        "contents",
        "continuationContents",
        "onResponseReceivedActions",
    ] {
        if let Some(v) = root.get(key) {
            walk(v, &mut out);
        }
    }
    out
}

/// Next-page token: the list's own `nextContinuationData`, else a
/// trailing `continuationItemRenderer`. A section list's token (more
/// shelves, not more items) is not one.
fn next_token(root: &Value) -> Option<String> {
    fn walk(v: &Value) -> Option<&str> {
        match v {
            Value::Object(map) => map.iter().find_map(|(key, child)| {
                if matches!(
                    key.as_str(),
                    "gridRenderer"
                        | "gridContinuation"
                        | "musicShelfRenderer"
                        | "musicShelfContinuation"
                ) {
                    if let Some(t) =
                        child.pointer("/continuations/0/nextContinuationData/continuation")
                    {
                        return t.as_str();
                    }
                }
                if key == "continuationItemRenderer" {
                    return child
                        .pointer("/continuationEndpoint/continuationCommand/token")
                        .and_then(Value::as_str);
                }
                walk(child)
            }),
            Value::Array(items) => items.iter().find_map(walk),
            _ => None,
        }
    }
    walk(root).filter(|t| !t.is_empty()).map(str::to_string)
}

fn parse_songs(root: &Value) -> Vec<Track> {
    page_items(root)
        .into_iter()
        .filter_map(crate::innertube::tolerant_row_to_track)
        .collect()
}

/// Album, artist and playlist cards, from grid cards and list rows.
pub(crate) fn parse_cards(root: &Value) -> Vec<ShelfItem> {
    page_items(root)
        .into_iter()
        .filter_map(|item| {
            let card = match item.get("musicTwoRowItemRenderer") {
                Some(card) => library_artist_as_channel(card.clone()),
                None => library_artist_as_channel(row_as_card(
                    item.get("musicResponsiveListItemRenderer")?,
                )?),
            };
            parse_item(&card)
        })
        .filter(|i| i.kind != ShelfItemKind::Video)
        .collect()
}

/// A list row (artists come as rows) in the grid card's shape.
fn row_as_card(row: &Value) -> Option<Value> {
    let col = |n: usize| {
        row.pointer(&format!(
            "/flexColumns/{n}/musicResponsiveListItemFlexColumnRenderer/text"
        ))
        .cloned()
        .unwrap_or(Value::Null)
    };
    Some(serde_json::json!({
        "title": col(0),
        "subtitle": col(1),
        "thumbnailRenderer": row.get("thumbnail").cloned().unwrap_or(Value::Null),
        "navigationEndpoint": row.get("navigationEndpoint")?,
    }))
}

/// The library names artists by their "songs you saved" page
/// (`MPLAUC...`): open the channel itself, which the app has a page for.
fn library_artist_as_channel(mut card: Value) -> Value {
    if let Some(browse) = card
        .pointer_mut("/navigationEndpoint/browseEndpoint")
        .and_then(Value::as_object_mut)
    {
        let channel = browse
            .get("browseId")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix("MPLA"))
            .map(str::to_string);
        if let Some(channel) = channel {
            browse.insert("browseId".into(), channel.into());
            browse.insert(
                "browseEndpointContextSupportedConfigs".into(),
                serde_json::json!({"browseEndpointContextMusicConfig":
                    {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}),
            );
        }
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn nav(id: &str, page: &str) -> Value {
        json!({"browseEndpoint": {"browseId": id,
            "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig":
                {"pageType": page}}}})
    }

    fn card(title: &str, sub: &str, nav: Value) -> Value {
        json!({"musicTwoRowItemRenderer": {
            "title": {"runs": [{"text": title}]},
            "subtitle": {"runs": [{"text": sub}]},
            "navigationEndpoint": nav,
        }})
    }

    fn page(body: Value) -> Value {
        json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer":
        {"content": {"sectionListRenderer": {
            "contents": [body],
            "continuations": [{"nextContinuationData": {"continuation": "sections"}}],
        }}}}]}}})
    }

    #[test]
    fn landing_keeps_openable_cards_in_order() {
        let new = json!({"musicTwoRowItemRenderer": {
            "title": {"runs": [{"text": "New playlist"}]},
            "navigationEndpoint": {"createPlaylistEndpoint": {}}}});
        let root = page(json!({"gridRenderer": {
            "items": [
                new,
                card("Road", "Playlist \u{2022} 12 tracks", nav("VLPLa", "MUSIC_PAGE_TYPE_PLAYLIST")),
                card("Jazz", "Album \u{2022} Queen", nav("MPREb_1", "MUSIC_PAGE_TYPE_ALBUM")),
                card("Queen", "Artist", nav("MPLAUCq", "MUSIC_PAGE_TYPE_LIBRARY_ARTIST")),
                card("Pod", "Podcast", nav("MPSPx", "MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE")),
            ],
            "continuations": [{"nextContinuationData": {"continuation": "tok"}}],
        }}));
        let got = parse_cards(&root);
        let ids: Vec<_> = got.iter().map(|i| (i.kind, i.id.as_str())).collect();
        assert_eq!(
            ids,
            vec![
                (ShelfItemKind::Playlist, "PLa"),
                (ShelfItemKind::Album, "MPREb_1"),
                (ShelfItemKind::Artist, "UCq"),
            ]
        );
        assert_eq!(got[0].subtitle, "Playlist \u{b7} 12 tracks");
        assert_eq!(next_token(&root).as_deref(), Some("tok"));
    }

    #[test]
    fn artist_rows_read_as_cards_and_pages_end() {
        let row = json!({"musicResponsiveListItemRenderer": {
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "ABBA"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "9M subscribers"}]}}},
            ],
            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails":
                [{"url": "https://lh3.googleusercontent.com/a=w60-h60", "width": 60}]}}},
            "navigationEndpoint": nav("UCabba", "MUSIC_PAGE_TYPE_ARTIST"),
        }});
        let root = page(json!({"musicShelfRenderer": {"contents": [row.clone()]}}));
        let got = parse_cards(&root);
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].title.as_str(), got[0].id.as_str()),
            ("ABBA", "UCabba")
        );
        assert_eq!(got[0].subtitle, "9M subscribers");
        assert!(got[0].thumbnail_url.is_some());
        // The section list's own token never pages the items.
        assert_eq!(next_token(&root), None);
        // A continuation answer carries the same rows.
        let more = json!({"continuationContents": {"musicShelfContinuation": {
            "contents": [row],
            "continuations": [{"nextContinuationData": {"continuation": "t2"}}]}}});
        assert_eq!(parse_cards(&more).len(), 1);
        assert_eq!(next_token(&more).as_deref(), Some("t2"));
        assert!(parse_cards(&json!({"error": 1})).is_empty());
    }
}
