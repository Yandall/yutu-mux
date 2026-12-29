//! Explore: caching, stale answers, navigation and the drawn page.

use super::*;
use crate::app_tests::{mk_track, test_state};
use crate::home_feed::{HOME_FEED_RETRY, HOME_FEED_TTL};
use std::time::Instant;
use yutu_core::{
    ChartTrend, ExploreItems, ExploreLink, ExploreMore, ExplorePage, ExploreSection, ExploreTarget,
    Ranked, ShelfItem, ShelfItemKind,
};

fn target(id: &str) -> ExploreTarget {
    ExploreTarget::new(id, None).unwrap()
}

fn section(title: &str, items: ExploreItems, grid: bool) -> ExploreSection {
    ExploreSection {
        title: title.into(),
        more: None,
        items,
        grid,
        rows: 4,
    }
}

fn link(title: &str, id: &str, icon: Option<&str>) -> ExploreLink {
    ExploreLink {
        title: title.into(),
        target: target(id),
        color: icon.is_none().then_some(0xffff_9800),
        icon: icon.map(str::to_string),
    }
}

/// Every kind of section Explore shows (snapshots use it too).
pub(crate) fn sample_page() -> ExplorePage {
    let item = |kind, id: String, title: String, sub: &str| ShelfItem {
        kind,
        thumbnail_url: Some(format!("https://example.invalid/{id}.jpg")),
        id,
        title,
        subtitle: sub.into(),
        year: None,
        artist: None,
    };
    let trend = |i: u32| {
        Some(match i % 3 {
            0 => ChartTrend::Same,
            1 => ChartTrend::Up,
            _ => ChartTrend::Down,
        })
    };
    let moods = || {
        [
            "Cumbia",
            "Argentinian rock",
            "Mandopop & cantopop",
            "Soundtracks & musicals",
            "Jazz",
            "Dance & electronic",
            "1950s",
            "Sad",
            "Metal",
            "Christmas",
        ]
        .map(|m| link(m, "FEmusic_moods_and_genres_category", None))
        .to_vec()
    };
    let mut albums = section(
        "New albums & singles",
        ExploreItems::Cards(
            (0..8)
                .map(|i| {
                    item(
                        ShelfItemKind::Album,
                        format!("MPREx{i}"),
                        format!("New album {i}"),
                        "Album · Somebody",
                    )
                })
                .collect(),
        ),
        false,
    );
    albums.more = Some(ExploreMore::Page(target("FEmusic_new_releases_albums")));
    let mut songs = section(
        "Top songs",
        ExploreItems::Songs(
            (1..=12)
                .map(|i| Ranked {
                    rank: Some(i),
                    trend: trend(i),
                    item: mk_track(&format!("top{i}"), &format!("Top song {i}"), "Somebody"),
                })
                .collect(),
        ),
        false,
    );
    songs.more = Some(ExploreMore::Playlist("PLtop".into()));
    ExplorePage {
        title: String::new(),
        sections: vec![
            section(
                "",
                ExploreItems::Links(vec![
                    link(
                        "New releases",
                        "FEmusic_new_releases",
                        Some("MUSIC_NEW_RELEASE"),
                    ),
                    link("Charts", "FEmusic_charts", Some("TRENDING_UP")),
                    link(
                        "Moods & genres",
                        "FEmusic_moods_and_genres",
                        Some("STICKER_EMOTICON"),
                    ),
                ]),
                true,
            ),
            albums,
            songs,
            section("Moods & genres", ExploreItems::Links(moods()), false),
            section(
                "Top artists",
                ExploreItems::Artists(
                    (1..=6)
                        .map(|i| Ranked {
                            rank: Some(i),
                            trend: trend(i),
                            item: item(
                                ShelfItemKind::Artist,
                                format!("UCx{i}"),
                                format!("Artist {i}"),
                                "4.4M subscribers",
                            ),
                        })
                        .collect(),
                ),
                false,
            ),
            section("Genres", ExploreItems::Links(moods()), true),
        ],
    }
}

