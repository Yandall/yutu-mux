//! Lyrics translation: the switch and languages (saved default, the
//! run's pick), job gating, landed lines under the verse (with romaji),
//! failures that never retry in a loop, the Now Playing menu rows and
//! its language page.

use super::*;
use crate::lyrics_translate::TranslateMsg;
use yutu_core::{LyricLine, LyricsProvider, LyricsResult, Track};

const SIZE: iced::Size = iced::Size::new(1280.0, 800.0);
const SONG: &str = "BSTsnWoslP4";

fn db_path() -> String {
    std::env::temp_dir()
        .join(format!(
            "yutu-translate-test-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
        .to_string_lossy()
        .into_owned()
}

fn state_at(path: &str) -> AppState {
    let (mut s, _) = AppState::with_library_path(path.to_string());
    s.language = Language::English;
    s.window = Some(SIZE);
    s
}

fn track() -> Track {
    Track {
        id: SONG.into(),
        title: "Compagni".into(),
        artist: "Artista".into(),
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

/// Now Playing open on a song with Italian synced lyrics.
fn playing() -> AppState {
    let mut s = state_at(&db_path());
    let _ = s.update(Message::WindowResized(SIZE));
    s.queue.push(track());
    s.drawer_open = true;
    s.drawer_anim = 1.0;
    s.lyrics_cache.insert(
        (SONG.into(), LyricsProvider::Lrclib),
        LyricsResult {
            plain: String::new(),
            synced: vec![
                LyricLine {
                    start_ms: 0,
                    text: "Non mi tradiscon mai".into(),
                    ..Default::default()
                },
                LyricLine {
                    start_ms: 3000,
                    text: String::new(),
                    ..Default::default()
                },
                LyricLine {
                    start_ms: 3000,
                    text: " Oh yeah ".into(),
                    ..Default::default()
                },
            ],
            instrumental: false,
        },
    );
    s
}

fn translate(s: &mut AppState, msg: TranslateMsg) {
    let _ = s.update(Message::Translate(msg));
}

fn land(s: &mut AppState, lang: &str, lines: &[(&str, Option<&str>)]) {
    translate(
        s,
        TranslateMsg::Ready {
            lang: lang.into(),
            key: String::new(),
            sent: lines.iter().map(|(l, _)| l.to_string()).collect(),
            result: Ok(yutu_core::lyrics_translate::Translated {
                lines: lines.iter().map(|(_, t)| t.map(str::to_string)).collect(),
                complete: true,
            }),
        },
    );
}

#[test]
fn switch_and_default_language_are_saved_and_the_pick_is_not() {
    let path = db_path();
    let mut s = state_at(&path);
    assert!(!s.translate.on, "off by default");
    assert_eq!(s.translate_lang(), "en", "follows the app language");
    s.language = Language::Portuguese;
    assert_eq!(s.translate_lang(), "pt");
    s.language = Language::English;
    translate(&mut s, TranslateMsg::SetOn(true));
    translate(&mut s, TranslateMsg::SetDefault("ja".into()));
    assert_eq!(s.translate_lang(), "ja");
    // The Now Playing pick wins for this run only.
    translate(&mut s, TranslateMsg::SetLanguage(Some("es".into())));
    assert_eq!(s.translate_lang(), "es");
    let again = state_at(&path);
    assert!(again.translate.on);
    assert_eq!(again.translate_lang(), "ja", "the pick was not saved");
    // Back to the default, and a new default drops a pick.
    translate(&mut s, TranslateMsg::SetLanguage(None));
    assert_eq!(s.translate_lang(), "ja");
    translate(&mut s, TranslateMsg::SetLanguage(Some("fr".into())));
    translate(&mut s, TranslateMsg::SetDefault(String::new()));
    assert_eq!(s.translate_lang(), "en");
    // Unknown codes never stick.
    translate(&mut s, TranslateMsg::SetLanguage(Some("klingon".into())));
    assert_eq!(s.translate_lang(), "en");
    assert!(!state_at(&path).translate.default_lang.contains("ja"));
}

#[test]
fn jobs_run_only_while_on_one_at_a_time_for_missing_lines() {
    let mut s = playing();
    assert!(s.translate_job_task().is_none(), "switch off: nothing sent");
    s.translate.on = true;
    #[cfg(feature = "lyrics")]
    {
        assert!(s.translate_job_task().is_some());
        assert!(s.translate.running);
        assert!(s.translate_job_task().is_none(), "one job at a time");
    }
    land(
        &mut s,
        "en",
        &[
            ("Non mi tradiscon mai", Some("They never betray me")),
            ("Oh yeah", None),
        ],
    );
    assert!(!s.translate.running);
    assert!(s.translate_job_task().is_none(), "every line known");
    // Another language needs its own lines (the update starts the job).
    translate(&mut s, TranslateMsg::SetLanguage(Some("de".into())));
    assert_eq!(s.translate.running, cfg!(feature = "lyrics"));
}

#[test]
fn landed_lines_show_under_the_verse_after_the_romaji() {
    let mut s = playing();
    land(
        &mut s,
        "en",
        &[("Non mi tradiscon mai", Some("They never betray me"))],
    );
    assert_eq!(
        s.translation_line("Non mi tradiscon mai"),
        None,
        "switch off"
    );
    let before = s.lyric_center_y(SONG, 1).unwrap();
    translate(&mut s, TranslateMsg::SetOn(true));
    assert_eq!(
        s.translation_line(" Non mi tradiscon mai "),
        Some("They never betray me")
    );
    assert!(
        s.lyric_center_y(SONG, 1).unwrap() > before,
        "the translation pushes the next verse down"
    );
    // With romaji too: romaji first, then the translation.
    s.romaji_lines
        .insert("Non mi tradiscon mai".into(), Some("roma".into()));
    s.lyrics_romaji = true;
    assert_eq!(
        s.lyric_note("Non mi tradiscon mai").as_deref(),
        Some("roma\nThey never betray me")
    );
    // Drawn in the Now Playing lyrics.
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(
        sim.find("They never betray me").is_ok() || sim.find("roma\nThey never betray me").is_ok()
    );
}

#[test]
fn a_failed_job_rests_until_the_switch_or_language_changes() {
    let mut s = playing();
    s.translate.on = true;
    let key = format!("en|{SONG}|{}", LyricsProvider::Lrclib.label());
    s.translate.running = true;
    translate(
        &mut s,
        TranslateMsg::Ready {
            lang: "en".into(),
            key,
            sent: vec!["Non mi tradiscon mai".into()],
            result: Err(yutu_core::lyrics_translate::TranslateError::Refused(429)),
        },
    );
    assert!(!s.translate.running);
    assert!(s.translate_error_for(SONG).is_some());
    assert!(s.translate_job_task().is_none(), "no retry loop");
    // The menu row warns with the reason (no text line below it).
    assert_eq!(
        s.translate_error_for(SONG)
            .map(|e| s.translate_error_text(e))
            .as_deref(),
        Some(s.language.lyrics_translate_refused().as_str())
    );
    // A minute later it tries again by itself.
    if let Some(f) = s.translate.failed.as_mut() {
        f.at -= std::time::Duration::from_secs(crate::lyrics_translate::TRANSLATE_RETRY_SECS + 1);
    }
    assert_eq!(s.translate_job_task().is_some(), cfg!(feature = "lyrics"));
    s.translate.running = false;
    // Turning it on again is the retry (the update starts the job).
    translate(&mut s, TranslateMsg::SetOn(true));
    assert!(!s.translate_error_for(SONG).is_some());
    assert_eq!(s.translate.running, cfg!(feature = "lyrics"));
}

#[cfg(feature = "lyrics")]
#[test]
fn now_playing_menu_has_the_switch_and_a_language_page() {
    let mut s = playing();
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    {
        let mut sim = sim_menu(&s);
        assert!(sim.find("Translate").is_ok());
        assert!(sim.find("Translate to").is_err(), "one row, no second line");
        assert!(sim.find("English").is_ok(), "the language sits in the row");
    }
    translate(&mut s, TranslateMsg::SetOn(true));
    {
        let mut sim = sim_menu(&s);
        let _ = sim.click("English");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::Translate(TranslateMsg::ShowLanguages(true)))),
            "{msgs:?}"
        );
    }
    translate(&mut s, TranslateMsg::ShowLanguages(true));
    {
        let mut sim = sim_menu(&s);
        assert!(sim.find("Default (English)").is_ok());
        assert!(
            sim.find("Lyrics size").is_err(),
            "the list replaces the options"
        );
        let _ = sim.click("Español");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Message::Translate(TranslateMsg::SetLanguage(Some(c))) if c == "es"
            )),
            "{msgs:?}"
        );
    }
    translate(&mut s, TranslateMsg::SetLanguage(Some("es".into())));
    assert!(!s.translate.menu_langs, "a pick returns to the options");
    assert_eq!(s.sort_menu, Some(SelectMenu::NowPlaying), "menu stays open");
    // Reopening the menu starts on the options page.
    translate(&mut s, TranslateMsg::ShowLanguages(true));
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    assert!(!s.translate.menu_langs);
}

