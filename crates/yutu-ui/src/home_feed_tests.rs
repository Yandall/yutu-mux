//! YouTube Music home feed: arrival, continuations, stale answers,
//! chips, refresh timing, the saved feed, shelf play and the rendered
//! page.

use super::*;
use std::time::{Duration, Instant};
use yutu_core::{HomeChip, HomePage, HomeShelf, LibraryStore, ShelfItem, ShelfItemKind, Track};

fn test_state() -> AppState {
    let path = std::env::temp_dir().join(format!(
        "yutu-home-feed-test-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let (s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
    s
}

fn song(id: &str) -> Track {
    Track {
        id: id.into(),
        title: format!("Song {id}"),
        artist: "Band".into(),
        album: Some("Record".into()),
        album_id: None,
        duration_secs: 0,
        thumbnail_url: Some(format!("https://example.invalid/{id}.jpg")),
        thumbnail_large_url: None,
        plays: Some("1M plays".into()),
        is_video: false,
        explicit: false,
    }
}

fn card(kind: ShelfItemKind, id: &str) -> ShelfItem {
    ShelfItem {
        kind,
        id: id.into(),
        title: format!("Card {id}"),
        subtitle: "Album · Band".into(),
        year: None,
        thumbnail_url: Some(format!("https://example.invalid/{id}.jpg")),
        artist: Some("Band".into()),
    }
}

fn song_shelf(title: &str, ids: &[&str]) -> HomeShelf {
    HomeShelf {
        title: title.into(),
        strapline: None,
        thumbnail_url: None,
        cards: Vec::new(),
        songs: ids.iter().map(|id| song(id)).collect(),
        rows: 4,
        more: None,
    }
}

fn card_shelf(title: &str, cards: Vec<ShelfItem>) -> HomeShelf {
    HomeShelf {
        title: title.into(),
        strapline: Some("FOR YOU".into()),
        thumbnail_url: Some("https://example.invalid/head.jpg".into()),
        cards,
        songs: Vec::new(),
        rows: 4,
        more: None,
    }
}

fn first_page(continuation: Option<&str>) -> HomePage {
    HomePage {
        chips: vec![
            HomeChip {
                title: "Relax".into(),
                params: "pRelax".into(),
            },
            HomeChip {
                title: "Energize".into(),
                params: "pEnergize".into(),
            },
        ],
        shelves: vec![
            song_shelf("Quick picks", &["s1", "s2", "s3", "s4", "s5"]),
            card_shelf(
                "Albums for you",
                vec![
                    card(ShelfItemKind::Album, "MPREa"),
                    card(ShelfItemKind::Video, "vid1"),
                ],
            ),
        ],
        continuation: continuation.map(str::to_string),
        visitor: Some("visitor".into()),
    }
}

/// Start a fetch the way Tick does and return its generation.
fn start_fetch(s: &mut AppState) -> u64 {
    let _ = s.home_feed_reload();
    s.home_feed.gen
}

#[test]
fn first_page_shows_the_feed_and_fills_the_catalog() {
    let mut s = test_state();
    assert!(!s.home_feed_showing(), "nothing until a feed lands");
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(first_page(None)),
    });
    assert!(s.home_feed_showing());
    assert!(!s.home_feed.loading);
    assert!(s.home_feed.fetched_at.is_some());
    assert_eq!(s.home_feed.session, s.session_gen);
    // A failed refetch after a sign in stays due (the feed on screen
    // still belongs to the old session).
    s.session_gen += 1;
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Err("offline".into()),
    });
    assert_ne!(s.home_feed.session, s.session_gen);
    // Songs play from the catalog, album cards resolve their artist.
    assert!(s.catalog.contains_key("s1"));
    assert_eq!(
        s.album_meta.get("MPREa").map(|a| a.artist.as_str()),
        Some("Band")
    );
    assert_eq!(s.home_feed_tracks().len(), 5);
}

