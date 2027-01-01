//! Info dialogs and the lyrics credits footnote: menu entries, the
//! rendered dialogs (song, album, artist), Esc, and the footnote.

use super::*;
#[cfg(feature = "innertube")]
use crate::info::Fetch;
use crate::info::{InfoMsg, InfoTarget};
use yutu_core::{AboutText, AlbumAbout, ArtistAbout, ArtistPage, CreditGroup, SongCredits, Track};

const SIZE: iced::Size = iced::Size::new(1280.0, 800.0);

fn test_state() -> AppState {
    let path = std::env::temp_dir().join(format!(
        "yutu-info-test-{}-{}.db",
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

/// A song with a real-looking video id (credits are only asked for
/// those).
fn song() -> Track {
    Track {
        id: "BSTsnWoslP4".into(),
        title: "Bohemian Rhapsody".into(),
        artist: "Queen".into(),
        album: Some("A Night At The Opera".into()),
        album_id: Some("MPREb_eEpQf8QskKl".into()),
        duration_secs: 355,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    }
}

fn credits() -> SongCredits {
    SongCredits {
        groups: vec![
            CreditGroup {
                role: "Written by".into(),
                names: vec!["Freddie Mercury".into()],
            },
            CreditGroup {
                role: "Produced by".into(),
                names: vec!["Queen".into(), "Roy Thomas Baker".into()],
            },
        ],
    }
}

fn with_song() -> AppState {
    let mut s = test_state();
    let t = song();
    s.catalog.insert(t.id.clone(), t);
    s
}

fn land_credits(s: &mut AppState) {
    let _ = s.update(Message::Info(InfoMsg::CreditsLoaded {
        id: "BSTsnWoslP4".into(),
        result: Ok(credits()),
    }));
}

#[test]
fn song_menu_offers_song_info() {
    let mut s = with_song();
    let _ = s.update(Message::OpenContext("BSTsnWoslP4".into()));
    s.menu_anim = 1.0;
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    let _ = sim.click("Song info");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Message::Info(InfoMsg::Open(InfoTarget::Song(id))) if id == "BSTsnWoslP4"
        )),
        "{msgs:?}"
    );
}

#[test]
fn song_info_shows_facts_then_credits() {
    let mut s = with_song();
    let _ = s.update(Message::OpenContext("BSTsnWoslP4".into()));
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Song(
        "BSTsnWoslP4".into(),
    ))));
    // Opening closes the menu and blocks the rows behind.
    assert!(s.context_menu.is_none());
    assert!(s.modal_open());
    #[cfg(feature = "innertube")]
    assert_eq!(
        s.info.credits.get("BSTsnWoslP4"),
        Some(&Fetch::Loading),
        "the dialog asks for the credits"
    );
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        assert!(sim.find("Song info").is_ok());
        assert!(sim.find("A Night At The Opera").is_ok());
        assert!(sim.find("5:55").is_ok());
    }
    land_credits(&mut s);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim.find("Written by").is_ok());
    assert!(sim.find("Freddie Mercury").is_ok());
    assert!(sim.find("Queen\nRoy Thomas Baker").is_ok());
}

#[test]
fn song_info_shows_the_audio_quality_once_played() {
    let mut s = with_song();
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Song(
        "BSTsnWoslP4".into(),
    ))));
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        assert!(sim.find("Audio").is_err(), "never played: no quality row");
    }
    let url = "https://rr1.googlevideo.com/videoplayback?itag=141&mime=audio%2Fmp4";
    s.info.put_stream_format(
        "BSTsnWoslP4",
        yutu_core::AudioFormat::from_stream_url(url).unwrap(),
    );
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim.find("Audio").is_ok());
    assert!(sim.find("AAC · 256 kbps · 44.1 kHz").is_ok());
    assert_eq!(
        s.control_info()["audio"],
        serde_json::json!("AAC · 256 kbps · 44.1 kHz")
    );
}

