//! Now Playing tabs (Up next, Lyrics, Comments, Related) and the
//! options menu: fetch gating per song, the grayed-out Comments tab,
//! the rendered tab bodies, lyrics follow staying on the Lyrics tab,
//! and the lyrics size steps.

use super::*;
use crate::info::Fetch;
use crate::np_tabs::{NpTab, NpTabsMsg, LYRICS_SIZE_MAX};
use yutu_core::{Comment, CommentsPage, HomeShelf, Track, WatchTabs};

const SIZE: iced::Size = iced::Size::new(1280.0, 800.0);
const SONG: &str = "BSTsnWoslP4";

fn test_state() -> AppState {
    let path = std::env::temp_dir().join(format!(
        "yutu-np-tabs-test-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
    s.language = Language::English;
    s.window = Some(SIZE);
    s
}

fn track(id: &str, title: &str) -> Track {
    Track {
        id: id.into(),
        title: title.into(),
        artist: "Queen".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    }
}

/// Now Playing open on a song with a real-looking video id.
fn playing() -> AppState {
    let mut s = test_state();
    s.queue.push(track(SONG, "Bohemian Rhapsody"));
    s.drawer_open = true;
    s.drawer_anim = 1.0;
    s
}

fn select(s: &mut AppState, tab: NpTab) {
    let _ = s.update(Message::NpTabs(NpTabsMsg::Select(tab)));
}

fn land_tabs(s: &mut AppState, comments: Option<&str>) {
    // The first update binds the tabs to the song (and asks for them).
    select(s, s.np_tabs.tab);
    let _ = s.update(Message::NpTabs(NpTabsMsg::TabsLoaded {
        id: SONG.into(),
        result: Ok(WatchTabs {
            comments: comments.map(str::to_string),
            related: Some("MPTRt_x".into()),
        }),
    }));
}

fn settle(s: &mut AppState) {
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
}

fn sim(s: &AppState) -> iced_test::Simulator<'_, Message> {
    iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view())
}

#[test]
fn lyrics_is_the_first_tab_and_the_bar_shows_all_four() {
    let mut s = playing();
    s.np_fullscreen = true;
    assert_eq!(s.np_tabs.tab, NpTab::Lyrics);
    let mut sim = sim(&s);
    for label in ["Up next", "Lyrics", "Comments", "Related"] {
        assert!(sim.find(label).is_ok(), "{label} tab");
    }
    let _ = sim.click("Related");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::NpTabs(NpTabsMsg::Click(NpTab::Related)))),
        "{msgs:?}"
    );
}

#[test]
fn comments_stay_grayed_out_until_the_song_has_some() {
    let mut s = playing();
    // Any update while Now Playing shows asks for the player tabs.
    select(&mut s, NpTab::Lyrics);
    #[cfg(feature = "innertube")]
    assert_eq!(s.np_tabs.tabs, Some(Fetch::Loading));
    select(&mut s, NpTab::Comments);
    assert_eq!(s.np_tabs.tab, NpTab::Lyrics, "no comments known yet");
    // Comments turned off (the server's unselectable tab): still gray,
    // and the button sends nothing.
    land_tabs(&mut s, None);
    select(&mut s, NpTab::Comments);
    assert_eq!(s.np_tabs.tab, NpTab::Lyrics);
    {
        let mut sim = sim(&s);
        let _ = sim.click("Comments");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m, Message::NpTabs(NpTabsMsg::Select(_)))),
            "{msgs:?}"
        );
    }
    // A song with comments: the tab opens and asks for them.
    land_tabs(&mut s, Some("TOKEN"));
    select(&mut s, NpTab::Comments);
    assert_eq!(s.np_tabs.tab, NpTab::Comments);
    #[cfg(feature = "innertube")]
    assert_eq!(s.np_tabs.comments, Some(Fetch::Loading));
    assert!(sim(&s).find("Loading comments…").is_ok());
}

