//! Sideways strips: paging math, arrow states, the slide, and what the
//! rendered arrows send.

use super::*;
use crate::strips::StripPos;
use std::time::{Duration, Instant};
use yutu_core::{
    ExploreMore, ExplorePage, ExploreTarget, HomePage, HomeShelf, ShelfItem, ShelfItemKind,
};

const SIZE: iced::Size = iced::Size::new(1280.0, 900.0);

fn test_state() -> AppState {
    let path = std::env::temp_dir().join(format!(
        "yutu-strips-test-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
    let _ = s.update(Message::WindowResized(SIZE));
    s
}

fn shelf(title: &str, cards: usize, more: Option<ExploreMore>) -> HomeShelf {
    HomeShelf {
        title: title.into(),
        strapline: None,
        thumbnail_url: None,
        cards: (0..cards)
            .map(|i| ShelfItem {
                kind: ShelfItemKind::Album,
                id: format!("MPRE{title}{i}"),
                title: format!("{title} {i}"),
                subtitle: "Album".into(),
                year: None,
                thumbnail_url: None,
                artist: None,
            })
            .collect(),
        songs: Vec::new(),
        rows: 4,
        more,
    }
}

fn home(shelves: Vec<HomeShelf>) -> AppState {
    let mut s = test_state();
    let _ = s.home_feed_reload();
    let gen = s.home_feed.gen;
    let _ = s.update(Message::HomeFeedLoaded {
        gen,
        more: false,
        result: Ok(HomePage {
            shelves,
            ..Default::default()
        }),
    });
    s
}

/// Run `act` on the rendered window, then handle what it sent.
fn drive(s: &mut AppState, act: impl FnOnce(&mut iced_test::Simulator<'_, Message>)) {
    let messages: Vec<Message> = {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        act(&mut sim);
        sim.into_messages().collect()
    };
    for m in messages {
        let _ = s.update(m);
    }
}

/// A frame, so strips report where they are.
fn frame(s: &mut AppState) {
    drive(s, |sim| {
        let _ = sim.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
            Instant::now(),
        ))]);
    });
}

fn pos(x: f32, max: f32, view_w: f32) -> StripPos {
    StripPos {
        x,
        max,
        view_w,
        item_w: 196.0,
        gap: 10.0,
    }
}

#[test]
fn a_page_lands_on_whole_items_and_stops_at_the_ends() {
    // 1000px show four whole cards (206 apart) and part of the fifth.
    let p = pos(0.0, 2000.0, 1000.0);
    assert_eq!(p.page(0.0, true), 824.0);
    assert_eq!(p.page(824.0, false), 0.0);
    assert_eq!(p.page(1648.0, true), 2000.0);
    assert_eq!(p.page(2000.0, true), 2000.0);
    assert_eq!(p.page(0.0, false), 0.0);
    // Exactly four cards: the fifth leads the next page.
    assert_eq!(pos(0.0, 2000.0, 814.0).page(0.0, true), 824.0);
    // Narrower than one card: still moves.
    let thin = pos(0.0, 2000.0, 150.0);
    assert_eq!(thin.page(0.0, true), 206.0);
    assert_eq!(thin.page(206.0, false), 0.0);
}

#[test]
fn arrows_go_inert_at_the_ends() {
    let mut s = test_state();
    assert_eq!(s.strip_ends("x"), (false, true), "not reported yet");
    for (x, ends) in [
        (0.0, (false, true)),
        (400.0, (true, true)),
        (1000.0, (true, false)),
    ] {
        s.strips.insert("x".into(), pos(x, 1000.0, 1000.0));
        assert_eq!(s.strip_ends("x"), ends, "at {x}");
    }
}

