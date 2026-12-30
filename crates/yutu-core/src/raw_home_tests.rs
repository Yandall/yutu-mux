//! Home feed: fixture parses (trimmed real anonymous responses, first
//! page plus one continuation, 3 items per shelf) and an ignored live
//! check.

use crate::models::{ExploreMore, ExploreTarget, ShelfItemKind};
use crate::raw_home::parse_home_json;

const FIRST: &str = include_str!("../fixtures/home_feed.json");
const MORE: &str = include_str!("../fixtures/home_more.json");

#[test]
fn first_page_keeps_carousels_chips_and_the_continuation() {
    let page = parse_home_json(FIRST);
    let titles: Vec<&str> = page.shelves.iter().map(|s| s.title.as_str()).collect();
    // The taste builder section holds nothing playable: it drops out.
    assert_eq!(titles, ["Trending community playlists", "Throwback jams"]);
    assert_eq!(
        page.shelves[1].strapline.as_deref(),
        Some("HITS FROM EVERY DECADE")
    );
    assert!(page.shelves[0].strapline.is_none());
    let cards = &page.shelves[0].cards;
    assert_eq!(cards.len(), 3);
    assert!(cards.iter().all(|c| c.kind == ShelfItemKind::Playlist));
    // Playlist ids lose their `VL` prefix like on the artist page.
    assert!(cards.iter().all(|c| !c.id.starts_with("VL")));
    assert!(page.shelves[0].songs.is_empty());
    let chips: Vec<&str> = page.chips.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(chips, ["Relax", "Sleep", "Energize"]);
    // Chip params come URL-decoded, ready for the API.
    assert!(page.chips.iter().all(|c| !c.params.contains('%')));
    assert!(page.continuation.is_some());
    assert!(page.visitor.is_some());
}

#[test]
fn continuation_page_parses_song_grids_and_card_shelves() {
    let page = parse_home_json(MORE);
    let titles: Vec<&str> = page.shelves.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["All the feelings", "Happy melodies", "Song mixes"]);
    assert!(page.chips.is_empty());
    assert!(page.continuation.is_some());
    let grid = &page.shelves[2];
    assert!(grid.cards.is_empty());
    assert_eq!(grid.rows, 4);
    assert_eq!(grid.songs.len(), 3);
    let first = &grid.songs[0];
    assert_eq!(first.id, "fRyhqobl0sk");
    assert_eq!(first.title, "All I Want for Christmas Is You");
    assert_eq!(first.artist, "Mariah Carey");
    assert_eq!(first.plays.as_deref(), Some("2.6B plays"));
    assert_eq!(first.album.as_deref(), Some("Merry Christmas"));
    assert!(first
        .album_id
        .as_deref()
        .is_some_and(|a| a.starts_with("MPRE")));
    assert!(!first.is_video);
    assert!(first.thumbnail_url.is_some() && first.thumbnail_large_url.is_some());
}

#[test]
fn signed_in_headers_keep_strapline_art_and_card_artists() {
    // Shape of a signed-in "Listen again" / "Similar to" header (not in
    // the anonymous fixtures): strapline, header art, and a song card
    // whose subtitle links the artist.
    let json = r#"{"contents":{"singleColumnBrowseResultsRenderer":{"tabs":[{"tabRenderer":{"content":{"sectionListRenderer":{"contents":[
      {"musicCarouselShelfRenderer":{
        "header":{"musicCarouselShelfBasicHeaderRenderer":{
          "title":{"runs":[{"text":"Listen again"}]},
          "strapline":{"runs":[{"text":"Ana"}]},
          "moreContentButton":{"buttonRenderer":{"text":{"runs":[{"text":"More"}]},"navigationEndpoint":{"browseEndpoint":{"browseId":"FEmusic_listen_again"}}}},
          "thumbnail":{"musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":"https://a/s","width":40},{"url":"https://a/l","width":88}]}}}}},
        "contents":[{"musicTwoRowItemRenderer":{
          "title":{"runs":[{"text":"Song A"}]},
          "subtitle":{"runs":[{"text":"Song"},{"text":" • "},{"text":"Band","navigationEndpoint":{"browseEndpoint":{"browseId":"UCx","browseEndpointContextSupportedConfigs":{"browseEndpointContextMusicConfig":{"pageType":"MUSIC_PAGE_TYPE_ARTIST"}}}}}]},
          "navigationEndpoint":{"watchEndpoint":{"videoId":"vid1"}}}}]}},
      {"musicCarouselShelfRenderer":{"header":{"musicCarouselShelfBasicHeaderRenderer":{"title":{"runs":[{"text":"Empty"}]}}},"contents":[{"musicMultiRowListItemRenderer":{}}]}}
    ]}}}}]}}}"#;
    let page = parse_home_json(json);
    assert_eq!(page.shelves.len(), 1, "shelves with nothing openable drop");
    let shelf = &page.shelves[0];
    assert_eq!(shelf.strapline.as_deref(), Some("Ana"));
    assert_eq!(shelf.thumbnail_url.as_deref(), Some("https://a/l"));
    let more = ExploreTarget::new("FEmusic_listen_again", None).map(ExploreMore::Page);
    assert!(more.is_some());
    assert_eq!(shelf.more, more);
    let card = &shelf.cards[0];
    assert_eq!(card.kind, ShelfItemKind::Video);
    assert_eq!(card.id, "vid1");
    assert_eq!(card.artist.as_deref(), Some("Band"));
}

#[test]
fn feeds_saved_before_more_still_load() {
    let old =
        r#"{"title":"T","strapline":null,"thumbnail_url":null,"cards":[],"songs":[],"rows":4}"#;
    let shelf: crate::models::HomeShelf = serde_json::from_str(old).expect("old cache");
    assert_eq!(shelf.more, None);
}

#[test]
fn garbage_parses_to_an_empty_page() {
    assert_eq!(parse_home_json("not json"), Default::default());
    assert_eq!(parse_home_json("{}"), Default::default());
}

/// Live: the anonymous feed has shelves and its continuation answers.
#[tokio::test]
#[ignore = "network"]
async fn home_feed_and_continuation_live() {
    let auth = crate::raw_search::SearchAuth::anonymous();
    let page = crate::raw_home::raw_home(None, "en", &auth)
        .await
        .expect("home");
    assert!(!page.shelves.is_empty());
    let token = page.continuation.clone().expect("continuation");
    let more = crate::raw_home::raw_home_more(&token, page.visitor.as_deref(), "en", &auth)
        .await
        .expect("more");
    assert!(
        !more.shelves.is_empty(),
        "continuation needs the visitor id"
    );
}