#[test]
fn song_without_credits_says_so() {
    let mut s = with_song();
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Song(
        "BSTsnWoslP4".into(),
    ))));
    let _ = s.update(Message::Info(InfoMsg::CreditsLoaded {
        id: "BSTsnWoslP4".into(),
        result: Ok(SongCredits::default()),
    }));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim
        .find("YouTube Music lists no credits for this song")
        .is_ok());
}

#[test]
fn escape_and_close_dismiss_the_dialog() {
    let mut s = with_song();
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Song(
        "BSTsnWoslP4".into(),
    ))));
    let _ = s.update(Message::CloseContext);
    assert!(s.info.open.is_none());
    assert!(!s.modal_open());
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Song(
        "BSTsnWoslP4".into(),
    ))));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim.find("Close").is_err());
    let _ = sim.click(iced::widget::Id::new(crate::info::INFO_CLOSE_ID));
    for m in sim.into_messages() {
        let _ = s.update(m);
    }
    assert!(s.info.open.is_none());
}

#[test]
fn album_name_in_song_info_opens_the_album() {
    let mut s = with_song();
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Song(
        "BSTsnWoslP4".into(),
    ))));
    let _ = s.update(Message::Info(InfoMsg::GoAlbum("BSTsnWoslP4".into())));
    assert!(s.info.open.is_none());
    assert!(matches!(s.route, Route::Album(_)), "{:?}", s.route);
}

#[test]
fn lyrics_end_with_the_credits_footnote() {
    let mut s = with_song();
    let _ = s.update(Message::OpenLyrics("BSTsnWoslP4".into()));
    {
        // Nothing known yet: no footnote.
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        assert!(sim.find("Freddie Mercury").is_err());
    }
    land_credits(&mut s);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim.find("Credits").is_ok());
    assert!(sim.find("Written by").is_ok());
    assert!(sim.find("Freddie Mercury").is_ok());
    assert!(sim.find("Queen, Roy Thomas Baker").is_ok());
}

#[cfg(feature = "innertube")]
#[test]
fn lyrics_fetch_asks_for_credits_once() {
    let mut s = with_song();
    let tasks = s.start_lyrics_fetch(song());
    assert!(!tasks.is_empty());
    assert_eq!(s.info.credits.get("BSTsnWoslP4"), Some(&Fetch::Loading));
    // In flight or landed: never asked again.
    assert!(s.credits_fetch("BSTsnWoslP4").is_none());
    land_credits(&mut s);
    assert!(s.credits_fetch("BSTsnWoslP4").is_none());
    // Local ids (uploads, fixtures) are never asked.
    assert!(s.credits_fetch("local-1").is_none());
}

#[test]
fn failed_credits_retry_when_the_dialog_opens() {
    let mut s = with_song();
    let _ = s.update(Message::Info(InfoMsg::CreditsLoaded {
        id: "BSTsnWoslP4".into(),
        result: Err("offline".into()),
    }));
    {
        let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Song(
            "BSTsnWoslP4".into(),
        ))));
        #[cfg(feature = "innertube")]
        assert_eq!(s.info.credits.get("BSTsnWoslP4"), Some(&Fetch::Loading));
        #[cfg(not(feature = "innertube"))]
        assert_eq!(s.info.credits.get("BSTsnWoslP4"), None);
    }
}

fn album_state() -> AppState {
    let mut s = with_song();
    s.page_albums.push(yutu_core::Album {
        id: "MPREb_eEpQf8QskKl".into(),
        title: "A Night At The Opera".into(),
        artist: "Queen".into(),
        year: Some(1975),
        thumbnail_url: None,
    });
    s
}