#[test]
fn answers_for_another_song_are_dropped_and_a_new_song_resets() {
    let mut s = playing();
    land_tabs(&mut s, Some("TOKEN"));
    let _ = s.update(Message::NpTabs(NpTabsMsg::TabsLoaded {
        id: "otherSong01".into(),
        result: Ok(WatchTabs::default()),
    }));
    assert!(s.np_tabs.comments_available(), "stale answer ignored");
    // The next song drops the last one's tabs (the tab itself stays).
    select(&mut s, NpTab::Related);
    s.queue.push(track("dQw4w9WgXcQ", "Next"));
    s.queue.jump_to(1);
    select(&mut s, NpTab::Related);
    assert_eq!(s.np_tabs.song.as_deref(), Some("dQw4w9WgXcQ"));
    assert_eq!(s.np_tabs.tab, NpTab::Related);
    assert!(!s.np_tabs.comments_available());
    // Offline builds know at once there is nothing related.
    #[cfg(feature = "innertube")]
    assert_eq!(s.np_tabs.related, None);
}

#[test]
fn nothing_is_fetched_while_now_playing_is_closed() {
    let mut s = playing();
    s.drawer_open = false;
    select(&mut s, NpTab::Related);
    assert_eq!(s.np_tabs.tabs, None);
    assert_eq!(s.np_tabs.related, None);
}

#[test]
fn comments_render_with_counts_and_a_show_more_button() {
    let mut s = playing();
    land_tabs(&mut s, Some("TOKEN"));
    select(&mut s, NpTab::Comments);
    let comment = Comment {
        id: "c1".into(),
        author: "@fan".into(),
        avatar_url: None,
        text: "Timeless song".into(),
        published: "2 years ago".into(),
        likes: Some("1.2K".into()),
        replies: Some("10".into()),
        pinned: Some("Pinned by @queen".into()),
        by_creator: false,
    };
    let _ = s.update(Message::NpTabs(NpTabsMsg::CommentsLoaded {
        id: SONG.into(),
        more: false,
        result: Ok(CommentsPage {
            count: Some("810 Comments".into()),
            comments: vec![comment.clone()],
            more: Some("MORE".into()),
        }),
    }));
    {
        let mut sim = sim(&s);
        for text in [
            "810 Comments",
            "@fan",
            "Timeless song",
            "1.2K",
            "10 replies",
            "Pinned by @queen",
        ] {
            assert!(sim.find(text).is_ok(), "{text}");
        }
        let _ = sim.click("Show more comments");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::NpTabs(NpTabsMsg::MoreComments))),
            "{msgs:?}"
        );
    }
    // A next page appends.
    let _ = s.update(Message::NpTabs(NpTabsMsg::CommentsLoaded {
        id: SONG.into(),
        more: true,
        result: Ok(CommentsPage {
            count: None,
            comments: vec![Comment {
                id: "c2".into(),
                text: "Second".into(),
                ..comment
            }],
            more: None,
        }),
    }));
    let Some(Fetch::Ready(page)) = &s.np_tabs.comments else {
        panic!("comments landed");
    };
    assert_eq!(page.comments.len(), 2);
    assert_eq!(page.count.as_deref(), Some("810 Comments"));
    assert!(sim(&s).find("Show more comments").is_err());
}

#[test]
fn related_songs_land_in_the_catalog_and_play() {
    let mut s = playing();
    land_tabs(&mut s, None);
    select(&mut s, NpTab::Related);
    #[cfg(feature = "innertube")]
    assert_eq!(s.np_tabs.related, Some(Fetch::Loading));
    let _ = s.update(Message::NpTabs(NpTabsMsg::RelatedLoaded {
        id: SONG.into(),
        result: Ok(vec![HomeShelf {
            title: "You might also like".into(),
            strapline: None,
            thumbnail_url: None,
            cards: Vec::new(),
            songs: vec![track("kickBack001", "KICK BACK")],
            rows: 4,
            more: None,
        }]),
    }));
    assert!(s.catalog.contains_key("kickBack001"));
    let mut sim = sim(&s);
    assert!(sim.find("You might also like").is_ok());
    let _ = sim.click("KICK BACK");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::PlayNow(id) if id == "kickBack001")),
        "{msgs:?}"
    );
}

fn queue_of_three() -> AppState {
    let mut s = test_state();
    for (id, title) in [
        ("aaaaaaaaaa1", "Played"),
        (SONG, "Now"),
        ("ccccccccc03", "Later"),
        ("eeeeeeeee05", "Last"),
    ] {
        s.queue.push(track(id, title));
    }
    s.queue.jump_to(1);
    s.autoplay = vec![track("ddddddddd04", "Radio pick")];
    s.drawer_open = true;
    s.drawer_anim = 1.0;
    s.np_fullscreen = true;
    select(&mut s, NpTab::UpNext);
    s
}