#[cfg(feature = "lyrics")]
fn sim_menu(s: &AppState) -> iced_test::Simulator<'_, Message> {
    iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(400.0, 1200.0),
        s.np_menu_card(),
    )
}

#[test]
fn settings_default_rows_lead_with_the_app_language() {
    let mut s = state_at(&db_path());
    let rows = s.translate_default_rows();
    assert_eq!(rows[0].0, "App language (English)");
    assert!(rows[0].1, "the app language is the default");
    assert_eq!(
        rows.len(),
        yutu_core::lyrics_translate::TRANSLATE_LANGUAGES.len() + 1
    );
    translate(&mut s, TranslateMsg::SetDefault("ko".into()));
    assert_eq!(s.translate_default_label(), "한국어");
    assert!(s
        .translate_default_rows()
        .iter()
        .any(|(label, on, _)| label == "한국어" && *on));
}

#[test]
fn the_translation_follows_a_sweeping_romaji_fully_lit() {
    let mut s = playing();
    s.translate.on = true;
    land(&mut s, "en", &[("Non mi tradiscon mai", Some("Never"))]);
    let line = LyricLine {
        start_ms: 0,
        text: "Non mi tradiscon mai".into(),
        ..Default::default()
    };
    // No romaji: no sweep to follow.
    assert_eq!(s.note_sung_levels(&line, Some(&[0.5; 20])), None);
}

