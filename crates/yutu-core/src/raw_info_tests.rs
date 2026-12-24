//! Song credits, album notes and artist About: fixture parses (trimmed
//! real responses: Queen's "Bohemian Rhapsody" song credits, Rick
//! Astley's video with none, "A Night At The Opera", Queen's page)
//! plus ignored live checks.

use crate::raw_artist::parse_artist_page_json;
use crate::raw_info::{
    about_text, credits_browse_id, parse_album_about_json, parse_song_credits_json,
};

const SONG: &str = include_str!("../fixtures/song_credits.json");
const VIDEO: &str = include_str!("../fixtures/video_credits.json");
const ALBUM: &str = include_str!("../fixtures/album_about.json");
const ARTIST: &str = include_str!("../fixtures/artist_about.json");

#[test]
fn song_credits_keep_roles_and_one_name_per_line() {
    let credits = parse_song_credits_json(SONG);
    let rows: Vec<(&str, Vec<&str>)> = credits
        .groups
        .iter()
        .map(|g| {
            (
                g.role.as_str(),
                g.names.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Performed by", vec!["Queen"]),
            ("Written by", vec!["Freddie Mercury"]),
            ("Produced by", vec!["Queen", "Roy Thomas Baker"]),
            ("Music metadata provided by", vec!["Columbia"]),
        ]
    );
}

#[test]
fn videos_and_junk_have_no_credits() {
    assert!(parse_song_credits_json(VIDEO).is_empty());
    assert!(parse_song_credits_json("not json").is_empty());
    assert!(parse_song_credits_json("{}").is_empty());
}

#[test]
fn credits_browse_id_prefixes_the_video_id() {
    assert_eq!(credits_browse_id("BSTsnWoslP4"), "MPTCBSTsnWoslP4");
}

#[test]
fn album_about_reads_header_facts_and_notes() {
    let about = parse_album_about_json(ALBUM);
    assert_eq!(about.title, "A Night At The Opera");
    assert_eq!(about.artist, "Queen");
    assert_eq!(about.kind.as_deref(), Some("Album · 1975"));
    assert_eq!(about.stats.as_deref(), Some("12 songs · 43 minutes"));
    let notes = about.description.expect("album notes");
    assert!(notes
        .body
        .starts_with("A Night at the Opera is the fourth studio album"));
    assert!(notes.body.ends_with("four non-consecutive weeks."));
    assert_eq!(
        notes.attribution.as_deref(),
        Some("From Wikipedia under Creative Commons Attribution CC-BY-SA 3.0")
    );
    assert_eq!(
        notes.source_url.as_deref(),
        Some("https://en.wikipedia.org/wiki/A_Night_at_the_Opera_(Queen_album)")
    );
}

#[test]
fn artist_page_carries_its_about_block() {
    let page = parse_artist_page_json(ARTIST);
    let about = page.about;
    assert_eq!(about.views.as_deref(), Some("11,695,203,861 views"));
    assert_eq!(about.audience.as_deref(), Some("152M monthly audience"));
    let bio = about.description.expect("biography");
    assert!(bio.body.starts_with("Queen are a British rock band"));
    assert!(!bio.body.contains("From Wikipedia"));
    assert_eq!(
        bio.source_url.as_deref(),
        Some("https://en.wikipedia.org/wiki/Queen_(band)")
    );
}

#[test]
fn about_text_without_links_is_all_prose() {
    let runs = serde_json::json!([{ "text": "Line one.\n\nLine two." }]);
    let about = about_text(&runs).expect("prose");
    assert_eq!(about.body, "Line one.\n\nLine two.");
    assert_eq!(about.attribution, None);
    assert_eq!(about.source_url, None);
    assert!(about_text(&serde_json::json!([{ "text": "  " }])).is_none());
}

#[test]
fn about_text_keeps_an_inline_link_in_a_lone_line() {
    let runs = serde_json::json!([
        { "text": "See " },
        { "text": "https://exa...", "navigationEndpoint": { "urlEndpoint": { "url": "https://example.com" } } },
        { "text": " for more." }
    ]);
    let about = about_text(&runs).expect("prose");
    assert_eq!(about.body, "See  for more.");
    assert_eq!(about.attribution, None);
    assert_eq!(about.source_url.as_deref(), Some("https://example.com"));
}

#[tokio::test]
#[ignore = "network"]
async fn song_credits_live() {
    let credits = crate::raw_info::raw_song_credits("BSTsnWoslP4", "en")
        .await
        .expect("credits");
    assert!(credits.groups.iter().any(|g| g.role == "Written by"));
}

#[tokio::test]
#[ignore = "network"]
async fn album_about_live() {
    let about = crate::raw_info::raw_album_about("MPREb_eEpQf8QskKl", "en")
        .await
        .expect("album");
    assert_eq!(about.title, "A Night At The Opera");
    assert!(about.description.is_some());
}
