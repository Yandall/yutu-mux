//! Header reload and the home feed reload after a fresh sign-in.

use super::*;
use yutu_core::{Artist, HomePage};

fn test_state() -> AppState {
    let path = std::env::temp_dir().join(format!(
        "yutu-reload-test-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let (s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
    s
}

#[test]
fn sign_in_on_home_refetches_and_drops_the_signed_out_answer() {
    let mut s = test_state();
    assert_eq!(s.route, Route::Home);
    // The Tick fetch that raced the saved session.
    let _ = s.home_feed_reload();
    let stale = s.home_feed.gen;
    let _ = s.home_feed_after_sign_in();
    assert!(s.home_feed.gen > stale);
    assert!(s.home_feed.loading, "a signed-in fetch is in flight");
    let _ = s.update(Message::HomeFeedLoaded {
        gen: stale,
        more: false,
        result: Ok(HomePage::default()),
    });
    assert!(s.home_feed.loading, "the signed-out answer is dropped");
}

#[test]
fn sign_in_elsewhere_marks_the_feed_due_for_the_next_visit() {
    let mut s = test_state();
    s.navigate(Route::History);
    s.home_feed.fetched_at = Some(std::time::Instant::now());
    s.home_feed.session = s.session_gen;
    let _ = s.home_feed_after_sign_in();
    assert!(!s.home_feed.loading);
    assert!(s.home_feed.due(std::time::Instant::now(), s.session_gen));
}

#[test]
fn reload_home_refetches_the_feed_in_place() {
    let mut s = test_state();
    s.navigate(Route::History);
    s.navigate(Route::Home);
    let back = s.nav_back.len();
    let gen = s.home_feed.gen;
    let _ = s.update(Message::ReloadPage);
    assert_eq!(s.route, Route::Home);
    assert_eq!(s.nav_back.len(), back, "reload adds no history");
    assert!(s.home_feed.gen > gen);
    assert!(s.home_feed.loading);
}

#[test]
fn reload_artist_drops_its_cached_answers_and_stays() {
    let mut s = test_state();
    let channel = "UCreload".to_string();
    s.page_artists.push(Artist {
        id: channel.clone(),
        name: "Band".into(),
        thumbnail_url: None,
    });
    let _ = s.open_artist(channel.clone());
    // Pretend every fetch landed.
    s.artist_loading = None;
    s.artist_page_loading = None;
    s.artist_full_loading = None;
    s.artist_top.insert(channel.clone(), vec!["a".into()]);
    s.artist_top_order.push(channel.clone());
    s.artist_pages
        .insert(channel.clone(), yutu_core::ArtistPage::default());
    s.artist_pages_order.push(channel.clone());
    s.artist_full.insert(channel.clone());
    let back = s.nav_back.len();
    let _ = s.update(Message::ReloadPage);
    assert_eq!(s.route, Route::Artist(channel.clone()));
    assert_eq!(s.nav_back.len(), back);
    assert!(!s.artist_top.contains_key(&channel));
    assert!(!s.artist_top_order.contains(&channel));
    assert!(!s.artist_pages.contains_key(&channel));
    assert!(!s.artist_full.contains(&channel));
    // The open path fetches all three again.
    assert_eq!(s.artist_loading.as_deref(), Some(channel.as_str()));
    assert_eq!(s.artist_page_loading.as_deref(), Some(channel.as_str()));
    assert_eq!(s.artist_full_loading.as_deref(), Some(channel.as_str()));
}

#[test]
fn reload_button_takes_a_slot_beside_the_arrows() {
    let mut s = test_state();
    s.window = Some(iced::Size::new(1400.0, 900.0));
    assert!(s.header_nav_arrows());
    let lead = s.header_lead_w();
    assert_eq!(lead, 3.0 * (AppState::NAV_BTN_W + 4.0));
}

#[test]
fn reload_shows_the_skeleton_until_the_fetch_settles() {
    let mut s = test_state();
    let _ = s.update(Message::ReloadPage);
    assert!(s.page_reloading(), "Home feed fetch in flight");
    assert!(s.skeleton_showing(), "the skeleton pulses (frames turn)");
    let gen = s.home_feed.gen;
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Err("offline".into()),
    });
    assert!(!s.page_reloading(), "a failed reload shows the old page");
    s.settle_reload();
    assert!(s.reloading.is_none());
    // A later background fetch on the same page is no reload.
    let _ = s.home_feed_reload();
    assert!(!s.page_reloading());
}

#[test]
fn leaving_the_page_drops_the_reload_mark() {
    let mut s = test_state();
    let _ = s.update(Message::ReloadPage);
    s.navigate(Route::History);
    assert!(!s.page_reloading());
    s.settle_reload();
    assert!(s.reloading.is_none());
    // Back on Home with the same fetch still running: no skeleton.
    let _ = s.update(Message::NavBack);
    assert!(s.home_feed.loading);
    assert!(!s.page_reloading());
}

#[test]
fn search_reload_swaps_kept_results_for_the_skeleton() {
    let mut s = test_state();
    s.navigate(Route::Search);
    s.search_query = "daft punk".into();
    s.results.artists.push(Artist {
        id: "UCdp".into(),
        name: "Daft Punk".into(),
        thumbnail_url: None,
    });
    assert!(!s.search_skeleton_showing());
    let _ = s.update(Message::ReloadPage);
    assert!(s.searching);
    assert!(s.search_skeleton_showing());
}

#[test]
fn reload_button_spins_while_the_page_loads() {
    let mut s = test_state();
    s.window = Some(iced::Size::new(1400.0, 900.0));
    assert!(!s.page_fetching());
    let _ = s.update(Message::ReloadPage);
    assert!(s.page_fetching(), "Home feed in flight");
    assert!(s.spinner_running(), "frames turn for the spinner");
    let gen = s.home_feed.gen;
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Err("offline".into()),
    });
    assert!(!s.page_fetching());
    // An artist page spins while any of its fetches is out.
    let channel = "UCspin".to_string();
    s.page_artists.push(Artist {
        id: channel.clone(),
        name: "Band".into(),
        thumbnail_url: None,
    });
    let _ = s.open_artist(channel.clone());
    assert!(s.page_fetching());
    s.artist_loading = None;
    s.artist_page_loading = None;
    assert!(s.page_fetching(), "full list still loading");
    s.artist_full_loading = None;
    assert!(!s.page_fetching());
}