#[test]
fn up_next_lists_the_whole_queue_then_autoplay() {
    let s = queue_of_three();
    assert_eq!(s.np_tabs.tab, NpTab::UpNext);
    // The tab body alone (the queue panel beside it lists every song).
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(560.0, 800.0),
        s.np_up_next(),
    );
    assert!(sim.find("Now").is_ok());
    assert!(
        sim.find("Played").is_ok(),
        "played songs sit above to scroll back to"
    );
    assert!(sim.find("Later").is_ok());
    assert!(sim.find("Radio pick").is_ok());
}

#[test]
fn up_next_rows_click_to_play_and_drag_to_reorder() {
    let mut s = queue_of_three();
    // A clean press and release on a row plays it (the queue drag).
    let _ = s.update(Message::PanelHover(2));
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_some(), "the row arms a drag");
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.queue.position(), Some(2));
    // A drag moves the row: "Last" before "Later".
    let _ = s.update(Message::PanelHover(3));
    let _ = s.update(Message::GlobalPress);
    let _ = s.update(Message::DragSlot(2));
    assert!(s.dragging());
    // The live list (gap + lanes) renders.
    let _ = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(560.0, 800.0),
        s.np_up_next(),
    );
    let _ = s.update(Message::DragEnd);
    let titles: Vec<&str> = s.queue.items().iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Played", "Now", "Last", "Later"]);
    // Heart and menu buttons never arm a drag.
    let _ = s.update(Message::PanelHover(2));
    let _ = s.update(Message::RemoveHover(Some(2)));
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_none());
}

#[test]
fn up_next_only_shows_in_fullscreen() {
    let mut s = playing();
    assert!(sim(&s).find("Up next").is_err() || s.queue_list_visible());
    assert!(!s.np_tabs_shown().contains(&NpTab::UpNext));
    select(&mut s, NpTab::UpNext);
    assert_eq!(s.np_tabs.tab, NpTab::Lyrics, "not outside fullscreen");
    s.np_fullscreen = true;
    select(&mut s, NpTab::UpNext);
    assert_eq!(s.np_tabs.tab, NpTab::UpNext);
    // Leaving fullscreen falls back to the lyrics.
    s.np_fullscreen = false;
    select(&mut s, NpTab::Lyrics);
    assert_eq!(s.np_tabs.tab, NpTab::Lyrics);
    s.np_fullscreen = true;
    select(&mut s, NpTab::UpNext);
    s.np_fullscreen = false;
    let _ = s.update(Message::NoOp);
    assert_eq!(s.np_tabs.tab, NpTab::Lyrics);
}

#[test]
fn clicks_on_blank_menu_areas_keep_menus_open() {
    let mut s = playing();
    s.catalog
        .insert(SONG.into(), track(SONG, "Bohemian Rhapsody"));
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    let mut sim = sim(&s);
    let _ = sim.click("Lyrics size");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        !msgs.iter().any(|m| matches!(m, Message::CloseContext)),
        "{msgs:?}"
    );
    // The song menu's header (title text, no button) too.
    let _ = s.update(Message::CloseContext);
    // The menu opens at the cursor: its card's top-left corner (padding
    // above the header) is blank.
    s.cursor = Some(iced::Point::new(300.0, 200.0));
    let _ = s.update(Message::OpenContext(SONG.into()));
    assert!(s.context_menu.is_some());
    s.menu_anim = 1.0;
    let click_at = |at: iced::Point| -> Vec<Message> {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        sim.point_at(at);
        let _ = sim.simulate(iced_test::simulator::click());
        sim.into_messages().collect()
    };
    let closes = |m: &[Message]| m.iter().any(|m| matches!(m, Message::CloseContext));
    let msgs = click_at(iced::Point::new(310.0, 206.0));
    assert!(!closes(&msgs), "{msgs:?}");
    // Outside the card the scrim still dismisses.
    assert!(closes(&click_at(iced::Point::new(150.0, 120.0))));
}