#[test]
fn continuations_append_until_the_chain_ends() {
    let mut s = test_state();
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(first_page(Some("tok1"))),
    });
    // The next page is on its way by itself.
    assert!(s.home_feed.loading);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: true,
        result: Ok(HomePage {
            shelves: vec![song_shelf("Trending", &["t1"])],
            ..Default::default()
        }),
    });
    assert!(!s.home_feed.loading, "no continuation left: done");
    let titles: Vec<&str> = s
        .home_feed
        .page
        .shelves
        .iter()
        .map(|x| x.title.as_str())
        .collect();
    assert_eq!(titles, ["Quick picks", "Albums for you", "Trending"]);
    // Chips of the first page survive the continuation.
    assert_eq!(s.home_feed.page.chips.len(), 2);
}

#[test]
fn page_cap_stops_the_continuation_chain() {
    let mut feed = crate::home_feed::HomeFeed::default();
    feed.absorb(first_page(Some("tok")), false);
    assert!(feed.next_token().is_some());
    for _ in 0..crate::home_feed::HOME_FEED_MAX_PAGES {
        feed.absorb(
            HomePage {
                continuation: Some("tok".into()),
                ..Default::default()
            },
            true,
        );
    }
    assert!(feed.next_token().is_none());
}

#[test]
fn answers_of_older_requests_are_dropped() {
    let mut s = test_state();
    let old = start_fetch(&mut s);
    let _ = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen: old,
        more: false,
        result: Ok(first_page(None)),
    });
    assert!(!s.home_feed_showing());
    assert!(s.home_feed.loading, "the newer request still counts");
}

#[test]
fn failures_and_empty_pages_keep_what_shows_and_cool_down() {
    let mut s = test_state();
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(first_page(None)),
    });
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(HomePage::default()),
    });
    assert!(s.home_feed_showing(), "an empty answer never blanks Home");
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Err("offline".into()),
    });
    assert!(s.home_feed_showing());
    let failed = s.home_feed.failed_at.expect("failure noted");
    // A stale feed (here: fetched for another session) retries only
    // once the cool-down is over.
    let other = s.session_gen + 1;
    assert!(!s.home_feed.due(failed + Duration::from_secs(5), other));
    assert!(s
        .home_feed
        .due(failed + crate::home_feed::HOME_FEED_RETRY, other));
    // A fresh feed stays as is.
    assert!(!s
        .home_feed
        .due(failed + crate::home_feed::HOME_FEED_RETRY, s.session_gen));
}

#[test]
fn refresh_is_due_on_first_sight_age_and_session_change() {
    let now = Instant::now();
    let mut feed = crate::home_feed::HomeFeed::default();
    assert!(feed.due(now, 0), "never fetched this run");
    feed.fetched_at = Some(now);
    feed.session = 0;
    assert!(!feed.due(now + Duration::from_secs(60), 0));
    assert!(feed.due(now + crate::home_feed::HOME_FEED_TTL, 0));
    assert!(
        feed.due(now + Duration::from_secs(60), 1),
        "signed in or out"
    );
    feed.loading = true;
    assert!(!feed.due(now + crate::home_feed::HOME_FEED_TTL, 1));
}

#[test]
fn chips_toggle_and_reload() {
    let mut s = test_state();
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(first_page(None)),
    });
    let _ = s.update(Message::HomeChip(Some("pRelax".into())));
    assert_eq!(s.home_feed.chip.as_deref(), Some("pRelax"));
    assert!(s.home_feed.loading);
    // A filtered answer without chips keeps the chip row.
    let gen = s.home_feed.gen;
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(HomePage {
            shelves: vec![song_shelf("Calm", &["c1"])],
            ..Default::default()
        }),
    });
    assert_eq!(s.home_feed.page.chips.len(), 2);
    assert_eq!(s.home_feed.page.shelves[0].title, "Calm");
    // The selected chip again goes back to the plain feed.
    let _ = s.update(Message::HomeChip(Some("pRelax".into())));
    assert_eq!(s.home_feed.chip, None);
}

