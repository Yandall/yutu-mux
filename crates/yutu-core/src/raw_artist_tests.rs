//! Artist page shelves: fixture parse (trimmed real Queen response,
//! 2 cards per shelf) plus an ignored live check.

use crate::models::{ShelfItemKind, ShelfMore};
use crate::raw_artist::{parse_artist_grid_json, parse_artist_page_json, year_of};

const PAGE: &str = include_str!("../fixtures/artist_page.json");
const GRID: &str = include_str!("../fixtures/artist_grid.json");

#[test]
fn page_keeps_every_openable_shelf_in_server_order() {
    let page = parse_artist_page_json(PAGE);
    assert_eq!(page.name, "Queen");
    assert!(page.thumbnail_url.is_some());
    let titles: Vec<&str> = page.shelves.iter().map(|s| s.title.as_str()).collect();
    // Top songs (list shelf) has its own section; Latest episodes and
    // Podcasts hold nothing the app can open, so they drop out.
    assert_eq!(
        titles,
        [
            "Albums",
            "Singles & EPs",
            "Videos",
            "Live performances",
            "Featured on",
            "Playlists by Queen",
            "Fans might also like",
        ]
    );
}

#[test]
fn cards_map_kind_id_subtitle_and_year() {
    let page = parse_artist_page_json(PAGE);
    let shelf = |t: &str| page.shelves.iter().find(|s| s.title == t).unwrap();

    let album = &shelf("Albums").items[0];
    assert_eq!(album.kind, ShelfItemKind::Album);
    assert!(album.id.starts_with("MPRE"));
    assert_eq!(album.year, Some(2026));
    assert!(album.thumbnail_url.is_some());

    let single = &shelf("Singles & EPs").items[0];
    assert_eq!(single.subtitle, "EP \u{b7} 2026");
    assert_eq!(single.year, Some(2026));

    let video = &shelf("Videos").items[0];
    assert_eq!(video.kind, ShelfItemKind::Video);
    assert_eq!(video.id, "eyGWZs5ZME0");
    assert_eq!(video.year, None);

    // Playlist ids lose the `VL` browse prefix.
    let featured = &shelf("Featured on").items[0];
    assert_eq!(featured.kind, ShelfItemKind::Playlist);
    assert!(featured.id.starts_with("RDCLAK"), "{}", featured.id);

    let fan = &shelf("Fans might also like").items[0];
    assert_eq!(fan.kind, ShelfItemKind::Artist);
    assert!(fan.id.starts_with("UC"));
}

#[test]
fn more_targets_only_where_they_open_anonymously() {
    let page = parse_artist_page_json(PAGE);
    let more = |t: &str| {
        page.shelves
            .iter()
            .find(|s| s.title == t)
            .unwrap()
            .more
            .clone()
    };
    match more("Albums") {
        Some(ShelfMore::Grid { browse_id, params }) => {
            assert!(browse_id.starts_with("MPAD"));
            assert!(!params.contains("%3D"), "params decoded: {params}");
        }
        other => panic!("albums more: {other:?}"),
    }
    assert!(matches!(more("Videos"), Some(ShelfMore::Playlist(id)) if id.starts_with("OLAK")));
    // Channel tabs need a session; shelves without a button stay None.
    assert_eq!(more("Live performances"), None);
    assert_eq!(more("Playlists by Queen"), None);
    assert_eq!(more("Featured on"), None);
}

#[test]
fn grid_parses_discography_cards() {
    let items = parse_artist_grid_json(GRID);
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|i| i.kind == ShelfItemKind::Album));
    assert_eq!(items[0].title, "Queen Budapest");
}

#[test]
fn junk_input_is_empty_never_fatal() {
    assert!(parse_artist_page_json("{}").shelves.is_empty());
    assert!(parse_artist_page_json("not json").shelves.is_empty());
    assert!(parse_artist_grid_json("{\"contents\":1}").is_empty());
}

#[test]
fn year_reads_last_plausible_four_digits() {
    assert_eq!(year_of("EP \u{b7} 2026"), Some(2026));
    assert_eq!(year_of("2025"), Some(2025));
    assert_eq!(year_of("1.2M views"), None);
    assert_eq!(year_of("Single \u{b7} 9999"), None);
}