#[test]
fn lyrics_follow_runs_only_on_the_lyrics_tab() {
    let mut s = playing();
    s.lyrics_cache.insert(
        (SONG.into(), yutu_core::LyricsProvider::Lrclib),
        yutu_core::LyricsResult {
            plain: String::new(),
            synced: (0..12)
                .map(|i| yutu_core::LyricLine {
                    start_ms: i * 5_000,
                    text: format!("verse {i}"),
                    ..Default::default()
                })
                .collect(),
            instrumental: false,
        },
    );
    s.position_secs = 31.0;
    select(&mut s, NpTab::Related);
    s.lyrics_follow_at = None;
    let _ = s.lyric_follow_task();
    assert!(s.lyrics_follow_at.is_none(), "no follow under another tab");
    assert!(!s.lyrics_gliding());
    // Back on Lyrics: follow picks the live verse up again.
    s.lyrics_follow = false;
    s.drawer_scroll = 300.0;
    select(&mut s, NpTab::Lyrics);
    assert!(s.lyrics_follow);
    assert_eq!(s.drawer_scroll, 0.0);
    assert!(s.lyrics_follow_at.is_some());
}

#[test]
fn lyrics_size_steps_clamp_persist_and_reset() {
    let mut s = playing();
    let base = s.lyric_text_scale();
    let _ = s.update(Message::NpTabs(NpTabsMsg::LyricsSize(1)));
    let _ = s.update(Message::NpTabs(NpTabsMsg::LyricsSize(1)));
    assert_eq!(s.np_tabs.lyrics_size, 2);
    assert!((s.lyric_text_scale() - base * 1.2).abs() < 1e-4);
    for _ in 0..20 {
        let _ = s.update(Message::NpTabs(NpTabsMsg::LyricsSize(1)));
    }
    assert_eq!(s.np_tabs.lyrics_size, LYRICS_SIZE_MAX);
    // Saved for the next launch.
    let store = yutu_core::LibraryStore::open(&s.library_path).unwrap();
    let mut fresh = crate::np_tabs::NpTabsUi::default();
    fresh.load_lyrics_size(&store);
    assert_eq!(fresh.lyrics_size, LYRICS_SIZE_MAX);
    let _ = s.update(Message::NpTabs(NpTabsMsg::LyricsSize(0)));
    assert_eq!(s.np_tabs.lyrics_size, 0);
    assert!((s.lyric_text_scale() - base).abs() < 1e-4);
}

#[test]
fn options_menu_holds_provider_romaji_and_size() {
    let mut s = playing();
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    let mut sim = sim(&s);
    assert!(sim.find("Lyrics provider").is_ok());
    #[cfg(feature = "romaji")]
    assert!(sim.find("Romaji").is_ok());
    assert!(sim.find("Lyrics size").is_ok());
    let _ = sim.click("100%");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::NpTabs(NpTabsMsg::LyricsSize(0)))),
        "{msgs:?}"
    );
    // Its controls leave it open for more changes.
    let _ = s.update(Message::CycleLyricsProvider(1));
    let _ = s.update(Message::NpTabs(NpTabsMsg::LyricsSize(1)));
    assert_eq!(s.sort_menu, Some(SelectMenu::NowPlaying));
}

#[test]
fn control_switches_tabs_and_reports_them() {
    let mut s = playing();
    land_tabs(&mut s, None);
    s.np_fullscreen = true;
    let _ = s.update(Message::NpTabs(NpTabsMsg::Select(
        NpTab::from_name("up-next").unwrap(),
    )));
    assert_eq!(s.np_tabs.tab, NpTab::UpNext);
    assert_eq!(NpTab::from_name("Related"), Some(NpTab::Related));
    assert_eq!(NpTab::from_name("video"), None);
    for tab in NpTab::ALL {
        assert_eq!(NpTab::from_name(tab.name()), Some(tab));
    }
}

#[test]
fn options_menu_ends_with_the_songs_actions() {
    let mut s = playing();
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(400.0, 900.0),
        s.np_menu_card(),
    );
    assert!(sim.find("Lyrics size").is_ok());
    assert!(sim.find("Play next").is_ok());
    assert!(sim.find("Add to queue").is_ok());
    assert!(sim.find("Go to album").is_ok());
    assert!(sim.find("Song info").is_ok());
    assert!(sim.find("Play now").is_err(), "the song already plays");
    assert!(sim.find("Lyrics").is_err(), "the page shows the lyrics");
    let _ = sim.click("Play next");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::PlayNext(id) if id == SONG)),
        "{msgs:?}"
    );
}