#[test]
fn presses_slide_add_up_and_settle() {
    let mut s = test_state();
    s.animations_enabled = true;
    s.strips.insert("x".into(), pos(0.0, 3000.0, 1000.0));
    let press = || Message::StripPage {
        id: "x".into(),
        next: true,
    };
    let _ = s.update(press());
    let _ = s.update(press());
    assert!(s.animating());
    let _ = s.step_strips(Instant::now() + Duration::from_secs(5));
    assert_eq!(s.strips["x"].x, 1648.0, "two pages");
    assert!(s.strip_glides.is_empty());
    // Animations off: no slide.
    s.animations_enabled = false;
    let _ = s.update(press());
    assert!(s.strip_glides.is_empty());
    assert_eq!(s.strips["x"].x, 2472.0);
}

#[test]
fn only_strips_that_overflow_get_arrows() {
    let mut s = home(vec![shelf("Short", 2, None), shelf("Long", 20, None)]);
    frame(&mut s);
    assert!(!s.strips.contains_key("home-feed-0"));
    let long = s.strips["home-feed-1"];
    assert_eq!(long.x, 0.0);
    assert!(long.max > 0.0);
    assert!(
        (long.view_w - s.content_width()).abs() <= 1.0,
        "the arrows' width guess: {} vs {}",
        long.view_w,
        s.content_width()
    );
    let strip = |n| s.card_strip_of("home-feed-1".into(), "home-strip", n);
    assert!(s.strip_controls(Some(&strip(2)), None).is_none());
    assert!(s.strip_controls(Some(&strip(20)), None).is_some());
}

#[test]
fn clicking_the_forward_arrow_pages_the_strip() {
    let mut s = home(vec![shelf("Long", 20, None)]);
    s.animations_enabled = false;
    frame(&mut s);
    let title = {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        sim.find("Long").expect("title").bounds()
    };
    // The forward arrow ends the title row, over the strip's right end.
    let at = iced::Point::new(
        title.x + s.strips["home-feed-0"].view_w - 16.0,
        title.center_y(),
    );
    drive(&mut s, |sim| {
        sim.point_at(at);
        let _ = sim.simulate(iced_test::simulator::click());
    });
    assert!(s.strips["home-feed-0"].x > 0.0);
}

#[test]
fn home_more_opens_its_page_under_home() {
    let target = ExploreTarget::new("FEmusic_listen_again", None).unwrap();
    let more = Some(ExploreMore::Page(target.clone()));
    let mut s = home(vec![shelf("Listen again", 3, more)]);
    let label = s.language.shelf_more();
    drive(&mut s, |sim| {
        let _ = sim.click(label.as_str()).expect("More");
    });
    assert_eq!(s.route, Route::Explore(target.clone()));
    assert!(s.is_nav(&Route::Home));
    assert!(!s.is_nav(&Route::Explore(Default::default())));
    // The page has no title of its own: it keeps the shelf's.
    let gen = s.explore.gen;
    let _ = s.update(Message::ExploreLoaded {
        gen,
        target,
        result: Ok(ExplorePage {
            title: String::new(),
            sections: vec![yutu_core::ExploreSection {
                title: String::new(),
                more: None,
                items: yutu_core::ExploreItems::Cards(shelf("Card", 3, None).cards),
                grid: true,
                rows: 1,
            }],
        }),
    });
    #[cfg(feature = "innertube")]
    drive(&mut s, |sim| {
        assert!(sim.find("Listen again").is_ok());
        assert!(sim.find("Card 1").is_ok());
    });
}

#[test]
fn wide_pages_fit_seven_whole_cards() {
    let mut s = home(vec![shelf("Long", 20, None)]);
    let _ = s.update(Message::WindowResized(iced::Size::new(2560.0, 1440.0)));
    for _ in 0..200 {
        let _ = s.update(Message::Animate);
    }
    let strip = |n| s.card_strip_of("home-feed-0".into(), "home-strip", n);
    assert!(s.strip_controls(Some(&strip(7)), None).is_none());
    assert!(s.strip_controls(Some(&strip(8)), None).is_some());
    assert_eq!(s.content_width(), 7.0 * 196.0 + 6.0 * 10.0);
}