/// Live: Queen's page has the full discography behind Albums "More".
#[tokio::test]
#[ignore = "network"]
async fn live_queen_page_and_discography() {
    let anon = crate::raw_search::SearchAuth::anonymous();
    let page = crate::raw_artist::raw_artist_page("UCiMhD4jzUqG-IgPzUmmytRQ", "en", &anon)
        .await
        .expect("page");
    assert!(page.shelves.len() >= 4, "{:?}", page.shelves.len());
    let albums = page.shelves.iter().find_map(|s| match &s.more {
        Some(ShelfMore::Grid { browse_id, params }) => Some((browse_id.clone(), params.clone())),
        _ => None,
    });
    let (browse, params) = albums.expect("discography more");
    let grid = crate::raw_artist::raw_artist_grid(&browse, &params, "en", &anon)
        .await
        .expect("grid");
    assert!(grid.len() > 10, "{}", grid.len());
}

/// Header trimmed from a live response: subscribe button plus the
/// menu's hide-recommendations toggle (the share item is skipped).
const HEADER_JSON: &str = r#"{"header":{"musicImmersiveHeaderRenderer":{
  "title":{"runs":[{"text":"Queen"}]},
  "subscriptionButton":{"subscribeButtonRenderer":{
    "subscriberCountText":{"runs":[{"text":"19.2M"}]},
    "shortSubscriberCountText":{"runs":[{"text":"19.2M"}]},
    "subscribed":false,"channelId":"UCiMhD4jzUqG-IgPzUmmytRQ"}},
  "menu":{"menuRenderer":{"items":[
    {"menuNavigationItemRenderer":{"text":{"runs":[{"text":"Share"}]}}},
    {"toggleMenuServiceItemRenderer":{
      "defaultText":{"runs":[{"text":"Hide artist recommendations"}]},
      "defaultServiceEndpoint":{"feedbackEndpoint":{"feedbackToken":"HIDE"}},
      "toggledServiceEndpoint":{"feedbackEndpoint":{"feedbackToken":"UNHIDE"}}}}
  ]}}
}}}"#;

#[test]
fn header_actions_parse_subscribe_and_hide_toggle() {
    let page = parse_artist_page_json(HEADER_JSON);
    assert_eq!(page.name, "Queen");
    assert_eq!(page.actions.subscribed, Some(false));
    assert_eq!(page.actions.subscribers.as_deref(), Some("19.2M"));
    let recs = page.actions.recs.expect("toggle");
    assert_eq!(recs.hide_token, "HIDE");
    assert_eq!(recs.unhide_token, "UNHIDE");
    assert!(!recs.hidden);
    // A toggled item reads as hidden.
    let hidden = HEADER_JSON.replace(
        r#""toggleMenuServiceItemRenderer":{"#,
        r#""toggleMenuServiceItemRenderer":{"isToggled":true,"#,
    );
    assert!(parse_artist_page_json(&hidden).actions.recs.unwrap().hidden);
}

#[test]
fn header_without_actions_stays_empty() {
    let page = parse_artist_page_json(
        r#"{"header":{"musicImmersiveHeaderRenderer":{"title":{"runs":[{"text":"X"}]}}}}"#,
    );
    assert_eq!(page.actions, crate::models::ArtistActions::default());
}

#[test]
fn feedback_answers_count_unless_marked_unprocessed() {
    use serde_json::json;
    assert!(crate::raw_artist::feedback_processed(
        &json!({"feedbackResponses":[{"isProcessed":true}]})
    ));
    assert!(crate::raw_artist::feedback_processed(&json!({})));
    assert!(!crate::raw_artist::feedback_processed(
        &json!({"feedbackResponses":[{"isProcessed":false}]})
    ));
}

#[test]
fn animated_and_unknown_card_art_still_finds_a_still() {
    use crate::raw_artist::card_thumb;
    use serde_json::json;
    let plain = json!({"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
        {"url": "s", "width": 60}, {"url": "l", "width": 544}]}}});
    assert_eq!(card_thumb(&plain).as_deref(), Some("l"));
    // Recap cards: animated frames plus a still backup; the still wins.
    let animated = json!({"musicAnimatedThumbnailRenderer": {
        "animatedThumbnail": {"thumbnails": [{"url": "a.webp", "width": 800}]},
        "backupRenderer": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
            {"url": "still", "width": 544}]}}}}});
    assert_eq!(card_thumb(&animated).as_deref(), Some("still"));
    // A shape the parser does not know: any still list inside it.
    let unknown = json!({"someNewRenderer": {
        "animatedThumbnail": {"thumbnails": [{"url": "a.webp", "width": 800}]},
        "image": {"thumbnails": [{"url": "new", "width": 400}]}}});
    assert_eq!(card_thumb(&unknown).as_deref(), Some("new"));
    // Only animated frames: better than no art.
    let only = json!({"x": {"animatedThumbnail": {"thumbnails": [{"url": "a.webp", "width": 1}]}}});
    assert_eq!(card_thumb(&only).as_deref(), Some("a.webp"));
    assert_eq!(card_thumb(&json!({})), None);
}