#[test]
fn play_now_hides_in_the_menu_of_the_playing_song() {
    let mut s = queue_of_three();
    s.drawer_open = false;
    s.drawer_anim = 0.0;
    let _ = s.update(Message::OpenContext(SONG.into()));
    let groups = s.song_menu_groups(&track(SONG, "Now"), true);
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(400.0, 900.0),
        crate::widgets::menu_groups(groups),
    );
    assert!(sim.find("Play now").is_err());
    assert!(sim.find("Lyrics").is_ok());
    drop(sim);
    let groups = s.song_menu_groups(&track("ccccccccc03", "Later"), true);
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(400.0, 900.0),
        crate::widgets::menu_groups(groups),
    );
    assert!(sim.find("Play now").is_ok());
}

#[test]
fn fullscreen_player_bar_hides_while_a_song_is_dragged() {
    let mut s = queue_of_three();
    s.np_fs_anim = 1.0;
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 790.0)));
    assert_eq!(s.np_fs_bar_target(), 1.0);
    let _ = s.update(Message::PanelHover(2));
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_some());
    assert_eq!(s.np_fs_bar_target(), 0.0, "no bar over the drop slots");
    let _ = s.update(Message::DragEnd);
    assert!(s.drag.is_none());
    assert_eq!(s.np_fs_bar_target(), 1.0, "back once the drag ends");
}

#[test]
fn clicking_the_open_tab_hides_the_panel_for_the_cover() {
    let mut s = playing();
    land_tabs(&mut s, None);
    let size = iced::Size::new(1600.0, 1000.0);
    let _ = s.update(Message::WindowResized(size));
    settle(&mut s);
    let normal = s.np_art_size();
    let _ = s.update(Message::NpTabs(NpTabsMsg::Click(NpTab::Lyrics)));
    assert!(s.np_tabs.hidden);
    assert!(!s.np_lyrics_open(), "no lyrics follow behind the cover");
    // The cover glides up to the page size (no snap).
    let _ = s.update(Message::Animate);
    let mid = s.np_art_size();
    assert!(
        mid > normal && mid < s.np_art_cover_size(),
        "{normal} {mid}"
    );
    settle(&mut s);
    assert_eq!(
        s.np_art_size(),
        s.np_art_cover_size(),
        "the cover takes the page"
    );
    assert!(s.np_art_size() > normal);
    // The tab bar stays to bring it back; the page renders.
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    let _ = sim.click("Related");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::NpTabs(NpTabsMsg::Click(NpTab::Related)))),
        "{msgs:?}"
    );
    // Any tab click reopens; the same tab again too.
    let _ = s.update(Message::NpTabs(NpTabsMsg::Click(NpTab::Related)));
    assert!(!s.np_tabs.hidden);
    assert_eq!(s.np_tabs.tab, NpTab::Related);
    let _ = s.update(Message::NpTabs(NpTabsMsg::Click(NpTab::Related)));
    assert!(s.np_tabs.hidden);
    let _ = s.update(Message::NpTabs(NpTabsMsg::Click(NpTab::Related)));
    assert!(!s.np_tabs.hidden);
    // `ctl np-tab` (Select) only ever opens.
    let _ = s.update(Message::NpTabs(NpTabsMsg::Select(NpTab::Related)));
    assert!(!s.np_tabs.hidden);
}

#[test]
fn fullscreen_top_controls_show_only_near_the_top() {
    let mut s = playing();
    let size = iced::Size::new(1600.0, 1000.0);
    let _ = s.update(Message::WindowResized(size));
    let _ = s.update(Message::CursorMoved(iced::Point::new(800.0, 600.0)));
    assert_eq!(s.np_fs_top_target(), 1.0, "windowed: always shown");
    s.np_fullscreen = true;
    s.np_fs_anim = 1.0;
    assert_eq!(s.np_fs_top_target(), 0.0);
    let _ = s.update(Message::CursorMoved(iced::Point::new(1500.0, 40.0)));
    assert_eq!(s.np_fs_top_target(), 1.0);
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    let _ = s.update(Message::CursorMoved(iced::Point::new(800.0, 600.0)));
    assert_eq!(s.np_fs_top_target(), 1.0, "the open menu keeps them up");
    let _ = s.update(Message::CloseContext);
    assert_eq!(s.np_fs_top_target(), 0.0);
    s.np_fs_top = 0.0;
    assert_eq!(s.np_tab_bar_alpha(), 0.0);
    // Collapse and the options menu never hide.
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    assert!(sim.find("Related").is_ok(), "tabs sit in the header");
    drop(sim);
    // Stacked (narrow), the tab bar sits under the cover and stays.
    let _ = s.update(Message::WindowResized(iced::Size::new(480.0, 900.0)));
    assert!(!s.np_two_col());
    s.np_tabs.hidden = true;
    assert_eq!(s.np_tab_bar_alpha(), 1.0);
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
}

