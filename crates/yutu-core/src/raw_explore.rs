//! Raw Innertube Explore pages: Explore itself (`FEmusic_explore`), New
//! releases, Charts, Moods & genres and one mood or genre. They all
//! share one shape (a list of grids and carousels), so one request and
//! one parser serve them. `ytmapi-rs` types only parts of them, so this
//! POSTs `youtubei/v1/browse` itself with the same tolerance as
//! [`crate::raw_home`]: items the app cannot open are skipped, sections
//! left empty drop out, nothing unknown is fatal.
//!
//! The server picks the country (charts, new releases) from the
//! connection or the session; the `gl` of the request is ignored.

use serde_json::Value;

use crate::models::{
    ChartTrend, ExploreItems, ExploreLink, ExploreMore, ExplorePage, ExploreSection, ExploreTarget,
    Ranked, ShelfItem, ShelfItemKind,
};
use crate::raw_artist::{card_thumb, context, parse_item, runs_text};
use crate::raw_browse::post_browse_session;
use crate::raw_home::{parse_song_row, rows_per_column};
use crate::raw_search::{flex_runs, SearchAuth};

const EXPLORE_TIMEOUT_SECS: u64 = 25;

const SECTIONS: &str =
    "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents";

/// Fetch one Explore page (`hl` = UI language code).
pub async fn raw_explore(
    target: &ExploreTarget,
    hl: &str,
    auth: &SearchAuth,
) -> Result<ExplorePage, String> {
    let mut body = serde_json::json!({
        "context": context(hl),
        "browseId": target.browse_id,
    });
    if let Some(p) = &target.params {
        body["params"] = Value::String(p.clone());
    }
    let text = post_browse_session(&body, auth, EXPLORE_TIMEOUT_SECS).await?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("explore json: {e}"))?;
    Ok(parse_explore(&root))
}

/// Parse a saved Explore response (fixtures, tests). Unparseable JSON
/// gives an empty page.
pub fn parse_explore_json(json: &str) -> ExplorePage {
    serde_json::from_str::<Value>(json)
        .map(|root| parse_explore(&root))
        .unwrap_or_default()
}

fn parse_explore(root: &Value) -> ExplorePage {
    let title = root
        .pointer("/header/musicHeaderRenderer/title/runs")
        .map(runs_text)
        .unwrap_or_default();
    let sections = root
        .pointer(SECTIONS)
        .and_then(Value::as_array)
        .map(|s| s.iter().filter_map(parse_section).collect())
        .unwrap_or_default();
    ExplorePage { title, sections }
}

/// One grid or carousel. Exactly one kind of item per section: the
/// first kind that parses wins, in the order links, songs, artists,
/// cards.
fn parse_section(section: &Value) -> Option<ExploreSection> {
    let (shelf, items, grid) = if let Some(g) = section.get("gridRenderer") {
        (g, g.get("items")?, true)
    } else {
        let c = section
            .get("musicCarouselShelfRenderer")
            .or_else(|| section.get("musicImmersiveCarouselShelfRenderer"))?;
        (c, c.get("contents")?, false)
    };
    let items = items.as_array()?;
    let header = shelf
        .get("header")
        .and_then(Value::as_object)
        .and_then(|h| h.values().next());
    let title = header
        .and_then(|h| h.pointer("/title/runs"))
        .map(runs_text)
        .unwrap_or_default();
    let more = header
        .and_then(|h| {
            h.pointer("/moreContentButton/buttonRenderer/navigationEndpoint/browseEndpoint")
                .or_else(|| h.pointer("/title/runs/0/navigationEndpoint/browseEndpoint"))
        })
        .and_then(parse_more);
    let items = parse_items(items)?;
    Some(ExploreSection {
        title,
        more,
        items,
        grid,
        rows: rows_per_column(shelf),
    })
}

