//! Explore pages: fixture parses (trimmed real anonymous responses, 3
//! items per section) and an ignored live check.

use crate::models::{ChartTrend, ExploreItems, ExploreMore, ExploreTarget, ShelfItemKind};
use crate::raw_explore::parse_explore_json;

const EXPLORE: &str = include_str!("../fixtures/explore.json");
const CHARTS: &str = include_str!("../fixtures/explore_charts.json");
const MOODS: &str = include_str!("../fixtures/explore_moods.json");
const CATEGORY: &str = include_str!("../fixtures/explore_category.json");

#[test]
fn explore_keeps_every_section_in_order() {
    let page = parse_explore_json(EXPLORE);
    let titles: Vec<&str> = page.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "",
            "New albums & singles",
            "Moods & genres",
            "Trending",
            "New music videos"
        ]
    );
    let ExploreItems::Links(top) = &page.sections[0].items else {
        panic!("the three page buttons");
    };
    assert!(page.sections[0].grid);
    let ids: Vec<&str> = top.iter().map(|l| l.target.browse_id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "FEmusic_new_releases",
            "FEmusic_charts",
            "FEmusic_moods_and_genres"
        ]
    );
    assert!(top.iter().all(|l| l.icon.is_some()));

    let albums = &page.sections[1];
    assert!(!albums.grid);
    assert!(matches!(&albums.items, ExploreItems::Cards(c)
        if c.len() == 3 && c.iter().all(|c| c.kind == ShelfItemKind::Album)));
    assert!(matches!(&albums.more, Some(ExploreMore::Page(t))
        if t.browse_id == "FEmusic_new_releases_albums"));

    let ExploreItems::Links(moods) = &page.sections[2].items else {
        panic!("mood buttons");
    };
    assert!(moods
        .iter()
        .all(|m| m.color.is_some() && m.target.params.is_some()));
    assert_eq!(page.sections[2].rows, 4);

    let ExploreItems::Songs(songs) = &page.sections[3].items else {
        panic!("trending songs");
    };
    assert_eq!(songs[0].rank, Some(1));
    assert!(!songs[0].item.id.is_empty() && !songs[0].item.artist.is_empty());
    // A chart's "More" is a playlist, without its `VL` prefix.
    assert!(
        matches!(&page.sections[3].more, Some(ExploreMore::Playlist(p))
        if !p.starts_with("VL"))
    );
    assert!(matches!(&page.sections[4].items, ExploreItems::Cards(c)
        if c.iter().all(|c| c.kind == ShelfItemKind::Video)));
}

#[test]
fn charts_rank_artists_with_their_trend() {
    let page = parse_explore_json(CHARTS);
    assert_eq!(page.title, "Charts");
    // The country picker shelf holds nothing to open: it drops out.
    assert_eq!(page.sections.len(), 2);
    let ExploreItems::Artists(artists) = &page.sections[1].items else {
        panic!("top artists");
    };
    assert_eq!(artists[0].rank, Some(1));
    assert_eq!(artists[0].trend, Some(ChartTrend::Up));
    assert_eq!(artists[0].item.kind, ShelfItemKind::Artist);
    assert!(artists[0].item.subtitle.contains("subscribers"));
    assert!(artists[0].item.thumbnail_url.is_some());
}

#[test]
fn moods_and_one_category_parse() {
    let moods = parse_explore_json(MOODS);
    let titles: Vec<&str> = moods.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Moods & moments", "Genres"]);
    assert!(moods.sections.iter().all(|s| s.grid));

    let category = parse_explore_json(CATEGORY);
    assert_eq!(category.title, "Christmas");
    assert!(category
        .sections
        .iter()
        .all(|s| matches!(s.items, ExploreItems::Cards(_))));
}

#[test]
fn only_explore_pages_are_targets() {
    assert!(ExploreTarget::new("FEmusic_charts", None).is_some());
    assert!(ExploreTarget::new("FEmusic_library_landing", None).is_none());
    assert!(ExploreTarget::new("UCabc", None).is_none());
    assert_eq!(
        ExploreTarget::default(),
        ExploreTarget::new("FEmusic_explore", None).unwrap()
    );
}

#[test]
fn garbage_parses_to_an_empty_page() {
    assert_eq!(parse_explore_json("not json"), Default::default());
    assert_eq!(parse_explore_json("{}"), Default::default());
}

/// Live: Explore and every page its buttons lead to have sections.
#[tokio::test]
#[ignore = "network"]
async fn explore_pages_live() {
    let auth = crate::raw_search::SearchAuth::anonymous();
    let fetch = |t: ExploreTarget| {
        let auth = &auth;
        async move { crate::raw_explore::raw_explore(&t, "en", auth).await }
    };
    let page = fetch(ExploreTarget::default()).await.expect("explore");
    let targets: Vec<ExploreTarget> = page
        .sections
        .iter()
        .filter_map(|s| match &s.items {
            ExploreItems::Links(l) => Some(l.iter().take(3).map(|l| l.target.clone())),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(targets.len() > 3, "page buttons and moods");
    for t in targets {
        let sub = fetch(t.clone()).await.expect("sub page");
        assert!(!sub.sections.is_empty(), "{t:?}");
    }
}