#[test]
fn cover_hover_shows_heart_and_glyph_and_a_click_toggles_play() {
    let mut s = playing();
    let size = iced::Size::new(1600.0, 1000.0);
    let _ = s.update(Message::WindowResized(size));
    assert_eq!(s.np_fs_heart_target(), 0.0, "heart waits for a hover");
    assert_eq!(s.np_art_hover_target(), 0.0);
    let _ = s.update(Message::NpTabs(NpTabsMsg::NearFace(true)));
    assert_eq!(s.np_fs_heart_target(), 1.0);
    assert_eq!(s.np_art_hover_target(), 1.0);
    // The glyph fades in (no pop).
    let _ = s.update(Message::Animate);
    assert!(s.np_art_hover > 0.0 && s.np_art_hover < 1.0);
    let _ = s.update(Message::NpTabs(NpTabsMsg::NearFace(false)));
    assert_eq!(s.np_fs_heart_target(), 0.0);
    // A liked heart always shows.
    s.liked.insert(SONG.into());
    assert_eq!(s.np_fs_heart_target(), 1.0);
    // Fullscreen: the Song / Video switch follows the cover hover.
    s.np_fullscreen = true;
    s.np_fs_anim = 1.0;
    assert_eq!(s.np_fs_face_target(), 0.0);
    let _ = s.update(Message::NpTabs(NpTabsMsg::NearFace(true)));
    assert_eq!(s.np_fs_face_target(), 1.0);
    // The cover gives room to the hover player bar in fullscreen.
    assert!(s.np_fs_bar_reserve() > 0.0);
    // The page (cover layers included) renders.
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), size, s.drawer_view());
}

fn with_autoplay() -> AppState {
    let mut s = queue_of_three();
    s.autoplay = vec![
        track("ddddddddd04", "Radio one"),
        track("fffffffff06", "Radio two"),
        track("ggggggggg07", "Radio three"),
    ];
    s
}

fn auto_titles(s: &AppState) -> Vec<String> {
    s.autoplay.iter().map(|t| t.title.clone()).collect()
}

fn queue_titles(s: &AppState) -> Vec<String> {
    s.queue.items().iter().map(|t| t.title.clone()).collect()
}

#[test]
fn autoplay_songs_drag_to_reorder() {
    let mut s = with_autoplay();
    let _ = s.update(Message::AutoHover(Some(0)));
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_some_and(|d| d.auto));
    let _ = s.update(Message::AutoDragSlot(3));
    assert!(s.drag.is_some_and(|d| d.auto && d.live));
    // The live lists render (gap and lanes, in Up next and the panel).
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    let _ = s.update(Message::DragEnd);
    assert_eq!(auto_titles(&s), ["Radio two", "Radio three", "Radio one"]);
    assert_eq!(queue_titles(&s), ["Played", "Now", "Later", "Last"]);
}

#[test]
fn autoplay_song_drops_into_the_queue() {
    let mut s = with_autoplay();
    let _ = s.update(Message::AutoHover(Some(1)));
    let _ = s.update(Message::GlobalPress);
    let _ = s.update(Message::AutoDragSlot(0));
    // Then over the queue: the queue lane wins.
    let _ = s.update(Message::DragSlot(2));
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    let _ = s.update(Message::DragEnd);
    assert_eq!(
        queue_titles(&s),
        ["Played", "Now", "Radio two", "Later", "Last"]
    );
    assert_eq!(auto_titles(&s), ["Radio one", "Radio three"]);
    assert_eq!(s.queue.position(), Some(1), "nothing new plays");
}