#[test]
fn album_info_shows_release_and_notes() {
    let mut s = album_state();
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Album(
        "MPREb_eEpQf8QskKl".into(),
    ))));
    #[cfg(feature = "innertube")]
    assert_eq!(
        s.info.albums.get("MPREb_eEpQf8QskKl"),
        Some(&Fetch::Loading),
        "a known browse id is read at once"
    );
    {
        // Local facts first (the year from the search hit).
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        assert!(sim.find("Album info").is_ok());
        assert!(sim.find("1975").is_ok());
    }
    let _ = s.update(Message::Info(InfoMsg::AlbumLoaded {
        browse_id: "MPREb_eEpQf8QskKl".into(),
        result: Ok(AlbumAbout {
            title: "A Night At The Opera".into(),
            artist: "Queen".into(),
            kind: Some("Album · 1975".into()),
            stats: Some("12 songs · 43 minutes".into()),
            description: Some(AboutText {
                body: "The fourth studio album by Queen.".into(),
                attribution: Some("From Wikipedia under CC-BY-SA 3.0".into()),
                source_url: Some("https://en.wikipedia.org/wiki/A_Night_at_the_Opera".into()),
            }),
        }),
    }));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim.find("Album · 1975").is_ok());
    assert!(sim.find("12 songs · 43 minutes").is_ok());
    assert!(sim.find("The fourth studio album by Queen.").is_ok());
    let _ = sim.click("From Wikipedia under CC-BY-SA 3.0");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Message::OpenUrl(u) if u == "https://en.wikipedia.org/wiki/A_Night_at_the_Opera"
        )),
        "{msgs:?}"
    );
}

#[test]
fn album_menu_offers_album_info() {
    let mut s = album_state();
    let _ = s.update(Message::OpenAlbumMenu("MPREb_eEpQf8QskKl".into()));
    s.menu_anim = 1.0;
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    let _ = sim.click("Album info");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Message::Info(InfoMsg::Open(InfoTarget::Album(id))) if id == "MPREb_eEpQf8QskKl"
        )),
        "{msgs:?}"
    );
}

fn artist_state() -> AppState {
    let mut s = test_state();
    s.store_artist_page(
        "UCq".into(),
        ArtistPage {
            name: "Queen".into(),
            about: ArtistAbout {
                description: Some(AboutText {
                    body: "Queen are a British rock band.".into(),
                    attribution: None,
                    source_url: None,
                }),
                views: Some("11,695,203,861 views".into()),
                audience: Some("152M monthly audience".into()),
            },
            ..Default::default()
        },
    );
    s
}

#[test]
fn artist_info_shows_audience_and_biography() {
    let mut s = artist_state();
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Artist(
        "UCq".into(),
    ))));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim.find("Artist info").is_ok());
    assert!(sim.find("152M monthly audience").is_ok());
    assert!(sim.find("11,695,203,861 views").is_ok());
    assert!(sim.find("Queen are a British rock band.").is_ok());
}

#[test]
fn artist_menu_offers_artist_info() {
    let mut s = artist_state();
    let _ = s.update(Message::OpenArtistMenu("UCq".into()));
    s.menu_anim = 1.0;
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    let _ = sim.click("Artist info");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Message::Info(InfoMsg::Open(InfoTarget::Artist(id))) if id == "UCq"
        )),
        "{msgs:?}"
    );
}

#[cfg(feature = "innertube")]
#[test]
fn artist_info_asks_for_the_page_once() {
    let mut s = test_state();
    s.artist_alias.insert("Queen".into(), "UCq".into());
    let _ = s.update(Message::Info(InfoMsg::Open(InfoTarget::Artist(
        "Queen".into(),
    ))));
    assert_eq!(s.artist_page_loading.as_deref(), Some("UCq"));
    assert!(s.info.artist_asked.contains("UCq"));
    // The page never lands: the dialog says so, and never re-asks.
    s.artist_page_loading = None;
    assert!(s.info_sync().is_none());
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim
        .find("Couldn't load the details. Check the connection.")
        .is_ok());
}

#[test]
fn every_info_string_is_translated() {
    let es = Language::Spanish;
    for (en, es) in [
        (Language::English.song_info(), es.song_info()),
        (Language::English.album_info(), es.album_info()),
        (Language::English.artist_info(), es.artist_info()),
        (Language::English.info_credits(), es.info_credits()),
    ] {
        assert_ne!(en, es);
    }
}
