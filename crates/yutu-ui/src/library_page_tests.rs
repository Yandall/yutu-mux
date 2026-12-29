use super::*;
use crate::app_tests::{click_view, control_call, mk_track, test_state};

fn titles(s: &AppState) -> Vec<String> {
    s.library_cards()
        .iter()
        .map(|c| c.title().to_string())
        .collect()
}

fn liked(s: &mut AppState, id: &str, title: &str, artist: &str, album: &str) {
    let mut t = mk_track(id, title, artist);
    t.album = Some(album.into());
    s.catalog.insert(id.into(), t);
    s.like_id(id);
}

fn library(s: &mut AppState) {
    let _ = s.update(Message::CreatePlaylist("Zebra".into()));
    let _ = s.update(Message::CreatePlaylist("Apple".into()));
    liked(s, "k1", "Bicycle", "Queen", "Jazz");
    liked(s, "k2", "Atlas", "Coldplay", "Moon");
    control_call(s, "nav library").unwrap();
    assert_eq!(s.route, Route::Library);
}

fn press(s: &mut AppState, msg: LibraryMsg) {
    let _ = s.update(Message::Library(msg));
}

#[test]
fn signed_out_the_library_comes_from_this_device() {
    let mut s = test_state();
    library(&mut s);
    assert_eq!(
        titles(&s),
        [
            "Favorites",
            "Apple",
            "Zebra",
            "Moon",
            "Jazz",
            "Coldplay",
            "Queen"
        ]
    );
    press(&mut s, LibraryMsg::Filter(LibraryFilter::Albums));
    assert_eq!(titles(&s), ["Moon", "Jazz"]);
    press(&mut s, LibraryMsg::Filter(LibraryFilter::Artists));
    assert_eq!(titles(&s), ["Coldplay", "Queen"]);
    // The active chip again: everything.
    press(&mut s, LibraryMsg::Filter(LibraryFilter::Artists));
    assert_eq!(titles(&s).len(), 7);
    press(&mut s, LibraryMsg::Filter(LibraryFilter::Songs));
    assert!(titles(&s).is_empty());
    let songs: Vec<String> = s
        .library_page_tracks()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(songs, ["Atlas", "Bicycle"], "latest like first");
}

#[test]
fn sorting_keeps_the_built_in_lists_first() {
    let mut s = test_state();
    library(&mut s);
    press(&mut s, LibraryMsg::Filter(LibraryFilter::Playlists));
    press(&mut s, LibraryMsg::Sort(LibrarySort::Za));
    assert_eq!(titles(&s), ["Favorites", "Zebra", "Apple"]);
    press(&mut s, LibraryMsg::Sort(LibrarySort::Az));
    assert_eq!(titles(&s), ["Favorites", "Apple", "Zebra"]);
}

#[test]
fn the_downloads_tab_shows_saved_things_only() {
    let mut s = test_state();
    library(&mut s);
    press(&mut s, LibraryMsg::Filter(LibraryFilter::Artists));
    press(&mut s, LibraryMsg::Tab(LibraryTab::Downloads));
    assert_eq!(s.library_page.filter, None, "artists are never saved");
    assert!(titles(&s).is_empty());
    let id = s.user_playlists[0].id.clone();
    s.user_playlists[0].tracks = vec![mk_track("k1", "Bicycle", "Queen")];
    let _ = s.update(Message::PlaylistMenu {
        id,
        action: PlaylistMenuAction::Download,
    });
    assert_eq!(titles(&s), [s.user_playlists[0].title.clone()]);
}

#[test]
#[cfg(feature = "innertube")]
fn the_accounts_order_and_extra_cards_lead_when_signed_in() {
    let mut s = test_state();
    library(&mut s);
    s.cookie_logged_in = true;
    s.user_playlists.push(yutu_core::Playlist {
        id: "PLowned1234".into(),
        title: "Synced".into(),
        tracks: vec![],
    });
    let card = |kind, id: &str, title: &str| ShelfItem {
        kind,
        id: id.into(),
        title: title.into(),
        subtitle: String::new(),
        year: None,
        thumbnail_url: None,
        artist: None,
    };
    let read = yutu_core::ServerLibrary {
        recent: Some(vec![
            card(ShelfItemKind::Album, "MPREb_1", "An album"),
            card(ShelfItemKind::Playlist, "VLLM", "Liked Music"),
            card(ShelfItemKind::Playlist, "VLPLowned1234", "Synced"),
            card(ShelfItemKind::Playlist, "VLPLpublic99", "Someone's"),
        ]),
        ..Default::default()
    };
    s.library_page.loading = true;
    let gen = s.session_gen;
    press(
        &mut s,
        LibraryMsg::Loaded {
            gen,
            result: Ok(Box::new(read)),
        },
    );
    assert_eq!(
        titles(&s),
        [
            "Favorites",
            "Apple",
            "Zebra",
            "An album",
            "Synced",
            "Someone's"
        ]
    );
    // A failed read keeps what is on screen.
    press(
        &mut s,
        LibraryMsg::Loaded {
            gen,
            result: Err("offline".into()),
        },
    );
    assert_eq!(titles(&s).len(), 6);
    // Signing out drops the account's cards.
    s.cookie_logged_in = false;
    let _ = s.library_tick(Instant::now());
    assert!(!titles(&s).contains(&"An album".to_string()));
}

#[test]
fn long_lists_page_in() {
    let mut s = test_state();
    for i in 0..PAGE + 5 {
        let id = format!("s{i}");
        s.catalog.insert(id.clone(), mk_track(&id, &id, "A"));
        s.like_id(&id);
    }
    let _ = s.update(Message::Navigate(Route::Library));
    press(&mut s, LibraryMsg::Filter(LibraryFilter::Songs));
    let find = |s: &AppState, label: &str| {
        let size = iced::Size::new(1280.0, 20_000.0);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        sim.find(label).is_ok()
    };
    assert!(find(&s, "Show more (5)"));
    press(&mut s, LibraryMsg::More);
    assert!(!find(&s, "Show more (5)"));
}

#[test]
fn the_history_button_opens_history() {
    let mut s = test_state();
    let size = iced::Size::new(360.0, 720.0);
    let _ = s.update(Message::WindowResized(size));
    let _ = s.update(Message::Navigate(Route::Library));
    // Under the chips, at the left edge, on a narrow window (how many
    // lines the chips take depends on the font).
    let opens = (150..300).step_by(20).any(|y| {
        click_view(&s, size, iced::Point::new(48.0, y as f32))
            .iter()
            .any(|m| matches!(m, Message::Navigate(Route::History)))
    });
    assert!(opens);
}