#[test]
fn autoplay_row_click_plays_and_its_buttons_never_arm() {
    let mut s = with_autoplay();
    let _ = s.update(Message::AutoActionsHover(Some(2)));
    let _ = s.update(Message::AutoHover(Some(2)));
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_none(), "heart / ⋮ / remove keep their presses");
    let _ = s.update(Message::AutoActionsHover(None));
    let _ = s.update(Message::GlobalPress);
    let _ = s.update(Message::DragEnd);
    assert_eq!(
        s.queue.current().map(|t| t.title.as_str()),
        Some("Radio three")
    );
    assert_eq!(auto_titles(&s), ["Radio one", "Radio two"]);
}

#[test]
fn queue_song_drops_into_autoplay() {
    let mut s = with_autoplay();
    let _ = s.update(Message::PanelHover(2));
    let _ = s.update(Message::GlobalPress);
    let _ = s.update(Message::DragSlot(0));
    // Then over autoplay: the autoplay lane wins.
    let _ = s.update(Message::AutoDragSlot(1));
    assert!(s
        .drag
        .is_some_and(|d| !d.auto && d.live && d.slot.is_none()));
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    let _ = s.update(Message::DragEnd);
    assert_eq!(queue_titles(&s), ["Played", "Now", "Last"]);
    assert_eq!(
        auto_titles(&s),
        ["Radio one", "Later", "Radio two", "Radio three"]
    );
    assert_eq!(s.queue.position(), Some(1), "nothing new plays");
}

#[test]
fn the_playing_song_never_drops_into_autoplay() {
    for (row, autoplay_on) in [(1, true), (2, false)] {
        let mut s = with_autoplay();
        s.autoplay_enabled = autoplay_on;
        let _ = s.update(Message::PanelHover(row));
        let _ = s.update(Message::GlobalPress);
        let _ = s.update(Message::AutoDragSlot(1));
        assert!(!s.dragging(), "row {row}: no autoplay lane latches");
        let _ = s.update(Message::DragEnd);
        assert_eq!(queue_titles(&s), ["Played", "Now", "Later", "Last"]);
        assert_eq!(s.autoplay.len(), 3);
    }
}

#[test]
fn menu_moves_a_queued_song_to_the_top_of_autoplay() {
    let mut s = with_autoplay();
    let _ = s.update(Message::MoveToAutoplay("eeeeeeeee05".into()));
    assert_eq!(queue_titles(&s), ["Played", "Now", "Later"]);
    assert_eq!(
        auto_titles(&s),
        ["Last", "Radio one", "Radio two", "Radio three"]
    );
    // Earlier songs move too and the playing one stays current.
    let _ = s.update(Message::MoveToAutoplay("aaaaaaaaaa1".into()));
    assert_eq!(queue_titles(&s), ["Now", "Later"]);
    assert_eq!(s.queue.current().map(|t| t.title.as_str()), Some("Now"));
    // The playing song never moves.
    let _ = s.update(Message::MoveToAutoplay(SONG.into()));
    assert_eq!(queue_titles(&s), ["Now", "Later"]);
    assert_eq!(s.autoplay.len(), 5);
    // An autoplay copy of the moved song is not duplicated.
    s.autoplay.push(track("ccccccccc03", "Later"));
    let _ = s.update(Message::MoveToAutoplay("ccccccccc03".into()));
    assert_eq!(auto_titles(&s)[0], "Later");
    assert_eq!(s.autoplay.iter().filter(|t| t.title == "Later").count(), 1);
}

/// Offline builds have no autoplay list, so no menu item.
#[cfg(feature = "innertube")]
#[test]
fn move_to_autoplay_shows_only_for_queued_songs_that_can_move() {
    let s = with_autoplay();
    let label = s.language.move_to_autoplay();
    let has = |s: &AppState, id: &str| {
        let groups = s.song_menu_groups(&track(id, "x"), true);
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            SIZE,
            iced::widget::column(groups.into_iter().flatten()),
        );
        sim.find(label.as_str()).is_ok()
    };
    assert!(has(&s, "ccccccccc03"));
    assert!(!has(&s, SONG), "not the song playing");
    assert!(!has(&s, "ddddddddd04"), "not an autoplay song");
    let mut off = with_autoplay();
    off.autoplay_enabled = false;
    assert!(!has(&off, "ccccccccc03"), "not with the switch off");
}

/// Where `label` sits on screen (first match).
fn y_of(s: &AppState, label: &str) -> f32 {
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    sim.find(label).expect(label).bounds().y
}

