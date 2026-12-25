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

fn sim(s: &AppState) -> iced_test::Simulator<'_, Message> {
    iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view())
}

#[test]
fn lyrics_is_the_first_tab_and_the_bar_shows_all_four() {
    let s = playing();
    assert_eq!(s.np_tabs.tab, NpTab::Lyrics);
    let mut sim = sim(&s);
    for label in ["Up next", "Lyrics", "Comments", "Related"] {
        assert!(sim.find(label).is_ok(), "{label} tab");
    }
    let _ = sim.click("Related");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::NpTabs(NpTabsMsg::Select(NpTab::Related)))),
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

#[test]
fn up_next_lists_the_rest_of_the_queue_then_autoplay() {
    let mut s = test_state();
    for (id, title) in [
        ("aaaaaaaaaa1", "Played"),
        (SONG, "Now"),
        ("ccccccccc03", "Later"),
    ] {
        s.queue.push(track(id, title));
    }
    s.queue.jump_to(1);
    s.autoplay = vec![track("ddddddddd04", "Radio pick")];
    s.drawer_open = true;
    s.drawer_anim = 1.0;
    select(&mut s, NpTab::UpNext);
    // The tab body alone (the queue panel beside it lists every song).
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(560.0, 800.0),
        s.np_up_next(),
    );
    assert!(sim.find("Now").is_ok());
    assert!(sim.find("Played").is_err(), "songs already played stay out");
    assert!(sim.find("Later").is_ok());
    assert!(sim.find("Autoplay").is_ok());
    assert!(sim.find("Radio pick").is_ok());
    let _ = sim.click("Later");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter().any(|m| matches!(m, Message::QueueJump(2))),
        "{msgs:?}"
    );
}

#[test]
fn lyrics_follow_runs_only_on_the_lyrics_tab() {
    let mut s = playing();
    s.lyrics_cache.insert(
        (SONG.into(), s.lyrics_provider),
        yutu_core::LyricsResult {
            plain: String::new(),
            synced: (0..12)
                .map(|i| yutu_core::LyricLine {
                    start_ms: i * 5_000,
                    text: format!("verse {i}"),
                })
                .collect(),
            instrumental: false,
        },
    );
    s.position_secs = 31.0;
    select(&mut s, NpTab::UpNext);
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