#[test]
fn plain_feed_is_saved_and_paints_at_boot() {
    let mut s = test_state();
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(first_page(None)),
    });
    let store = LibraryStore::open(&s.library_path).expect("store");
    let mut fresh = test_state();
    fresh.load_cached_home_feed(&store);
    assert!(fresh.home_feed_showing());
    assert!(fresh.catalog.contains_key("s1"), "saved songs play at once");
    assert!(
        fresh.home_feed.due(Instant::now(), fresh.session_gen),
        "a boot cache refreshes on the first Tick"
    );
    // Chip-filtered feeds never overwrite the saved plain one.
    s.home_feed.chip = Some("pRelax".into());
    s.home_feed.page.shelves.truncate(1);
    s.persist_home_feed();
    let mut again = test_state();
    again.load_cached_home_feed(&store);
    assert_eq!(again.home_feed.page.shelves.len(), 2);
}

#[test]
fn play_home_shelf_queues_its_songs() {
    let mut s = test_state();
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(first_page(None)),
    });
    let _ = s.update(Message::PlayHomeShelf(0));
    let ids: Vec<String> = s.queue.items().iter().map(|t| t.id.clone()).collect();
    assert_eq!(ids, ["s1", "s2", "s3", "s4", "s5"]);
    // Card shelves and missing indexes do nothing.
    let _ = s.update(Message::PlayHomeShelf(1));
    let _ = s.update(Message::PlayHomeShelf(9));
    assert_eq!(s.queue.items().len(), 5);
}

#[test]
fn hidden_explicit_songs_stay_out_of_home_shelf_play() {
    let mut s = test_state();
    let gen = start_fetch(&mut s);
    let mut page = first_page(None);
    page.shelves[0].songs[1].explicit = true;
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(page),
    });
    s.hide_explicit = true;
    let _ = s.update(Message::PlayHomeShelf(0));
    let ids: Vec<String> = s.queue.items().iter().map(|t| t.id.clone()).collect();
    assert_eq!(ids, ["s1", "s3", "s4", "s5"]);
}

#[test]
fn home_video_cards_play_under_the_subtitle_artist() {
    let item = card(ShelfItemKind::Video, "vid1");
    assert_eq!(AppState::shelf_video_track(&item, "").artist, "Band");
    assert_eq!(AppState::shelf_video_track(&item, "Queen").artist, "Queen");
}

#[test]
fn feed_renders_at_every_width_with_art_slots() {
    let mut s = test_state();
    let gen = start_fetch(&mut s);
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(first_page(None)),
    });
    s.route = Route::Home;
    for w in [360.0, 900.0, 1300.0, 1800.0] {
        s.window = Some(iced::Size::new(w, 800.0));
        let _ = s.view();
    }
    let slots = s.body_art_slots();
    // Header art, 5 song rows, 2 cards.
    assert_eq!(slots.len(), 8);
    // Song rows wrap into columns of 4: the fifth sits on the first row.
    let row_y = |id: &str| {
        slots
            .iter()
            .find(|(u, _)| u.contains(id))
            .map(|(_, y)| *y)
            .expect("slot")
    };
    assert_eq!(row_y("s1"), row_y("s5"));
    assert!(row_y("s2") > row_y("s1"));
    assert!(row_y("MPREa") > row_y("s4"));
}

/// Home is only the feed: placeholders while the first one loads, a
/// short message when it cannot (failed fetch, no connection).
#[cfg(feature = "innertube")]
#[test]
fn home_without_a_feed_loads_or_says_it_could_not() {
    let failed = |s: &AppState| {
        iced_test::simulator(s.home_feed_view())
            .find(s.language.explore_failed())
            .is_ok()
    };
    let mut s = test_state();
    assert!(!failed(&s), "nothing tried yet: placeholders");
    let gen = start_fetch(&mut s);
    assert!(s.skeleton_showing() && !failed(&s));
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Err("boom".into()),
    });
    assert!(!s.skeleton_showing() && failed(&s));
    // A retry goes back to the placeholders, offline to the message.
    let _ = start_fetch(&mut s);
    assert!(s.skeleton_showing() && !failed(&s));
    let mut s = test_state();
    s.connection.offline = true;
    assert!(failed(&s));
}