fn parse_items(items: &[Value]) -> Option<ExploreItems> {
    let links: Vec<ExploreLink> = items
        .iter()
        .filter_map(|i| i.get("musicNavigationButtonRenderer"))
        .filter_map(parse_link)
        .collect();
    if !links.is_empty() {
        return Some(ExploreItems::Links(links));
    }
    let list_rows = || {
        items
            .iter()
            .filter_map(|i| i.get("musicResponsiveListItemRenderer"))
    };
    let songs: Vec<_> = list_rows()
        .filter_map(|r| Some(ranked(r, parse_song_row(r)?)))
        .collect();
    if !songs.is_empty() {
        return Some(ExploreItems::Songs(songs));
    }
    let artists: Vec<_> = list_rows()
        .filter_map(|r| Some(ranked(r, parse_artist_row(r)?)))
        .collect();
    if !artists.is_empty() {
        return Some(ExploreItems::Artists(artists));
    }
    let cards: Vec<ShelfItem> = items
        .iter()
        .filter_map(|i| i.get("musicTwoRowItemRenderer"))
        .filter_map(parse_item)
        .collect();
    (!cards.is_empty()).then_some(ExploreItems::Cards(cards))
}

/// A page this parser reads (`None` for library, podcasts, ...).
fn parse_target(browse: &Value) -> Option<ExploreTarget> {
    let id = browse.get("browseId")?.as_str()?;
    // The web sends the params URL-encoded (`%3D`); the API wants the
    // raw base64.
    let params = browse
        .get("params")
        .and_then(Value::as_str)
        .map(|p| p.replace("%3D", "="));
    ExploreTarget::new(id, params)
}

pub(crate) fn parse_more(browse: &Value) -> Option<ExploreMore> {
    if let Some(list) = browse.get("browseId")?.as_str()?.strip_prefix("VL") {
        return Some(ExploreMore::Playlist(list.to_string()));
    }
    parse_target(browse).map(ExploreMore::Page)
}

fn parse_link(button: &Value) -> Option<ExploreLink> {
    let title = button.pointer("/buttonText/runs").map(runs_text)?;
    if title.is_empty() {
        return None;
    }
    Some(ExploreLink {
        title,
        target: parse_target(button.pointer("/clickCommand/browseEndpoint")?)?,
        color: button
            .pointer("/solid/leftStripeColor")
            .and_then(Value::as_u64)
            .and_then(|c| u32::try_from(c).ok()),
        icon: button
            .pointer("/iconStyle/icon/iconType")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Chart position and trend of a list row, around its item.
fn ranked<T>(row: &Value, item: T) -> Ranked<T> {
    let index = row.pointer("/customIndexColumn/musicCustomIndexColumnRenderer");
    let rank = index
        .and_then(|i| i.pointer("/text/runs"))
        .and_then(|r| runs_text(r).parse().ok());
    let trend = index
        .and_then(|i| i.pointer("/icon/iconType"))
        .and_then(Value::as_str)
        .and_then(|t| match t {
            "ARROW_DROP_UP" => Some(ChartTrend::Up),
            "ARROW_DROP_DOWN" => Some(ChartTrend::Down),
            "ARROW_CHART_NEUTRAL" => Some(ChartTrend::Same),
            _ => None,
        });
    Ranked { rank, trend, item }
}

/// An artist listed as a row (Top artists): name, then subscribers.
fn parse_artist_row(row: &Value) -> Option<ShelfItem> {
    let browse = row.pointer("/navigationEndpoint/browseEndpoint")?;
    let page = browse.pointer(
        "/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType",
    )?;
    if page.as_str()? != "MUSIC_PAGE_TYPE_ARTIST" {
        return None;
    }
    let id = browse.get("browseId")?.as_str()?.to_string();
    let title = flex_runs(row, 0).concat().trim().to_string();
    if id.is_empty() || title.is_empty() {
        return None;
    }
    Some(ShelfItem {
        kind: ShelfItemKind::Artist,
        id,
        title,
        subtitle: flex_runs(row, 1).concat().trim().to_string(),
        year: None,
        thumbnail_url: row.get("thumbnail").and_then(card_thumb),
        artist: None,
    })
}