#[test]
fn holding_an_autoplay_song_never_shifts_the_rows_below() {
    // Up next (fullscreen) and the queue panel (windowed).
    for fullscreen in [true, false] {
        let mut s = with_autoplay();
        s.np_fullscreen = fullscreen;
        if !fullscreen {
            s.drawer_open = false;
            s.drawer_anim = 0.0;
        }
        let rest = y_of(&s, "Radio three");
        let _ = s.update(Message::AutoHover(Some(0)));
        let _ = s.update(Message::GlobalPress);
        // Live over its own spot: the gap holds the row's place.
        let _ = s.update(Message::AutoDragSlot(0));
        assert!(s.drag.is_some_and(|d| d.auto && d.live));
        let y = y_of(&s, "Radio three");
        assert!(
            (y - rest).abs() < 0.5,
            "fullscreen {fullscreen}: {rest} -> {y}"
        );
        // Over the queue: a gap opens there, the old spot closes.
        let _ = s.update(Message::DragSlot(4));
        let y = y_of(&s, "Radio three");
        assert!(
            (y - rest).abs() < 0.5,
            "fullscreen {fullscreen}: {rest} -> {y}"
        );
    }
}

#[test]
fn up_next_opens_scrolled_to_the_current_song() {
    let mut s = queue_of_three();
    s.np_tabs.tab = NpTab::Lyrics;
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 1000.0)));
    // The current song (second) starts one row down the list.
    let first = s.np_up_next_top();
    let _ = s.queue.jump_to(3);
    assert!(s.np_up_next_top() - first > 2.0 * TRACK_ROW_H);
    select(&mut s, NpTab::UpNext);
    assert_eq!(s.np_tabs.tab, NpTab::UpNext);
}

#[test]
fn holding_a_queue_song_never_shifts_the_rows_below() {
    for fullscreen in [true, false] {
        let mut s = with_autoplay();
        s.np_fullscreen = fullscreen;
        if !fullscreen {
            s.drawer_open = false;
            s.drawer_anim = 0.0;
        }
        let rest = y_of(&s, "Radio three");
        let _ = s.update(Message::PanelHover(2));
        let _ = s.update(Message::GlobalPress);
        // Live over its own spot, then a few rows away.
        for slot in [2, 0, 4] {
            let _ = s.update(Message::DragSlot(slot));
            assert!(s.dragging());
            let y = y_of(&s, "Radio three");
            assert!(
                (y - rest).abs() < 0.5,
                "fullscreen {fullscreen} slot {slot}: {rest} -> {y}"
            );
        }
        // Over autoplay: a gap opens there, the old spot closes.
        let _ = s.update(Message::AutoDragSlot(1));
        let y = y_of(&s, "Radio three");
        assert!(
            (y - rest).abs() < 0.5,
            "fullscreen {fullscreen} over autoplay: {rest} -> {y}"
        );
    }
}

#[test]
fn wide_tabs_reach_the_sheet_edge_and_lyrics_keep_their_margin() {
    let mut s = playing();
    land_tabs(&mut s, None);
    assert!(s.np_two_col());
    let sheet = s.center_width();
    let left = NP_SHEET_PAD + s.np_hero_w();
    select(&mut s, NpTab::Lyrics);
    assert!((sheet - left - s.lyrics_col_w() - NP_EDGE_GAP).abs() < 0.01);
    select(&mut s, NpTab::Related);
    assert!((sheet - left - s.np_tab_col_w() - NP_TAB_EDGE).abs() < 0.01);
}

#[test]
fn queue_panel_menu_button_opens_the_song_menu() {
    for auto in [false, true] {
        let mut s = with_autoplay();
        s.right_pinned = true;
        settle(&mut s);
        let (title, id) = if auto {
            let _ = s.update(Message::AutoHover(Some(1)));
            ("Radio two", s.autoplay[1].id.clone())
        } else {
            let _ = s.update(Message::PanelHover(2));
            ("Later", s.queue.items()[2].id.clone())
        };
        let mut sim = sim(&s);
        let row = sim.find(title).expect("row").bounds();
        // The button closes the row, at the panel's right padding.
        let edge = SIZE.width - window_pad_x() / 2.0 - 12.0;
        sim.point_at(iced::Point::new(edge - 20.0, row.y + row.height));
        let _ = sim.simulate(iced_test::simulator::click());
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::OpenContext(i) if *i == id)),
            "{msgs:?}"
        );
    }
}