/// Open Explore and land `sample_page` on it.
pub(crate) fn open_sample(s: &mut AppState) {
    let _ = s.update(Message::Navigate(Route::Explore(Default::default())));
    let gen = s.explore.gen;
    let _ = s.update(Message::ExploreLoaded {
        gen,
        target: Default::default(),
        result: Ok(sample_page()),
    });
}

#[test]
fn opening_explore_fetches_once_and_shows_the_skeleton_until_it_lands() {
    let mut s = test_state();
    let root = ExploreTarget::default();
    let _ = s.update(Message::Navigate(Route::Explore(root.clone())));
    assert!(s.explore.is_loading(&root));
    assert!(s.skeleton_showing() && s.page_fetching());
    let gen = s.explore.gen;
    let _ = s.explore_tick(Instant::now());
    assert_eq!(s.explore.gen, gen, "one request in flight");
    open_sample(&mut s);
    assert!(!s.skeleton_showing() && !s.page_fetching());
    // Songs and cards resolve for play, pages and menus; the chart's
    // full list keeps the section title.
    assert!(s.find_track("top1").is_some());
    assert!(s.album_meta.contains_key("MPREx0"));
    assert!(s.artist_meta.contains_key("UCx1"));
    assert_eq!(s.remote_playlist_meta["PLtop"].title, "Top songs");
}

#[test]
fn pages_refetch_when_old_or_for_another_session_or_language() {
    let mut s = test_state();
    open_sample(&mut s);
    let (root, now, session, lang) = (
        ExploreTarget::default(),
        Instant::now(),
        s.session_gen,
        s.language,
    );
    assert!(!s.explore.due(&root, now, session, lang));
    assert!(s.explore.due(&root, now + HOME_FEED_TTL, session, lang));
    assert!(s.explore.due(&root, now, session + 1, lang));
    assert!(s.explore.due(&root, now, session, Language::German));
    assert!(s.explore.due(&target("FEmusic_charts"), now, session, lang));
}

#[test]
fn failures_cool_down_and_stale_answers_are_dropped() {
    let mut s = test_state();
    let charts = target("FEmusic_charts");
    let _ = s.update(Message::Navigate(Route::Explore(charts.clone())));
    let gen = s.explore.gen;
    // An empty page counts as a failure, never as content.
    let _ = s.update(Message::ExploreLoaded {
        gen,
        target: charts.clone(),
        result: Ok(ExplorePage::default()),
    });
    assert!(!s.explore_pending(&charts) && s.explore.page(&charts).is_none());
    let now = Instant::now();
    assert!(!s.explore.due(&charts, now, s.session_gen, s.language));
    assert!(s
        .explore
        .due(&charts, now + HOME_FEED_RETRY, s.session_gen, s.language));
    // Reload asks again; the older request's answer no longer counts.
    let _ = s.update(Message::ReloadPage);
    assert!(s.explore.is_loading(&charts));
    let _ = s.update(Message::ExploreLoaded {
        gen,
        target: charts.clone(),
        result: Ok(sample_page()),
    });
    assert!(s.explore.page(&charts).is_none());
}

#[test]
fn buttons_open_pages_and_back_returns_to_the_cached_one() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 1000.0)));
    open_sample(&mut s);
    let messages: Vec<Message> = {
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(1600.0, 1000.0),
            s.view(),
        );
        sim.click("Charts").expect("the Charts button");
        sim.into_messages().collect()
    };
    for m in messages {
        let _ = s.update(m);
    }
    assert_eq!(s.route, Route::Explore(target("FEmusic_charts")));
    assert!(s.is_nav(&Route::Explore(Default::default())));
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Explore(Default::default()));
    assert!(!s.explore_pending(&Default::default()));
}

#[test]
fn ctl_route_words_round_trip() {
    for t in [
        ExploreTarget::default(),
        target("FEmusic_charts"),
        ExploreTarget::new("FEmusic_moods_and_genres_category", Some("ggMP=".into())).unwrap(),
    ] {
        let mut s = test_state();
        let route = Route::Explore(t);
        let word = control::route_word(&route);
        for m in s.control_nav(&word).expect("known page") {
            let _ = s.update(m);
        }
        assert_eq!(s.route, route, "{word}");
    }
    assert!(test_state().control_nav("explore:FEmusic_library").is_err());
}