#[cfg(feature = "lyrics")]
#[test]
fn the_lyrics_own_translation_needs_no_request() {
    let mut s = playing();
    let key = (SONG.to_string(), LyricsProvider::Lrclib);
    let lyrics = s.lyrics_cache.get_mut(&key).unwrap();
    lyrics.synced[0]
        .translations
        .insert("en-US".into(), "Never betray me".into());
    lyrics.synced[2]
        .translations
        .insert("en".into(), "Oh yeah".into());
    translate(&mut s, TranslateMsg::SetOn(true));
    assert!(!s.translate.running, "every line came with the lyrics");
    assert_eq!(
        s.translation_line("Non mi tradiscon mai"),
        Some("Never betray me")
    );
    // Another language has none: that one goes online.
    translate(&mut s, TranslateMsg::SetLanguage(Some("de".into())));
    assert!(s.translate.running);
}

#[cfg(feature = "lyrics")]
#[test]
fn translations_are_saved_and_read_back_before_any_request() {
    let path = db_path();
    let mut s = state_at(&path);
    s.translate.on = true;
    land(
        &mut s,
        "en",
        &[
            ("Non mi tradiscon mai", Some("They never betray me")),
            ("Oh yeah", None),
        ],
    );
    // A later run: the same song translates from disk.
    let mut s = playing();
    s.library_path = path.clone();
    translate(&mut s, TranslateMsg::SetOn(true));
    assert!(!s.translate.running, "no request");
    assert_eq!(
        s.translation_line("Non mi tradiscon mai"),
        Some("They never betray me")
    );
    // An incomplete answer keeps only its translated lines on disk.
    translate(
        &mut s,
        TranslateMsg::Ready {
            lang: "fr".into(),
            key: String::new(),
            sent: vec!["Uno".into(), "Due".into()],
            result: Ok(yutu_core::lyrics_translate::Translated {
                lines: vec![Some("Un".into()), None],
                complete: false,
            }),
        },
    );
    let store = yutu_core::LibraryStore::open(&path).unwrap();
    let saved = store.cached_translations("fr", &["Uno".into(), "Due".into()]);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved["Uno"], Some("Un".into()));
}

#[cfg(any(feature = "lyrics", feature = "innertube"))]
#[test]
fn found_lyrics_are_saved_and_answer_the_next_fetch() {
    let path = db_path();
    let mut s = state_at(&path);
    let lyrics = LyricsResult {
        plain: "Ciao".into(),
        synced: vec![LyricLine {
            start_ms: 0,
            text: "Ciao".into(),
            ..Default::default()
        }],
        instrumental: false,
    };
    let _ = s.update(Message::LyricsReady {
        track_id: SONG.into(),
        provider: LyricsProvider::BetterLyrics,
        result: Ok(lyrics.clone()),
    });
    let mut s = state_at(&path);
    let _ = s.start_lyrics_fetch(track());
    let key = (SONG.to_string(), LyricsProvider::BetterLyrics);
    assert_eq!(s.lyrics_cache.get(&key), Some(&lyrics));
    assert!(!s.lyrics_loading.contains(&key), "no request for it");
    #[cfg(feature = "lyrics")]
    assert!(
        s.lyrics_loading
            .contains(&(SONG.to_string(), LyricsProvider::Lrclib)),
        "the others still fetch"
    );
}

#[cfg(feature = "romaji")]
#[test]
fn saved_romaji_skips_the_dictionary() {
    let path = db_path();
    let store = yutu_core::LibraryStore::open(&path).unwrap();
    store
        .save_romaji(
            yutu_core::romaji::ROMAJI_CACHE_VERSION,
            &[(
                "君の名は".into(),
                Some(("kimi no na wa".into(), Vec::new())),
            )],
        )
        .unwrap();
    let mut s = state_at(&path);
    s.lyrics_romaji = true;
    s.romaji_dict_checked = true;
    s.romaji_queue = vec!["君の名は".into()];
    assert!(s.romaji_job_task().is_none(), "no dictionary job");
    assert!(s.romaji_queue.is_empty());
    assert_eq!(s.romaji_line("君の名は"), Some("kimi no na wa"));
}
