//! yutu-ui app_tests: update/view regression tests (no behavior change).

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use std::sync::atomic::{AtomicU64, Ordering};
#[allow(unused_imports)]
use yutu_core::{
    Album, Artist, HistoryEntry, HistorySection, LibraryStore, LyricsProvider, LyricsResult,
    Playlist, PlaylistHit, QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

static TEST_DB_SEQ: AtomicU64 = AtomicU64::new(0);

/// Isolated state per test: never touches the real library.db.
/// Fabricated track (no fixtures needed for most update-logic tests).
pub(crate) fn mk_track(id: &str, title: &str, artist: &str) -> Track {
    Track {
        id: id.into(),
        title: title.into(),
        artist: artist.into(),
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

/// Search payload with an empty All half (filter-tab tests only
/// need the filtered depth, not server order).
fn bundle_of(filtered: SearchResults) -> SearchBundle {
    SearchBundle {
        all: SearchAll::default(),
        filtered,
    }
}

pub(crate) fn test_state() -> AppState {
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("yutu-test-{}-{}.db", std::process::id(), n));
    let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
    // Unit tests pin English (system-locale default would make
    // string assertions env-dependent); Spanish gets its own tests.
    s.language = Language::English;
    // Settle the silent startup update probe: unit tests drive
    // completions explicitly, and a perpetually-checking flag would
    // pin `animating()` on for every animation test.
    s.update_checking = false;
    // The sign-in helper is whatever this machine has on PATH: tests
    // that need one set it themselves.
    // Same for a saved session: tests start signed out (a developer's
    // own sign-in would flip the History page to its YouTube copy).
    #[cfg(feature = "innertube")]
    {
        s.sign_in_helper = None;
        s.logged_in = false;
        s.cookie_logged_in = false;
    }
    // Unit-test scaffolding: seed the catalog so id-based flows resolve.
    // User-visible views never read fixtures.
    for t in yutu_core::MockBackend::fixture_tracks() {
        s.catalog.insert(t.id.clone(), t);
    }
    s
}

/// Offline backend for staged-import tests: a fabricated OAuth token
/// builds the client with no network (mirrors the core fixture).
#[cfg(feature = "innertube")]
fn test_backend() -> yutu_core::InnertubeBackend {
    let token: yutu_core::OAuthToken = serde_json::from_str(
        r#"{"token_type": "Bearer", "access_token": "ya29.test", "refresh_token": "1//test", "expires_in": 3599, "request_time": {"secs_since_epoch": 1790000000, "nanos_since_epoch": 0}, "client_id": "test-id", "client_secret": "test-secret"}"#,
    )
    .unwrap();
    yutu_core::InnertubeBackend::connect_with_oauth(&yutu_core::OAuthPersist::from_token(token))
        .unwrap()
}

/// Staged base payload for tests (headers as id/title pairs).
#[cfg(feature = "innertube")]
fn staged(tracks: Vec<Track>, liked_ids: Vec<String>, headers: Vec<(&str, &str)>) -> StagedImport {
    StagedImport {
        backend: test_backend(),
        tracks,
        liked_ids,
        disliked_ids: Vec::new(),
        headers: headers
            .into_iter()
            .map(|(id, title)| yutu_core::ServerPlaylist {
                id: id.into(),
                title: title.into(),
            })
            .collect(),
        headers_clean: true,
        library_ok: true,
    }
}

#[test]
fn navigate() {
    let mut s = test_state();
    s.navigate(Route::Search);
    assert_eq!(s.route, Route::Search);
}

#[test]
fn search_updates_results() {
    let mut s = test_state();
    // Real flow: keystrokes set the query before the payload lands.
    let _ = s.update(Message::HomeSearchChanged("beatles".into()));
    // A completed real search lands in results + catalog.
    let _ = s.update(Message::SearchCompleted {
        query: "beatles".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![
                mk_track("v1", "Yesterday", "The Beatles"),
                mk_track("v2", "Yellow Submarine", "The Beatles"),
            ],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    assert_eq!(s.results.tracks.len(), 2);
    assert!(s.find_track("v1").is_some());
    assert!(!s.searching);
    // Keystrokes filter the landed payload locally (no network).
    let _ = s.update(Message::SearchChanged("yesterday".into()));
    assert_eq!(s.results.tracks.len(), 1);
    assert_eq!(s.results.tracks[0].id, "v1");
    // New keystrokes clear the old rows and search once: no
    // premature catalog snapshot flashes before the live payload.
    let _ = s.update(Message::HomeSearchChanged("come".into()));
    assert!(s.results.tracks.is_empty());
    // Failures for the current query report without painting.
    let _ = s.update(Message::SearchCompleted {
        query: "come".into(),
        result: Err("offline".into()),
    });
    assert!(s.status.contains("Search failed"));
    assert!(s.results.tracks.is_empty());
    // Stale-query failures stay silent.
    let _ = s.update(Message::SearchCompleted {
        query: "ancient".into(),
        result: Err("offline".into()),
    });
    assert!(s.status.contains("Search failed"));
}

#[test]
fn search_preserves_play_counts() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("beatles".into()));
    let mut hit = mk_track("v1", "Yesterday", "The Beatles");
    hit.plays = Some("213M plays".into());
    let _ = s.update(Message::SearchCompleted {
        query: "beatles".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![hit],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    // Counts survive staging into results + catalog (popup reads them).
    assert_eq!(s.results.tracks[0].plays.as_deref(), Some("213M plays"));
    assert_eq!(
        s.find_track("v1").and_then(|t| t.plays).as_deref(),
        Some("213M plays")
    );
    // Local keystroke filtering keeps the counts.
    let _ = s.update(Message::SearchChanged("yesterday".into()));
    assert_eq!(s.results.tracks.len(), 1);
    assert_eq!(s.results.tracks[0].plays.as_deref(), Some("213M plays"));
    // Long names build every touched row shape with no panic.
    let long = "y".repeat(120);
    let mut wide = mk_track("v9", &long, &long);
    wide.plays = Some("1B plays".into());
    let _ = s.view();
    let _ = s.suggest_track_row_in("suggest", &wide, false);
    let _ = s.track_row("search", &wide);
    let _ = s.queue_row(0);
    // Queue text boxes hold 2 title lines + 1 artist line always.
    for explicit in [false, true] {
        let _ = AppState::track_text(&long, &long, 12, tk().text, explicit);
        let _ = AppState::track_text_single(&long, &long, 14, tk().text, explicit, Some(&long));
    }
    // Home pick strip renders with real picks (long names truncate).
    s.history.push("m1".into());
    s.history.push("m2".into());
    let _ = s.view();
}

#[test]
fn queue_row_fits_wrapped_title_and_artist() {
    // `track_text` allows a 2-line title plus one artist line at a
    // 1.25 line height with a 2px gap, inside 8px top/bottom row
    // padding. The fixed row height must cover that worst case or
    // long titles clip the artist (the container clips, never grows).
    let title = 2.0 * 12.0 * 1.25 + 2.0 + 11.0 * 1.25 + 16.0;
    assert!(
        QUEUE_ROW_H >= title,
        "queue row {QUEUE_ROW_H}px < {title}px for 2-line title + artist"
    );
}

#[test]
fn server_search_keeps_mixed_order() {
    #[allow(unused_imports)]
    use yutu_core::{Album, Artist, MixedRef, SearchAll};
    // The web row order survives verbatim: no client re-sort, even
    // when a playlist title exactly matches and a cover sorts
    // textually first.
    let mixed = |kind: u8, id: &str| MixedRef {
        kind,
        id: id.into(),
    };
    let all = SearchAll {
        top: None,
        tracks: vec![
            mk_track("v1", "Bohemian Rhapsody", "Queen"),
            mk_track("v2", "Queens", "Ruby Darkrose"),
        ],
        artists: vec![Artist {
            id: "r1".into(),
            name: "Queen".into(),
            thumbnail_url: None,
        }],
        albums: vec![Album {
            id: "a1".into(),
            title: "Bohemian Rhapsody".into(),
            artist: "Queen".into(),
            year: Some(2011),
            thumbnail_url: None,
        }],
        playlists: vec![PlaylistHit {
            id: "PL1".into(),
            title: "Bohemian Rhapsody".into(),
            author: "Fan Club".into(),
            detail: "50 songs".into(),
            thumbnail_url: None,
        }],
        mixed: vec![
            mixed(0, "v1"),
            mixed(1, "r1"),
            mixed(0, "v2"),
            mixed(2, "a1"),
            mixed(3, "PL1"),
        ],
        ..Default::default()
    };
    // No top hit: hero falls back to the first track, rows skip it.
    let rows = order_all_hits(&all);
    assert_eq!(rows.len(), 4);
    assert!(matches!(rows[0], SearchHit::Artist(a) if a.id == "r1"));
    assert!(matches!(rows[1], SearchHit::Song(t) if t.id == "v2"));
    assert!(matches!(rows[2], SearchHit::Album(a) if a.id == "a1"));
    assert!(matches!(rows[3], SearchHit::Playlist(p) if p.id == "PL1"));
}

#[test]
fn server_search_top_hit_resolves_to_hero() {
    #[allow(unused_imports)]
    use yutu_core::{Artist, MixedRef, SearchAll, TopHit, TopKind};
    let mixed = |kind: u8, id: &str| MixedRef {
        kind,
        id: id.into(),
    };
    let all = SearchAll {
        top: Some(TopHit {
            kind: TopKind::Video,
            id: "official".into(),
            title: "Chop Suey!".into(),
            artist: "System Of A Down".into(),
            thumbnail_url: None,
            plays: None,
        }),
        tracks: vec![
            mk_track("cover", "Chop Suey", "Mister Chicken"),
            mk_track("official", "Chop Suey!", "System Of A Down"),
        ],
        artists: vec![Artist {
            id: "r1".into(),
            name: "System Of A Down".into(),
            thumbnail_url: None,
        }],
        albums: vec![],
        playlists: vec![],
        mixed: vec![mixed(0, "cover"), mixed(1, "r1"), mixed(0, "official")],
        ..Default::default()
    };
    // Id resolution beats text order: the cover lists first but the
    // official video heroes.
    let hero = top_hero(&all).expect("hero resolves");
    assert!(matches!(hero, SearchHit::Song(t) if t.id == "official"));
    let rows = order_all_hits(&all);
    assert!(rows
        .iter()
        .any(|h| matches!(h, SearchHit::Song(t) if t.id == "cover")));
    assert!(!rows
        .iter()
        .any(|h| matches!(h, SearchHit::Song(t) if t.id == "official")));
    // Stale card id falls back to title match, then first row.
    let stale = SearchAll {
        top: Some(TopHit {
            kind: TopKind::Song,
            id: "gone".into(),
            title: "Chop Suey".into(),
            artist: "Mister Chicken".into(),
            thumbnail_url: None,
            plays: None,
        }),
        ..all.clone()
    };
    assert!(matches!(top_hero(&stale), Some(SearchHit::Song(t)) if t.id == "cover"));
    let unknown = SearchAll {
        top: Some(TopHit {
            kind: TopKind::Song,
            id: "gone".into(),
            title: "Unknown".into(),
            artist: "Nobody".into(),
            thumbnail_url: None,
            plays: None,
        }),
        ..all.clone()
    };
    assert!(matches!(top_hero(&unknown), Some(SearchHit::Song(t)) if t.id == "cover"));
    // Empty response has no hero and no rows.
    let empty = SearchAll::default();
    assert!(top_hero(&empty).is_none());
    assert!(order_all_hits(&empty).is_empty());
    assert!(all_empty(&empty));
    assert!(!all_empty(&all));
}

#[test]
fn server_search_caps_total_and_narrows() {
    #[allow(unused_imports)]
    use yutu_core::{MixedRef, SearchAll};
    let tracks: Vec<Track> = (0..40)
        .map(|i| mk_track(&format!("v{i}"), "Run", "A"))
        .collect();
    let mixed: Vec<MixedRef> = tracks
        .iter()
        .map(|t| MixedRef {
            kind: 0,
            id: t.id.clone(),
        })
        .collect();
    let all = SearchAll {
        tracks,
        mixed,
        ..SearchAll::default()
    };
    let rows = order_all_hits(&all);
    assert_eq!(rows.len(), MIXED_SEARCH_CAP);
    // Keystroke narrowing drops dangling refs at render.
    let base = SearchAll {
        tracks: vec![
            mk_track("v1", "Yesterday", "The Beatles"),
            mk_track("v2", "Yellow Submarine", "The Beatles"),
        ],
        mixed: vec![
            MixedRef {
                kind: 0,
                id: "v1".into(),
            },
            MixedRef {
                kind: 0,
                id: "v2".into(),
            },
        ],
        ..SearchAll::default()
    };
    let narrowed = filter_all(&base, "yesterday");
    assert_eq!(narrowed.tracks.len(), 1);
    // The survivor heroes, so rows are empty but rendering is not.
    assert!(matches!(top_hero(&narrowed), Some(SearchHit::Song(t)) if t.id == "v1"));
    assert!(order_all_hits(&narrowed).is_empty());
    assert!(filter_all(&base, "xyz").tracks.is_empty());
    assert!(order_all_hits(&filter_all(&base, "xyz")).is_empty());
    assert!(filter_all(&base, "").tracks.is_empty());
}

#[test]
fn accented_hits_match_unaccented_queries() {
    #[allow(unused_imports)]
    use yutu_core::{Artist, SearchAll};
    assert_eq!(
        fold_diacritics(&"Héroes del Silencio".to_lowercase()),
        "heroes del silencio"
    );
    assert_eq!(fold_diacritics(&"Beyoncé".to_lowercase()), "beyonce");
    assert_eq!(fold_diacritics(&"Motörhead".to_lowercase()), "motorhead");
    assert!(hit_matches(&["Héroes del Silencio"], "heroes"));
    // Words may span title and artist, in any order.
    assert!(hit_matches(
        &["Una Muchacha y una Guitarra", "Sandro"],
        "una muchacha y una guitarra sandro"
    ));
    assert!(!hit_matches(
        &["Una Muchacha y una Guitarra", "José Luis Rodríguez"],
        "una muchacha y una guitarra sandro"
    ));
    // The server-ranked accented artist survives the All narrow.
    let all = SearchAll {
        top: None,
        tracks: vec![mk_track("v1", "Heroes", "David Bowie")],
        artists: vec![Artist {
            id: "a1".into(),
            name: "Héroes del Silencio".into(),
            thumbnail_url: None,
        }],
        albums: vec![],
        playlists: vec![],
        mixed: vec![],
        ..Default::default()
    };
    let narrowed = filter_all(&all, "heroes");
    assert_eq!(narrowed.artists.len(), 1);
    assert_eq!(narrowed.artists[0].id, "a1");
    // Same for the tab-depth narrow.
    let filtered = SearchResults {
        tracks: vec![],
        albums: vec![],
        artists: vec![Artist {
            id: "a1".into(),
            name: "Héroes del Silencio".into(),
            thumbnail_url: None,
        }],
        playlists: vec![],
        ..Default::default()
    };
    let narrowed = filter_results(&filtered, "heroes");
    assert_eq!(narrowed.artists.len(), 1);
}

#[test]
fn search_bundle_paints_both_halves() {
    use yutu_core::SearchAll;
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("beatles".into()));
    let all = SearchAll {
        tracks: vec![mk_track("v9", "Hey Jude", "The Beatles")],
        ..SearchAll::default()
    };
    let _ = s.update(Message::SearchCompleted {
        query: "beatles".into(),
        result: Ok(Box::new(SearchBundle {
            all,
            filtered: SearchResults {
                tracks: vec![mk_track("v1", "Yesterday", "The Beatles")],
                albums: vec![],
                artists: vec![],
                playlists: vec![],
                ..Default::default()
            },
        })),
    });
    // Tabs read the filtered half, All reads the server half.
    assert_eq!(s.results.tracks.len(), 1);
    assert_eq!(s.all_results.tracks.len(), 1);
    assert_eq!(s.all_results.tracks[0].id, "v9");
    // Both halves register, so track menus resolve off either list.
    assert!(s.find_track("v9").is_some());
    // Keystrokes narrow both halves with no network.
    let _ = s.update(Message::SearchChanged("yesterday".into()));
    assert_eq!(s.results.tracks.len(), 1);
    assert!(s.all_results.tracks.is_empty());
}

#[test]
#[cfg(feature = "innertube")]
fn all_from_filtered_keeps_server_order() {
    let filtered = SearchResults {
        tracks: vec![mk_track("v1", "Song", "A")],
        albums: vec![],
        artists: vec![],
        playlists: vec![PlaylistHit {
            id: "PL1".into(),
            title: "Mix".into(),
            author: "Fan".into(),
            detail: "5 songs".into(),
            thumbnail_url: None,
        }],
        ..Default::default()
    };
    let all = all_from_filtered(&filtered);
    assert!(all.top.is_none());
    assert_eq!(
        all.mixed
            .iter()
            .map(|m| (m.kind, m.id.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "v1"), (3, "PL1")]
    );
    // Hero falls back to the first row, rows exclude it, no dups.
    let hero = top_hero(&all).expect("fallback hero");
    assert!(matches!(hero, SearchHit::Song(t) if t.id == "v1"));
    let rows = order_all_hits(&all);
    assert_eq!(rows.len(), 1);
    assert!(matches!(rows[0], SearchHit::Playlist(_)));
}

#[test]
fn empty_top_id_never_dupes_the_hero() {
    #[allow(unused_imports)]
    use yutu_core::{MixedRef, SearchAll, TopHit, TopKind};
    // Card without a tap target: title match still heroes right.
    let all = SearchAll {
        top: Some(TopHit {
            kind: TopKind::Song,
            id: String::new(),
            title: "Hey Jude".into(),
            artist: "The Beatles".into(),
            thumbnail_url: None,
            plays: None,
        }),
        tracks: vec![mk_track("v9", "Hey Jude", "The Beatles")],
        artists: vec![],
        albums: vec![],
        playlists: vec![],
        mixed: vec![MixedRef {
            kind: 0,
            id: "v9".into(),
        }],
        ..Default::default()
    };
    let hero = top_hero(&all).expect("title-match hero");
    assert!(matches!(hero, SearchHit::Song(t) if t.id == "v9"));
    assert!(order_all_hits(&all).is_empty());
}

#[test]
fn search_filter_defaults_all_and_switches() {
    let mut s = test_state();
    assert_eq!(s.search_filter, SearchFilter::All);
    let _ = s.update(Message::SetSearchFilter(SearchFilter::Albums));
    assert_eq!(s.search_filter, SearchFilter::Albums);
    // Filtered views render with no panic, even with empty lists.
    s.search_query = "run".into();
    let _ = s.view();
    let _ = s.update(Message::SetSearchFilter(SearchFilter::Songs));
    let _ = s.view();
}

#[test]
fn scrollbar_fade_lights_and_decays() {
    let mut s = test_state();
    assert_eq!(s.scroll_opacity("queue"), 0.0);
    assert!(!s.scroll_fading());
    assert!(!s.animating());
    // Scroll motion lights the bar at full strength (no tick needed
    // while fresh: it sits at 1).
    let _ = s.update(Message::Scrolled("queue", 0.0));
    assert_eq!(s.scroll_opacity("queue"), 1.0);
    assert!(!s.scroll_fading());
    // Other lists stay invisible.
    assert_eq!(s.scroll_opacity("body"), 0.0);
    // Aged activity needs ticker frames and decays on tick.
    if let Some(h) = s.scroll_hint.get_mut("queue") {
        h.0 = std::time::Instant::now() - std::time::Duration::from_millis(5_000);
    }
    assert!(s.scroll_fading());
    assert!(s.animating());
    let _ = s.update(Message::Animate);
    let faded = s.scroll_opacity("queue");
    assert!(faded < 1.0 && faded > 0.0);
    // Drawer scrolling lights its own key through its own message.
    let _ = s.update(Message::DrawerScrolled(10.0, 0.0, 0.0));
    assert_eq!(s.scroll_opacity("drawer"), 1.0);
}

// Offline builds never start a mix (StartRadio only reports).
#[cfg(feature = "innertube")]
#[test]
fn mix_ready_queues_youtube_mix_without_navigating() {
    let mut s = test_state();
    let route = s.route.clone();
    // Unknown seed: the mix response itself carries the seed, so no
    // hydration round-trip and no view change.
    let _ = s.update(Message::StartRadio("unknown-id".into()));
    assert_eq!(s.route, route);
    assert!(s.queue.is_empty());
    let _ = s.update(Message::StartRadio("m1".into()));
    assert_eq!(s.route, route);
    let gen = s.mix_gen;
    let _ = s.update(Message::MixReady {
        gen,
        seed: "m1".into(),
        result: Ok(vec![
            mk_track("v9", "Come Together", "The Beatles"),
            mk_track("m1", "Seed Song", "Seed Artist"),
            mk_track("v9", "Come Together", "The Beatles"),
            mk_track("v8", "Something", "The Beatles"),
        ]),
    });
    // Seed leads, server order after it, duplicates dropped.
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["m1", "v9", "v8"]);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert_eq!(s.route, route);
    assert_eq!(
        s.playing_from.as_deref(),
        Some("Mix of Seed Song - Seed Artist")
    );
    // Failures report cleanly and leave the queue alone.
    let _ = s.update(Message::StartRadio("m1".into()));
    let gen = s.mix_gen;
    let _ = s.update(Message::MixReady {
        gen,
        seed: "m1".into(),
        result: Err("offline".into()),
    });
    assert!(s.status.contains("Mix failed"));
    assert_eq!(s.queue.len(), 3);
}

/// Move the pending action's clocks `ms` into the past, then tick.
fn age_pending(s: &mut AppState, ms: u64) {
    let back = std::time::Duration::from_millis(ms);
    if let Some(p) = s.pending.as_mut() {
        p.since -= back;
        if let Some(at) = p.shown_at.as_mut() {
            *at -= back;
        }
        if let Some((at, _)) = p.outcome.as_mut() {
            *at -= back;
        }
    }
    s.tick_pending(std::time::Instant::now());
}

#[test]
fn pending_feedback_waits_lingers_and_flashes_failures() {
    let mut s = test_state();
    s.begin_pending(PendingKind::Playlist, "PL1", true);
    // Fast actions never flash: nothing shows before the delay.
    assert!(s.animating(), "the delay needs ticks");
    s.tick_pending(std::time::Instant::now());
    assert_eq!(s.pending_look(PendingKind::Playlist, "PL1"), None);
    assert!(!s.pending_plays());
    s.finish_pending(PendingKind::Playlist, "PL1", true);
    assert!(s.pending.is_none(), "an unseen success just drops");
    // Shown: the pill and play button spin, other targets stay calm.
    s.begin_pending(PendingKind::Playlist, "PL1", true);
    age_pending(&mut s, PENDING_SHOW_DELAY_MS);
    let msg = Message::PlaySearchPlaylist("PL1".into());
    assert_eq!(s.pending_look_for(&msg), Some(PendingLook::Spin));
    assert_eq!(
        s.pending_look_for(&Message::PlaySearchPlaylist("PL2".into())),
        None
    );
    assert_eq!(
        s.pending_look_for(&Message::PlaySearchPlaylistShuffled("PL1".into())),
        None
    );
    assert!(s.pending_plays() && s.spinner_running());
    // A success right after showing lingers up to the minimum.
    s.finish_pending(PendingKind::Playlist, "PL1", true);
    s.tick_pending(std::time::Instant::now());
    assert_eq!(s.pending_look_for(&msg), Some(PendingLook::Spin));
    age_pending(&mut s, PENDING_MIN_SHOWN_MS);
    assert!(s.pending.is_none());
    // A failure flashes a cross even when it never showed, then goes.
    s.begin_pending(PendingKind::Playlist, "PL1", true);
    s.finish_pending(PendingKind::Playlist, "PL1", false);
    assert_eq!(s.pending_look_for(&msg), Some(PendingLook::Failed));
    assert!(!s.pending_plays(), "a failed action never spins play");
    age_pending(&mut s, PENDING_FAIL_MS);
    assert!(s.pending.is_none());
    assert!(!s.animating());
}

#[cfg(feature = "innertube")]
#[test]
fn starting_a_mix_spins_its_source_and_fills_autoplay_placeholders() {
    let mut s = test_state();
    let _ = s.update(Message::StartRadio("m1".into()));
    age_pending(&mut s, PENDING_SHOW_DELAY_MS);
    let msg = Message::StartRadio("m1".into());
    assert_eq!(s.pending_look_for(&msg), Some(PendingLook::Spin));
    assert!(s.mix_loading());
    assert!(s.pending_plays(), "nothing plays m1 yet: the mix starts it");
    // The queue panel shows the Autoplay heading over placeholders.
    {
        let size = iced::Size::new(1280.0, 800.0);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Autoplay").is_ok());
    }
    let gen = s.mix_gen;
    let _ = s.update(Message::MixReady {
        gen,
        seed: "m1".into(),
        result: Ok(vec![mk_track("v9", "Come Together", "The Beatles")]),
    });
    assert!(!s.mix_loading(), "real rows replace the placeholders");
    age_pending(&mut s, PENDING_MIN_SHOWN_MS);
    assert!(s.pending.is_none());
    // A mix for the live song only refills the queue: play stays put.
    let _ = s.update(Message::StartRadio("m1".into()));
    age_pending(&mut s, PENDING_SHOW_DELAY_MS);
    assert!(s.mix_loading());
    assert!(!s.pending_plays());
    // A failed mix flashes the cross on its source.
    let gen = s.mix_gen;
    let _ = s.update(Message::MixReady {
        gen,
        seed: "m1".into(),
        result: Err("offline".into()),
    });
    assert_eq!(s.pending_look_for(&msg), Some(PendingLook::Failed));
}

#[test]
fn loading_pages_show_pulsing_skeletons_until_data_lands() {
    let mut s = test_state();
    // Search: a query in flight with nothing to show yet.
    s.search_query = "queen".into();
    s.navigate(Route::Search);
    s.results = Default::default();
    s.all_results = Default::default();
    s.searching = true;
    assert!(s.skeleton_showing() && s.animating());
    let f0 = s.spin_frame;
    let _ = s.update(Message::Animate);
    assert_eq!(s.spin_frame, f0 + 1, "the pulse needs the frame");
    s.searching = false;
    assert!(!s.skeleton_showing());
    // Album tracklist resolving.
    s.navigate(Route::Album("A Night at the Opera".into()));
    s.album_resolving = Some("A Night at the Opera".into());
    assert!(s.skeleton_showing());
    {
        let size = iced::Size::new(1280.0, 800.0);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(
            sim.find("0 songs").is_err(),
            "no empty counts while loading"
        );
    }
    s.album_resolving = None;
    assert!(!s.skeleton_showing());
    // Remote playlist songs on their way.
    s.navigate(Route::RemotePlaylist("PLmix".into()));
    s.remote_playlist_loading = Some("PLmix".into());
    assert!(s.skeleton_showing());
    s.remote_playlist_loading = None;
    assert!(!s.skeleton_showing());
    // Artist top songs resolving.
    s.navigate(Route::Artist("Queen".into()));
    s.artist_resolving = Some("Queen".into());
    assert!(s.skeleton_showing());
    // Other pages never pulse.
    s.navigate(Route::Home);
    assert!(!s.skeleton_showing());
}

#[cfg(feature = "innertube")]
#[test]
fn replacing_the_queue_drops_a_loading_mix_spinner() {
    let mut s = test_state();
    let _ = s.update(Message::StartRadio("m1".into()));
    age_pending(&mut s, PENDING_SHOW_DELAY_MS);
    assert!(s.mix_loading());
    let _ = s.update(Message::PlayNow("m2".into()));
    assert!(s.pending.is_none(), "the mix will never land");
}

#[cfg(feature = "innertube")]
#[test]
fn search_playlist_play_spins_until_its_songs_land() {
    let mut s = test_state();
    let _ = s.update(Message::PlaySearchPlaylistShuffled("PLx".into()));
    age_pending(&mut s, PENDING_SHOW_DELAY_MS);
    assert_eq!(s.pending_playlist_look("PLx"), Some(PendingLook::Spin));
    assert!(s.pending_plays());
    let _ = s.update(Message::SearchPlaylistReady {
        id: "PLx".into(),
        label: "Mixtape".into(),
        shuffle: true,
        result: Err("offline".into()),
    });
    assert_eq!(s.pending_playlist_look("PLx"), Some(PendingLook::Failed));
}

// Offline builds never start a mix (StartRadio only reports).
#[cfg(feature = "innertube")]
#[test]
fn stale_mix_never_hijacks_a_replaced_queue() {
    let mut s = test_state();
    let _ = s.update(Message::StartRadio("m1".into()));
    let stale = s.mix_gen;
    // The user plays something else before the mix lands.
    let _ = s.update(Message::PlayNow("m2".into()));
    let _ = s.update(Message::MixReady {
        gen: stale,
        seed: "m1".into(),
        result: Ok(vec![mk_track("v9", "Come Together", "The Beatles")]),
    });
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    // The stale mix never relabels the queue: it stays m2's radio.
    assert!(s
        .playing_from
        .as_deref()
        .is_some_and(|l| l.starts_with("Radio of")));
}

// Offline builds never start a mix (StartRadio only reports).
#[cfg(feature = "innertube")]
#[test]
fn mix_is_dropped_when_playback_moved_on_while_loading() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::QueueTrack("m2".into()));
    let _ = s.update(Message::StartRadio("m3".into()));
    let gen = s.mix_gen;
    // The user skips ahead before the mix arrives.
    let _ = s.update(Message::QueueJump(1));
    let _ = s.update(Message::MixReady {
        gen,
        seed: "m3".into(),
        result: Ok(vec![mk_track("m3", "Seed Song", "Seed Artist")]),
    });
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    assert!(s
        .playing_from
        .as_deref()
        .is_some_and(|l| l.starts_with("Radio of")));
}

// Offline builds never start a mix (StartRadio only reports).
#[cfg(feature = "innertube")]
#[test]
fn mix_of_live_song_keeps_it_playing() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    // Pretend the load settled into a paused session (alive): a reload
    // would set `loading_track` again.
    s.loading_track = None;
    s.paused = true;
    let _ = s.update(Message::StartRadio("m1".into()));
    let gen = s.mix_gen;
    let _ = s.update(Message::MixReady {
        gen,
        seed: "m1".into(),
        result: Ok(vec![
            mk_track("m1", "Seed Song", "Seed Artist"),
            mk_track("v9", "Come Together", "The Beatles"),
        ]),
    });
    assert!(s.loading_track.is_none(), "live song must not restart");
    assert_eq!(s.queue.position(), Some(0));
    assert_eq!(s.queue.len(), 2);
    assert!(s.playing_from.is_some());
    // Replacing the queue drops the "Playing from" context.
    let _ = s.update(Message::QueueClear);
    assert!(s.playing_from.is_none());
}

#[test]
fn every_fresh_context_sets_playing_from() {
    let mut s = test_state();
    // A single song click plays its radio.
    let _ = s.update(Message::PlayNow("m1".into()));
    assert!(s
        .playing_from
        .as_deref()
        .is_some_and(|l| l.starts_with("Radio of")));
    // A list (playlist, album, artist, home card) labels itself.
    let _ = s.queue_many(vec![mk_track("v1", "A", "B")], "Album Probe");
    assert_eq!(s.playing_from.as_deref(), Some("Album Probe"));
    // Append-only adds never relabel a live queue...
    let _ = s.append_tracks(vec![mk_track("v2", "C", "D")], "Playlist Other");
    assert_eq!(s.playing_from.as_deref(), Some("Album Probe"));
    // ...but an add into an empty queue starts that list. Nothing
    // live, so Clear empties it (a live song would stay).
    s.loading_track = None;
    s.paused = false;
    s.audio = None;
    let _ = s.update(Message::QueueClear);
    assert!(s.queue.is_empty());
    assert!(s.playing_from.is_none());
    let _ = s.append_tracks(vec![mk_track("v3", "E", "F")], "Playlist Other");
    assert_eq!(s.playing_from.as_deref(), Some("Playlist Other"));
}

#[test]
fn queue_jump_and_repeat_controls() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(1));
    assert_eq!(s.queue.position(), Some(1));
    let _ = s.update(Message::QueueJump(99));
    assert_eq!(s.queue.position(), Some(1));
    let _ = s.update(Message::ToggleShuffle);
    assert!(s.queue.shuffle);
    let _ = s.update(Message::ToggleShuffle);
    assert!(!s.queue.shuffle);
    let _ = s.update(Message::CycleRepeat);
    assert_eq!(s.queue.repeat, yutu_player::RepeatMode::All);
}

#[test]
fn like_toggles() {
    let mut s = test_state();
    let _ = s.update(Message::Like("m1".into()));
    assert!(s.liked.contains("m1"));
    let _ = s.update(Message::Like("m1".into()));
    assert!(!s.liked.contains("m1"));
}

#[test]
fn dislike_toggles_and_excludes_likes() {
    let mut s = test_state();
    let _ = s.update(Message::Dislike("m1".into()));
    assert!(s.disliked.contains("m1"));
    assert_eq!(s.disliked_order, vec!["m1".to_string()]);
    assert!(s.status.contains("Won't recommend"));
    let _ = s.update(Message::Dislike("m1".into()));
    assert!(!s.disliked.contains("m1"));
    assert!(s.disliked_order.is_empty());
    // Disliking a liked track clears the like (one status server-side).
    let _ = s.update(Message::Like("m2".into()));
    assert!(s.liked.contains("m2"));
    let _ = s.update(Message::Dislike("m2".into()));
    assert!(s.disliked.contains("m2"));
    assert!(!s.liked.contains("m2"));
    // Liking a disliked track clears the dislike.
    let _ = s.update(Message::Like("m2".into()));
    assert!(s.liked.contains("m2"));
    assert!(!s.disliked.contains("m2"));
}

#[test]
fn server_playlist_remove_reports_without_local_only() {
    let mut s = test_state();
    s.user_playlists.push(yutu_core::Playlist {
        id: "PLserver1".into(),
        title: "Road".into(),
        tracks: vec![mk_track("m1", "Song", "Someone")],
    });
    let _ = s.update(Message::RemoveFromPlaylist {
        playlist_id: "PLserver1".into(),
        track_id: "m1".into(),
    });
    assert!(s.user_playlists[0].tracks.is_empty());
    assert!(s.status.contains("Removed m1 from Road"));
    assert!(!s.status.contains("local only"));
}

#[test]
fn stored_browse_ids_migrate_to_edit_form() {
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("yutu-test-mig-{}-{}.db", std::process::id(), n));
    let path_s = path.to_string_lossy().into_owned();
    {
        let store = LibraryStore::open(&path_s).unwrap();
        store
            .sync_server_playlist("VLPLabc123", "Road", &[mk_track("m1", "Song", "Someone")])
            .unwrap();
    }
    let (s, _) = AppState::with_library_path(path_s.clone());
    assert!(
        s.user_playlists.iter().any(|p| p.id == "PLabc123"),
        "browse id must migrate, got {:?}",
        s.user_playlists.iter().map(|p| &p.id).collect::<Vec<_>>()
    );
    assert!(
        !s.user_playlists.iter().any(|p| p.id == "VLPLabc123"),
        "stale browse row must go"
    );
    let pl = s
        .user_playlists
        .iter()
        .find(|p| p.id == "PLabc123")
        .unwrap();
    assert!(pl.tracks.iter().any(|t| t.id == "m1"));
    // Reopening does not duplicate or revive the stale row.
    let (s2, _) = AppState::with_library_path(path_s);
    assert_eq!(
        s2.user_playlists
            .iter()
            .filter(|p| p.id == "PLabc123")
            .count(),
        1
    );
    assert!(!s2.user_playlists.iter().any(|p| p.id == "VLPLabc123"));
}

#[test]
fn disliked_tracks_stay_out_of_autoplay_and_mixes() {
    let mut s = test_state();
    let _ = s.update(Message::Dislike("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m2".into(),
        result: Ok(vec![
            mk_track("m1", "Nope", "Someone"),
            mk_track("m3", "Yep", "Someone"),
        ]),
    });
    // Seed mismatch: set the seed first via PlayNow-style state.
    s.autoplay_for = Some("m2".into());
    let _ = s.update(Message::AutoplayReady {
        seed: "m2".into(),
        result: Ok(vec![
            mk_track("m1", "Nope", "Someone"),
            mk_track("m3", "Yep", "Someone"),
        ]),
    });
    assert!(!s.autoplay.iter().any(|t| t.id == "m1"));
    assert!(s.autoplay.iter().any(|t| t.id == "m3"));
    // Mixes also skip disliked ids (Weekly Mix needs history; at least
    // the filter composes without panicking on the fixture catalog).
    for t in s.weekly_mix_tracks() {
        assert!(!s.disliked.contains(&t.id));
    }
    for t in s.forgotten_tracks() {
        assert!(!s.disliked.contains(&t.id));
    }
}

#[cfg(feature = "innertube")]
#[test]
fn dislike_sync_results_report_honestly() {
    let mut s = test_state();
    let _ = s.update(Message::DislikeSynced {
        track_id: "m1".into(),
        disliked: true,
        result: Ok(()),
    });
    // Success stays silent (row already shows the state).
    let _ = s.update(Message::DislikeSynced {
        track_id: "m1".into(),
        disliked: true,
        result: Err("offline".into()),
    });
    assert!(s.status.contains("don't-recommend"));
    assert!(s.status.contains("failed"));
}

#[cfg(feature = "innertube")]
#[test]
fn sync_due_math() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    // Disabled never fires.
    assert!(!sync_due(
        false,
        None,
        start,
        start + Duration::from_secs(10_000)
    ));
    // No completed pull yet: grace period after launch.
    assert!(!sync_due(
        true,
        None,
        start,
        start + Duration::from_secs(10)
    ));
    assert!(sync_due(
        true,
        None,
        start,
        start + Duration::from_secs(AUTO_SYNC_STARTUP_GRACE_SECS + 1)
    ));
    // Afterwards the interval rules.
    let last = start + Duration::from_secs(1_000);
    assert!(!sync_due(
        true,
        Some(last),
        start,
        last + Duration::from_secs(60)
    ));
    assert!(sync_due(
        true,
        Some(last),
        start,
        last + Duration::from_secs(AUTO_SYNC_INTERVAL_SECS)
    ));
}

#[cfg(feature = "innertube")]
#[test]
fn sync_ago_labels() {
    let en = Language::English;
    assert_eq!(en.sync_ago(None, 1_000), "never");
    assert_eq!(en.sync_ago(Some(999), 1_000), "just now");
    assert_eq!(en.sync_ago(Some(700), 1_000), "5m ago");
    assert_eq!(en.sync_ago(Some(1_000 - 7_200), 1_000), "2h ago");
    assert_eq!(en.sync_ago(Some(1_000 - 3 * 86_400), 1_000), "3d ago");
    // Spanish renders the same instants in words.
    let es = Language::Spanish;
    assert_eq!(es.sync_ago(None, 1_000), "nunca");
    assert_eq!(es.sync_ago(Some(999), 1_000), "ahora mismo");
    assert_eq!(es.sync_ago(Some(700), 1_000), "hace 5 min");
    assert_eq!(es.sync_ago(Some(1_000 - 7_200), 1_000), "hace 2 h");
    assert_eq!(es.sync_ago(Some(1_000 - 3 * 86_400), 1_000), "hace 3 d");
}

#[cfg(feature = "innertube")]
#[test]
fn like_action_records_pending_and_success_clears() {
    let mut s = test_state();
    let _ = s.update(Message::Like("m1".into()));
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(store.pending_ops().unwrap().len(), 1);
    let _ = s.update(Message::LikeSynced {
        track_id: "m1".into(),
        liked: true,
        result: Ok(()),
    });
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert!(store.pending_ops().unwrap().is_empty());
    // A stale success for the older op cannot clear the newer row.
    let _ = s.update(Message::Like("m2".into()));
    let _ = s.update(Message::Like("m2".into()));
    let _ = s.update(Message::LikeSynced {
        track_id: "m2".into(),
        liked: true,
        result: Ok(()),
    });
    let store = LibraryStore::open(&s.library_path).unwrap();
    let ops = store.pending_ops().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].op, "unlike");
}

#[cfg(feature = "innertube")]
#[test]
fn sync_reconciles_likes_server_wins_with_pending_override() {
    let mut s = test_state();
    s.like_id("stale-local");
    // Server knows only w1; the user unliked w1 while offline.
    let store = LibraryStore::open(&s.library_path).unwrap();
    store.like("w1").unwrap();
    store
        .record_pending("unlike", None, Some("w1"), None)
        .unwrap();
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(StagedImport {
            backend: test_backend(),
            tracks: vec![],
            liked_ids: vec!["w1".into()],
            disliked_ids: vec![],
            headers: vec![],
            headers_clean: true,
            library_ok: true,
        }),
    });
    // Server-wins dropped the stale id; the pending unlike dropped w1.
    assert!(!s.liked.contains("stale-local"));
    assert!(!s.liked.contains("w1"));
    assert!(s.liked_order.is_empty());
}

#[cfg(feature = "innertube")]
#[test]
fn sync_prunes_deleted_lists_only_on_clean_headers() {
    let mut s = test_state();
    s.user_playlists.push(yutu_core::Playlist {
        id: "PLgone".into(),
        title: "Gone".into(),
        tracks: vec![],
    });
    s.user_playlists.push(yutu_core::Playlist {
        id: "PLkept".into(),
        title: "Kept".into(),
        tracks: vec![],
    });
    // Clean headers without PLgone: pruned.
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(StagedImport {
            backend: test_backend(),
            tracks: vec![],
            liked_ids: vec![],
            disliked_ids: vec![],
            headers: vec![yutu_core::ServerPlaylist {
                id: "PLkept".into(),
                title: "Kept".into(),
            }],
            headers_clean: true,
            library_ok: false,
        }),
    });
    assert!(s.user_playlists.iter().all(|p| p.id != "PLgone"));
    assert!(s.user_playlists.iter().any(|p| p.id == "PLkept"));
    // Dirty headers: nothing pruned even when absent.
    s.user_playlists.push(yutu_core::Playlist {
        id: "PLgone2".into(),
        title: "Gone2".into(),
        tracks: vec![],
    });
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(StagedImport {
            backend: test_backend(),
            tracks: vec![],
            liked_ids: vec![],
            disliked_ids: vec![],
            headers: vec![],
            headers_clean: false,
            library_ok: false,
        }),
    });
    assert!(s.user_playlists.iter().any(|p| p.id == "PLgone2"));
}

#[cfg(feature = "innertube")]
#[test]
fn sync_skips_lists_with_unpushed_edits() {
    let mut s = test_state();
    s.user_playlists.push(yutu_core::Playlist {
        id: "PLedit".into(),
        title: "Edit".into(),
        tracks: vec![mk_track("m1", "Song", "Someone")],
    });
    let store = LibraryStore::open(&s.library_path).unwrap();
    store
        .record_pending("add", Some("PLedit"), Some("m2"), None)
        .unwrap();
    // The pull carries a depleted server copy: the pending list keeps
    // its local rows instead of being replaced.
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Sync,
        gen: s.import_gen,
        title: "Edit".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(yutu_core::Playlist {
            id: "PLedit".into(),
            title: "Edit".into(),
            tracks: vec![],
        }),
    });
    let pl = s.user_playlists.iter().find(|p| p.id == "PLedit").unwrap();
    assert!(pl.tracks.iter().any(|t| t.id == "m1"));
    // Headers with pending deletes never fan out fetches.
    let store = LibraryStore::open(&s.library_path).unwrap();
    store
        .record_pending("delete", Some("PLdel"), None, None)
        .unwrap();
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(staged(vec![], vec![], vec![("PLa", "A"), ("PLdel", "Del")])),
    });
    assert_eq!(s.import_total, 1);
}

#[cfg(feature = "innertube")]
#[test]
fn sync_now_needs_sign_in_and_toggle_persists() {
    let mut s = test_state();
    let _ = s.update(Message::SyncNow);
    assert!(s.status.contains("sign-in") || s.status.contains("Sync"));
    let _ = s.update(Message::AutoSyncToggled(false));
    assert!(!s.auto_sync);
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(store.get_pref("auto_sync").unwrap().as_deref(), Some("0"));
    let _ = s.update(Message::AutoSyncToggled(true));
    assert!(s.auto_sync);
    // Busy pipelines ignore the button silently.
    s.import_active = true;
    let before = s.status.clone();
    let _ = s.update(Message::SyncNow);
    assert_eq!(s.status, before);
}

#[test]
fn playlist_delete_confirms_first() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    // The menu row only arms the dialog: nothing is deleted yet.
    let _ = s.update(Message::OpenPlaylistMenu(pid.clone()));
    let _ = s.update(Message::RequestDeletePlaylist(pid.clone()));
    assert!(s.pl_menu.is_none());
    assert_eq!(s.pending_playlist_delete.as_deref(), Some(pid.as_str()));
    assert_eq!(s.user_playlists.len(), 1);
    let _ = s.view();
    // Cancel keeps the playlist; Esc dismisses too.
    let _ = s.update(Message::CancelDeletePlaylist);
    assert!(s.pending_playlist_delete.is_none());
    assert_eq!(s.user_playlists.len(), 1);
    let _ = s.update(Message::RequestDeletePlaylist(pid.clone()));
    let _ = s.update(Message::CloseContext);
    assert!(s.pending_playlist_delete.is_none());
    assert_eq!(s.user_playlists.len(), 1);
    // Confirm deletes and lands home from the detail page.
    let _ = s.update(Message::OpenPlaylist(pid.clone()));
    let _ = s.update(Message::RequestDeletePlaylist(pid.clone()));
    let _ = s.update(Message::DeletePlaylist(pid.clone()));
    assert!(s.user_playlists.is_empty());
    assert!(s.pending_playlist_delete.is_none());
    assert_eq!(s.route, Route::Home);
    // Unknown ids never arm the dialog.
    let _ = s.update(Message::RequestDeletePlaylist("nope".into()));
    assert!(s.pending_playlist_delete.is_none());
    // Favorites never arms the dialog either.
    let _ = s.update(Message::RequestDeletePlaylist("__favorites".into()));
    assert!(s.pending_playlist_delete.is_none());
    assert!(s.status.contains("can't be deleted"));
}

#[cfg(feature = "innertube")]
#[test]
fn signout_confirms_first() {
    let mut s = test_state();
    s.cookie_logged_in = true;
    // The Settings row only arms the dialog: still signed in.
    let _ = s.update(Message::RequestSignOut);
    assert!(s.pending_signout);
    assert!(s.cookie_logged_in);
    assert!(s.signout_dialog().is_some());
    let _ = s.view();
    // Cancel and Esc stay signed in.
    let _ = s.update(Message::CancelSignOut);
    assert!(!s.pending_signout);
    assert!(s.cookie_logged_in);
    let _ = s.update(Message::RequestSignOut);
    let _ = s.update(Message::CloseContext);
    assert!(!s.pending_signout);
    assert!(s.cookie_logged_in);
    // Confirm signs out.
    let _ = s.update(Message::RequestSignOut);
    let _ = s.update(Message::CookieLogout);
    assert!(!s.pending_signout);
    assert!(!s.cookie_logged_in);
    assert!(s.status.contains("cleared"));
}

#[test]
fn playlist_rename_via_dialog() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    // The menu row arms the dialog with the current title, nothing renamed yet.
    let _ = s.update(Message::OpenPlaylistMenu(pid.clone()));
    let _ = s.update(Message::RequestRenamePlaylist(pid.clone()));
    assert!(s.pl_menu.is_none());
    assert_eq!(s.pending_playlist_rename.as_deref(), Some(pid.as_str()));
    assert_eq!(s.rename_playlist_name, "Gym");
    assert_eq!(s.user_playlists[0].title, "Gym");
    let _ = s.view();
    // Cancel keeps the old name; Esc dismisses too.
    let _ = s.update(Message::RenamePlaylistNameChanged("Evening".into()));
    let _ = s.update(Message::CancelRenamePlaylist);
    assert!(s.pending_playlist_rename.is_none());
    assert_eq!(s.user_playlists[0].title, "Gym");
    let _ = s.update(Message::RequestRenamePlaylist(pid.clone()));
    let _ = s.update(Message::CloseContext);
    assert!(s.pending_playlist_rename.is_none());
    assert_eq!(s.user_playlists[0].title, "Gym");
    // Confirm renames in memory and in SQLite.
    let _ = s.update(Message::RequestRenamePlaylist(pid.clone()));
    let _ = s.update(Message::RenamePlaylist {
        playlist_id: pid.clone(),
        title: "Evening".into(),
    });
    assert!(s.pending_playlist_rename.is_none());
    assert_eq!(s.user_playlists[0].title, "Evening");
    let store = LibraryStore::open(&s.library_path).unwrap();
    let saved = store.user_playlists().unwrap();
    assert_eq!(saved[0].title, "Evening");
    // Empty names are rejected; unknown and Favorites never arm.
    let _ = s.update(Message::RequestRenamePlaylist(pid.clone()));
    let _ = s.update(Message::RenamePlaylist {
        playlist_id: pid.clone(),
        title: "   ".into(),
    });
    assert_eq!(s.user_playlists[0].title, "Evening");
    let _ = s.update(Message::RequestRenamePlaylist("nope".into()));
    assert!(s.pending_playlist_rename.is_none());
    let _ = s.update(Message::RequestRenamePlaylist("__favorites".into()));
    assert!(s.pending_playlist_rename.is_none());
    assert!(s.status.contains("can't be deleted"));
    // Same name is a no-op with no status churn.
    let _ = s.update(Message::RequestRenamePlaylist(pid.clone()));
    let _ = s.update(Message::RenamePlaylist {
        playlist_id: pid.clone(),
        title: "Evening".into(),
    });
    assert_eq!(s.user_playlists[0].title, "Evening");
}

#[cfg(feature = "update")]
#[test]
fn update_check_reports_newer_and_up_to_date() {
    fn info(tag: &str, newer: bool) -> yutu_core::UpdateInfo {
        yutu_core::UpdateInfo {
            latest_tag: tag.into(),
            html_url: "https://example.test/r".into(),
            notes: "Highlights.".into(),
            newer,
        }
    }
    let mut s = test_state();
    // Manual check arms the probe with a checking status.
    let _ = s.update(Message::CheckForUpdates);
    assert!(s.update_checking);
    assert!(s.status.contains("Checking"));
    // A newer release surfaces with its tag but never arms the modal
    // on a manual check (inline settings row + status only).
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info("v9.9.9", true)),
    });
    assert!(!s.update_checking);
    assert!(s.update_checked);
    assert!(s.pending_update.is_none());
    assert!(s
        .update_available
        .as_ref()
        .is_some_and(|i| i.latest_tag == "v9.9.9"));
    assert!(s.status.contains("v9.9.9"));
    let _ = s.view();
    // Same version clears the badge and confirms up-to-date on manual checks.
    let _ = s.update(Message::CheckForUpdates);
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info(APP_VERSION, false)),
    });
    assert!(s.update_available.is_none());
    assert!(s.status.contains("Up to date"));
    // Failures report honestly on manual checks.
    let _ = s.update(Message::CheckForUpdates);
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Err("boom".into()),
    });
    assert!(!s.update_checking);
    assert!(s.update_available.is_none());
    assert!(s.status.contains("failed"));
    // The silent startup probe reports only newer releases: up-to-date
    // and failed probes leave the status alone.
    let quiet = s.language.ready_status();
    s.status = quiet.clone();
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info(APP_VERSION, false)),
    });
    assert_eq!(s.status, quiet);
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Err("boom".into()),
    });
    assert_eq!(s.status, quiet);
    assert!(s.update_checked);
}

#[cfg(feature = "update")]
#[test]
fn update_modal_omits_defers_and_installs() {
    fn info(tag: &str) -> yutu_core::UpdateInfo {
        yutu_core::UpdateInfo {
            latest_tag: tag.into(),
            html_url: "https://example.test/r".into(),
            notes: "Highlights.".into(),
            newer: true,
        }
    }
    let mut s = test_state();
    // The silent startup probe arms the modal for a newer release.
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info("v9.9.9")),
    });
    assert!(s.pending_update.is_some());
    assert!(s.update_available.is_some());
    assert!(s.update_dialog().is_some());
    let _ = s.view();
    // "Later" dismisses for this session but keeps the settings offer.
    // Esc and scrim clicks never dismiss this modal (an explicit
    // action does).
    let _ = s.update(Message::CloseContext);
    assert!(s.pending_update.is_some());
    let _ = s.update(Message::NoOp);
    assert!(s.pending_update.is_some());
    let _ = s.update(Message::UpdateLater);
    assert!(s.pending_update.is_none());
    assert!(s.update_dialog().is_none());
    assert!(s.update_available.is_some());
    // "Omit" persists the skip and clears everything.
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info("v9.9.9")),
    });
    let _ = s.update(Message::UpdateOmitVersion);
    assert!(s.pending_update.is_none());
    assert!(s.update_available.is_none());
    assert_eq!(s.update_skipped_tag.as_deref(), Some("v9.9.9"));
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(
        store.get_pref("update_skipped_tag").unwrap().as_deref(),
        Some("v9.9.9")
    );
    // An omitted tag never re-arms the auto-modal (manual checks still
    // report it inline).
    let _ = s.update(Message::CheckForUpdates);
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info("v9.9.9")),
    });
    assert!(s.pending_update.is_none());
    assert!(s.update_available.is_some());
    // A different newer tag prompts again despite the omit.
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info("v9.9.10")),
    });
    assert!(s.pending_update.is_some());
    // "Update and restart" starts the download with modal progress.
    let _ = s.update(Message::UpdateAndRestart);
    assert_eq!(s.update_phase, UpdatePhase::Downloading);
    assert!(s.update_progress.is_some());
    let _ = s.view();
    // Progress lands; a stale generation from a dismissed modal drops.
    let _ = s.update(Message::UpdateProgress {
        gen: s.update_gen,
        downloaded: 10,
        total: Some(100),
    });
    assert_eq!(s.update_progress, Some((10, Some(100))));
    let _ = s.update(Message::UpdateLater);
    let _ = s.update(Message::UpdateProgress {
        gen: s.update_gen - 1,
        downloaded: 99,
        total: Some(100),
    });
    assert!(s.update_progress.is_none());
    // Download completion moves to installing; install failure reports
    // honestly without touching the app.
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info("v9.9.10")),
    });
    let _ = s.update(Message::UpdateAndRestart);
    let gen = s.update_gen;
    let _ = s.update(Message::UpdateDownloaded {
        gen,
        result: Err("net down".into()),
    });
    assert_eq!(s.update_phase, UpdatePhase::Idle);
    assert!(s.status.contains("failed"));
}

#[cfg(feature = "update")]
#[test]
fn arming_any_modal_clears_hovers() {
    let mut s = test_state();
    // Frozen highlights (cursor never exits the row the modal opens
    // over) plus the unfocus task clear everything behind dialogs.
    s.hovered_track = Some("m1".into());
    s.hovered_playlist = Some("u1".into());
    s.hovered_queue = Some(0);
    s.pl_hover = Some(0);
    let _ = s.update(Message::RequestDeletePlaylist("nope".into()));
    // Unknown id never arms: hovers stay (nothing opened).
    assert!(s.hovered_track.is_some());
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    s.hovered_track = Some("m1".into());
    s.hovered_playlist = Some(pid.clone());
    let _ = s.update(Message::RequestDeletePlaylist(pid.clone()));
    assert!(s.pending_playlist_delete.is_some());
    assert!(s.hovered_track.is_none());
    assert!(s.hovered_playlist.is_none());
    assert!(s.hovered_queue.is_none());
    assert!(s.pl_hover.is_none());
    let _ = s.update(Message::CancelDeletePlaylist);
    s.hovered_track = Some("m1".into());
    let _ = s.update(Message::RequestRenamePlaylist(pid));
    assert!(s.pending_playlist_rename.is_some());
    assert!(s.hovered_track.is_none());
    let _ = s.view();
}

#[cfg(feature = "update")]
#[test]
fn hovers_stay_frozen_behind_dialogs() {
    fn info(tag: &str) -> yutu_core::UpdateInfo {
        yutu_core::UpdateInfo {
            latest_tag: tag.into(),
            html_url: "https://example.test/r".into(),
            notes: "".into(),
            newer: true,
        }
    }
    let mut s = test_state();
    // Arm the update modal, then hover like the cursor gliding over a
    // row behind the scrim: nothing highlights, nothing arms.
    let _ = s.update(Message::UpdateCheckCompleted {
        result: Ok(info("v9.9.9")),
    });
    assert!(s.pending_update.is_some());
    let _ = s.update(Message::TrackHover(Some("m1".into())));
    let _ = s.update(Message::PlaylistHover(Some("u1".into())));
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::AlbumHover(Some("al1".into())));
    let _ = s.update(Message::RemoveHover(Some(0)));
    let _ = s.update(Message::PlActionHover(Some(0)));
    assert!(s.hovered_track.is_none());
    assert!(s.hovered_playlist.is_none());
    assert!(s.hovered_queue.is_none());
    assert!(s.hovered_album.is_none());
    assert!(s.hover_remove.is_none());
    assert!(s.pl_action_hover.is_none());
    assert!(s.pl_hover.is_none());
    // Sidebar latches freeze too (no glide behind the dialog).
    s.sidebar_pinned = false;
    s.sidebar_latched = false;
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 400.0)));
    assert!(!s.sidebar_latched);
    let _ = s.view();
    // Dismiss and the rows highlight again.
    let _ = s.update(Message::UpdateLater);
    let _ = s.update(Message::TrackHover(Some(track_hover_key("quick", "m1"))));
    assert_eq!(
        s.hovered_track.as_deref(),
        Some(track_hover_key("quick", "m1").as_str())
    );
}

#[test]
fn hover_keys_scope_rows_to_their_own_list() {
    // Same track id in two scopes keys differently (the format is the
    // contract: views build it, the detail derivation strips the
    // `playlist:` prefix).
    assert_eq!(track_hover_key("quick", "m1"), "quick:m1");
    assert_ne!(
        track_hover_key("quick", "m1"),
        track_hover_key("more", "m1")
    );
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    for tid in ["m1", "m2"] {
        let _ = s.update(Message::AddToPlaylist {
            playlist_id: pid.clone(),
            track_id: tid.into(),
        });
    }
    s.route = Route::PlaylistDetail(pid.clone());
    // Playlist-scoped hover derives the ordered-view index.
    let _ = s.update(Message::TrackHover(Some(track_hover_key("playlist", "m2"))));
    assert_eq!(s.hovered_track.as_deref(), Some("playlist:m2"));
    assert_eq!(s.pl_hover, Some(1));
    // Another list's key for the same track is a different hover:
    // exiting with it never clears the armed one.
    let _ = s.update(Message::TrackHover(Some(track_hover_key("more", "m2"))));
    assert_eq!(s.hovered_track.as_deref(), Some("more:m2"));
    // ...and it never derives the detail index either.
    assert!(s.pl_hover.is_none());
    let _ = s.update(Message::TrackExit(track_hover_key("playlist", "m2")));
    assert_eq!(s.hovered_track.as_deref(), Some("more:m2"));
    let _ = s.update(Message::TrackExit(track_hover_key("more", "m2")));
    assert!(s.hovered_track.is_none());
}

#[test]
fn playlist_crud() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    assert_eq!(s.user_playlists.len(), 1);
    let pid = s.user_playlists[0].id.clone();
    assert_eq!(s.user_playlists[0].title, "Gym");
    // Empty names are rejected.
    let _ = s.update(Message::CreatePlaylist("   ".into()));
    assert_eq!(s.user_playlists.len(), 1);
    // Add + dedupe + unknown track.
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: pid.clone(),
        track_id: "m1".into(),
    });
    assert_eq!(s.user_playlists[0].tracks.len(), 1);
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: pid.clone(),
        track_id: "m1".into(),
    });
    assert_eq!(s.user_playlists[0].tracks.len(), 1);
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: pid.clone(),
        track_id: "nope".into(),
    });
    assert_eq!(s.user_playlists[0].tracks.len(), 1);
    // Unknown playlists are rejected.
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: "nope".into(),
        track_id: "m1".into(),
    });
    assert_eq!(s.user_playlists[0].tracks.len(), 1);
    // Remove + delete.
    let _ = s.update(Message::RemoveFromPlaylist {
        playlist_id: pid.clone(),
        track_id: "m1".into(),
    });
    assert!(s.user_playlists[0].tracks.is_empty());
    let _ = s.update(Message::OpenPlaylist(pid.clone()));
    let _ = s.update(Message::DeletePlaylist(pid.clone()));
    assert!(s.user_playlists.is_empty());
    assert_eq!(s.route, Route::Home);
    // Deleting an unknown playlist is a no-op with a message.
    let _ = s.update(Message::DeletePlaylist("nope".into()));
    assert!(s.user_playlists.is_empty());
}

#[test]
fn save_dialog_opens_from_the_song_menu_and_esc_closes_it() {
    use crate::save_to_playlist::{SaveMsg, SaveTarget};
    let mut s = test_state();
    let _ = s.update(Message::OpenContext("m1".into()));
    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Song("m1".into()))));
    // The menu closes behind the dialog.
    assert!(s.context_menu.is_none());
    assert_eq!(s.save.open, Some(SaveTarget::Song("m1".into())));
    assert!(s.modal_open());
    let _ = s.view();
    // Esc closes it and drops the filter.
    let _ = s.update(Message::Save(SaveMsg::Filter("gy".into())));
    let _ = s.update(Message::CloseContext);
    assert!(s.save.open.is_none());
    assert!(s.save.filter.is_empty());
    assert!(!s.modal_open());
}

#[test]
fn save_dialog_top_right_x_closes_it() {
    use crate::save_to_playlist::{SaveMsg, SaveTarget, SAVE_CLOSE_ID};
    let mut s = test_state();
    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Song("m1".into()))));
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(1280.0, 800.0),
        s.view(),
    );
    // No footer button any more: the X is the one close control.
    assert!(sim.find("Done").is_err());
    let _ = sim.click(iced::widget::Id::new(SAVE_CLOSE_ID));
    for m in sim.into_messages() {
        let _ = s.update(m);
    }
    assert!(s.save.open.is_none());
    assert!(!s.modal_open());
}

#[test]
fn save_dialog_filters_adds_and_removes_while_open() {
    use crate::save_to_playlist::{SaveMsg, SaveTarget};
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let _ = s.update(Message::CreatePlaylist("Road trip".into()));
    let gym = s
        .user_playlists
        .iter()
        .find(|p| p.title == "Gym")
        .unwrap()
        .id
        .clone();
    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Song("m1".into()))));
    // Favorites leads, then every playlist; nothing saved yet.
    let titles: Vec<String> = s.save_rows().into_iter().map(|r| r.title).collect();
    assert_eq!(titles[0], "Favorites");
    assert!(titles.contains(&"Gym".to_string()) && titles.contains(&"Road trip".to_string()));
    assert!(s.save_rows().iter().all(|r| !r.has));
    // Case-insensitive title filter.
    let _ = s.update(Message::Save(SaveMsg::Filter("ROAD".into())));
    let titles: Vec<String> = s.save_rows().into_iter().map(|r| r.title).collect();
    assert_eq!(titles, vec!["Road trip".to_string()]);
    let _ = s.update(Message::Save(SaveMsg::Filter("zzz".into())));
    assert!(s.save_rows().is_empty());
    let _ = s.view();
    let _ = s.update(Message::Save(SaveMsg::Filter(String::new())));
    // Add: the row's button sends the existing message, the dialog
    // stays open for the next pick.
    let add = s.control_save_press("gym", true).unwrap();
    let _ = s.update(add);
    assert!(s.playlist_has(&gym, "m1"));
    assert!(s.save.open.is_some());
    assert!(s.save_rows().iter().any(|r| r.id == gym && r.has));
    assert!(s.control_save_press(&gym, true).is_err());
    let _ = s.view();
    // Remove flips it back.
    let remove = s.control_save_press(&gym, false).unwrap();
    let _ = s.update(remove);
    assert!(!s.playlist_has(&gym, "m1"));
    assert!(s.save.open.is_some());
    // Favorites maps to likes.
    let fav = s.control_save_press("Favorites", true).unwrap();
    let _ = s.update(fav);
    assert!(s.liked.contains("m1"));
}

#[test]
fn save_dialog_creates_a_playlist_holding_the_song() {
    use crate::save_to_playlist::{SaveMsg, SaveTarget};
    let mut s = test_state();
    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Song("m1".into()))));
    // The name field starts from the filter.
    let _ = s.update(Message::Save(SaveMsg::Filter("Gym".into())));
    let _ = s.update(Message::Save(SaveMsg::NewStart));
    assert_eq!(s.save.creating.as_deref(), Some("Gym"));
    let _ = s.view();
    // Esc closes the field first, the dialog stays.
    let _ = s.update(Message::CloseContext);
    assert!(s.save.creating.is_none());
    assert!(s.save.open.is_some());
    // A blank name creates nothing.
    let _ = s.update(Message::Save(SaveMsg::NewStart));
    let _ = s.update(Message::Save(SaveMsg::NewTitle("  ".into())));
    let _ = s.update(Message::Save(SaveMsg::NewSubmit));
    assert!(s.user_playlists.is_empty());
    let _ = s.update(Message::Save(SaveMsg::NewTitle("Gym mix".into())));
    let _ = s.update(Message::Save(SaveMsg::NewSubmit));
    let pl = s
        .user_playlists
        .iter()
        .find(|p| p.title == "Gym mix")
        .unwrap();
    let id = pl.id.clone();
    assert!(s.playlist_has(&id, "m1"));
    // The dialog stays open with the new row checked, field closed.
    assert!(s.save.open.is_some());
    assert!(s.save.creating.is_none());
    assert!(s.save.filter.is_empty());
    assert!(s.save_rows().iter().any(|r| r.id == id && r.has));
    let _ = s.view();
    // `ctl save-to new` takes the same path.
    let _ = s.update(Message::Save(SaveMsg::Create("Road".into())));
    let road = s.user_playlists.iter().find(|p| p.title == "Road").unwrap();
    assert!(road.tracks.iter().any(|t| t.id == "m1"));
}

#[test]
fn playlist_has_tracks_membership() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    assert!(!s.playlist_has(&pid, "m1"));
    assert!(!s.playlist_has("nope", "m1"));
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: pid.clone(),
        track_id: "m1".into(),
    });
    assert!(s.playlist_has(&pid, "m1"));
    assert!(!s.playlist_has(&pid, "m2"));
    // Menu stays open for multi-toggle.
    let _ = s.update(Message::OpenContext("m1".into()));
    let _ = s.update(Message::RemoveFromPlaylist {
        playlist_id: pid.clone(),
        track_id: "m1".into(),
    });
    assert!(!s.playlist_has(&pid, "m1"));
    assert!(s.context_menu.is_some());
}

#[test]
fn artwork_ext_sniffs_magic_bytes() {
    assert_eq!(artwork_ext(&[0xFF, 0xD8, 0xFF, 0x00]), "jpg");
    assert_eq!(artwork_ext(&[0x89, b'P', b'N', b'G', 0x0D]), "png");
    let mut webp = b"RIFF\x00\x00\x00\x00WEBP".to_vec();
    assert_eq!(artwork_ext(&webp), "webp");
    webp[11] = b'X';
    assert_eq!(artwork_ext(&webp), "jpg");
    assert_eq!(artwork_ext(b"GIF89a"), "gif");
    assert_eq!(artwork_ext(b""), "jpg");
    assert_eq!(artwork_ext(b"whatever"), "jpg");
}

#[test]
fn sanitize_filename_maps_like_the_lyrics_files() {
    assert_eq!(sanitize_filename("abcXYZ012"), "abcXYZ012");
    assert_eq!(sanitize_filename("a/b-c_d e"), "a_b_c_d_e");
    assert_eq!(sanitize_filename(""), "unknown");
    assert_eq!(lyrics_file_in("/tmp/x", "a/b"), "/tmp/x/a_b.json");
}

#[test]
fn radio_generation_is_deterministic() {
    let seq = radio_for("m3");
    assert_eq!(seq.len(), 5);
    assert_eq!(seq[0].id, "m3");
    let ids: Vec<&str> = seq.iter().map(|t| t.id.as_str()).collect();
    for want in ["m1", "m2", "m3", "m4", "m5"] {
        assert!(ids.contains(&want), "missing {want}");
    }
    // Unknown seed falls back to fixture order.
    let seq = radio_for("zzz");
    assert_eq!(seq[0].id, "m1");
    assert_eq!(seq.len(), 5);
}

#[test]
fn route_navigation() {
    let mut s = test_state();
    let _ = s.update(Message::OpenArtist("The Beatles".into()));
    assert_eq!(s.route, Route::Artist("The Beatles".into()));
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    let _ = s.update(Message::OpenPlaylist(pid.clone()));
    assert_eq!(s.route, Route::PlaylistDetail(pid));
    let _ = s.update(Message::OpenLyrics("m4".into()));
    assert_eq!(s.route, Route::Lyrics("m4".into()));
    // Starting a mix never leaves the current page.
    let _ = s.update(Message::StartRadio("m1".into()));
    assert_eq!(s.route, Route::Lyrics("m4".into()));
}

#[test]
fn play_all_shuffled_turns_on_shuffle_first() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("beatles".into()));
    let _ = s.update(Message::SearchCompleted {
        query: "beatles".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![
                mk_track("v1", "Yesterday", "The Beatles"),
                mk_track("v2", "Hey Jude", "The Beatles"),
            ],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    assert!(!s.queue.shuffle);
    let _ = s.update(Message::PlayAllShuffled);
    assert!(s.queue.shuffle);
    assert_eq!(s.queue.len(), 2);
}

#[test]
fn shuffle_play_starts_random_and_always_reshuffles() {
    let mut s = test_state();
    let ids: Vec<String> = (0..6).map(|i| format!("v{i}")).collect();
    s.results.tracks = ids
        .iter()
        .map(|id| mk_track(id, "Song", "Artist"))
        .collect();
    s.route = Route::Search;
    // Random first track: 20 plays never start on the same song.
    let mut firsts = std::collections::HashSet::new();
    for _ in 0..20 {
        let _ = s.update(Message::PlayAllShuffled);
        firsts.insert(s.queue.current().unwrap().id.clone());
    }
    assert!(firsts.len() > 1, "shuffle play should start anywhere");
    // Snapshot is the playlist order (toggle-off restores exactly it).
    let ordered: Vec<String> = ids.clone();
    assert_eq!(s.pre_shuffle, Some(ordered.clone()));
    assert!(s.queue.shuffle);
    let _ = s.update(Message::ToggleShuffle);
    assert!(!s.queue.shuffle);
    assert_eq!(
        s.queue
            .items()
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>(),
        ordered
    );
    // Shuffle-play while already on reshuffles (no early-return).
    let _ = s.update(Message::PlayAllShuffled);
    assert!(s.queue.shuffle);
    assert_eq!(s.pre_shuffle, Some(ordered));
    // The fetch targets the shuffled head, never the pre-shuffle
    // first song (a stale fetch would drop and play nothing).
    let head = s.queue.current().unwrap().id.clone();
    assert_eq!(s.loading_track.as_deref(), Some(head.as_str()));
}

#[test]
fn playlist_click_plays_from_clicked_row() {
    let mut s = test_state();
    let tracks: Vec<Track> = (0..4)
        .map(|i| mk_track(&format!("t{i}"), "Song", "Artist"))
        .collect();
    s.user_playlists.push(Playlist {
        id: "u1".into(),
        title: "Gym".into(),
        tracks: tracks.clone(),
    });
    let _ = s.update(Message::PlayPlaylistAt {
        playlist_id: "u1".into(),
        index: 2,
        track_id: "t2".into(),
    });
    // The whole playlist replaces the queue; playback starts at the
    // clicked song with the earlier songs behind it.
    assert_eq!(
        s.queue
            .items()
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>(),
        vec!["t0", "t1", "t2", "t3"]
    );
    assert_eq!(s.queue.position(), Some(2));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("t2"));
    assert_eq!(s.loading_track.as_deref(), Some("t2"));
    // Detail page renders the new rows with no panic.
    s.route = Route::PlaylistDetail("u1".into());
    let _ = s.view();
    // Past-the-end index reports honestly with no queue change.
    let _ = s.update(Message::PlayPlaylistAt {
        playlist_id: "u1".into(),
        index: 9,
        track_id: "missing".into(),
    });
    assert_eq!(s.queue.len(), 4);
    assert!(s.status.contains("nothing to play"));
    // Unknown playlist reports honestly too.
    let _ = s.update(Message::PlayPlaylistAt {
        playlist_id: "nope".into(),
        index: 0,
        track_id: "t0".into(),
    });
    assert!(s.status.contains("not found"));
}

#[test]
fn playlist_search_click_queues_the_full_playlist() {
    let mut s = test_state();
    let tracks: Vec<Track> = ["Alpha", "Bravo", "Charlie", "Delta"]
        .iter()
        .enumerate()
        .map(|(i, title)| mk_track(&format!("t{i}"), title, "Artist"))
        .collect();
    s.user_playlists.push(Playlist {
        id: "u1".into(),
        title: "Gym".into(),
        tracks,
    });
    s.navigate(Route::PlaylistDetail("u1".into()));
    let _ = s.update(Message::PlaylistFilterChanged("charl".into()));
    // Filtered page renders (match and no-match) with no panic.
    let _ = s.view();
    // A click in the filtered view queues as if there were no search:
    // the full list, starting at the clicked song.
    let _ = s.update(Message::PlayPlaylistAt {
        playlist_id: "u1".into(),
        index: 2,
        track_id: "t2".into(),
    });
    assert_eq!(
        s.queue
            .items()
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>(),
        vec!["t0", "t1", "t2", "t3"]
    );
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("t2"));
    let _ = s.update(Message::PlaylistFilterChanged("zzz".into()));
    let _ = s.view();
    // Leaving the page drops the search text.
    s.navigate(Route::History);
    assert!(s.playlist_filter.is_empty());
    s.playlist_filter = "x".into();
    s.go_back();
    assert!(s.playlist_filter.is_empty());
}

/// Songs added in the same second (YouTube Music bulk adds share one
/// add time) keep their manual order in both directions, like the
/// website does.
#[test]
fn playlist_sort_ties_keep_manual_order() {
    let mut s = test_state();
    let tracks: Vec<Track> = ["a", "b", "c"]
        .iter()
        .map(|id| mk_track(id, id, "Someone"))
        .collect();
    s.user_playlists.push(Playlist {
        id: "u1".into(),
        title: "Bulk".into(),
        tracks,
    });
    s.playlist_added.insert(
        "u1".into(),
        [
            ("a".to_string(), vec![100]),
            ("b".to_string(), vec![100]),
            ("c".to_string(), vec![50]),
        ]
        .into_iter()
        .collect(),
    );
    let p = s.find_playlist("u1").expect("playlist");
    let ids = |v: Vec<Track>| v.into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::NewestFirst)),
        vec!["a", "b", "c"]
    );
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::OldestFirst)),
        vec!["c", "a", "b"]
    );
}

/// A song listed twice sorts each copy by its own add date (YouTube
/// Music keeps one per row), not both by the first copy's.
#[test]
fn playlist_sort_places_each_copy_of_a_repeated_song() {
    let mut s = test_state();
    let tracks: Vec<Track> = ["new", "dup", "mid", "dup"]
        .iter()
        .map(|id| mk_track(id, id, "Artist"))
        .collect();
    s.user_playlists.push(Playlist {
        id: "u1".into(),
        title: "Rock".into(),
        tracks,
    });
    s.playlist_added.insert(
        "u1".into(),
        [
            ("new".to_string(), vec![400]),
            ("dup".to_string(), vec![300, 100]),
            ("mid".to_string(), vec![200]),
        ]
        .into_iter()
        .collect(),
    );
    let p = s.find_playlist("u1").expect("playlist");
    let ids = |v: Vec<Track>| v.into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::OldestFirst)),
        vec!["dup", "mid", "dup", "new"]
    );
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::NewestFirst)),
        vec!["new", "dup", "mid", "dup"]
    );
    // Oldest first shows the second stored copy (added at 100) on top:
    // its menu names that copy, never the first one.
    assert_eq!(
        s.playlist_display_rows(&p, PlaylistSort::OldestFirst),
        vec![3, 2, 1, 0]
    );
    s.persist_playlist_sort("u1", PlaylistSort::OldestFirst);
    assert_eq!(s.playlist_entry_at("u1", 0).map(|e| e.occurrence), Some(1));
    assert_eq!(s.playlist_entry_at("u1", 2).map(|e| e.occurrence), Some(0));
}

#[test]
fn playlist_sort_orders_tracks_all_picks() {
    let mut s = test_state();
    let mut t1 = mk_track("t1", "Banana", "Zebra");
    t1.album = Some("Zulu".into());
    let mut t2 = mk_track("t2", "Apple", "Alpha");
    t2.album = Some("Alpha".into());
    let mut t3 = mk_track("t3", "Cherry", "Mike");
    t3.album = Some("Mike".into());
    for t in [&t1, &t2, &t3] {
        s.catalog.insert(t.id.clone(), t.clone());
    }
    s.user_playlists.push(Playlist {
        id: "u1".into(),
        title: "Gym".into(),
        tracks: vec![t1.clone(), t2.clone(), t3.clone()],
    });
    s.playlist_added.insert(
        "u1".into(),
        [
            ("t1".to_string(), vec![10]),
            ("t2".to_string(), vec![20]),
            ("t3".to_string(), vec![30]),
        ]
        .into_iter()
        .collect(),
    );
    let p = s.find_playlist("u1").expect("playlist");
    let ids = |v: Vec<Track>| v.into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::Manual)),
        vec!["t1", "t2", "t3"]
    );
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::OldestFirst)),
        vec!["t1", "t2", "t3"]
    );
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::NewestFirst)),
        vec!["t3", "t2", "t1"]
    );
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::Title)),
        vec!["t2", "t1", "t3"]
    );
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::Artist)),
        vec!["t2", "t3", "t1"]
    );
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::Album)),
        vec!["t2", "t3", "t1"]
    );
    s.like_id("t3");
    assert_eq!(
        ids(s.playlist_ordered_tracks_with(&p, PlaylistSort::LikedFirst)),
        vec!["t3", "t2", "t1"]
    );
    // Detail page renders every pick with no panic (picker + rows).
    s.route = Route::PlaylistDetail("u1".into());
    for sort in PlaylistSort::ALL {
        s.playlist_sorts.insert("u1".into(), sort);
        let _ = s.view();
    }
}

#[test]
fn playlist_sort_pick_persists_and_play_follows_it() {
    let mut s = test_state();
    let t1 = mk_track("t1", "Banana", "Zebra");
    let t2 = mk_track("t2", "Apple", "Alpha");
    for t in [&t1, &t2] {
        s.catalog.insert(t.id.clone(), t.clone());
    }
    s.user_playlists.push(Playlist {
        id: "u1".into(),
        title: "Gym".into(),
        tracks: vec![t1.clone(), t2.clone()],
    });
    s.playlist_added.insert(
        "u1".into(),
        [("t1".to_string(), vec![1]), ("t2".to_string(), vec![2])]
            .into_iter()
            .collect(),
    );
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: "u1".into(),
        sort: PlaylistSort::Title,
    });
    assert_eq!(s.playlist_sort_cached("u1"), PlaylistSort::Title);
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(
        store.get_pref(&AppState::playlist_sort_key("u1")).unwrap(),
        Some("title".to_string())
    );
    s.route = Route::PlaylistDetail("u1".into());
    let _ = s.update(Message::PlayAll);
    assert_eq!(
        s.queue
            .items()
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec!["t2", "t1"]
    );
    let _ = s.update(Message::PlayPlaylistAt {
        playlist_id: "u1".into(),
        index: 1,
        track_id: "t1".into(),
    });
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("t1"));
}

#[test]
fn playlist_sort_menu_opens_picks_and_dismisses() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let sort = || SelectMenu::Sort("u1".into());
    // Opens like the other menus, closing them.
    let _ = s.update(Message::OpenPlaylistMenu("u1".into()));
    let _ = s.update(Message::OpenSelectMenu(sort()));
    assert_eq!(s.sort_menu, Some(sort()));
    assert!(s.pl_menu.is_none());
    // A pick persists and closes the menu.
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: "u1".into(),
        sort: PlaylistSort::Artist,
    });
    assert_eq!(s.playlist_sort_cached("u1"), PlaylistSort::Artist);
    assert!(s.sort_menu.is_none());
    // Esc closes an open sort menu.
    let _ = s.update(Message::OpenSelectMenu(sort()));
    assert!(s.sort_menu.is_some());
    let _ = s.update(Message::CloseContext);
    assert!(s.sort_menu.is_none());
    // An open sort menu freezes row hovers like the other menus.
    let _ = s.update(Message::OpenSelectMenu(sort()));
    let _ = s.update(Message::TrackHover(Some("t0".into())));
    assert!(s.hovered_track.is_none());
    assert!(s.pl_hover.is_none());
}

#[test]
fn settings_select_menus_open_pick_and_dismiss() {
    let mut s = test_state();
    for kind in [SelectMenu::Language, SelectMenu::FontFamily] {
        let _ = s.update(Message::OpenPlaylistMenu("x".into()));
        let _ = s.update(Message::OpenSelectMenu(kind.clone()));
        assert_eq!(s.sort_menu, Some(kind.clone()));
        assert!(s.pl_menu.is_none());
        let _ = s.update(Message::CloseContext);
        assert!(s.sort_menu.is_none());
    }
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::Language));
    let _ = s.update(Message::LanguageChanged(Language::parse("Español")));
    assert_eq!(s.language, Language::Spanish);
    assert!(s.sort_menu.is_none());
}

#[test]
fn playlist_manual_drag_never_shifts_the_rows_below() {
    let mut s = test_state();
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    let ids = ["t0", "t1", "t2", "t3"];
    for id in ids {
        let t = mk_track(id, &format!("Song {id}"), "A");
        s.catalog.insert(t.id.clone(), t);
    }
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = "u1".to_string();
    for tid in ids {
        let _ = s.update(Message::AddToPlaylist {
            playlist_id: pid.clone(),
            track_id: tid.into(),
        });
    }
    let _ = s.update(Message::OpenPlaylist(pid.clone()));
    let y = |s: &AppState| {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        sim.find("Song t3").expect("last row").bounds().y
    };
    let rest = y(&s);
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 0,
    });
    // Live over its own spot, then further down: the gap takes the held
    // row's place, rows keep their height (row halves, no lanes).
    for slot in [0, 2] {
        let _ = s.update(Message::PlDragSlot(slot));
        let live = y(&s);
        assert!((live - rest).abs() < 0.5, "slot {slot}: {rest} -> {live}");
    }
}

#[test]
fn playlist_manual_drag_reorders_and_persists() {
    let mut s = test_state();
    for t in ["t0", "t1", "t2"].iter().map(|id| mk_track(id, id, "A")) {
        s.catalog.insert(t.id.clone(), t.clone());
    }
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = "u1".to_string();
    for tid in ["t0", "t1", "t2"] {
        let _ = s.update(Message::AddToPlaylist {
            playlist_id: pid.clone(),
            track_id: tid.into(),
        });
    }
    assert_eq!(s.playlist_sort_cached(&pid), PlaylistSort::Manual);
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 0,
    });
    let _ = s.update(Message::PlDragSlot(3));
    let _ = s.update(Message::DragEnd);
    assert!(s.status.contains("reordered"));
    assert_eq!(
        s.find_playlist(&pid)
            .unwrap()
            .tracks
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec!["t1", "t2", "t0"]
    );
    let store = LibraryStore::open(&s.library_path).unwrap();
    let stored = store.user_playlists().unwrap();
    let stored_ids = stored
        .iter()
        .find(|p| p.id == pid)
        .unwrap()
        .tracks
        .iter()
        .map(|t| t.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(stored_ids, vec!["t1", "t2", "t0"]);
    let added = store.playlist_added_map(&pid).unwrap();
    assert!(added["t0"] < added["t1"] && added["t1"] < added["t2"]);
    let p = s.find_playlist(&pid).unwrap();
    let oldest = s.playlist_ordered_tracks_with(&p, PlaylistSort::OldestFirst);
    assert_eq!(oldest.first().map(|t| t.id.as_str()), Some("t0"));
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: pid.clone(),
        sort: PlaylistSort::Title,
    });
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 0,
    });
    assert!(s.pl_drag.is_none());
}

/// Reordering a YouTube Music playlist queues an `order` push (so a
/// sync cannot undo it before it lands); only a push of the current
/// order clears it, a stale one keeps it queued.
#[cfg(feature = "innertube")]
#[test]
fn server_playlist_drag_queues_an_order_push() {
    let mut s = test_state();
    let pid = "PLorder123".to_string();
    let tracks: Vec<Track> = ["t0", "t1", "t2"]
        .iter()
        .map(|id| mk_track(id, id, "A"))
        .collect();
    LibraryStore::open(&s.library_path)
        .unwrap()
        .sync_server_playlist(&pid, "Road", &tracks)
        .unwrap();
    s.user_playlists.push(Playlist {
        id: pid.clone(),
        title: "Road".into(),
        tracks,
    });
    s.refresh_playlist_added(&pid);
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 0,
    });
    let _ = s.update(Message::PlDragSlot(3));
    let _ = s.update(Message::DragEnd);
    assert!(s.has_pending_op("order", Some(&pid), None));
    assert!(
        s.playlist_has_pending(&pid),
        "sync must keep the local order"
    );
    let synced = |order: &[&str]| Message::ServerPlaylistSynced {
        detail: String::new(),
        op: PlaylistSyncOp::Order {
            playlist_id: pid.clone(),
            order: order.iter().map(|id| id.to_string()).collect(),
        },
        result: Ok(()),
    };
    let _ = s.update(synced(&["t0", "t1", "t2"]));
    assert!(s.has_pending_op("order", Some(&pid), None), "stale push");
    let _ = s.update(synced(&["t1", "t2", "t0"]));
    assert!(!s.has_pending_op("order", Some(&pid), None));
}

#[test]
fn playlist_manual_drag_needs_a_move_and_ignores_action_presses() {
    let mut s = test_state();
    for t in ["t0", "t1", "t2"].iter().map(|id| mk_track(id, id, "A")) {
        s.catalog.insert(t.id.clone(), t.clone());
    }
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = "u1".to_string();
    for tid in ["t0", "t1", "t2"] {
        let _ = s.update(Message::AddToPlaylist {
            playlist_id: pid.clone(),
            track_id: tid.into(),
        });
    }
    let order_of = |s: &AppState| {
        s.find_playlist(&pid)
            .unwrap()
            .tracks
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>()
    };
    // Presses on the heart/ellipsis never arm (slipping off an action
    // must not become a reorder).
    let _ = s.update(Message::PlActionHover(Some(0)));
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 0,
    });
    assert!(s.pl_drag.is_none());
    let _ = s.update(Message::PlActionExit(0));
    // A press released with no move never reorders (no slot latched,
    // drag never went live): the row click just plays instead.
    let before = order_of(&s);
    s.route = Route::PlaylistDetail(pid.clone());
    let _ = s.update(Message::TrackHover(Some(track_hover_key("playlist", "t0"))));
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 0,
    });
    assert!(s.pl_drag.is_some());
    assert!(!s.pl_drag.is_some_and(|d| d.live));
    let _ = s.update(Message::DragEnd);
    assert_eq!(order_of(&s), before);
    assert!(!s.status.contains("reordered"));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("t0"));
}

#[test]
fn playlist_manual_click_queues_the_whole_playlist() {
    let mut s = test_state();
    for t in ["t0", "t1", "t2", "t3"]
        .iter()
        .map(|id| mk_track(id, id, "A"))
    {
        s.catalog.insert(t.id.clone(), t.clone());
    }
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = "u1".to_string();
    for tid in ["t0", "t1", "t2", "t3"] {
        let _ = s.update(Message::AddToPlaylist {
            playlist_id: pid.clone(),
            track_id: tid.into(),
        });
    }
    assert_eq!(s.playlist_sort_cached(&pid), PlaylistSort::Manual);
    s.route = Route::PlaylistDetail(pid.clone());
    // A clean press/release on the third row (Manual sort's own click
    // path) queues the whole playlist and starts at the clicked song.
    let _ = s.update(Message::TrackHover(Some(track_hover_key("playlist", "t2"))));
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 2,
    });
    let _ = s.update(Message::DragEnd);
    assert_eq!(
        s.queue
            .items()
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec!["t0", "t1", "t2", "t3"]
    );
    assert_eq!(s.queue.position(), Some(2));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("t2"));
}

#[test]
fn bulk_queue_caches_everything_in_one_shot() {
    let mut s = test_state();
    let tracks: Vec<Track> = (0..250)
        .map(|i| mk_track(&format!("v{i}"), "Song", "Artist"))
        .collect();
    let start = std::time::Instant::now();
    let _ = s.queue_many(tracks, "Probe");
    assert!(
        start.elapsed().as_secs() < 10,
        "bulk queue must never stall the GUI thread"
    );
    assert_eq!(s.queue.len(), 250);
    let store = LibraryStore::open(&s.library_path).unwrap();
    let cached = store.all_cached_tracks().unwrap();
    assert!(cached.iter().any(|t| t.id == "v0"));
    assert!(cached.iter().any(|t| t.id == "v249"));
}

#[test]
fn hero_shuffle_plays_known_tracks_shuffled() {
    #[allow(unused_imports)]
    use yutu_core::{Album, Artist};
    let mut s = test_state();
    assert!(!s.queue.shuffle);
    // Artist hero shuffle: all known catalog tracks, shuffle on.
    let _ = s.update(Message::PlayArtistShuffled("The Beatles".into()));
    assert!(s.queue.shuffle);
    assert_eq!(s.queue.len(), 5);
    // Album hero shuffle by title: the Abbey Road tracks.
    let _ = s.update(Message::PlayAlbumShuffled("Abbey Road".into()));
    assert!(s.queue.shuffle);
    assert_eq!(s.queue.len(), 3);
    // Unknown names report honestly with no queue change.
    let _ = s.update(Message::PlayArtistShuffled("Nobody".into()));
    assert_eq!(s.queue.len(), 3);
    assert!(s.status.contains("nothing to play"));
    // Heroes render their actions with no panic.
    s.search_query = "beatles".into();
    s.results = SearchResults {
        tracks: vec![mk_track("v1", "Yesterday", "The Beatles")],
        albums: vec![Album {
            id: "a1".into(),
            title: "Abbey Road".into(),
            artist: "The Beatles".into(),
            year: Some(1969),
            thumbnail_url: None,
        }],
        artists: vec![Artist {
            id: "r1".into(),
            name: "The Beatles".into(),
            thumbnail_url: None,
        }],
        playlists: vec![PlaylistHit {
            id: "PL1".into(),
            title: "Beatles Mix".into(),
            author: "Fan".into(),
            detail: "25 songs".into(),
            thumbnail_url: None,
        }],
        ..Default::default()
    };
    let _ = s.view();
    let album = s.results.albums[0].clone();
    let _ = s.search_hero(&SearchHit::Album(&album));
    let _ = s.search_hero_tall(&SearchHit::Album(&album), SEARCH_TOP_MAX_W);
    let artist = s.results.artists[0].clone();
    let _ = s.search_hero(&SearchHit::Artist(&artist));
    let _ = s.search_hero_tall(&SearchHit::Artist(&artist), SEARCH_TOP_MAX_W);
    let playlist = s.results.playlists[0].clone();
    let _ = s.search_hero(&SearchHit::Playlist(&playlist));
    let _ = s.search_hero_tall(&SearchHit::Playlist(&playlist), SEARCH_TOP_MAX_W);
    let _ = s.search_playlist_row(&playlist);
    let _ = s.update(Message::SetSearchFilter(SearchFilter::Playlists));
    let _ = s.view();
}

#[test]
fn search_playlist_ready_queues_or_reports() {
    let mut s = test_state();
    // Success queues the fetched tracks from a fresh context.
    let _ = s.update(Message::SearchPlaylistReady {
        id: "PL1".into(),
        label: "Beatles Mix".into(),
        shuffle: false,
        result: Ok(vec![
            mk_track("v1", "Yesterday", "The Beatles"),
            mk_track("v2", "Hey Jude", "The Beatles"),
        ]),
    });
    assert_eq!(s.queue.len(), 2);
    assert!(!s.queue.shuffle);
    // Shuffle variant turns shuffle on.
    let _ = s.update(Message::SearchPlaylistReady {
        id: "PL1".into(),
        label: "Beatles Mix".into(),
        shuffle: true,
        result: Ok(vec![mk_track("v1", "Yesterday", "The Beatles")]),
    });
    assert!(s.queue.shuffle);
    assert_eq!(s.queue.len(), 1);
    // Failures report honestly with no queue change.
    let _ = s.update(Message::SearchPlaylistReady {
        id: "PL1".into(),
        label: "Beatles Mix".into(),
        shuffle: false,
        result: Err("offline".into()),
    });
    assert_eq!(s.queue.len(), 1);
    assert!(s.status.contains("offline"));
    // Play actions label known playlists and fire without panic.
    s.results.playlists.push(PlaylistHit {
        id: "PL9".into(),
        title: "Beatles Mix".into(),
        author: "Fan".into(),
        detail: "25 songs".into(),
        thumbnail_url: None,
    });
    assert_eq!(s.search_playlist_label("PL9"), "Beatles Mix");
    assert_eq!(s.search_playlist_label("unknown"), "unknown");
    let _ = s.update(Message::PlaySearchPlaylist("PL9".into()));
    let _ = s.update(Message::PlaySearchPlaylistShuffled("PL9".into()));
}

#[test]
fn own_playlist_found_elsewhere_opens_its_library_page() {
    let mut s = test_state();
    s.user_playlists.push(yutu_core::Playlist {
        id: "PLmine123".into(),
        title: "Rocksito".into(),
        tracks: vec![mk_track("m1", "Song", "Someone")],
    });
    // Search hit or pasted link, either id form: the editable page.
    let _ = s.update(Message::OpenSearchPlaylist("PLmine123".into()));
    assert_eq!(s.route, Route::PlaylistDetail("PLmine123".into()));
    s.route = Route::Home;
    let _ = s.update(Message::OpenSearchPlaylist("VLPLmine123".into()));
    assert_eq!(s.route, Route::PlaylistDetail("PLmine123".into()));
    // Liked Music is the Favorites page.
    let _ = s.update(Message::OpenSearchPlaylist("VLLM".into()));
    assert_eq!(
        s.route,
        Route::PlaylistDetail(AppState::FAVORITES_ID.into())
    );
    // Someone else's playlist stays read-only.
    let _ = s.update(Message::OpenSearchPlaylist("PLtheirs456".into()));
    assert_eq!(s.route, Route::RemotePlaylist("PLtheirs456".into()));
}

#[test]
fn remote_playlist_header_shows_hours_and_minutes() {
    let mut s = test_state();
    let _ = s.update(Message::OpenSearchPlaylist("PLlong".into()));
    let mut long = mk_track("l1", "Long", "Someone");
    long.duration_secs = 2 * 3600 + 5 * 60;
    let _ = s.update(Message::RemotePlaylistLoaded {
        id: "PLlong".into(),
        result: Ok(vec![long]),
    });
    let total: u32 = s
        .remote_playlist_tracks("PLlong")
        .iter()
        .map(|t| s.track_secs(t))
        .sum();
    assert_eq!(fmt_total(u64::from(total)), "2 h 5 min");
    let _ = s.view();
}

#[test]
fn search_playlist_opens_its_page_instead_of_playing() {
    let mut s = test_state();
    s.results.playlists.push(PlaylistHit {
        id: "PL7".into(),
        title: "Queen Mix".into(),
        author: "Fan".into(),
        detail: "3 songs".into(),
        thumbnail_url: None,
    });
    // Opening routes to the page and never touches playback.
    let _ = s.update(Message::OpenSearchPlaylist("PL7".into()));
    assert_eq!(s.route, Route::RemotePlaylist("PL7".into()));
    assert!(s.queue.is_empty());
    let _ = s.view();
    // Metadata survives a later search replacing the results.
    s.results.playlists.clear();
    assert_eq!(s.search_playlist_label("PL7"), "Queen Mix");
    // Tracks land in server order and render.
    let _ = s.update(Message::RemotePlaylistLoaded {
        id: "PL7".into(),
        result: Ok(vec![
            mk_track("q1", "Bohemian Rhapsody", "Queen"),
            mk_track("q2", "Somebody to Love", "Queen"),
            mk_track("q3", "Killer Queen", "Queen"),
        ]),
    });
    let ids: Vec<String> = s
        .remote_playlist_tracks("PL7")
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, ["q1", "q2", "q3"]);
    assert!(s.queue.is_empty());
    let _ = s.view();
    // Row click queues the whole playlist and starts at that song.
    let _ = s.update(RowPlay::RemotePlaylistAt("PL7".into()).message("q2", 2));
    let queued: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(queued, ["q1", "q2", "q3"]);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("q2"));
    // Play pill reuses the fetched list (whole playlist, no refetch).
    let _ = s.update(Message::PlaySearchPlaylist("PL7".into()));
    assert_eq!(s.queue.len(), 3);
}

#[test]
fn remote_playlist_failure_reports_on_its_page() {
    let mut s = test_state();
    let _ = s.update(Message::OpenSearchPlaylist("PLx".into()));
    s.remote_playlist_loading = Some("PLx".into());
    let _ = s.update(Message::RemotePlaylistLoaded {
        id: "PLx".into(),
        result: Err("offline".into()),
    });
    assert!(s.remote_playlist_loading.is_none());
    assert!(s.language.is_failure_line(&s.status));
    let _ = s.view();
}

#[test]
fn artist_album_sub_skips_empty_parts() {
    assert_eq!(
        AppState::artist_album_sub("Queen", Some("A Night At The Opera")),
        "Queen · A Night At The Opera"
    );
    assert_eq!(AppState::artist_album_sub("Queen", None), "Queen");
    assert_eq!(AppState::artist_album_sub("Queen", Some("  ")), "Queen");
    assert_eq!(AppState::artist_album_sub("", Some("Jazz")), "Jazz");
    assert_eq!(AppState::artist_album_sub("", None), "");
}

#[test]
fn artist_show_more_opens_own_page_and_back_returns() {
    let mut s = test_state();
    s.page_artists.push(Artist {
        id: "UCx".into(),
        name: "Queen".into(),
        thumbnail_url: None,
    });
    let _ = s.update(Message::OpenArtist("UCx".into()));
    // The full list (and the server's song count) starts loading with
    // the artist page, so "Show all" usually opens at once.
    #[cfg(feature = "innertube")]
    assert_eq!(s.artist_full_loading.as_deref(), Some("UCx"));
    // "Show all" opens a separate page (the artist page never grows,
    // so its shelves stay put); back returns to the artist.
    let _ = s.update(Message::OpenArtistSongs("UCx".into()));
    assert_eq!(s.route, Route::ArtistSongs("UCx".into()));
    assert_eq!(
        control::route_word(&s.route),
        "artist-songs:UCx".to_string()
    );
    let _ = s.view();
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Artist("UCx".into()));
}

#[test]
fn artist_page_popular_stays_at_five_rows() {
    let mut s = test_state();
    s.page_artists.push(Artist {
        id: "UCq".into(),
        name: "Queen".into(),
        thumbnail_url: None,
    });
    let full: Vec<Track> = (0..9)
        .map(|i| mk_track(&format!("v{i}"), &format!("Song {i}"), "Queen"))
        .collect();
    s.artist_full_loading = Some("UCq".into());
    let _ = s.update(Message::ArtistFullLoaded {
        channel_id: "UCq".into(),
        result: Ok(yutu_core::ArtistSongList {
            tracks: full,
            total: Some(12),
        }),
    });
    let _ = s.update(Message::OpenArtist("UCq".into()));
    let size = iced::Size::new(1280.0, 800.0);
    {
        // The artist page renders the head only, never all 9 rows.
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Song 4").is_ok());
        assert!(sim.find("Song 5").is_err());
        // The header states the server's song count, not the local
        // catalog's (no albums count: the server gives none).
        assert!(sim.find("12 songs · 30 min").is_ok());
        let _ = sim.click("Show all");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::OpenArtistSongs(id) if id == "UCq")),
            "{msgs:?}"
        );
    }
    // The songs page lists every song.
    let _ = s.update(Message::OpenArtistSongs("UCq".into()));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    assert!(sim.find("Song 8").is_ok());
    // Same server count on the songs page header.
    assert!(sim.find("12 songs · 30 min").is_ok());
}

#[test]
fn row_play_maps_rows_to_messages() {
    // 1-based row numbers become 0-based suffix offsets.
    match RowPlay::Now.message("v1", 3) {
        Message::PlayNow(id) => assert_eq!(id, "v1"),
        _ => panic!("wrong message"),
    }
    match RowPlay::ArtistAt("UCq".into()).message("v1", 2) {
        Message::PlayArtistAt {
            artist_id,
            index,
            track_id,
        } => {
            assert_eq!(artist_id, "UCq");
            assert_eq!(index, 1);
            assert_eq!(track_id, "v1");
        }
        _ => panic!("wrong message"),
    }
    match RowPlay::AlbumAt("MPREa".into()).message("v1", 1) {
        Message::PlayAlbumAt {
            album_id,
            index,
            track_id,
        } => {
            assert_eq!(album_id, "MPREa");
            assert_eq!(index, 0);
            assert_eq!(track_id, "v1");
        }
        _ => panic!("wrong message"),
    }
}

#[test]
fn play_artist_at_queues_clicked_plus_suffix() {
    let mut s = test_state();
    for (i, title) in ["A Song", "B Song", "C Song"].iter().enumerate() {
        let mut t = mk_track(&format!("v{}", i + 1), title, "Queen");
        t.album = Some("Jazz".into());
        s.catalog.insert(t.id.clone(), t);
    }
    s.page_artists.push(Artist {
        id: "UCq".into(),
        name: "Queen".into(),
        thumbnail_url: None,
    });
    // Catalog fallback is alphabetical: skip(1) plays B, C.
    let _ = s.update(Message::PlayArtistAt {
        artist_id: "Queen".into(),
        index: 1,
        track_id: "v2".into(),
    });
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["v2", "v3"]);
    // Same-song no-op (app contract): clicking the live track's
    // own row never restarts audio (queue keeps its head).
    let _ = s.update(Message::PlayArtistAt {
        artist_id: "Queen".into(),
        index: 0,
        track_id: "v2".into(),
    });
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["v2", "v3"]);
    // A catalog insert between render and click (shifts the index)
    // still starts at the clicked id, not the shifted offset.
    let mut shifted = mk_track("v0", "0 Song", "Queen");
    shifted.album = Some("Jazz".into());
    s.catalog.insert(shifted.id.clone(), shifted);
    s.queue.clear();
    let _ = s.update(Message::PlayArtistAt {
        artist_id: "Queen".into(),
        index: 1,
        track_id: "v2".into(),
    });
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["v2", "v3"]);
    // Out of range with a missing id: status names it, queue kept.
    let _ = s.update(Message::PlayArtistAt {
        artist_id: "Queen".into(),
        index: 9,
        track_id: "gone".into(),
    });
    assert!(s.status.contains("nothing to play"), "{}", s.status);
    assert_eq!(s.queue.items().len(), 2);
}

#[test]
fn play_album_at_queues_whole_album_from_click() {
    let mut s = test_state();
    for (i, title) in ["A Song", "B Song", "C Song"].iter().enumerate() {
        let mut t = mk_track(&format!("v{}", i + 1), title, "Queen");
        t.album = Some("Jazz".into());
        s.catalog.insert(t.id.clone(), t);
    }
    let _ = s.update(Message::PlayAlbumAt {
        album_id: "Jazz".into(),
        index: 0,
        track_id: "v1".into(),
    });
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["v1", "v2", "v3"]);
    // A later row queues the whole album too: earlier songs sit
    // behind the clicked one (Prev reaches them), playback starts
    // at the click.
    s.queue.clear();
    let _ = s.update(Message::PlayAlbumAt {
        album_id: "Jazz".into(),
        index: 1,
        track_id: "v2".into(),
    });
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["v1", "v2", "v3"]);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("v2"));
}

#[test]
fn pick_helpers_match_exact_only() {
    let artists = vec![
        Artist {
            id: "UCq".into(),
            name: "Queen".into(),
            thumbnail_url: None,
        },
        Artist {
            id: "UCf".into(),
            name: "Queens of the Stone Age".into(),
            thumbnail_url: None,
        },
    ];
    assert_eq!(
        AppState::pick_artist_channel(&artists, "queen").as_deref(),
        Some("UCq")
    );
    assert_eq!(AppState::pick_artist_channel(&artists, "Que"), None);
    let albums = vec![
        Album {
            id: "MPREa".into(),
            title: "Greatest Hits".into(),
            artist: "Queen".into(),
            year: None,
            thumbnail_url: None,
        },
        Album {
            id: "MPREb".into(),
            title: "Greatest Hits".into(),
            artist: "ABBA".into(),
            year: None,
            thumbnail_url: None,
        },
    ];
    assert_eq!(
        AppState::pick_album_browse(&albums, "Greatest Hits", Some("ABBA")).as_deref(),
        Some("MPREb")
    );
    assert_eq!(
        AppState::pick_album_browse(&albums, "Greatest Hits", Some("Nobody")),
        None
    );
    assert_eq!(
        AppState::pick_album_browse(&albums, "Greatest Hits", None).as_deref(),
        Some("MPREa")
    );
    assert_eq!(AppState::pick_album_browse(&albums, "Unknown", None), None);
}

#[test]
fn album_resolve_accepts_the_owners_edition() {
    let album = |id: &str, title: &str, artist: &str| Album {
        id: id.into(),
        title: title.into(),
        artist: artist.into(),
        year: None,
        thumbnail_url: None,
    };
    // Live shape: the reissue leads, namesakes by others follow.
    let albums = vec![
        album(
            "MPREb_lp20",
            "Hybrid Theory (20th Anniversary Edition)",
            "Linkin Park",
        ),
        album(
            "MPREb_live",
            "Hybrid Theory Live Around the World",
            "Linkin Park",
        ),
        album("MPREb_other", "Hybrid Theory", "Unconscious Selection"),
    ];
    assert_eq!(
        AppState::pick_album_browse(&albums, "Hybrid Theory", Some("linkin park")).as_deref(),
        Some("MPREb_lp20")
    );
    // An exact title by the owner still wins over its edition.
    let mut with_exact = albums.clone();
    with_exact.push(album("MPREb_lp", "Hybrid Theory", "Linkin Park"));
    assert_eq!(
        AppState::pick_album_browse(&with_exact, "Hybrid Theory", Some("Linkin Park")).as_deref(),
        Some("MPREb_lp")
    );
    // Without an owner only exact titles count (case aside).
    assert_eq!(
        AppState::pick_album_browse(&albums, "hybrid theory", None).as_deref(),
        Some("MPREb_other")
    );
}

#[test]
fn artist_resolve_chains_into_top_fetch() {
    let mut s = test_state();
    s.artist_resolving = Some("Queen".into());
    let _ = s.update(Message::ArtistChannelResolved {
        route_id: "Queen".into(),
        name: "Queen".into(),
        result: Ok("UCq".into()),
    });
    assert_eq!(s.artist_resolving, None);
    assert_eq!(s.artist_alias.get("Queen").map(String::as_str), Some("UCq"));
    assert_eq!(s.artist_loading.as_deref(), Some("UCq"));
    // Failures name the failure only for the page still showing.
    s.route = Route::Artist("Queen".into());
    s.artist_resolving = Some("Queen".into());
    let _ = s.update(Message::ArtistChannelResolved {
        route_id: "Queen".into(),
        name: "Queen".into(),
        result: Err("offline".into()),
    });
    assert!(s.status.contains("failed"), "{}", s.status);
    s.status = "Ready.".into();
    s.route = Route::Home;
    s.artist_resolving = Some("Y".into());
    let _ = s.update(Message::ArtistChannelResolved {
        route_id: "Y".into(),
        name: "Y".into(),
        result: Err("offline".into()),
    });
    assert_eq!(s.status, "Ready.");
}

#[test]
fn album_resolve_chains_into_tracklist_fetch() {
    let mut s = test_state();
    s.album_resolving = Some("Test Album".into());
    let _ = s.update(Message::AlbumBrowseResolved {
        route_id: "Test Album".into(),
        title: "Test Album".into(),
        result: Ok("MPREt".into()),
    });
    assert_eq!(s.album_resolving, None);
    assert_eq!(
        s.album_alias.get("Test Album").map(String::as_str),
        Some("MPREt")
    );
    assert_eq!(s.album_loading.as_deref(), Some("MPREt"));
    // Failures name the failure only for the page still showing.
    s.route = Route::Album("Zed".into());
    s.album_resolving = Some("Zed".into());
    let _ = s.update(Message::AlbumBrowseResolved {
        route_id: "Zed".into(),
        title: "Zed".into(),
        result: Err("offline".into()),
    });
    assert!(s.status.contains("failed"), "{}", s.status);
    s.status = "Ready.".into();
    s.route = Route::Home;
    s.album_resolving = Some("Y".into());
    let _ = s.update(Message::AlbumBrowseResolved {
        route_id: "Y".into(),
        title: "Y".into(),
        result: Err("offline".into()),
    });
    assert_eq!(s.status, "Ready.");
}

#[test]
fn open_track_entries_funnel_to_detail_routes() {
    let mut s = test_state();
    let mut t = mk_track("v1", "Song", "Queen");
    t.album = Some("Test Album".into());
    s.catalog.insert("v1".into(), t);
    let _ = s.update(Message::OpenTrackArtist("v1".into()));
    assert!(matches!(s.route, Route::Artist(_)));
    let _ = s.update(Message::OpenTrackAlbum("v1".into()));
    assert!(matches!(s.route, Route::Album(_)));
}

#[test]
fn artist_full_arrival_replaces_head_and_marks_full() {
    let mut s = test_state();
    s.page_artists.push(Artist {
        id: "UCq".into(),
        name: "Queen".into(),
        thumbnail_url: None,
    });
    // Head fetch first (5-song typed shelf).
    let mut h1 = mk_track("v1", "One", "Queen");
    h1.plays = Some("1M plays".into());
    s.artist_loading = Some("UCq".into());
    let _ = s.update(Message::ArtistTopLoaded {
        channel_id: "UCq".into(),
        result: Ok(vec![h1]),
    });
    assert!(!s.artist_full.contains("UCq"));
    assert_eq!(s.artist_display_tracks("UCq").len(), 1);
    // Loading state renders the songs page with skeleton rows below
    // the head (no panic) before the full shelf lands.
    let _ = s.update(Message::OpenArtist("Queen".into()));
    let _ = s.update(Message::OpenArtistSongs("Queen".into()));
    assert_eq!(s.route, Route::ArtistSongs("Queen".into()));
    #[cfg(feature = "innertube")]
    assert_eq!(s.artist_full_loading.as_deref(), Some("UCq"));
    #[cfg(feature = "innertube")]
    assert!(s.skeleton_showing());
    s.artist_full_loading = Some("UCq".into());
    let _ = s.view();
    // The ticker runs for the fetch: the spinner turns one frame
    // per tick until the shelf lands.
    #[cfg(feature = "innertube")]
    {
        let f0 = s.spin_frame;
        let _ = s.update(Message::Animate);
        assert_eq!(s.spin_frame, f0 + 1);
    }
    // "Show all" fetch swaps in the full ranked shelf.
    let full: Vec<Track> = (0..8)
        .map(|i| {
            let mut t = mk_track(&format!("v{i}"), &format!("Song {i}"), "Queen");
            t.plays = Some("1M plays".into());
            t
        })
        .collect();
    let _ = s.update(Message::ArtistFullLoaded {
        channel_id: "UCq".into(),
        result: Ok(yutu_core::ArtistSongList {
            tracks: full,
            total: None,
        }),
    });
    assert_eq!(s.artist_full_loading, None);
    assert!(s.artist_full.contains("UCq"));
    let shown = s.artist_display_tracks("UCq");
    assert_eq!(shown.len(), 8);
    assert_eq!(shown[0].id, "v0");
    // A late head never clobbers the landed full shelf.
    let _ = s.update(Message::ArtistTopLoaded {
        channel_id: "UCq".into(),
        result: Ok(vec![mk_track("vX", "Late", "Queen")]),
    });
    assert_eq!(s.artist_display_tracks("UCq").len(), 8);
}

#[test]
fn capped_detail_insert_evicts_oldest_first() {
    use std::collections::HashMap;
    let mut map = HashMap::new();
    let mut order = Vec::new();
    for i in 0..70 {
        AppState::capped_detail_insert(
            &mut map,
            &mut order,
            format!("k{i}"),
            vec![format!("v{i}")],
        );
    }
    assert_eq!(map.len(), 64);
    assert!(!map.contains_key("k0"));
    assert!(map.contains_key("k69"));
    // Re-insert of a live key neither evicts nor grows the order.
    let evicted =
        AppState::capped_detail_insert(&mut map, &mut order, "k69".into(), vec!["v".into()]);
    assert_eq!(evicted, None);
    assert_eq!(map.len(), 64);
    assert_eq!(order.len(), 64);
}

#[test]
fn detail_pending_only_while_fetch_in_flight() {
    let mut s = test_state();
    // Nothing cached, nothing in flight: catalog paints, no loading
    // row (offline and failed fetches never set the markers).
    assert!(!s.artist_list_pending("UCx"));
    assert!(!s.album_list_pending("MPREx"));
    s.page_artists.push(Artist {
        id: "UCx".into(),
        name: "X".into(),
        thumbnail_url: None,
    });
    s.artist_loading = Some("UCx".into());
    assert!(s.artist_list_pending("UCx"));
    // Cached: never pending (instant live page, no flash).
    s.artist_top.insert("UCx".into(), vec!["v1".into()]);
    s.catalog.insert("v1".into(), mk_track("v1", "Song", "X"));
    assert!(!s.artist_list_pending("UCx"));
    // Resolving marker: pending even before the channel is known.
    s.artist_top.clear();
    s.artist_loading = None;
    s.artist_resolving = Some("X".into());
    assert!(s.artist_list_pending("X"));
    // Album mirror.
    s.page_albums.push(Album {
        id: "MPREx".into(),
        title: "A".into(),
        artist: "X".into(),
        year: None,
        thumbnail_url: None,
    });
    s.album_loading = Some("MPREx".into());
    assert!(s.album_list_pending("MPREx"));
    s.album_loading = None;
    s.album_resolving = Some("A".into());
    assert!(s.album_list_pending("A"));
}

#[test]
fn song_meta_combines_plays_and_duration() {
    // Popup idiom ("213M plays · 3:45"); raw All results carry
    // no durations, so a zero one leaves the bare count (never
    // "· 0:00"). Count-less rows keep the bare duration (blank
    // when zero).
    assert_eq!(song_meta(Some("213M plays"), 225), "213M plays · 3:45");
    assert_eq!(song_meta(Some("1B plays"), 0), "1B plays");
    assert_eq!(song_meta(None, 225), "3:45");
    assert_eq!(song_meta(None, 0), "");
    assert_eq!(song_meta(Some("  "), 225), "3:45");
}

#[test]
fn hero_song_subtitle_skips_empty_parts() {
    assert_eq!(
        AppState::hero_song_subtitle(false, "Queen", Some("A Night at the Opera"), None),
        "Song · Queen · A Night at the Opera"
    );
    assert_eq!(
        AppState::hero_song_subtitle(false, "Queen", None, None),
        "Song · Queen"
    );
    assert_eq!(
        AppState::hero_song_subtitle(false, "Queen", Some("  "), None),
        "Song · Queen"
    );
    assert_eq!(
        AppState::hero_song_subtitle(true, "System Of A Down", None, Some("1.6B views")),
        "Video · System Of A Down · 1.6B views"
    );
    assert_eq!(
        AppState::hero_song_subtitle(
            false,
            "System Of A Down",
            Some("Toxicity"),
            Some("2.1B plays")
        ),
        "Song · System Of A Down · Toxicity · 2.1B plays"
    );
}

#[test]
fn search_rows_differentiate_songs_and_videos() {
    #[allow(unused_imports)]
    use yutu_core::{SearchAll, TopHit, TopKind};
    let mut song = mk_track("s1", "Chop Suey!", "System Of A Down");
    song.plays = Some("2.1B plays".into());
    assert_eq!(Language::English.track_kind(false), "Song");
    let mut video = mk_track("v1", "Chop Suey!", "System Of A Down");
    video.is_video = true;
    video.plays = Some("1.6B views".into());
    assert_eq!(Language::English.track_kind(true), "Video");
    assert_eq!(Language::Spanish.track_kind(false), "Canción");
    assert_eq!(Language::Spanish.track_kind(true), "Vídeo");
    // Rows and heroes build for both kinds (no panic); the hero
    // subtitle carries the kind plus the view/play count.
    let s = test_state();
    let _ = s.search_song_row_in("hits", &song);
    let _ = s.search_song_row_in("hits", &video);
    let _ = s.search_hero(&SearchHit::Song(&song));
    let _ = s.search_hero(&SearchHit::Song(&video));
    assert_eq!(
        AppState::hero_song_subtitle(
            video.is_video,
            &video.artist,
            video.album.as_deref(),
            video.plays.as_deref()
        ),
        "Video · System Of A Down · 1.6B views"
    );
    // Card-only top hits lend their count when the shelf row has
    // none (the recording exists only as the card).
    let mut s = test_state();
    s.all_results = SearchAll {
        top: Some(TopHit {
            kind: TopKind::Video,
            id: "v1".into(),
            title: "Chop Suey!".into(),
            artist: "System Of A Down".into(),
            thumbnail_url: None,
            plays: Some("1.6B views".into()),
        }),
        ..SearchAll::default()
    };
    let mut bare = mk_track("v1", "Chop Suey!", "System Of A Down");
    bare.is_video = true;
    assert_eq!(s.top_hit_plays("v1"), Some("1.6B views"));
    assert_eq!(s.top_hit_plays("other"), None);
    let _ = s.search_hero(&SearchHit::Song(&bare));
    let _ = s.search_hero_tall(&SearchHit::Song(&bare), SEARCH_TOP_MIN_W);
}

#[test]
fn search_rows_hover_and_collection_menus() {
    #[allow(unused_imports)]
    use yutu_core::{Album, Artist};
    let mut s = test_state();
    s.results.albums.push(Album {
        id: "al1".into(),
        title: "Toxicity".into(),
        artist: "System of a Down".into(),
        year: Some(2001),
        thumbnail_url: None,
    });
    s.results.artists.push(Artist {
        id: "ar1".into(),
        name: "System of a Down".into(),
        thumbnail_url: None,
    });
    s.results.playlists.push(PlaylistHit {
        id: "PL1".into(),
        title: "Mix".into(),
        author: "Fan".into(),
        detail: "25 songs".into(),
        thumbnail_url: None,
    });
    // A landed search feeds the page entities (apply_search_hit).
    s.sync_page_entities();
    // Every row shape builds plain and hovered with no panic.
    let album = s.results.albums[0].clone();
    let artist = s.results.artists[0].clone();
    let pl = s.results.playlists[0].clone();
    let t = mk_track("v1", "Chop Suey!", "System of a Down");
    let _ = s.search_album_row(&album);
    let _ = s.search_artist_row(&artist);
    let _ = s.search_playlist_row(&pl);
    let _ = s.search_song_row_in("hits", &t);
    let _ = s.numbered_track_row("search", &t, 1, &RowPlay::Now);
    let _ = s.track_row("search", &t);
    // Play-count rows build with and without counts (search and
    // catalog hits carry "213M plays"; album, playlist, and radio
    // rows often carry none and must keep their layout).
    let mut played = mk_track("v2", "Toxicity", "System of a Down");
    played.plays = Some("213M plays".into());
    let _ = s.search_song_row_in("hits", &played);
    let _ = s.numbered_track_row("search", &played, 2, &RowPlay::Now);
    let _ = s.track_row("search", &played);
    // Top-song rows build with and without the album subtitle.
    let mut with_album = mk_track("v3", "Bicycle Race", "Queen");
    with_album.album = Some("Jazz".into());
    with_album.plays = Some("76M plays".into());
    let _ = s.artist_top_row(&with_album, 5, "UCq");
    let _ = s.artist_top_row(&played, 6, "UCq");
    s.hovered_album = Some("al1".into());
    s.hovered_artist = Some("ar1".into());
    s.hovered_search_playlist = Some("PL1".into());
    s.hovered_track = Some("v1".into());
    let _ = s.search_album_row(&album);
    let _ = s.search_artist_row(&artist);
    let _ = s.search_playlist_row(&pl);
    let _ = s.search_song_row_in("hits", &t);
    let _ = s.numbered_track_row("search", &t, 1, &RowPlay::Now);
    // Liked heart stays on the row at rest.
    s.liked.insert("v1".into());
    s.hovered_track = None;
    let _ = s.search_song_row_in("hits", &t);
    // Hover messages latch, clear, and freeze behind menus.
    let _ = s.update(Message::AlbumHover(Some("al1".into())));
    assert_eq!(s.hovered_album.as_deref(), Some("al1"));
    let _ = s.update(Message::ArtistHover(Some("ar1".into())));
    assert_eq!(s.hovered_artist.as_deref(), Some("ar1"));
    let _ = s.update(Message::SearchPlaylistHover(Some("PL1".into())));
    assert_eq!(s.hovered_search_playlist.as_deref(), Some("PL1"));
    let _ = s.update(Message::ClearHovers);
    assert!(
        s.hovered_album.is_none()
            && s.hovered_artist.is_none()
            && s.hovered_search_playlist.is_none()
    );
    // Menus open, freeze hovers, render, and close.
    let _ = s.update(Message::OpenAlbumMenu("al1".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Album("al1".into())));
    let _ = s.update(Message::AlbumHover(Some("al1".into())));
    assert!(s.hovered_album.is_none());
    let _ = s.update(Message::ArtistHover(Some("ar1".into())));
    assert!(s.hovered_artist.is_none());
    let _ = s.update(Message::SearchPlaylistHover(Some("PL1".into())));
    assert!(s.hovered_search_playlist.is_none());
    let _ = s.view();
    let _ = s.update(Message::OpenArtistMenu("ar1".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Artist("ar1".into())));
    let _ = s.view();
    let _ = s.update(Message::OpenSearchPlaylistMenu("PL1".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Playlist("PL1".into())));
    let _ = s.view();
    // Menu actions dismiss the menu.
    let _ = s.update(Message::OpenAlbum("al1".into()));
    assert!(s.coll_menu.is_none());
    let _ = s.update(Message::OpenSearchPlaylistMenu("PL1".into()));
    let _ = s.update(Message::PlaySearchPlaylistShuffled("PL1".into()));
    assert!(s.coll_menu.is_none());
    let _ = s.update(Message::OpenAlbumMenu("al1".into()));
    let _ = s.update(Message::CloseContext);
    assert!(s.coll_menu.is_none());
    // Unknown ids never open a scrim-less modal.
    let _ = s.update(Message::OpenArtistMenu("ghost".into()));
    assert!(s.coll_menu.is_none());
    assert!(s.status.contains("gone"));
    let _ = s.view();
    // One menu kind at a time, either direction.
    let _ = s.update(Message::OpenAlbumMenu("al1".into()));
    let _ = s.update(Message::OpenContext("v1".into()));
    assert!(s.coll_menu.is_none());
    assert_eq!(s.context_menu.as_deref(), Some("v1"));
    let _ = s.update(Message::OpenAlbumMenu("al1".into()));
    assert!(s.context_menu.is_none());
    assert_eq!(s.coll_menu, Some(CollectionMenu::Album("al1".into())));
    let _ = s.update(Message::CloseContext);
    // Filter cards build and right-click through to the same menus.
    s.route = Route::Search;
    s.search_query = "system of a down".into();
    s.search_filter = SearchFilter::Albums;
    let _ = s.view();
    let _ = s.update(Message::OpenAlbumMenu("al1".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Album("al1".into())));
    let _ = s.update(Message::CloseContext);
    s.search_filter = SearchFilter::Artists;
    let _ = s.view();
    let _ = s.update(Message::OpenArtistMenu("ar1".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Artist("ar1".into())));
    let _ = s.update(Message::CloseContext);
    // Fresh results without the hit prune the open menu.
    let _ = s.update(Message::OpenArtistMenu("ar1".into()));
    s.results.artists.clear();
    let _ = s.update(Message::SearchCompleted {
        query: "system of a down".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    assert!(s.coll_menu.is_none());
}

#[test]
fn album_cover_prefers_api_art_then_track() {
    use yutu_core::Album;
    let mut s = test_state();
    // API art wins when present.
    let api = Album {
        id: "a1".into(),
        title: "Abbey Road".into(),
        artist: "The Beatles".into(),
        year: Some(1969),
        thumbnail_url: Some("https://example.invalid/cover.jpg".into()),
    };
    assert_eq!(
        s.album_cover(&api).as_deref(),
        Some("https://example.invalid/cover.jpg")
    );
    // Otherwise the first known track's art fills in.
    let mut t = mk_track("v9", "Come Together", "The Beatles");
    t.album = Some("Past Masters".into());
    t.thumbnail_url = Some("https://example.invalid/track.jpg".into());
    s.catalog.insert(t.id.clone(), t);
    let derived = Album {
        id: "ax".into(),
        title: "Past Masters".into(),
        artist: "The Beatles".into(),
        year: None,
        thumbnail_url: None,
    };
    assert_eq!(
        s.album_cover(&derived).as_deref(),
        Some("https://example.invalid/track.jpg")
    );
    // YTM-style URLs rewrite to the 544px hero key.
    let ytm = Album {
        id: "a2".into(),
        title: "A".into(),
        artist: "B".into(),
        year: None,
        thumbnail_url: Some("https://x=w60-h60-l90-rj".into()),
    };
    let url = s.album_cover(&ytm).expect("hires");
    assert!(url.contains("=w544-h544"), "{url}");
    // Row variants share the source at the small display raster.
    let row = s.album_row_cover(&ytm).expect("row");
    assert!(row.contains("=w120-h120"), "{row}");
    // Artist photos rewrite the same way.
    s.page_artists.push(yutu_core::Artist {
        id: "r1".into(),
        name: "Queen".into(),
        thumbnail_url: Some("https://y=w60-h60-l90-rj".into()),
    });
    let photo = s.artist_photo("Queen").expect("photo");
    assert!(photo.contains("=w544-h544"), "{photo}");
    // Unknown album: no cover, honest None.
    let ghost = Album {
        id: "ax".into(),
        title: "Nope".into(),
        artist: "Nobody".into(),
        year: None,
        thumbnail_url: None,
    };
    assert!(s.album_cover(&ghost).is_none());
    assert!(s.artist_photo("Nobody").is_none());
}

#[test]
fn play_all_queues_current_detail_view() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("beatles".into()));
    let _ = s.update(Message::SearchCompleted {
        query: "beatles".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![
                mk_track("v1", "Yesterday", "The Beatles"),
                mk_track("v2", "Hey Jude", "The Beatles"),
            ],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    let _ = s.update(Message::PlayAll);
    assert_eq!(s.queue.len(), 2);
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: pid.clone(),
        track_id: "v1".into(),
    });
    let _ = s.update(Message::OpenPlaylist(pid));
    let _ = s.update(Message::PlayAll);
    // Play-all is a fresh context: clears, then plays from the top.
    assert_eq!(s.queue.len(), 1);
}

#[test]
fn enqueue_track_and_toggle_pause() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    assert_eq!(s.queue.len(), 1);
    assert!(s.history.contains(&"m2".to_string()));
    let _ = s.update(Message::EnqueueTrack("nope".into()));
    assert_eq!(s.queue.len(), 1);
    let _ = s.update(Message::TogglePause);
    assert!(s.paused);
    let _ = s.update(Message::TogglePause);
    assert!(!s.paused);
}

#[test]
fn every_playback_path_logs_the_new_current_track() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.queue.push(mk_track("m3", "Three", "A"));
    assert!(s.queue.jump_to(0));
    // Next, QueueJump and Prev all start a load for the new
    // current track, so all of them land in history (no landing
    // or audio device needed: logging happens at load start).
    let _ = s.update(Message::Next);
    assert_eq!(s.history.last(), Some(&"m2".to_string()));
    let _ = s.update(Message::QueueJump(2));
    assert_eq!(s.history.last(), Some(&"m3".to_string()));
    let _ = s.update(Message::Prev);
    assert_eq!(s.history.last(), Some(&"m2".to_string()));
}

#[test]
fn played_tracks_persist_metadata_for_later_sessions() {
    // A logged play must survive a restart with its metadata, so
    // Recent renders days later with no search in between.
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir()
        .join(format!("yutu-recent-{}-{}.db", std::process::id(), n))
        .to_string_lossy()
        .into_owned();
    let (mut s, _) = AppState::with_library_path(path.clone());
    s.queue.push(mk_track("v1", "Song", "A"));
    s.queue.push(mk_track("v2", "Two", "B"));
    assert!(s.queue.jump_to(0));
    let _ = s.update(Message::Next);
    assert!(s.history.contains(&"v2".to_string()));
    let store = LibraryStore::open(&path).unwrap();
    let plays = store.history(10).unwrap();
    assert!(plays.iter().any(|e| e.track_id == "v2"));
    let cached = store.all_cached_tracks().unwrap();
    assert!(cached.iter().any(|t| t.id == "v2" && t.title == "Two"));
    drop(s);
    // Reopen with an empty in-memory catalog: the played track
    // still resolves from the cache.
    let (s2, _) = AppState::with_library_path(path);
    assert!(s2.history.contains(&"v2".to_string()));
    assert_eq!(
        s2.find_track("v2").map(|t| t.title),
        Some("Two".to_string())
    );
    // The timestamped log restores newest-first too.
    assert_eq!(
        s2.history_full.first().map(|e| e.track_id.as_str()),
        Some("v2")
    );
}

/// Fixed Friday noon (2026-10-23 12:00 UTC) for deterministic
/// section tests (mirrors the core bucketing tests).
const HIST_NOW: i64 = 1_792_756_800;

fn hist_entry(id: &str, played_at_unix: i64) -> HistoryEntry {
    HistoryEntry {
        track_id: id.into(),
        played_at_unix,
    }
}

#[test]
fn history_page_groups_by_recency() {
    let mut s = test_state();
    for (id, title) in [
        ("h1", "Today One"),
        ("h2", "Today Two"),
        ("h3", "Yesterday Hit"),
        ("h4", "Week Song"),
        ("h5", "Week Opener"),
        ("h6", "Month Tune"),
        ("h7", "Oldie"),
    ] {
        let mut t = mk_track(id, title, "A");
        t.duration_secs = 200;
        s.catalog.insert(id.into(), t);
    }
    let day = 86_400;
    s.history_full = vec![
        hist_entry("h1", HIST_NOW),
        hist_entry("h2", HIST_NOW - 3_600),
        hist_entry("h3", HIST_NOW - day),
        hist_entry("h4", HIST_NOW - 2 * day),
        hist_entry("h5", HIST_NOW - 4 * day),
        hist_entry("h6", HIST_NOW - 7 * day),
        hist_entry("h7", HIST_NOW - 40 * day),
    ];
    let (groups, total) = s.history_groups(HIST_NOW, usize::MAX);
    assert_eq!(total, 7);
    let headers: Vec<&str> = groups.iter().map(|(h, _)| h.as_str()).collect();
    assert_eq!(
        headers,
        vec![
            "Today",
            "Yesterday",
            "This week",
            "This month",
            "September 2026"
        ]
    );
    let counts: Vec<usize> = groups.iter().map(|(_, rows)| rows.len()).collect();
    assert_eq!(counts, vec![2, 1, 2, 1, 1]);
    // Rows keep their track identity in newest-first order.
    let ids: Vec<&str> = groups
        .iter()
        .flat_map(|(_, rows)| rows.iter().map(|t| t.id.as_str()))
        .collect();
    assert_eq!(ids, vec!["h1", "h2", "h3", "h4", "h5", "h6", "h7"]);
}

#[cfg(feature = "innertube")]
fn server_snap(s: &AppState, fetched_at: i64, rows: &[(&str, &str)]) -> ServerHistorySnap {
    ServerHistorySnap {
        gen: s.session_gen,
        fetched_at,
        rows: rows
            .iter()
            .map(|(period, id)| (yutu_core::server_period(period), (*id).to_string()))
            .collect(),
    }
}

#[cfg(feature = "innertube")]
#[test]
fn history_page_shows_the_account_history_when_signed_in() {
    let mut s = test_state();
    for id in ["local", "fresh", "phone", "web", "old"] {
        s.catalog.insert(id.into(), mk_track(id, id, "A"));
    }
    let fetched = HIST_NOW - 600;
    // Local log: one play after the fetch (not on YouTube's list yet),
    // and an older one YouTube already lists as "phone".
    s.history_full = vec![
        hist_entry("fresh", HIST_NOW - 60),
        hist_entry("local", HIST_NOW - 7_200),
    ];
    s.server_history = Some(server_snap(
        &s,
        fetched,
        &[
            ("Hoy", "phone"),
            ("Hoy", "fresh"),
            ("Last week", "web"),
            ("noviembre de 2026", "old"),
        ],
    ));
    // Signed out: the local log, as before.
    s.logged_in = false;
    s.cookie_logged_in = false;
    let (groups, total) = s.history_groups(HIST_NOW, usize::MAX);
    assert_eq!(total, 2);
    assert!(!s.history_is_synced());
    assert_eq!(groups[0].0, "Today");

    s.cookie_logged_in = true;
    assert!(s.history_is_synced());
    let (groups, total) = s.history_groups(HIST_NOW, usize::MAX);
    let flat: Vec<(&str, Vec<&str>)> = groups
        .iter()
        .map(|(h, rows)| (h.as_str(), rows.iter().map(|t| t.id.as_str()).collect()))
        .collect();
    // The new play tops the list and is not repeated below; "Hoy"
    // merges with the local Today; the local-only older play is gone
    // (YouTube's list is the source); month names pass through.
    assert_eq!(
        flat,
        vec![
            ("Today", vec!["fresh", "phone"]),
            ("Last week", vec!["web"]),
            ("noviembre de 2026", vec!["old"]),
        ]
    );
    assert_eq!(total, 4);

    // A copy from another session never shows: the new one is awaited.
    s.session_gen += 1;
    assert!(!s.history_is_synced());
    assert!(s.history_server_pending());
    assert_eq!(s.history_groups(HIST_NOW, usize::MAX).1, 0);
}

#[cfg(feature = "innertube")]
#[test]
fn history_page_waits_on_a_skeleton_not_the_local_log() {
    let mut s = test_state();
    s.catalog
        .insert("local".into(), mk_track("local", "Local", "A"));
    s.history_full = vec![hist_entry("local", HIST_NOW - 60)];
    s.route = Route::History;
    // Signed out: the local log, no skeleton.
    s.logged_in = false;
    s.cookie_logged_in = false;
    assert!(!s.history_server_pending());
    assert_eq!(s.history_groups(HIST_NOW, usize::MAX).1, 1);
    // Signed in, first fetch pending: no rows (never the local log
    // swapped out a moment later), and the skeleton pulses.
    s.cookie_logged_in = true;
    assert!(s.history_server_pending());
    assert!(s.skeleton_showing());
    assert_eq!(s.history_groups(HIST_NOW, usize::MAX).1, 0);
    assert!(s.history_rows(HIST_NOW).is_empty());
    let _ = s.history_view();
    // The first fetch fails: stop waiting, show the local log.
    let _ = s.update(Message::ServerHistoryLoaded {
        gen: s.session_gen,
        fetched_at: HIST_NOW,
        result: Err("offline".into()),
    });
    assert!(!s.history_server_pending());
    assert_eq!(s.history_groups(HIST_NOW, usize::MAX).1, 1);
    // A later success takes over.
    let _ = s.update(Message::ServerHistoryLoaded {
        gen: s.session_gen,
        fetched_at: HIST_NOW - 600,
        result: Ok(vec![yutu_core::ServerHistoryEntry {
            period: "Today".into(),
            track: mk_track("srv", "Server", "A"),
        }]),
    });
    assert!(s.history_is_synced());
    assert!(!s.history_server_pending());
}

#[cfg(feature = "innertube")]
#[test]
fn server_history_fetch_is_paced_and_only_on_the_history_page() {
    let mut s = test_state();
    s.cookie_logged_in = true;
    let t0 = std::time::Instant::now();
    s.route = Route::Home;
    let _ = s.server_history_tick(t0);
    assert!(!s.server_history_busy, "other pages never fetch");
    s.route = Route::History;
    let _ = s.server_history_tick(t0);
    assert!(s.server_history_busy);
    // A stale answer (old session) is dropped; a current one lands.
    let entry = yutu_core::ServerHistoryEntry {
        period: "Today".into(),
        track: mk_track("srv", "Server Song", "A"),
    };
    let _ = s.update(Message::ServerHistoryLoaded {
        gen: s.session_gen + 1,
        fetched_at: HIST_NOW,
        result: Ok(vec![entry.clone()]),
    });
    assert!(!s.server_history_busy);
    assert!(s.server_history.is_none());
    // Within the interval nothing refires.
    let _ = s.server_history_tick(t0 + std::time::Duration::from_secs(5));
    assert!(!s.server_history_busy);
    let _ = s.update(Message::ServerHistoryLoaded {
        gen: s.session_gen,
        fetched_at: HIST_NOW,
        result: Ok(vec![entry]),
    });
    assert!(s.catalog.contains_key("srv"));
    assert_eq!(s.server_history.as_ref().unwrap().rows.len(), 1);
    // A failure keeps the copy.
    let _ = s.update(Message::ServerHistoryLoaded {
        gen: s.session_gen,
        fetched_at: HIST_NOW,
        result: Err("offline".into()),
    });
    assert_eq!(s.server_history.as_ref().unwrap().rows.len(), 1);
    // Past the interval it refreshes.
    let later = t0 + std::time::Duration::from_secs(SERVER_HISTORY_REFRESH_SECS);
    let _ = s.server_history_tick(later);
    assert!(s.server_history_busy);
}

#[test]
fn times_past_an_hour_show_hours() {
    assert_eq!(fmt_time(215.0), "3:35");
    assert_eq!(fmt_time(3_599.0), "59:59");
    assert_eq!(fmt_time(3_746.0), "1:02:26");
    assert_eq!(fmt_time(-4.0), "0:00");
}

#[test]
fn history_hover_is_per_row_not_per_track() {
    // Repeat plays share a track id: hovering one row must not
    // highlight its twin (id-keyed hover lit them both up).
    let mut s = test_state();
    let mut t = mk_track("h1", "Today One", "A");
    t.duration_secs = 200;
    s.catalog.insert("h1".into(), t);
    let day = 86_400;
    s.history_full = vec![hist_entry("h1", HIST_NOW), hist_entry("h1", HIST_NOW - day)];
    let _ = s.update(Message::HistoryHover(Some(1)));
    assert_eq!(s.hovered_history, Some(1));
    assert_ne!(s.hovered_history, Some(0));
    // Exit clears, and a filter change drops a stale index.
    let _ = s.update(Message::HistoryHover(None));
    assert_eq!(s.hovered_history, None);
    let _ = s.update(Message::HistoryHover(Some(0)));
    let _ = s.update(Message::HistoryFilterChanged("one".into()));
    assert_eq!(s.hovered_history, None);
    // The rows render with the per-row hover wired.
    s.history_filter = String::new();
    let _ = s.view();
}

#[test]
fn history_search_narrows_to_matching_rows() {
    let mut s = test_state();
    for (id, title) in [("h1", "Today One"), ("h2", "Week Two")] {
        let mut t = mk_track(id, title, "A");
        t.duration_secs = 200;
        s.catalog.insert(id.into(), t);
    }
    let day = 86_400;
    s.history_full = vec![
        hist_entry("h1", HIST_NOW),
        hist_entry("h2", HIST_NOW - 2 * day),
    ];
    let _ = s.update(Message::HistoryFilterChanged("two".into()));
    let (groups, total) = s.history_groups(HIST_NOW, usize::MAX);
    assert_eq!(total, 1);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].0, "This week");
    assert_eq!(groups[0].1.len(), 1);
    assert_eq!(groups[0].1[0].id, "h2");
    // Clearing the filter restores every section.
    let _ = s.update(Message::HistoryFilterChanged(String::new()));
    assert_eq!(s.history_groups(HIST_NOW, usize::MAX).0.len(), 2);
}

#[test]
fn history_page_renders_with_entries_and_filter() {
    let mut s = test_state();
    s.route = Route::History;
    // Empty state renders without panicking.
    let _ = s.view();
    let mut t = mk_track("h1", "Today One", "A");
    t.duration_secs = 200;
    s.catalog.insert("h1".into(), t);
    s.history_full = vec![hist_entry("h1", HIST_NOW)];
    let _ = s.view();
    s.history_filter = "zzz-no-match".into();
    let _ = s.view();
}

#[test]
fn history_page_caps_rendered_rows_with_show_more() {
    let mut s = test_state();
    for i in 0..500 {
        let id = format!("h{i}");
        s.catalog.insert(id.clone(), mk_track(&id, "Title", "A"));
        s.history_full.push(hist_entry(&id, HIST_NOW - i as i64));
    }
    // Counting scans everything borrow-only; only the window
    // resolves (clones) tracks.
    let (groups, total) = s.history_groups(HIST_NOW, s.history_limit);
    assert_eq!(total, 500);
    let shown: usize = groups.iter().map(|(_, rows)| rows.len()).sum();
    assert_eq!(shown, HISTORY_PAGE_SIZE);
    // "Show more" pages the window forward; the filter resets it.
    let _ = s.update(Message::HistoryMore);
    assert_eq!(s.history_limit, 2 * HISTORY_PAGE_SIZE);
    let (groups, _) = s.history_groups(HIST_NOW, s.history_limit);
    let shown: usize = groups.iter().map(|(_, rows)| rows.len()).sum();
    assert_eq!(shown, 2 * HISTORY_PAGE_SIZE);
    let _ = s.update(Message::HistoryFilterChanged("title".into()));
    assert_eq!(s.history_limit, HISTORY_PAGE_SIZE);
}

#[test]
fn fps_ema_glides_without_spikes() {
    // First sample lands on the instant rate.
    assert!((AppState::fps_ema(0.0, 1.0 / 60.0) - 60.0).abs() < 0.01);
    // Later samples blend 20% toward the instant rate.
    assert!((AppState::fps_ema(60.0, 1.0 / 30.0) - 54.0).abs() < 0.01);
    // Bad intervals keep the previous value (never NaN, never 0).
    assert_eq!(AppState::fps_ema(60.0, 0.0), 60.0);
    assert_eq!(AppState::fps_ema(60.0, -1.0), 60.0);
    assert_eq!(AppState::fps_ema(60.0, f32::NAN), 60.0);
    assert!(AppState::fps_ema(60.0, f32::INFINITY) > 0.0);
    // Timer noise floors at ~1000 fps instead of exploding.
    assert!((AppState::fps_ema(0.0, 0.000_001) - 1000.0).abs() < 1.0);
}

#[test]
fn frame_messages_feed_the_meter() {
    use std::time::{Duration, Instant};
    let mut s = test_state();
    assert_eq!(s.fps, 0.0);
    let t0 = Instant::now();
    let _ = s.update(Message::Frame(t0));
    assert_eq!(s.fps, 0.0);
    assert_eq!(s.last_frame, Some(t0));
    let _ = s.update(Message::Frame(t0 + Duration::from_millis(16)));
    assert!((s.fps - 62.5).abs() < 1.0, "got {}", s.fps);
}

#[test]
fn language_parse_labels_and_locale() {
    assert_eq!(Language::parse("es"), Language::Spanish);
    assert_eq!(Language::parse(" Español "), Language::Spanish);
    assert_eq!(Language::parse("es-ES"), Language::Spanish);
    assert_eq!(Language::parse("en"), Language::English);
    assert_eq!(Language::parse("xx"), Language::English);
    assert_eq!(Language::parse(""), Language::English);
    assert_eq!(Language::English.stored(), "en");
    assert_eq!(Language::Spanish.stored(), "es");
    assert_eq!(Language::English.label(), "English");
    assert_eq!(Language::Spanish.label(), "Español");
    assert_eq!(
        Language::from_locale_value("es_ES.UTF-8"),
        Language::Spanish
    );
    assert_eq!(Language::from_locale_value("es:en"), Language::Spanish);
    assert_eq!(
        Language::from_locale_value("en_US.UTF-8"),
        Language::English
    );
    assert_eq!(Language::from_locale_value("C.UTF-8"), Language::English);
    assert_eq!(Language::from_locale_value(""), Language::English);
}

#[test]
fn language_selector_persists_and_renders_spanish() {
    let mut s = test_state();
    assert_eq!(s.language, Language::English);
    let _ = s.update(Message::LanguageChanged(Language::Spanish));
    assert_eq!(s.language, Language::Spanish);
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(store.get_pref("language").unwrap().as_deref(), Some("es"));
    // The stored pick wins over the system default on reload.
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(again.language, Language::Spanish);
    // Both languages render Home and every Settings section with no panic.
    s.route = Route::Home;
    let _ = s.view();
    for section in crate::settings::SettingsSection::ALL {
        let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(Some(
            section,
        ))));
        let _ = s.view();
    }
    assert!(s.language.settings_title() != Language::English.settings_title());
    // Back to English persists too.
    let _ = s.update(Message::LanguageChanged(Language::English));
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(store.get_pref("language").unwrap().as_deref(), Some("en"));
}

#[test]
fn about_section_renders_version_in_both_languages() {
    for lang in [Language::English, Language::Spanish] {
        for s in [
            lang.about_section(),
            lang.about_version(),
            lang.about_license(),
            lang.about_source(),
            lang.about_notices(),
            lang.about_backend(),
        ] {
            assert!(!s.is_empty(), "blank about string");
        }
    }
    assert!(Language::English.about_version().contains(APP_VERSION));
    assert!(Language::Spanish.about_version().contains(APP_VERSION));
    assert_ne!(
        Language::English.about_section(),
        Language::Spanish.about_section()
    );
    assert!(GITHUB_URL.starts_with("https://github.com/"));
}

#[test]
fn failure_filter_matches_in_both_languages() {
    use yutu_core::HistorySection as S;
    let en = Language::English;
    let es = Language::Spanish;
    // (english line, spanish line, surfaces in release)
    // `mut` only when the innertube-only import case below compiles in.
    #[cfg_attr(not(feature = "innertube"), allow(unused_mut))]
    let mut cases: Vec<(String, String, bool)> = vec![
        (en.fail_search(), es.fail_search(), true),
        (en.fail_sync(), es.fail_sync(), true),
        (
            en.fail_youtube_op("like", "v1"),
            es.fail_youtube_op("like", "v1"),
            true,
        ),
        (
            en.fail_created_local("Gym"),
            es.fail_created_local("Gym"),
            true,
        ),
        (
            en.playlist_fetch_failed("Gym", "boom", 1, 2),
            es.playlist_fetch_failed("Gym", "boom", 1, 2),
            true,
        ),
        // Honest non-failures stay silent in both.
        (en.result_gone(), es.result_gone(), false),
        (en.favorites_locked(), es.favorites_locked(), false),
        (en.playlist_locked("u1"), es.playlist_locked("u1"), false),
        (en.cookie_cleared(), es.cookie_cleared(), false),
        (en.no_lyrics(), es.no_lyrics(), false),
        (en.no_audio_device(), es.no_audio_device(), false),
        (
            en.fail_kept_locally("add x"),
            es.fail_kept_locally("add x"),
            false,
        ),
        (en.queued_tracks("Q", 2), es.queued_tracks("Q", 2), false),
        (
            en.history_section(&S::Older {
                year: 2026,
                month: 9,
            }),
            es.history_section(&S::Older {
                year: 2026,
                month: 9,
            }),
            false,
        ),
    ];
    #[cfg(feature = "innertube")]
    cases.push((
        en.import_done_lists_errors(crate::ImportKind::Sync, 3, 1, 1, 2),
        es.import_done_lists_errors(crate::ImportKind::Sync, 3, 1, 1, 2),
        true,
    ));
    for (en_line, es_line, surfaces) in cases {
        assert_eq!(en.is_failure_line(&en_line), surfaces, "{en_line}");
        assert_eq!(es.is_failure_line(&es_line), surfaces, "{es_line}");
    }
    // Spanish month names render in words, English as-is.
    assert_eq!(
        es.history_section(&S::Older {
            year: 2026,
            month: 9
        }),
        "septiembre de 2026"
    );
    assert_eq!(
        en.history_section(&S::Older {
            year: 2026,
            month: 9
        }),
        "September 2026"
    );
}

#[test]
fn queue_session_persists_and_restores_across_restart() {
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir()
        .join(format!("yutu-queue-{}-{}.db", std::process::id(), n))
        .to_string_lossy()
        .into_owned();
    let (mut s, _) = AppState::with_library_path(path.clone());
    let tracks = yutu_core::MockBackend::fixture_tracks();
    s.register_tracks(tracks.clone());
    for t in &tracks {
        s.queue.push(t.clone());
    }
    s.queue.jump_to(2);
    s.position_secs = 42.0;
    s.queue.shuffle = true;
    s.queue.repeat = yutu_player::RepeatMode::All;
    s.volume = 0.5;
    s.persist_queue();
    drop(s);
    // Reopen: queue, index and modes come back paused at 00:00 (the
    // saved position is not restored),
    // but shuffle always starts off (order kept as saved). With an
    // audio backend the restored track starts buffering paused
    // (autoload); without one it waits for the first play.
    let (s2, _) = AppState::with_library_path(path);
    assert_eq!(s2.queue.len(), 5);
    assert_eq!(s2.queue.position(), Some(2));
    assert_eq!(s2.queue.current().map(|t| t.id.as_str()), Some("m3"));
    assert_eq!(s2.position_secs, 0.0);
    assert!(!s2.queue.shuffle);
    assert_eq!(s2.queue.repeat, yutu_player::RepeatMode::All);
    assert!((s2.volume - 0.5).abs() < f32::EPSILON);
    assert!(s2.paused);
    if s2.audio.is_some() {
        assert!(!s2.restored_pending);
        assert!(s2.autoload);
        assert_eq!(s2.loading_track.as_deref(), Some("m3"));
        assert_eq!(s2.pending_resume, None);
        assert!(s2.status.contains("Loading"));
    } else {
        assert!(s2.restored_pending);
        assert!(s2.status.contains("Restored queue"));
    }
}

// Offline builds never start a mix (StartRadio only reports).
#[cfg(feature = "innertube")]
#[test]
fn mix_of_stopped_current_song_starts_it() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    // Stopped: nothing loading, not paused, no live backend file.
    s.loading_track = None;
    s.paused = false;
    let _ = s.update(Message::StartRadio("m1".into()));
    let gen = s.mix_gen;
    let _ = s.update(Message::MixReady {
        gen,
        seed: "m1".into(),
        result: Ok(vec![
            mk_track("m1", "Seed Song", "Seed Artist"),
            mk_track("v9", "Come Together", "The Beatles"),
        ]),
    });
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    assert_eq!(s.queue.len(), 2);
}

#[test]
fn playing_from_persists_across_restart() {
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir()
        .join(format!("yutu-queue-{}-{}.db", std::process::id(), n))
        .to_string_lossy()
        .into_owned();
    let (mut s, _) = AppState::with_library_path(path.clone());
    let tracks = yutu_core::MockBackend::fixture_tracks();
    s.register_tracks(tracks.clone());
    for t in &tracks {
        s.queue.push(t.clone());
    }
    s.playing_from = Some("Mix of Song - Artist".into());
    s.persist_queue();
    drop(s);
    let (s2, _) = AppState::with_library_path(path);
    assert_eq!(s2.playing_from.as_deref(), Some("Mix of Song - Artist"));
}

#[test]
fn fit_lines_truncates_past_the_line_budget() {
    let short = "Mix of Song - Artist";
    assert_eq!(fit_lines(short, 2000.0, 14.0, 2), short);
    let long = "Mix of 21 de septiembre - El Cuarteto de Nos ".repeat(6);
    let fitted = fit_lines(&long, 220.0, 14.0, 2);
    assert!(fitted.ends_with('…'), "{fitted}");
    assert!(fitted.chars().count() < long.chars().count());
    // Unknown widths (first layout pass) leave the text alone.
    assert_eq!(fit_lines(short, 0.0, 14.0, 2), short);
}

#[test]
fn muted_session_restores_silenced() {
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir()
        .join(format!("yutu-queue-{}-{}.db", std::process::id(), n))
        .to_string_lossy()
        .into_owned();
    let (mut s, _) = AppState::with_library_path(path.clone());
    let tracks = yutu_core::MockBackend::fixture_tracks();
    s.register_tracks(tracks.clone());
    for t in &tracks {
        s.queue.push(t.clone());
    }
    s.volume = 0.5;
    s.muted = true;
    s.persist_queue();
    drop(s);
    // Reopen: the level comes back with output still silenced.
    let (s2, _) = AppState::with_library_path(path);
    assert!((s2.volume - 0.5).abs() < f32::EPSILON);
    assert!(s2.muted);
    let _ = s2.mute_button();
}

#[test]
fn queue_restore_drops_unknown_ids() {
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir()
        .join(format!("yutu-queue-{}-{}.db", std::process::id(), n))
        .to_string_lossy()
        .into_owned();
    let store = LibraryStore::open(&path).unwrap();
    store
        .save_queue(&QueueSnapshot {
            ids: vec!["ghost".into()],
            index: Some(0),
            position_secs: 10.0,
            shuffle: false,
            repeat: "off".into(),
            volume: 0.8,
            muted: false,
            playing_from: None,
            playing_from_playlist: false,
        })
        .unwrap();
    let (s, _) = AppState::with_library_path(path);
    assert!(s.queue.is_empty());
    assert!(!s.restored_pending);
    assert_eq!(s.status, "Ready: search for music");
}

#[test]
fn window_title_names_the_live_song() {
    let mut s = test_state();
    assert_eq!(s.window_title(), "yutu-mux");
    s.queue.push(mk_track("v1", "Song", "A"));
    assert_eq!(s.window_title(), "Song · A");
    // Artistless rows fall back to the bare title (no dangling
    // separator); paused keeps naming the song.
    s.queue.push(mk_track("v2", "Solo", ""));
    assert!(s.queue.jump_to(1));
    assert_eq!(s.window_title(), "Solo");
    s.paused = true;
    assert_eq!(s.window_title(), "Solo");
    // Padded or empty titles never leak whitespace or dangling
    // separators into the title bar.
    s.queue.push(mk_track("v3", "  Spaced  ", "  B  "));
    assert!(s.queue.jump_to(2));
    assert_eq!(s.window_title(), "Spaced · B");
    s.queue.push(mk_track("v4", "", "Nobody"));
    assert!(s.queue.jump_to(3));
    assert_eq!(s.window_title(), "yutu-mux");
}

#[test]
fn restored_play_loads_saved_track_then_seeks() {
    let mut s = test_state();
    s.queue.push(mk_track("v1", "Song", "A"));
    s.position_secs = 42.0;
    s.restored_pending = true;
    s.paused = true;
    // No audio backend in tests: first play loads the saved track and
    // arms the saved-position seek.
    let _ = s.update(Message::TogglePause);
    assert_eq!(s.loading_track.as_deref(), Some("v1"));
    assert_eq!(s.pending_resume, Some(42.0));
    assert!(!s.restored_pending);
    // The display stays on the seek target through the load (it must
    // never flash 00:00 between the press and the landing).
    assert!((s.position_secs - 42.0).abs() < f64::EPSILON);
    // Failure drops the pending seek instead of firing it later.
    let _ = s.update(Message::StreamResolved {
        video_id: "v1".into(),
        result: Err("offline".into()),
    });
    assert_eq!(s.pending_resume, None);
}

#[test]
fn seek_before_first_play_survives_the_load_without_flashing_zero() {
    let mut s = test_state();
    s.queue.push(mk_track("v1", "Song", "A"));
    s.position_secs = 10.0;
    s.restored_pending = true;
    s.paused = true;
    // A seek made before the first play (queued: no file yet) is an
    // explicit target, honored even under the 5s resume threshold.
    s.pending_seek = Some(43.0);
    s.position_secs = 43.0;
    let _ = s.update(Message::TogglePause);
    assert_eq!(s.loading_track.as_deref(), Some("v1"));
    assert!(!s.restored_pending);
    assert!((s.position_secs - 43.0).abs() < f64::EPSILON);
    assert_eq!(s.pending_seek, Some(43.0));
    assert_eq!(s.pending_resume, None);
}

#[test]
fn autoload_buffers_the_restored_track_paused() {
    let mut s = test_state();
    if s.audio.is_none() {
        eprintln!("SKIP: no audio backend in this environment");
        return;
    }
    s.queue.push(mk_track("v1", "Song", "A"));
    s.position_secs = 42.0;
    s.paused = true;
    let _ = s.autoload_current_task();
    // Buffering, display untouched, landing armed paused.
    assert_eq!(s.loading_track.as_deref(), Some("v1"));
    assert!((s.position_secs - 42.0).abs() < f64::EPSILON);
    assert!(s.paused);
    assert!(s.autoload);
    assert_eq!(s.pending_resume, Some(42.0));
    assert!(!s.restored_pending);
    // Buffering is not a play: nothing is logged (the track is
    // already the history tail from last session).
    assert!(s.history.is_empty());
}

#[test]
fn artist_live_top_merges_order_and_counts() {
    let mut s = test_state();
    // Catalog row with art but no count; live rows bring counts.
    let mut cached = mk_track("v1", "Song", "Queen");
    cached.thumbnail_url = Some("http://art".into());
    cached.duration_secs = 0;
    s.catalog.insert("v1".into(), cached);
    s.page_artists.push(Artist {
        id: "UCqueen".into(),
        name: "Queen".into(),
        thumbnail_url: None,
    });
    // Resolvers: direct id, name fallback, unknown none.
    assert_eq!(s.artist_channel_id("UCqueen").as_deref(), Some("UCqueen"));
    assert_eq!(s.artist_channel_id("Queen").as_deref(), Some("UCqueen"));
    assert_eq!(s.artist_channel_id("Nobody"), None);
    // Display falls back to the catalog before the fetch lands.
    let fallback = s.artist_display_tracks("UCqueen");
    assert_eq!(fallback.len(), 1);
    assert!(fallback[0].plays.is_none());
    // Arrival merges in server order (art kept, blanks filled).
    let mut live = mk_track("v1", "Song", "Queen");
    live.plays = Some("76M plays".into());
    live.duration_secs = 200;
    let mut fresh = mk_track("v9", "New Hit", "Queen");
    fresh.plays = Some("1M plays".into());
    s.artist_loading = Some("UCqueen".into());
    let _ = s.update(Message::ArtistTopLoaded {
        channel_id: "UCqueen".into(),
        result: Ok(vec![fresh, live]),
    });
    assert_eq!(s.artist_loading, None);
    let shown = s.artist_display_tracks("UCqueen");
    assert_eq!(
        shown.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["v9", "v1"]
    );
    let merged = s.find_track("v1").expect("merged");
    assert_eq!(merged.plays.as_deref(), Some("76M plays"));
    assert_eq!(merged.thumbnail_url.as_deref(), Some("http://art"));
    assert_eq!(merged.duration_secs, 200);
    // Failures name the failure only for the page still showing
    // it (release builds show failures only); arrivals for pages
    // already left (wrong marker or wrong route) stay quiet.
    s.page_artists.push(Artist {
        id: "UCzz".into(),
        name: "Zed".into(),
        thumbnail_url: None,
    });
    s.route = Route::Artist("UCzz".into());
    s.artist_loading = Some("UCzz".into());
    let _ = s.update(Message::ArtistTopLoaded {
        channel_id: "UCzz".into(),
        result: Err("offline".into()),
    });
    assert!(s.status.contains("failed"), "{}", s.status);
    s.status = "Ready.".into();
    s.artist_loading = Some("UCother".into());
    let _ = s.update(Message::ArtistTopLoaded {
        channel_id: "UCzz".into(),
        result: Err("offline".into()),
    });
    assert_eq!(s.status, "Ready.");
    s.status = "Ready.".into();
    s.route = Route::Home;
    s.artist_loading = Some("UCzz".into());
    let _ = s.update(Message::ArtistTopLoaded {
        channel_id: "UCzz".into(),
        result: Err("offline".into()),
    });
    assert_eq!(s.status, "Ready.");
    // Cache + aliases survive later searches replacing `results`
    // (aliases record at open; direct routes self-resolve anyway).
    let _ = s.update(Message::OpenArtist("UCqueen".into()));
    s.page_artists.clear();
    assert_eq!(s.artist_display_tracks("UCqueen").len(), 2);
    assert_eq!(s.artist_display_tracks("Queen").len(), 2);
}

#[test]
fn album_live_tracklist_merges_track_order_and_counts() {
    let mut s = test_state();
    let mut cached = mk_track("v1", "First", "Queen");
    cached.album = Some("Test Album".into());
    s.catalog.insert("v1".into(), cached);
    s.page_albums.push(Album {
        id: "MPREalbum".into(),
        title: "Test Album".into(),
        artist: "Queen".into(),
        year: None,
        thumbnail_url: None,
    });
    // Resolvers: direct id, title fallback, synthetic cards
    // upgrade via their title, unknown none.
    assert_eq!(s.album_browse_id("MPREalbum").as_deref(), Some("MPREalbum"));
    assert_eq!(
        s.album_browse_id("Test Album").as_deref(),
        Some("MPREalbum")
    );
    assert_eq!(
        s.album_browse_id("ax-Test Album").as_deref(),
        Some("MPREalbum")
    );
    assert_eq!(s.album_browse_id("Unknown"), None);
    // Arrival merges in `track_no` order with counts and durations.
    let mut second = mk_track("v2", "Second", "Queen");
    second.plays = Some("50M plays".into());
    second.duration_secs = 261;
    second.album = Some("Test Album".into());
    let mut first = mk_track("v1", "First", "Queen");
    first.plays = Some("100M plays".into());
    first.duration_secs = 179;
    first.album = Some("Test Album".into());
    s.album_loading = Some("MPREalbum".into());
    let _ = s.update(Message::AlbumLiveLoaded {
        album_id: "MPREalbum".into(),
        result: Ok(vec![first, second]),
    });
    assert_eq!(s.album_loading, None);
    let shown = s.album_display_tracks("MPREalbum");
    assert_eq!(
        shown.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["v1", "v2"]
    );
    assert_eq!(shown[0].plays.as_deref(), Some("100M plays"));
    assert_eq!(shown[1].duration_secs, 261);
    // Cache + aliases survive later searches replacing `results`
    // (recorded at open; direct routes self-resolve anyway).
    let _ = s.update(Message::OpenAlbum("MPREalbum".into()));
    s.page_albums.clear();
    assert_eq!(s.album_display_tracks("MPREalbum").len(), 2);
    assert_eq!(s.album_display_tracks("Test Album").len(), 2);
}

#[test]
fn album_browse_id_disambiguates_duplicate_titles() {
    let mut s = test_state();
    for (id, artist) in [("MPREa", "Queen"), ("MPREb", "ABBA")] {
        s.page_albums.push(Album {
            id: id.into(),
            title: "Greatest Hits".into(),
            artist: artist.into(),
            year: None,
            thumbnail_url: None,
        });
    }
    // The catalog owner wins over first-match.
    let mut t = mk_track("v1", "Song", "ABBA");
    t.album = Some("Greatest Hits".into());
    s.catalog.insert("v1".into(), t);
    assert_eq!(s.album_browse_id("Greatest Hits").as_deref(), Some("MPREb"));
}

#[test]
fn tick_saver_writes_queue_changes() {
    let mut s = test_state();
    s.queue.push(mk_track("v1", "Song", "A"));
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    let store = LibraryStore::open(&s.library_path).unwrap();
    let snap = store.load_queue().unwrap().expect("saved");
    assert_eq!(snap.ids, vec!["v1".to_string()]);
    assert_eq!(snap.index, Some(0));
}

#[test]
fn eq_preset_selection_valid_and_invalid() {
    let mut s = test_state();
    assert_eq!(s.eq_preset, "Flat");
    let _ = s.update(Message::SelectEqPreset("Rock".into()));
    assert_eq!(s.eq_preset, "Rock");
    // Presets overwrite all ten slider gains.
    assert_eq!(s.eq_gains, EqPreset::rock().bands);
    assert!(s.status.contains("EQ: Rock"));
    // Case-insensitive lookup keeps the canonical name.
    let _ = s.update(Message::SelectEqPreset("pop".into()));
    assert_eq!(s.eq_preset, "Pop");
    // Unknown names leave the selection unchanged.
    let _ = s.update(Message::SelectEqPreset("Nope".into()));
    assert_eq!(s.eq_preset, "Pop");
    assert!(s.status.contains("Unknown EQ preset"));
}

#[test]
fn eq_band_sliders_go_custom_and_snap_back() {
    let mut s = test_state();
    // One nudge off Flat relabels to Custom and records the gain.
    let _ = s.update(Message::SetEqBand(0, 6.0));
    assert_eq!(s.eq_preset, "Custom");
    assert_eq!(s.eq_gains[0], 6.0);
    assert!(s.eq_gains[1..].iter().all(|g| *g == 0.0));
    assert!(s.status.contains("EQ: Custom"));
    // Out-of-range band indices are ignored, NaN gains too.
    let _ = s.update(Message::SetEqBand(99, 6.0));
    assert_eq!(s.eq_preset, "Custom");
    let _ = s.update(Message::SetEqBand(1, f32::NAN));
    assert_eq!(s.eq_gains[1], 0.0);
    // Clamping keeps sliders inside +/-12 dB.
    let _ = s.update(Message::SetEqBand(1, 99.0));
    assert_eq!(s.eq_gains[1], 12.0);
    // Landing back on a builtin curve restores its name.
    let _ = s.update(Message::SetEqBand(0, 0.0));
    let _ = s.update(Message::SetEqBand(1, 0.0));
    assert_eq!(s.eq_preset, "Flat");
}

#[test]
fn eq_curve_survives_restarts() {
    use std::time::Instant;
    let mut s = test_state();
    // Preset pick persists through the tick saver + reopens intact.
    let _ = s.update(Message::SelectEqPreset("Rock".into()));
    let _ = s.update(Message::Tick(Instant::now()));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(reopened.eq_preset, "Rock");
    assert_eq!(reopened.eq_gains, EqPreset::rock().bands);
    assert!(reopened.eq_enabled);
    // A band nudge persists as Custom with the exact gains.
    let _ = s.update(Message::SetEqBand(0, 6.5));
    let _ = s.update(Message::Tick(Instant::now()));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(reopened.eq_preset, "Custom");
    assert_eq!(reopened.eq_gains[0], 6.5);
    // Bypass persists too (curve kept, toggle off)...
    let _ = s.update(Message::EqToggled(false));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.eq_enabled);
    assert_eq!(reopened.eq_gains[0], 6.5);
    // ...and re-enabling persists as well (no stuck bypass).
    let _ = s.update(Message::EqToggled(true));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.eq_enabled);
    assert_eq!(reopened.eq_preset, "Custom");
    // Garbage gains fall back to Flat.
    let store = LibraryStore::open(&s.library_path).unwrap();
    let _ = store.set_pref("eq_gains", "junk");
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(reopened.eq_preset, "Flat");
    assert_eq!(reopened.eq_gains, [0.0; BAND_COUNT]);
}

#[test]
fn eq_drag_throttle_defers_to_tick() {
    use std::time::{Duration, Instant};
    let mut s = test_state();
    // First nudge pushes at once.
    let _ = s.update(Message::SetEqBand(0, 6.0));
    assert_eq!(s.eq_preset, "Custom");
    assert!(!s.eq_dirty);
    // Second nudge inside the cooldown defers to the Tick flush
    // (gains + label still update instantly for the sliders).
    let _ = s.update(Message::SetEqBand(1, 6.0));
    assert!(s.eq_dirty);
    assert!(s.status.contains("tuning"));
    assert_eq!(s.eq_gains[1], 6.0);
    // A tick past the cooldown lands the trailing edge.
    let _ = s.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
    assert!(!s.eq_dirty);
    assert!(s.status.contains("EQ: Custom"));
    assert!(!s.status.contains("tuning"));
}

#[test]
fn eq_bypass_keeps_curve() {
    let mut s = test_state();
    // Off: preset picks are kept, nothing pushes.
    let _ = s.update(Message::EqToggled(false));
    assert!(!s.eq_enabled);
    assert!(s.status.contains("EQ off"));
    let _ = s.update(Message::SelectEqPreset("Rock".into()));
    assert_eq!(s.eq_preset, "Rock");
    assert_eq!(s.eq_gains, EqPreset::rock().bands);
    assert!(s.status.contains("kept"));
    // Slider edits while off keep gains + label, set no flush.
    let _ = s.update(Message::SetEqBand(0, 6.0));
    assert_eq!(s.eq_gains[0], 6.0);
    assert!(!s.eq_dirty);
    // Back on: the stored curve pushes.
    let _ = s.update(Message::EqToggled(true));
    assert!(s.eq_enabled);
    assert!(s.status.contains("EQ: Custom"));
}

#[test]
fn discord_presence_switch_defaults_off_and_persists() {
    let mut s = test_state();
    assert!(!s.discord_presence, "opt-in");
    let _ = s.update(Message::SetDiscordPresence(true));
    assert!(s.discord_presence);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.discord_presence, "the switch survives restarts");
    let _ = s.update(Message::SetDiscordPresence(false));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.discord_presence);
    assert!(
        !yutu_desktop::discord::enabled(),
        "the presence thread hears it"
    );
}

#[test]
fn log_volume_switch_defaults_off_persists_and_keeps_the_slider() {
    let mut s = test_state();
    assert!(!s.log_volume, "off by default");
    let _ = s.update(Message::SetVolume(0.5));
    let _ = s.update(Message::SetLogVolume(true));
    assert!(s.log_volume);
    assert_eq!(s.volume, 0.5, "the slider position never moves");
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.log_volume, "the switch survives restarts");
    let _ = s.update(Message::SetLogVolume(false));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.log_volume);
}

#[test]
fn volume_leveling_toggle_persists() {
    let mut s = test_state();
    assert!(!s.volume_leveling, "off by default");
    let _ = s.update(Message::VolumeLevelingToggled(true));
    assert!(s.volume_leveling);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.volume_leveling);
    let _ = s.update(Message::VolumeLevelingToggled(false));
    assert!(!s.volume_leveling);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.volume_leveling);
}

#[test]
fn karaoke_cpu_choice_persists_and_retrying_the_gpu_clears_the_alert() {
    let mut s = test_state();
    assert!(!s.karaoke_cpu, "the GPU first by default");
    assert!(!s.karaoke_gpu_alert);
    // What the Tick poll does when the GPU cannot run the model.
    s.karaoke_gpu_alert = true;
    let _ = s.update(Message::KaraokeCpuToggled(true));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.karaoke_cpu);
    assert!(
        reopened.karaoke_gpu_alert,
        "the alert stays until the GPU is retried"
    );
    // Turning the CPU off retries the GPU and clears the alert.
    let _ = s.update(Message::KaraokeCpuToggled(false));
    assert!(!s.karaoke_gpu_alert);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.karaoke_cpu);
    assert!(!reopened.karaoke_gpu_alert);
}

#[test]
fn karaoke_lead_only_choice_persists() {
    let mut s = test_state();
    assert!(!s.karaoke_lead, "all vocals by default");
    let _ = s.update(Message::KaraokeLeadToggled(true));
    assert!(s.karaoke_lead);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.karaoke_lead);
    let _ = s.update(Message::KaraokeLeadToggled(false));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.karaoke_lead);
}

#[test]
fn karaoke_toggle_and_level_persist() {
    let mut s = test_state();
    assert!(!s.karaoke, "off by default");
    assert_eq!(
        s.karaoke_vocals,
        crate::karaoke_mode::KARAOKE_VOCALS_DEFAULT
    );
    let _ = s.update(Message::KaraokeToggled(true));
    let _ = s.update(Message::SetKaraokeVocals(0.35));
    // Out-of-range and non-finite levels never reach the filter.
    let _ = s.update(Message::SetKaraokeVocals(7.0));
    assert_eq!(s.karaoke_vocals, 1.0);
    let _ = s.update(Message::SetKaraokeVocals(f32::NAN));
    assert_eq!(
        s.karaoke_vocals,
        crate::karaoke_mode::KARAOKE_VOCALS_DEFAULT
    );
    let _ = s.update(Message::SetKaraokeVocals(0.35));
    // The level saves on the next tick (drags settle first).
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.karaoke);
    assert!((reopened.karaoke_vocals - 0.35).abs() < 1e-6);
    let _ = s.update(Message::KaraokeToggled(false));
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.karaoke);
    assert!((reopened.karaoke_vocals - 0.35).abs() < 1e-6, "level kept");
}

#[test]
fn karaoke_ctl_commands_dispatch_messages() {
    let mut s = test_state();
    control_call(&mut s, "karaoke").unwrap();
    assert!(s.karaoke, "bare toggles");
    control_call(&mut s, "karaoke vocals 0.5").unwrap();
    assert_eq!(s.karaoke_vocals, 0.5);
    let st = control_call(&mut s, "state").unwrap();
    assert_eq!(st["karaoke"]["enabled"], true);
    assert_eq!(st["karaoke"]["vocals"], 0.5);
    control_call(&mut s, "karaoke off").unwrap();
    assert!(!s.karaoke);
    assert!(control_call(&mut s, "karaoke vocals 3").is_err());
}

#[test]
fn karaoke_menu_note_follows_the_download_and_the_engine() {
    use crate::{KaraokeEngineState, KaraokeSetup};
    let mut s = test_state();
    s.queue.push(mk_track("k1", "Song", "A"));
    s.queue.jump_to(0);
    let has = |s: &AppState, label: &str| {
        iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(400.0, 1200.0),
            s.np_menu_card(),
        )
        .find(label)
        .is_ok()
    };
    s.karaoke = true;
    assert_eq!(s.karaoke_note(), None, "nothing to say while idle");
    s.karaoke_gen = 3;
    s.karaoke_setup = KaraokeSetup::Downloading {
        done: 0,
        total: 200,
    };
    // Progress from an older download drops; the current one counts.
    let _ = s.update(Message::KaraokeDownloadProgress {
        gen: 2,
        done: 150,
        total: 200,
    });
    let _ = s.update(Message::KaraokeDownloadProgress {
        gen: 3,
        done: 50,
        total: 200,
    });
    assert!(has(&s, "Downloading 25%"));
    let st = control_call(&mut s, "state").unwrap();
    assert_eq!(st["karaoke"]["state"], "downloading");
    let _ = s.update(Message::KaraokeFilesReady {
        gen: 3,
        result: Err("karaoke download failed: offline".into()),
    });
    assert_eq!(s.karaoke_setup, KaraokeSetup::Failed);
    assert!(has(&s, "Couldn't start, toggle to retry"));
    assert_eq!(
        control_call(&mut s, "state").unwrap()["karaoke"]["state"],
        "failed"
    );
    // Turning it on again is the retry.
    let _ = s.update(Message::KaraokeToggled(false));
    let _ = s.update(Message::KaraokeToggled(true));
    assert_ne!(s.karaoke_setup, KaraokeSetup::Failed);
    // The engine's own state shows once the files are there.
    s.karaoke_setup = KaraokeSetup::Idle;
    s.karaoke_engine = KaraokeEngineState::Preparing;
    assert!(has(&s, "Preparing…"));
    assert_eq!(
        control_call(&mut s, "state").unwrap()["karaoke"]["state"],
        "preparing"
    );
    s.karaoke_engine = KaraokeEngineState::Playing;
    assert_eq!(s.karaoke_note(), None);
    s.karaoke = false;
    assert_eq!(s.karaoke_note(), None);
    assert_eq!(
        control_call(&mut s, "state").unwrap()["karaoke"]["state"],
        "off"
    );
}

#[test]
fn karaoke_vocals_live_on_their_own_menu_page() {
    let mut s = test_state();
    s.queue.push(mk_track("k1", "Song", "A"));
    s.queue.jump_to(0);
    s.karaoke = true;
    s.karaoke_vocals = 0.25;
    let has = |s: &AppState, label: &str| {
        iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(400.0, 1200.0),
            s.np_menu_card(),
        )
        .find(label)
        .is_ok()
    };
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    // The options page shows the level on the Karaoke row, no slider.
    assert!(has(&s, "Karaoke"));
    assert!(has(&s, "25%"));
    assert!(!has(&s, "Vocals"));
    let _ = s.update(Message::KaraokeShowVocals(true));
    assert!(has(&s, "Vocals"));
    assert!(!has(&s, "Karaoke"), "the page replaces the options");
    // The slider keeps the page open; back returns to the options.
    let _ = s.update(Message::SetKaraokeVocals(0.4));
    assert!(s.karaoke_menu_vocals);
    assert!(has(&s, "40%"));
    let _ = s.update(Message::KaraokeShowVocals(false));
    assert!(has(&s, "Karaoke"));
    // The menu always reopens on its options page.
    let _ = s.update(Message::KaraokeShowVocals(true));
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
    assert!(!s.karaoke_menu_vocals);
}

#[test]
fn settings_view_builds_with_graph_eq() {
    // Widget-tree smoke: Settings (preset buttons, bypass toggle,
    // canvas graph) constructs without panicking.
    let mut s = test_state();
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(Some(
        crate::settings::SettingsSection::Playback,
    ))));
    let _ = s.view();
    // Bypassed, custom, and preset states all build.
    let _ = s.update(Message::EqToggled(false));
    let _ = s.view();
    let _ = s.update(Message::SetEqBand(4, 3.5));
    let _ = s.view();
}

#[test]
fn discovery_sections_nonempty_with_seeded_history() {
    let mut s = test_state();
    let _ = s.update(Message::Like("m1".into()));
    let _ = s.update(Message::Like("m2".into()));
    // Seed plays older than 24h so the Weekly Mix doesn't skip them.
    let old = now_unix() - 5 * 86_400;
    let store = LibraryStore::open(&s.library_path).unwrap();
    store.record_play("m2", old).unwrap();
    store.record_play("m3", old).unwrap();
    let weekly = s.weekly_mix_tracks();
    assert!(!weekly.is_empty(), "weekly mix should be non-empty");
    let forgotten = s.forgotten_tracks();
    // m1 is liked and never played -> forgotten.
    assert!(forgotten.iter().any(|t| t.id == "m1"));
    // Play-all appends via the existing queue path.
    let _ = s.update(Message::PlayWeeklyMix);
    assert_eq!(s.queue.len(), weekly.len());
    assert!(s.status.contains("Weekly Mix"));
    let _ = s.update(Message::PlayForgotten);
    assert_eq!(s.queue.len(), weekly.len() + forgotten.len());
}

#[test]
fn discovery_play_all_empty_is_graceful() {
    let s = test_state();
    assert!(s.weekly_mix_tracks().is_empty());
    assert!(s.forgotten_tracks().is_empty());
    let mut s = s;
    let _ = s.update(Message::PlayWeeklyMix);
    assert!(s.status.contains("nothing to queue"));
    let _ = s.update(Message::PlayForgotten);
    assert!(s.status.contains("nothing to queue"));
}

#[test]
fn scrobble_fields_live_in_settings() {
    let mut s = test_state();
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(Some(
        crate::settings::SettingsSection::Connections,
    ))));
    // The section is below the fold until its scroll lands (probes do
    // not run here): a search brings it to the top.
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Query(
        "scrobbling".into(),
    )));
    {
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(1280.0, 4000.0),
            s.view(),
        );
        // The ListenBrainz field sits right in the dialog.
        assert!(sim.find(s.language.scrobble_lb_token_label()).is_ok());
    }
    // Edits stick around the dialog close.
    let _ = s.update(Message::ScrobbleLbTokenChanged("tok".into()));
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Close));
    assert_eq!(s.scrobble_lb_token, "tok");
}

#[test]
fn connections_section_opens_by_new_and_old_name() {
    use crate::settings::SettingsSection;
    assert_eq!(
        SettingsSection::parse("connections"),
        Some(SettingsSection::Connections)
    );
    assert_eq!(
        SettingsSection::parse("scrobbling"),
        Some(SettingsSection::Connections)
    );
    assert_eq!(
        SettingsSection::Connections.title(Language::English),
        "Connections"
    );
}

#[test]
fn scrobble_toggle_survives_restart() {
    let mut s = test_state();
    let _ = s.update(Message::ScrobbleToggled(true));
    // Secrets ride in memory for the session (the keychain is never
    // touched by unit builds) and survive the dialog close.
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
    let _ = s.update(Message::ScrobbleLbTokenChanged("tok".into()));
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Close));
    assert_eq!(s.scrobble_lb_token, "tok");
    // Non-secrets round-trip through SQLite; tokens do not.
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.scrobble_enabled);
    assert!(again.scrobble_lb_token.is_empty());
}

#[test]
fn seg_button_marks_active_preset() {
    use iced::widget::button::Status;
    let theme = iced::Theme::Dark;
    let on = seg_button(true)(&theme, Status::Hovered);
    let off = seg_button(false)(&theme, Status::Hovered);
    assert_eq!(on.background, Some(iced::Background::Color(tk().text)));
    assert_eq!(
        off.background,
        Some(iced::Background::Color(tk().surface_hover))
    );
    let idle_on = seg_button(true)(&theme, Status::Active);
    let idle_off = seg_button(false)(&theme, Status::Active);
    assert_eq!(idle_on.background, Some(iced::Background::Color(tk().text)));
    assert_eq!(idle_off.background, None);
    // A pressed pick keeps its fill; disabled falls back to idle.
    let pressed_on = seg_button(true)(&theme, Status::Pressed);
    let disabled_off = seg_button(false)(&theme, Status::Disabled);
    assert_eq!(
        pressed_on.background,
        Some(iced::Background::Color(tk().text))
    );
    assert_eq!(disabled_off.background, None);
}

#[test]
fn all_caps_labels_read_in_sentence_case() {
    assert_eq!(
        sentence_case("START RADIO FROM A SONG"),
        "Start radio from a song"
    );
    assert_eq!(sentence_case("SIMILAR TO"), "Similar to");
    assert_eq!(sentence_case("PARECIDO A ÉL"), "Parecido a él");
    // Mixed case is someone's choice, one word may be a name.
    assert_eq!(sentence_case("Similar to ABBA"), "Similar to ABBA");
    assert_eq!(sentence_case("ABBA"), "ABBA");
    assert_eq!(sentence_case(""), "");
}

/// Every weight the app asks for has a bundled face that declares it:
/// the text engine takes no near match and would use a system font.
#[test]
fn bundled_font_has_a_face_per_weight() {
    let mut db = fontdb::Database::new();
    for face in crate::fonts::bundled_fonts() {
        db.load_font_data(face.into_owned());
    }
    let mut weights: Vec<u16> = db.faces().map(|f| f.weight.0).collect();
    weights.sort_unstable();
    assert_eq!(weights, [400, 500, 600, 700]);
    assert_eq!(family_names_of(&db), vec!["Adwaita Sans".to_string()]);
}

#[test]
fn warnings_never_share_the_accent() {
    for theme in ["dark", "light"] {
        let mut s = test_state();
        let _ = s.update(Message::ThemeSelected(theme.into()));
        assert_ne!(warn_color(), tk().accent, "{theme}");
    }
    set_tokens(Tokens::DARK);
}

#[test]
fn eq_flow_rows_fill_first_row_like_flex_wrap() {
    let names: Vec<String> = [
        "Flat",
        "Bass Boost",
        "Treble Boost",
        "Vocal",
        "Rock",
        "Pop",
        "Jazz",
        "Classical",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // Wide body: one strip of 8.
    let wide = eq_flow_rows(&names, 1200.0);
    assert_eq!(wide.len(), 1);
    assert_eq!(wide[0].len(), 8);
    // Tight body: greedy fill beats fixed halves ([5, 3], not [4, 4]),
    // order preserved, every row non-empty.
    let narrow = eq_flow_rows(&names, 380.0);
    assert_eq!(narrow.iter().map(Vec::len).collect::<Vec<_>>(), vec![5, 3]);
    let flat: Vec<&String> = narrow.iter().flatten().collect();
    assert_eq!(flat, names.iter().collect::<Vec<_>>());
    // Empty input: no rows (never a panic, never an empty box row).
    assert!(eq_flow_rows(&[], 1200.0).is_empty());
}

#[test]
fn scrobble_counts_real_listening_once_per_load() {
    let mut s = test_state();
    s.audio = None;
    let _ = s.update(Message::ScrobbleToggled(true));
    s.queue.push(mk_track("dQw4w9WgXcQ", "One", "A"));
    let length = s.audio_duration();
    assert!(length > 60.0, "fixture has a real length: {length}");
    // Starting a song scrobbles nothing (the old bug: it scrobbled on
    // click, before a second was heard).
    s.loading_track = Some("dQw4w9WgXcQ".into());
    let _ = s.scrobble_tick(2.0);
    s.loading_track = None;
    let _ = s.scrobble_tick(2.0);
    assert_eq!(s.scrobble_listened, 0.0, "nothing heard yet");
    assert!(!s.now_playing_sent);
    s.heard_audio = true;
    // Paused time never counts.
    s.paused = true;
    let _ = s.scrobble_tick(2.0);
    assert_eq!(s.scrobble_listened, 0.0);
    s.paused = false;
    // First heard tick: now playing goes out, the start time is kept.
    let _ = s.scrobble_tick(1.0);
    assert!(s.now_playing_sent);
    assert!(s.scrobble_started_at.is_some());
    let due = (length / 2.0).min(240.0);
    while s.scrobble_listened + 1.0 < due {
        let _ = s.scrobble_tick(1.0);
    }
    assert!(!s.scrobble_sent, "short of half the song");
    let _ = s.scrobble_tick(1.0);
    assert!(s.scrobble_sent, "half the song is a scrobble");
    // Once per load: more listening adds nothing.
    let heard = s.scrobble_listened;
    let _ = s.scrobble_tick(1.0);
    assert_eq!(s.scrobble_listened, heard);
    // A new load starts over.
    s.reset_scrobble();
    assert!(!s.scrobble_sent && !s.now_playing_sent);
    assert_eq!(s.scrobble_listened, 0.0);
    assert_eq!(s.scrobble_started_at, None);
}

#[test]
fn every_play_path_resets_the_scrobble() {
    let mut s = test_state();
    let _ = s.update(Message::ScrobbleToggled(true));
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    // Clicking a song no longer scrobbles it on the spot.
    assert!(!s.scrobble_sent);
    s.scrobble_sent = true;
    s.now_playing_sent = true;
    s.scrobble_listened = 99.0;
    // Next (not just click-to-play) starts a fresh count.
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::Prev);
    assert!(!s.scrobble_sent && !s.now_playing_sent);
    assert_eq!(s.scrobble_listened, 0.0);
}

#[test]
fn scrobbling_off_still_counts_but_sends_nothing() {
    let mut s = test_state();
    s.audio = None;
    s.queue.push(mk_track("dQw4w9WgXcQ", "One", "A"));
    s.heard_audio = true;
    let _ = s.scrobble_tick(1.0);
    // Off: no now playing, so turning it on mid-song still announces.
    assert!(!s.now_playing_sent);
    assert_eq!(s.scrobble_listened, 1.0);
}

#[test]
fn scrobble_results_reach_the_status_line() {
    let mut s = test_state();
    let _ = s.update(Message::ScrobbleSubmitted {
        target: "ListenBrainz".into(),
        result: Ok(()),
    });
    assert!(s.status.contains("Scrobbled to ListenBrainz"));
    let _ = s.update(Message::ScrobbleSubmitted {
        target: "Last.fm".into(),
        result: Err("last.fm: timestamp too old".into()),
    });
    assert!(s.status.contains("failed"), "{}", s.status);
    // Now playing failures stay in the log.
    s.status.clear();
    let _ = s.update(Message::ListenBrainzNowPlaying {
        track_id: "m1".into(),
        result: Err("x".into()),
    });
    assert!(s.status.is_empty());
}

/// State ready to send ListenBrainz love/hate for a known song.
fn lb_ready_state(id: &str) -> AppState {
    let mut s = test_state();
    s.audio = None;
    let _ = s.update(Message::ScrobbleToggled(true));
    let _ = s.update(Message::ScrobbleLbTokenChanged("tok".into()));
    s.catalog.insert(id.into(), mk_track(id, "One", "A"));
    s
}

#[test]
fn likes_and_dislikes_become_listenbrainz_love_and_hate() {
    let mut s = lb_ready_state("dQw4w9WgXcQ");
    let id = "dQw4w9WgXcQ".to_string();
    let _ = s.update(Message::Like(id.clone()));
    assert_eq!(s.lb_feedback.get(&id), Some(&1), "like is love");
    let _ = s.update(Message::Dislike(id.clone()));
    assert_eq!(s.lb_feedback.get(&id), Some(&-1), "dislike is hate");
    let _ = s.update(Message::Dislike(id.clone()));
    assert_eq!(s.lb_feedback.get(&id), Some(&0), "undislike clears");
}

#[test]
fn listenbrainz_feedback_needs_scrobbling_a_token_and_a_named_song() {
    // Scrobbling off: nothing goes out.
    let mut s = lb_ready_state("dQw4w9WgXcQ");
    let _ = s.update(Message::ScrobbleToggled(false));
    let _ = s.update(Message::Like("dQw4w9WgXcQ".into()));
    assert!(s.lb_feedback.is_empty());
    // No token: nothing.
    let mut s = lb_ready_state("dQw4w9WgXcQ");
    let _ = s.update(Message::ScrobbleLbTokenChanged(String::new()));
    let _ = s.update(Message::Like("dQw4w9WgXcQ".into()));
    assert!(s.lb_feedback.is_empty());
    // A bare id with no metadata and no msid cannot be named: nothing.
    let mut s = lb_ready_state("dQw4w9WgXcQ");
    let _ = s.update(Message::Like("zzzzzzzzzzz".into()));
    assert!(s.lb_feedback.is_empty());
    // ...but once it plays and ListenBrainz names it, its love goes out.
    let _ = s.update(Message::ListenBrainzNowPlaying {
        track_id: "zzzzzzzzzzz".into(),
        result: Ok(Some("msid".into())),
    });
    assert_eq!(s.lb_feedback.get("zzzzzzzzzzz"), Some(&1));
}

#[test]
fn playing_a_liked_song_sends_its_love_once() {
    let mut s = lb_ready_state("dQw4w9WgXcQ");
    let id = "dQw4w9WgXcQ".to_string();
    // A song with no like or dislike sends nothing on play.
    let _ = s.update(Message::ListenBrainzNowPlaying {
        track_id: id.clone(),
        result: Ok(Some("msid-1".into())),
    });
    assert_eq!(s.lb_msids.get(&id).map(String::as_str), Some("msid-1"));
    assert!(s.lb_feedback.is_empty());
    // A liked song (liked before this session) sends love on play...
    s.like_id(&id);
    let _ = s.update(Message::ListenBrainzNowPlaying {
        track_id: id.clone(),
        result: Ok(None),
    });
    assert_eq!(s.lb_feedback.get(&id), Some(&1));
    // ...once: replays do not resend.
    s.lb_feedback.insert(id.clone(), 1);
    let before = s.lb_feedback.clone();
    let _ = s.update(Message::ListenBrainzNowPlaying {
        track_id: id.clone(),
        result: Ok(None),
    });
    assert_eq!(s.lb_feedback, before);
    // A failed send is forgotten, so the next play retries.
    let _ = s.update(Message::ListenBrainzFeedback {
        track_id: id.clone(),
        score: 1,
        result: Err("http 503".into()),
    });
    assert!(!s.lb_feedback.contains_key(&id));
    // No match stays recorded (no lookup on every play).
    s.lb_feedback.insert(id.clone(), 1);
    let _ = s.update(Message::ListenBrainzFeedback {
        track_id: id.clone(),
        score: 1,
        result: Ok(false),
    });
    assert_eq!(s.lb_feedback.get(&id), Some(&1));
}

#[test]
fn mpris_publish_never_panics_headless() {
    // No handle (tests): publish is a no-op.
    let s = test_state();
    s.publish_mpris();
    // Volume clamping + status mapping are covered by publish internals;
    // reaching here without a handle or bus is the assertion.
}

#[test]
fn mpris_publishes_track_and_status_to_shared_handle() {
    let handle: yutu_desktop::SharedPlayer =
        std::sync::Arc::new(std::sync::Mutex::new(yutu_desktop::MprisPlayer::default()));
    let mut s = test_state();
    s.mpris = Some(handle.clone());
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let player = handle.lock().unwrap();
    assert_eq!(player.now_playing().title, "Come Together");
    assert_eq!(player.now_playing().artist, "The Beatles");
    assert_eq!(player.status(), yutu_desktop::PlaybackStatus::Playing);
    assert_eq!(player.volume(), f64::from(s.volume));
    drop(player);
    // Pause propagates too.
    let _ = s.update(Message::TogglePause);
    assert_eq!(
        handle.lock().unwrap().status(),
        yutu_desktop::PlaybackStatus::Paused
    );
}

#[test]
fn click_to_play_loads_then_resolves_or_reports() {
    let mut s = test_state();
    // Clicking a song marks it loading (fetch runs async, no network here).
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    assert!(s.status.contains("Loading"));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    // Stale arrival (user moved on): dropped silently, and the new
    // load's flag survives so its own resolve still lands.
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Ok(vec![1, 2, 3]),
    });
    assert_eq!(s.loading_track.as_deref(), Some("m2"));
    assert!(s.queue.current().map(|t| t.id.as_str()) == Some("m2"));
    // Fetch failure for the current track retries the same load.
    let _ = s.update(Message::StreamResolved {
        video_id: "m2".into(),
        result: Err("403 Forbidden".into()),
    });
    assert_eq!(s.loading_track.as_deref(), Some("m2"));
    assert!(s.status.contains("retrying"));
}

#[test]
fn stream_resolved_reports_errors() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    // First failure retries the same load (never stuck on one flake).
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Err("403 Forbidden".into()),
    });
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    assert!(s.status.contains("retrying"));
    // Budget exhausted on a single track: honest error, loader clear.
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Err("403 Forbidden".into()),
    });
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Err("403 Forbidden".into()),
    });
    assert!(s.status.contains("end of queue"), "status: {}", s.status);
    assert_eq!(s.loading_track, None);
    // Empty bytes: whatever the backend does (play async / refuse /
    // no device), it must settle loading and report: never panic.
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Ok(Vec::new()),
    });
    assert_eq!(s.loading_track, None);
    assert!(
        s.status.contains("Playing:")
            || s.status.contains("no audio device")
            || s.status.contains("failed"),
        "unexpected status: {}",
        s.status
    );
}

#[test]
fn queue_many_merges_catalog_art() {
    let mut s2 = test_state();
    s2.catalog.insert(
        "m1".into(),
        Track {
            id: "m1".into(),
            title: "M1".into(),
            artist: "A".into(),
            album: None,
            album_id: None,
            duration_secs: 1,
            thumbnail_url: Some("https://example.invalid/cover".into()),
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        },
    );
    let _ = s2.update(Message::CreatePlaylist("Gym".into()));
    let pid = s2.user_playlists[0].id.clone();
    s2.user_playlists[0].tracks.push(Track {
        id: "m1".into(),
        title: "M1".into(),
        artist: "A".into(),
        album: None,
        album_id: None,
        duration_secs: 1,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    });
    let _ = s2.update(Message::PlayPlaylist(pid));
    assert_eq!(
        s2.queue.items()[0].thumbnail_url.as_deref(),
        Some("https://example.invalid/cover")
    );
}

#[test]
fn user_playlists_survive_restart() {
    let path = std::env::temp_dir().join(format!("yutu-test-restart-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let p = path.to_string_lossy().into_owned();
    let (mut s, _) = AppState::with_library_path(p.clone());
    for t in yutu_core::MockBackend::fixture_tracks() {
        s.catalog.insert(t.id.clone(), t);
    }
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: pid.clone(),
        track_id: "m1".into(),
    });
    drop(s);
    let (s2, _) = AppState::with_library_path(p);
    assert_eq!(s2.user_playlists.len(), 1);
    assert_eq!(s2.user_playlists[0].title, "Gym");
    assert_eq!(s2.user_playlists[0].tracks.len(), 1);
    assert_eq!(s2.user_playlists[0].tracks[0].id, "m1");
    // Loaded ids reserve the sequence: next create must not collide.
    // (seq resumes from max uN.)
    // Startup seeding: the persisted track resolves with no search.
    assert!(s2.find_track("m1").is_some());
}

#[test]
fn favorites_survive_restart_without_search() {
    let path = std::env::temp_dir().join(format!(
        "yutu-test-fav-restart-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let p = path.to_string_lossy().into_owned();
    let (mut s, _) = AppState::with_library_path(p.clone());
    // Like via the full catalog row (search result shape with art).
    let liked = Track {
        id: "stone-cold".into(),
        title: "Stone Cold Crazy".into(),
        artist: "Queen".into(),
        album: Some("Sheer Heart Attack".into()),
        album_id: None,
        duration_secs: 135,
        thumbnail_url: Some("https://example.invalid/s".into()),
        thumbnail_large_url: Some("https://example.invalid/l".into()),
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.catalog.insert(liked.id.clone(), liked.clone());
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: AppState::FAVORITES_ID.into(),
        track_id: liked.id.clone(),
    });
    assert!(s.liked.contains("stone-cold"));
    drop(s);
    // Fresh launch with no search: Favorites renders from the cache.
    let (s2, _) = AppState::with_library_path(p);
    assert!(s2.liked.contains("stone-cold"));
    let favs = s2.favorite_tracks();
    assert_eq!(favs.len(), 1, "liked song must survive restart");
    assert_eq!(favs[0].title, "Stone Cold Crazy");
    assert_eq!(favs[0].artist, "Queen");
    assert!(s2.find_track("stone-cold").is_some());
    // Art seeded too (no placeholder after restart).
    assert!(s2.find_track("stone-cold").unwrap().thumbnail_url.is_some());
}

#[test]
fn register_tracks_writes_through_to_cache() {
    let mut s = test_state();
    let t = mk_track("cache-me", "Cached", "Someone");
    let _ = s.register_tracks(vec![t]);
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert!(store.cached_track("cache-me").unwrap().is_some());
}

#[test]
fn hydrated_tracks_register_cache_and_warm() {
    let mut s = test_state();
    s.like_id("hydra");
    assert!(s.find_track("hydra").is_none());
    let incoming = Track {
        id: "hydra".into(),
        title: "Hydra Song".into(),
        artist: "Queen".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: Some("https://example.invalid/s".into()),
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    let _ = s.update(Message::TracksHydrated {
        requested: vec!["hydra".into()],
        tracks: vec![incoming],
    });
    // Catalog + Favorites now resolve with no search.
    assert!(s.find_track("hydra").is_some());
    assert_eq!(s.favorite_tracks().len(), 1);
    assert_eq!(s.favorite_tracks()[0].title, "Hydra Song");
    // Cache write-through: a restart would keep it.
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert!(store.cached_track("hydra").unwrap().is_some());
}

#[test]
fn unknown_ids_fetch_instead_of_not_found() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("ghost".into()));
    assert!(s.status.contains("Fetching info"));
    let _ = s.update(Message::QueueTrack("ghost2".into()));
    assert!(s.status.contains("Fetching info"));
    let _ = s.update(Message::PlayNext("ghost3".into()));
    assert!(s.status.contains("Fetching info"));
}

#[test]
fn startup_does_zero_network_work() {
    // A bare liked id (old install, no cached row) must not trigger
    // any fetch or write during open: the window appears instantly,
    // cached titles plus disk covers paint first.
    let path = std::env::temp_dir().join(format!(
        "yutu-test-lazy-start-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let p = path.to_string_lossy().into_owned();
    {
        let store = LibraryStore::open(&p).unwrap();
        store.like("bare-like").unwrap();
    }
    let (mut s, _) = AppState::with_library_path(p);
    assert!(s.liked.contains("bare-like"));
    // Nothing resolved yet (no eager sweep), nothing in flight.
    assert!(s.find_track("bare-like").is_none());
    assert!(s.hydrating.is_empty());
    assert!(s.artwork_loading.is_empty());
    assert!(!s.lazy_init_done);
    // First Tick after the window shows: Home (the feed) lists no
    // library songs, so none is looked up.
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    assert!(s.lazy_init_done);
    assert!(s.hydrating.is_empty());
    // A page that lists it does.
    let _ = s.update(Message::Navigate(Route::Discovery));
    assert!(s.hydrating.contains("bare-like"));
}

#[test]
fn local_pages_hydrate_only_a_screenful() {
    let mut s = test_state();
    // 20 bare liked ids, a page that lists liked songs.
    for i in 0..20 {
        s.like_id(&format!("bare-{i}"));
    }
    s.route = Route::Discovery;
    let _ = s.ensure_visible_tasks();
    // Capped small batch, deduped in flight.
    assert!(!s.hydrating.is_empty());
    assert!(s.hydrating.len() <= 8);
    let n = s.hydrating.len();
    // Second call while in flight: no duplicates, no growth.
    let _ = s.ensure_visible_tasks();
    assert_eq!(s.hydrating.len(), n);
}

#[test]
fn navigation_hydrates_playlist_head_only() {
    let mut s = test_state();
    // Playlist with 30 bare ids (no catalog rows at all).
    let tracks: Vec<Track> = (0..30)
        .map(|i| Track {
            id: format!("pl-{i}"),
            title: format!("Song {i}"),
            artist: "Someone".into(),
            album: None,
            album_id: None,
            duration_secs: 200,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        })
        .collect();
    s.user_playlists.push(Playlist {
        id: "u9".into(),
        title: "Big".into(),
        tracks,
    });
    let _ = s.update(Message::OpenPlaylist("u9".into()));
    assert_eq!(s.route, Route::PlaylistDetail("u9".into()));
    // Visible scope is the head (15), metadata batch capped at 8.
    assert!(s.hydrating.len() <= 8);
    assert!(!s.hydrating.is_empty());
}

#[test]
fn visible_ids_capped_per_route() {
    let mut s = test_state();
    for i in 0..30 {
        s.like_id(&format!("v-{i}"));
    }
    s.route = Route::Discovery;
    assert!(s.visible_ids().len() <= 12);
    s.route = Route::Home;
    // Home is the feed: its songs bring their own metadata.
    assert!(s.visible_ids().is_empty());
}

#[test]
fn hydrated_empty_cools_down_before_navigation_retries() {
    let mut s = test_state();
    s.hydrating.insert("retry-me".into());
    let _ = s.update(Message::TracksHydrated {
        requested: vec!["retry-me".into()],
        tracks: vec![],
    });
    assert!(!s.hydrating.contains("retry-me"));
    // Unresolvable ids cool down: an immediate re-scan (art arrival
    // chaining) must not re-probe at once.
    s.like_id("retry-me");
    s.route = Route::Discovery;
    let _ = s.ensure_visible_tasks();
    assert!(!s.hydrating.contains("retry-me"));
}

#[test]
fn menu_open_warms_the_hero_header_key() {
    // Regression: row slots warm the row raster only, but menu
    // headers render the 544px hero (menus never scroll-sweep).
    redirect_art_cache();
    let mut s = test_state();
    let t = Track {
        id: "menu-hero".into(),
        title: "Menu Hero".into(),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: Some("https://example.invalid/ms=w60-h60-l90-rj".into()),
        thumbnail_large_url: Some("https://example.invalid/ml=w120-h120-l90-rj".into()),
        plays: None,
        is_video: false,
        explicit: false,
    };
    let hero = yutu_core::hires_thumb_url(t.thumbnail_large_url.as_deref().unwrap(), 544);
    s.catalog.insert(t.id.clone(), t);
    let _ = s.update(Message::OpenContext("menu-hero".into()));
    assert!(
        s.artwork_loading.contains(&hero),
        "menu header hero must warm on open"
    );
}

#[test]
fn failed_hero_cools_down_like_failed_thumbs() {
    // `large_art_task` must respect the failure cooldown, or every
    // chained re-scan refetches dead heroes in a loop.
    redirect_art_cache();
    let mut s = test_state();
    let url = "https://example.invalid/dead-hero=w60-h60-l90-rj".to_string();
    let t = Track {
        id: "dead-hero".into(),
        title: "Dead Hero".into(),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: Some(url.clone()),
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.catalog.insert(t.id.clone(), t.clone());
    let hero = yutu_core::hires_thumb_url(&url, 544);
    let _ = s.update(Message::ArtworkReady {
        url: hero.clone(),
        result: Err("404".into()),
    });
    assert!(s.large_art_task(&t).is_none());
}

#[test]
fn failed_artwork_cools_down_against_chained_rescans() {
    let mut s = test_state();
    let url = "https://example.invalid/dead.jpg".to_string();
    let t = Track {
        id: "dead-art".into(),
        title: "Dead Art".into(),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: Some(url.clone()),
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.catalog.insert(t.id.clone(), t);
    s.history.push("dead-art".into());
    s.route = Route::Discovery;
    let _ = s.ensure_visible_tasks();
    assert!(s.artwork_loading.contains(&url));
    // The fetch fails: completion chaining must not requeue at once.
    let _ = s.update(Message::ArtworkReady {
        url: url.clone(),
        result: Err("404".into()),
    });
    assert!(!s.artwork_loading.contains(&url));
    let _ = s.ensure_visible_tasks();
    assert!(
        !s.artwork_loading.contains(&url),
        "failed covers cool down instead of refetch-looping"
    );
}

#[test]
fn artwork_ready_chains_the_capped_remainder() {
    // Batch cap (12 tasks per sweep) leaves remainder on long lists;
    // each arrival re-scans visible so the rest still loads.
    redirect_art_cache();
    let mut s = test_state();
    for i in 0..8 {
        let id = format!("chain-{i}");
        s.catalog.insert(
            id.clone(),
            Track {
                id: id.clone(),
                title: format!("Chain {i}"),
                artist: "Someone".into(),
                album: None,
                album_id: None,
                duration_secs: 200,
                thumbnail_url: Some(format!("https://example.invalid/c{i}.jpg")),
                thumbnail_large_url: None,
                plays: None,
                is_video: false,
                explicit: false,
            },
        );
        s.history.push(id);
    }
    s.route = Route::Discovery;
    let _ = s.ensure_visible_tasks();
    let first_batch = s.artwork_loading.len();
    assert!(first_batch > 0);
    // One arrival chains the remainder: still progress, no duplicates.
    let url = s.artwork_loading.iter().next().unwrap().clone();
    let _ = s.update(Message::ArtworkReady {
        url: url.clone(),
        result: Ok(vec![0u8; 1024]),
    });
    assert!(s.artwork.contains_key(&url));
    assert!(
        !s.artwork_loading.is_empty(),
        "chained scan picks up the capped remainder"
    );
}

/// Process-unique art cache dir shared by all art tests (same
/// value in every test, so parallel `set_var` races are benign;
/// urls stay unique per test so files never collide; nanos-unique
/// so stale files from past runs cannot linger).
pub(crate) fn redirect_art_cache() -> String {
    pub(crate) static DIR: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let dir = DIR
        .get_or_init(|| {
            let ns = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            std::env::temp_dir()
                .join(format!("yutu-test-art-{}-{ns}", std::process::id()))
                .to_string_lossy()
                .into_owned()
        })
        .clone();
    std::env::set_var("YUTU_TEST_ART_DIR", &dir);
    dir
}

/// Track with both art keys (rows read the row raster, heroes the
/// 544px key, like real search hits).
fn art_track(id: &str) -> Track {
    Track {
        id: id.into(),
        title: id.into(),
        artist: "A".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: Some(format!("https://example.invalid/{id}.jpg=w60-h60-l90-rj")),
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    }
}

#[test]
fn scroll_sweep_fetches_only_the_viewport() {
    redirect_art_cache();
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    s.search_query = "ab".into();
    s.route = Route::Search;
    s.search_filter = SearchFilter::Songs;
    s.results.tracks = (0..30).map(|i| art_track(&format!("sw{i}"))).collect();
    // Top of list: head urls fetch, tail does not.
    let _ = s.update(Message::Scrolled("body", 0.0));
    assert!(s.artwork_loading.iter().any(|u| u.contains("sw0.jpg")));
    assert!(!s.artwork_loading.iter().any(|u| u.contains("sw29.jpg")));
    let first = s.artwork_loading.len();
    assert!(first > 0);
    // Same bucket immediately: storm collapses, nothing new.
    let _ = s.update(Message::Scrolled("body", 10.0));
    assert_eq!(s.artwork_loading.len(), first);
    // Deep scroll: a new bucket fetches the window head (cap 12).
    let _ = s.update(Message::Scrolled("body", 1200.0));
    assert!(s.artwork_loading.iter().any(|u| u.contains("sw13.jpg")));
    assert!(!s.artwork_loading.iter().any(|u| u.contains("sw29.jpg")));
    // Completing the head lets the next sweep progress the tail
    // (single thumb key per row now: each 12-task batch covers
    // twice the rows the old two-key batches did).
    for url in s.artwork_loading.clone() {
        let _ = s.update(Message::ArtworkReady {
            url,
            result: Ok(vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x00, 0x10]),
        });
    }
    let _ = s.update(Message::Scrolled("body", 1320.0));
    assert!(s.artwork_loading.iter().any(|u| u.contains("sw25.jpg")));
    assert_eq!(
        s.scroll_offsets.get("body").copied().unwrap_or(-1.0),
        1320.0
    );
}

#[test]
fn history_row_slots_cover_scrolled_tail() {
    redirect_art_cache();
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    for i in 0..30 {
        let id = format!("hh{i}");
        s.catalog.insert(id.clone(), art_track(&id));
        s.history_full.push(HistoryEntry {
            track_id: id,
            played_at_unix: now_unix() - i as i64 * 60,
        });
    }
    s.route = Route::History;
    let slots = s.art_slots("body");
    // Tail rows get slots too, not just the nav-time head (12).
    assert!(slots.len() > 12, "slots: {}", slots.len());
    assert!(slots.iter().any(|(u, _)| u.contains("hh0.jpg")));
    assert!(slots.iter().any(|(u, _)| u.contains("hh29.jpg")));
    // Deep scroll fetches the window head first (12-task batches);
    // completing it chains the tail, same as the search sweep.
    let _ = s.update(Message::Scrolled("body", 1200.0));
    assert!(s.artwork_loading.iter().any(|u| u.contains("hh10.jpg")));
    for url in s.artwork_loading.clone() {
        let _ = s.update(Message::ArtworkReady {
            url,
            result: Ok(vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x00, 0x10]),
        });
    }
    let _ = s.update(Message::Scrolled("body", 1320.0));
    assert!(s.artwork_loading.iter().any(|u| u.contains("hh29.jpg")));
}

#[test]
fn search_row_slots_follow_pitch() {
    redirect_art_cache();
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    s.route = Route::Search;
    s.search_filter = SearchFilter::Songs;
    s.results.tracks = vec![art_track("a"), art_track("b"), art_track("c")];
    let slots = s.art_slots("body");
    // Chips + spacing head, then exact 58px pitch per row: one
    // thumb slot per row (heroes warm on demand, never per row).
    let ya: Vec<f32> = slots
        .iter()
        .filter(|(u, _)| u.contains("/a.jpg"))
        .map(|(_, y)| *y)
        .collect();
    let yb: Vec<f32> = slots
        .iter()
        .filter(|(u, _)| u.contains("/b.jpg"))
        .map(|(_, y)| *y)
        .collect();
    assert_eq!(ya, vec![BODY_PAD + 34.0 + SEARCH_CHIPS_GAP]);
    assert_eq!(yb.len(), 1);
    assert!((yb[0] - ya[0] - 58.0).abs() < 0.01);
}

#[test]
fn queue_slots_use_divider_pitch() {
    redirect_art_cache();
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    for id in ["q0", "q1", "q2"] {
        s.queue.push(art_track(id));
    }
    let slots = s.art_slots("queue");
    // One thumb slot per row (heroes warm on demand).
    let y0: Vec<f32> = slots
        .iter()
        .filter(|(u, _)| u.contains("q0.jpg"))
        .map(|(_, y)| *y)
        .collect();
    let y1: Vec<f32> = slots
        .iter()
        .filter(|(u, _)| u.contains("q1.jpg"))
        .map(|(_, y)| *y)
        .collect();
    assert_eq!(y0, vec![0.0]);
    // One row pitch + hairline between (never leading).
    assert_eq!(y1.len(), 1);
    let pitch = QUEUE_ROW_H + DIVIDER_PX;
    assert!(y1.iter().all(|y| (y - pitch).abs() < 0.01));
}

#[test]
fn grid_cols_follow_center_width() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    // (1280 - 16 - 235 - 8 - 285 - 8 - 40) = 688, / (HOME_CARD_W + 10).
    assert_eq!(s.content_width(), 688.0);
    assert_eq!(s.grid_cols(), 3);
}

#[test]
fn lazy_image_never_fetches_from_view() {
    redirect_art_cache();
    let s = test_state();
    // Placeholder builds with no cache touch and no fetch state.
    let _ = s.lazy_image(None, 40.0);
    assert!(s.artwork.is_empty());
    assert!(s.artwork_loading.is_empty());
    // Cached handle renders from memory (still no fetch).
    let mut s = s;
    s.artwork.insert(
        "https://example.invalid/cached.jpg".into(),
        (
            iced::widget::image::Handle::from_bytes(vec![0u8; 600]),
            std::time::Instant::now(),
        ),
    );
    let _ = s.lazy_image(Some("https://example.invalid/cached.jpg"), 40.0);
    assert!(s.artwork_loading.is_empty());
}

#[test]
fn artwork_ready_saves_every_cover_to_disk() {
    let dir = redirect_art_cache();
    let mut s = test_state();
    let url = "https://i.ytimg.com/vi/saveall/hqdefault.jpg".to_string();
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x00, 0x10];
    jpeg.resize(1024, 0);
    let _ = s.update(Message::ArtworkReady {
        url: url.clone(),
        result: Ok(jpeg),
    });
    assert!(s.artwork.contains_key(&url));
    assert!(
        artwork_path_in(&dir, &url).is_some(),
        "fetched covers persist to disk"
    );
}

/// Backdate a file's mtime by `secs` (wall-clock: hermetic no
/// matter the machine uptime, unlike `Instant` arithmetic).
fn backdate(path: &std::path::Path, secs: u64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(secs);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

#[test]
fn art_age_fresh_spans_the_ttl() {
    assert!(art_age_fresh(std::time::Duration::from_secs(60)));
    assert!(art_age_fresh(std::time::Duration::from_secs(
        ART_CACHE_TTL_SECS
    )));
    assert!(!art_age_fresh(std::time::Duration::from_secs(
        ART_CACHE_TTL_SECS + 1
    )));
}

#[test]
fn expired_artwork_reads_as_missing() {
    let base = std::env::temp_dir().join(format!(
        "yutu-test-ttl-{}-{}",
        std::process::id(),
        TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let dir = base.to_string_lossy().into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    let fresh_url = "https://i.ytimg.com/vi/ttlfresh/hqdefault.jpg";
    let old_url = "https://i.ytimg.com/vi/ttlold/hqdefault.jpg";
    save_artwork_in(&dir, fresh_url, &[0xFF, 0xD8, 0xFF, 0xE0]);
    save_artwork_in(&dir, old_url, &[0xFF, 0xD8, 0xFF, 0xE0]);
    // Age one cover past the TTL: it reads as missing (the file
    // itself stays until a prune sweep: offline viewers keep
    // their bytes until a fetch can replace them).
    let old_path = artwork_path_in(&dir, old_url).expect("present before ageing");
    backdate(std::path::Path::new(&old_path), ART_CACHE_TTL_SECS + 3600);
    assert!(
        artwork_path_in(&dir, old_url).is_none(),
        "day-old covers refetch"
    );
    assert!(
        std::path::Path::new(&old_path).exists(),
        "expired files survive reads; prune sweeps them"
    );
    assert!(artwork_path_in(&dir, fresh_url).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prune_sweeps_expired_before_size_cap() {
    let base = std::env::temp_dir().join(format!(
        "yutu-test-ttl-prune-{}-{}",
        std::process::id(),
        TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let dir = base.to_string_lossy().into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(base.join("fresh.bin"), vec![0u8; 8]).unwrap();
    std::fs::write(base.join("old.bin"), vec![0u8; 8]).unwrap();
    backdate(&base.join("old.bin"), ART_CACHE_TTL_SECS + 3600);
    // No size pressure at all: expiry alone sweeps.
    prune_artwork_dir_in(&dir, u64::MAX);
    assert!(!base.join("old.bin").exists());
    assert!(base.join("fresh.bin").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn memory_art_expires_after_ttl() {
    redirect_art_cache();
    let mut s = test_state();
    // Fresh entries render from memory with no fetch.
    s.artwork.insert(
        "https://example.invalid/mem-fresh".into(),
        (
            iced::widget::image::Handle::from_bytes(vec![0u8; 600]),
            std::time::Instant::now(),
        ),
    );
    assert!(s.art_mem("https://example.invalid/mem-fresh").is_some());
    // Unknown urls miss memory (and the empty test dir): the view
    // holds the placeholder and never fetches itself.
    assert!(s.art_mem("https://example.invalid/mem-ghost").is_none());
    let _ = s.lazy_image(Some("https://example.invalid/mem-ghost"), 40.0);
    assert!(s.artwork_loading.is_empty());
    // The TTL comparison itself is pinned by
    // `art_age_fresh_spans_the_ttl` (past `Instant`s cannot be
    // fabricated hermetically: `Instant` is uptime, not wall time).
}

#[test]
fn history_and_lyrics_caches_stay_capped() {
    redirect_art_cache();
    let mut s = test_state();
    for i in 0..HISTORY_CAP + 50 {
        s.push_history(format!("h{i}"));
    }
    assert_eq!(s.history.len(), HISTORY_CAP);
    assert_eq!(s.history.last().unwrap(), "h549");
    #[cfg(feature = "lyrics")]
    {
        for i in 0..LYRICS_CACHE_CAP + 10 {
            s.cache_lyrics(
                format!("l{i}"),
                yutu_core::LyricsResult {
                    instrumental: false,
                    synced: vec![],
                    plain: String::new(),
                },
                LyricsProvider::Lrclib,
            );
        }
        assert!(s.lyrics_cache.len() <= LYRICS_CACHE_CAP);
    }
}

#[test]
fn album_menu_open_warms_the_header_key() {
    // Coll menus never sweep: the 544 header key warms on open
    // (rows stage the small raster only).
    redirect_art_cache();
    let mut s = test_state();
    s.page_albums.push(Album {
        id: "ma1".into(),
        title: "Menu Album".into(),
        artist: "Someone".into(),
        year: None,
        thumbnail_url: Some("https://example.invalid/ma=w60-h60-l90-rj".into()),
    });
    let _ = s.update(Message::OpenAlbumMenu("ma1".into()));
    assert!(s.coll_menu.is_some());
    assert!(
        s.artwork_loading.iter().any(|u| u.contains("=w544-h544")),
        "menu 544 key must warm on open"
    );
}

#[test]
fn stage_search_warms_row_rasters_not_heroes() {
    // Staging both rasters double-fetches under the task gates;
    // rows display the small key, heroes warm on demand.
    redirect_art_cache();
    let mut s = test_state();
    let bundle = bundle_of(SearchResults {
        tracks: vec![],
        albums: vec![Album {
            id: "sa1".into(),
            title: "Staged".into(),
            artist: "Someone".into(),
            year: None,
            thumbnail_url: Some("https://example.invalid/sa=w60-h60-l90-rj".into()),
        }],
        artists: vec![],
        playlists: vec![],
        ..Default::default()
    });
    let _ = s.stage_search(bundle);
    assert!(s.artwork_loading.iter().any(|u| u.contains("sa=w120-h120")));
    assert!(
        !s.artwork_loading.iter().any(|u| u.contains("=w544-h544")),
        "staged coll keys stay small"
    );
}

#[test]
fn mem_cap_evicts_oldest_half_not_everything() {
    redirect_art_cache();
    let mut s = test_state();
    for i in 0..ART_MEM_CAP {
        s.artwork.insert(
            format!("https://example.invalid/old-{i}.jpg"),
            (
                iced::widget::image::Handle::from_bytes(vec![0u8; 600]),
                std::time::Instant::now(),
            ),
        );
    }
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x00, 0x10];
    jpeg.resize(1024, 0);
    let fresh = "https://example.invalid/fresh.jpg".to_string();
    let _ = s.update(Message::ArtworkReady {
        url: fresh.clone(),
        result: Ok(jpeg),
    });
    // Half the stale entries go (amortized), the fresh arrival stays,
    // and the cap holds: the old `clear()` refetched the viewport at
    // once and spiked straight back to the cap.
    assert_eq!(s.artwork.len(), ART_MEM_CAP / 2 + 1);
    assert!(s.art_mem(&fresh).is_some());
}

#[test]
fn prune_artwork_dir_evicts_oldest_first() {
    let base = std::env::temp_dir().join(format!(
        "yutu-test-prune-{}-{}",
        std::process::id(),
        TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let dir = base.to_string_lossy().into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.bin", "b.bin", "c.bin"] {
        std::fs::write(base.join(name), vec![0u8; 8]).unwrap();
    }
    // 24 bytes live, cap 10: two files must go, one survives.
    prune_artwork_dir_in(&dir, 10);
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    assert_eq!(left.len(), 1);
    let total: u64 = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum();
    assert!(total <= 10);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_artwork_replaces_sibling_extensions() {
    let base = std::env::temp_dir().join(format!(
        "yutu-test-ext-{}-{}",
        std::process::id(),
        TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let dir = base.to_string_lossy().into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    let url = "https://i.ytimg.com/vi/changing/hqdefault.jpg";
    save_artwork_in(&dir, url, &[0xFF, 0xD8, 0xFF, 0xE0]);
    assert!(artwork_path_in(&dir, url).is_some());
    // Same stem, new content type: the stale jpg must not shadow it.
    save_artwork_in(&dir, url, &[0x89, b'P', b'N', b'G', 0x0D, 0x0A]);
    let path = artwork_path_in(&dir, url).expect("png wins");
    assert!(path.ends_with(".png"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Synced fixture: two verses, a stanza gap, then a third verse.
/// `position_secs` picks the highlight; geometry is hand-checked
/// below (window 1230x800, default sidebars: the stacked Now Playing,
/// just under the two-column width, with the full 560px lyrics column).
fn synced_state(pos_secs: f64) -> AppState {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1230.0, 800.0)));
    s.queue.push(mk_track("m1", "T", "A"));
    s.lyrics_cache.insert(
        ("m1".into(), LyricsProvider::Lrclib),
        yutu_core::LyricsResult {
            plain: String::new(),
            synced: vec![
                yutu_core::LyricLine {
                    start_ms: 0,
                    text: "aaa".into(),
                    ..Default::default()
                },
                yutu_core::LyricLine {
                    start_ms: 5000,
                    text: String::new(),
                    ..Default::default()
                },
                yutu_core::LyricLine {
                    start_ms: 5000,
                    text: "bbb".into(),
                    ..Default::default()
                },
                yutu_core::LyricLine {
                    start_ms: 10000,
                    text: "ccc".into(),
                    ..Default::default()
                },
            ],
            instrumental: false,
        },
    );
    s.drawer_open = true;
    s.position_secs = pos_secs;
    s
}

#[test]
fn now_playing_verses_fade_toward_the_viewport_edges() {
    let mut s = synced_state(1.0);
    s.drawer_view_h = Some(400.0);
    s.drawer_scroll = 100.0;
    // The follow anchor (100 + a third of 400) is full; both edges
    // keep the floor.
    let anchor = 100.0 + 400.0 * LYRIC_ANCHOR_FRAC;
    assert_eq!(s.lyric_edge_fade(anchor, None), 1.0);
    let edge = s.lyric_edge_fade(100.0, None);
    assert!((edge - LYRIC_FADE_FLOOR).abs() < 1e-4, "got {edge}");
    assert!((s.lyric_edge_fade(500.0, None) - edge).abs() < 1e-4);
    assert_eq!(s.lyric_edge_fade(900.0, None), edge);
    // Fades steadily on the way out, scaled by the room on each side
    // (twice as much below the anchor as above it).
    let near = s.lyric_edge_fade(anchor + 100.0, None);
    let far = s.lyric_edge_fade(anchor + 160.0, None);
    assert!(1.0 > near && near > far && far > edge);
    assert!((near - s.lyric_edge_fade(anchor - 50.0, None)).abs() < 1e-4);
    // An anchor (the live verse while follow runs) moves the center:
    // a verse near the top stays full when it is the live one.
    assert_eq!(s.lyric_edge_fade(120.0, Some(120.0)), 1.0);
    // The view builds with the fade on (both layouts).
    let _ = s.lyrics_content_in("m1", 560.0, Some(LYRIC_HERO_H + LYRIC_LIST_GAP));
    let _ = s.drawer_view();
}

#[test]
fn two_column_lyrics_scroll_under_a_fixed_stepper() {
    // Wide enough for art beside lyrics: the provider stepper sits
    // above the scroll, so the lyrics start under the head pad only.
    let mut s = synced_state(1.0);
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 900.0)));
    assert!(s.np_two_col());
    s.drawer_view_h = Some(500.0);
    let col_w = s.lyrics_col_w();
    let h0 = s.lyric_row_h("aaa", None, 0, col_w);
    let head = s.lyric_head_pad();
    assert_eq!(s.lyric_list_top(), head);
    let y0 = s.lyric_center_y("m1", 0).expect("verse 0 targets");
    assert!(
        (y0 - (head + h0 / 2.0 - 500.0 / 3.0)).abs() < 0.5,
        "got {y0}"
    );
    let _ = s.drawer_view();
}

#[test]
fn first_two_column_verse_reaches_the_follow_anchor() {
    // Room above the lyrics lets the first (single-line) verse center
    // on the anchor, like the tail pad does for the last one: its
    // target lands at the top (zero), never below the floor.
    let mut s = synced_state(1.0);
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 900.0)));
    s.drawer_view_h = Some(540.0);
    let head = s.lyric_head_pad();
    assert!(head > 100.0 && head < 180.0, "got {head}");
    let y0 = s.lyric_center_y("m1", 0).expect("verse 0 targets");
    assert!(y0.abs() < 0.5, "got {y0}");
    // The pad follows the viewport only, never the live verse.
    let mut s1 = synced_state(6.0);
    let _ = s1.update(Message::WindowResized(iced::Size::new(1600.0, 900.0)));
    s1.drawer_view_h = Some(540.0);
    assert_eq!(s1.lyric_head_pad(), head);
    // One column: the hero sits above, no head pad.
    let _ = s.update(Message::WindowResized(iced::Size::new(700.0, 900.0)));
    assert!(!s.np_two_col());
    assert_eq!(s.lyric_head_pad(), 0.0);
    assert_eq!(s.lyric_list_top(), LYRIC_HERO_H + LYRIC_LIST_GAP);
}

#[test]
fn fullscreen_resume_pill_sits_above_the_bar_reveal_band() {
    let mut s = synced_state(1.0);
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 900.0)));
    // Windowed: no lift.
    assert_eq!(s.resume_pill_lift(), 0.0);
    s.np_fullscreen = true;
    s.np_fs_anim = 1.0;
    // Fullscreen: the lyrics reach the window edge (no padding), and
    // the pill (16px off it) clears the band that reveals the bar.
    assert_eq!(s.np_edge_pad(), 0.0);
    let pill_bottom = 900.0 - 16.0 - s.resume_pill_lift();
    assert!(pill_bottom < 900.0 - s.player_zone_h() - NP_FULLSCREEN_BAR_SLACK);
    s.cursor = Some(iced::Point::new(800.0, pill_bottom - 10.0));
    assert!(!s.np_fullscreen_bar_shown());
}

#[test]
fn resume_pill_follows_the_lyrics_alignment() {
    // Two columns: left-aligned verses, the pill centers a third in.
    let mut s = synced_state(1.0);
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 900.0)));
    assert!(s.np_two_col());
    let pad = s.resume_pill_right_pad();
    assert!((pad - s.lyrics_col_w() * RESUME_PILL_RIGHT_FRAC).abs() < 0.01);
    // One column: centered verses, centered pill.
    let _ = s.update(Message::WindowResized(iced::Size::new(700.0, 900.0)));
    assert_eq!(s.resume_pill_right_pad(), 0.0);
}

#[test]
fn lyric_follow_centers_each_verse() {
    // col 560, viewport 540 (anchor a third down, 180), mini player
    // sizes x1.35 at line height 1.3 plus 8px padding: current row
    // 36.96, every other row 32.57; rows 40 apart; stanza
    // gap 50.
    let s = synced_state(1.0);
    assert_eq!(s.lyric_cursor_at("m1"), Some(0));
    // Verse 0 top 460, center 460 + 18.48 - 180.
    let y0 = s.lyric_follow_y("m1", 0).expect("verse 0 targets");
    assert!((y0 - 298.48).abs() < 1.0, "got {y0}");
    // Verse 1 sits past a stanza gap: top 582.57, taller current row.
    let s = synced_state(6.0);
    assert_eq!(s.lyric_cursor_at("m1"), Some(1));
    let y1 = s.lyric_follow_y("m1", 1).expect("verse 1 targets");
    assert!((y1 - 421.05).abs() < 1.0, "got {y1}");
    assert!(y1 > y0);
    // Verse 2 advances again (rows above are all the same size).
    let s = synced_state(11.0);
    let y2 = s.lyric_follow_y("m1", 2).expect("verse 2 targets");
    assert!((y2 - 493.62).abs() < 1.0, "got {y2}");
    assert!(y2 > y1);
    // Room under the lyrics lets the last verse reach the anchor: two
    // thirds of the viewport.
    let mut s = synced_state(11.0);
    s.drawer_view_h = Some(540.0);
    assert!((s.lyric_tail_pad() - 360.0).abs() < 0.01);
    // No highlight (position before the first timestamp): no target.
    let mut s = synced_state(0.0);
    s.lyrics_cache
        .get_mut(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .synced
        .iter_mut()
        .for_each(|l| l.start_ms += 5000);
    assert_eq!(s.lyric_cursor_at("m1"), None);
    // The task path returns before geometry on no highlight, and
    // unknown ids have no rows to center.
    assert!(s.lyric_follow_y("ghost", 0).is_none());
    // Instrumentals never follow, even with stray synced lines.
    let mut s = synced_state(6.0);
    s.lyrics_cache
        .get_mut(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .instrumental = true;
    assert_eq!(s.lyric_cursor_at("m1"), None);
    assert!(s.lyric_follow_y("m1", 1).is_none());
}

#[test]
fn lyrics_of_a_song_not_playing_never_highlight() {
    // m2's lyrics opened from a context menu while m1 plays at 6s:
    // the page must not follow m1's clock.
    let mut s = synced_state(6.0);
    let lines = s
        .lyrics_cache
        .get(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .clone();
    s.lyrics_cache
        .insert(("m2".into(), LyricsProvider::Lrclib), lines);
    assert_eq!(s.lyric_cursor_at("m1"), Some(1));
    assert_eq!(s.lyric_cursor_at("m2"), None);
}

#[test]
fn lyric_follow_centers_in_the_measured_viewport() {
    // Short windows: the scrollable reports its own height and the
    // verse centers in it, not in a window-height guess that would
    // park the highlight below the visible area.
    let mut s = synced_state(11.0);
    s.drawer_open = true;
    let _ = s.update(Message::DrawerScrolled(0.0, 600.0, 0.0));
    let tall = s.lyric_follow_y("m1", 2).unwrap();
    let _ = s.update(Message::DrawerScrolled(0.0, 200.0, 0.0));
    let short = s.lyric_follow_y("m1", 2).unwrap();
    assert!((short - tall - 400.0 / 3.0).abs() < 0.01);
    // Zero heights (tests, unknown bounds) keep the last measurement.
    let _ = s.update(Message::DrawerScrolled(0.0, 0.0, 0.0));
    assert_eq!(s.drawer_view_h, Some(200.0));
    // A resize while following drops the recorded verse so the next
    // tick retargets to the new center.
    s.lyrics_follow = true;
    let _ = s.lyric_follow_task();
    assert!(s.lyrics_follow_at.is_some());
    let _ = s.update(Message::DrawerScrolled(s.drawer_scroll, 260.0, 0.0));
    assert!(s.lyrics_follow_at.is_none());
    let _ = s.lyric_follow_task();
    assert!((s.lyrics_target - (short - 20.0)).abs() < 0.01);
}

#[test]
fn lyric_follow_takes_the_measured_row_center() {
    let mut s = synced_state(11.0);
    s.drawer_open = true;
    s.lyrics_follow = true;
    let _ = s.lyric_follow_task();
    let estimate = s.lyrics_target;
    let geom = |track: &str, at: usize| LyricRowGeom {
        track: track.into(),
        at,
        top: 900.0,
        h: 60.0,
        view_h: 200.0,
        max_y: 5000.0,
    };
    // The live layout wins over the estimate: row center minus a
    // third of the viewport (wrapped rows and short windows land exactly).
    let _ = s.update(Message::LyricRowMeasured(geom("m1", 2)));
    assert!((s.lyrics_target - (930.0 - 200.0 / 3.0)).abs() < 0.01);
    assert!((s.lyrics_target - estimate).abs() > 1.0);
    assert_eq!(s.drawer_view_h, Some(200.0));
    // Stale probes (other verse or track) never move the target.
    let _ = s.update(Message::LyricRowMeasured(geom("m1", 1)));
    let _ = s.update(Message::LyricRowMeasured(geom("ghost", 2)));
    assert!((s.lyrics_target - (930.0 - 200.0 / 3.0)).abs() < 0.01);
    // A manual takeover ignores measurements until follow resumes.
    s.lyrics_follow = false;
    let mut far = geom("m1", 2);
    far.top = 1500.0;
    let _ = s.update(Message::LyricRowMeasured(far.clone()));
    assert!((s.lyrics_target - (930.0 - 200.0 / 3.0)).abs() < 0.01);
    // Centers clamp to the scrollable range at both ends.
    far.max_y = 1000.0;
    assert!((far.center_y() - 1000.0).abs() < 0.01);
    far.top = 10.0;
    assert_eq!(far.center_y(), 0.0);
}

#[test]
fn lyric_follow_survives_relayout_and_the_scroll_end() {
    // The verse glide resizes rows every frame and late verses sit
    // past the scroll end: neither may count as a user scroll.
    let mut s = synced_state(6.0);
    s.drawer_open = false;
    let _ = s.update(Message::ToggleDrawer);
    assert!(s.drawer_open);
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
    let _ = s.update(Message::DrawerScrolled(0.0, 300.0, 1000.0));
    s.lyrics_follow = true;
    s.lyrics_follow_at = None;
    let _ = s.lyric_follow_task();
    // Rows growing (content height changes) re-report the offset
    // unchanged or clamped: a layout echo, follow stays on.
    let _ = s.update(Message::DrawerScrolled(37.0, 300.0, 1030.0));
    assert!(s.lyrics_follow, "relayout disengaged follow");
    // A target past the end glides to the end and settles there.
    s.lyrics_target = 900.0;
    s.drawer_scroll = 500.0;
    s.drawer_content_h = Some(900.0);
    let mut commanded = false;
    for _ in 0..80 {
        let before = s.last_lyrics_cmd();
        let _ = s.update(Message::Animate);
        let cmd = s.last_lyrics_cmd();
        if cmd.to_bits() != before.to_bits() {
            commanded = true;
            let _ = s.update(Message::DrawerScrolled(cmd.min(600.0), 300.0, 900.0));
        }
    }
    assert!(commanded);
    assert!((s.drawer_scroll - 600.0).abs() <= 1.0);
    assert!(s.lyrics_follow, "clamped echo disengaged follow");
    assert!(!s.lyrics_gliding(), "glide never settles at the end");
    // An overshooting command echoed clamped is still an echo.
    s.lyrics_cmds = [640.0].into();
    let _ = s.update(Message::DrawerScrolled(600.0, 300.0, 900.0));
    assert!(s.lyrics_follow);
    // A real scroll (same content height, no matching command) still
    // takes over.
    let _ = s.update(Message::DrawerScrolled(420.0, 300.0, 900.0));
    assert!(!s.lyrics_follow);
}

#[test]
fn lyric_auto_follow_scrolls_quietly_and_tracks_resizing_lines() {
    let mut s = synced_state(1.0);
    s.drawer_open = false;
    let _ = s.update(Message::ToggleDrawer);
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
    let _ = s.lyric_follow_task();
    s.scroll_hint.clear();
    // The follow's own scrolls (echoes, relayouts) keep the
    // scrollbar hidden.
    let _ = s.update(Message::Animate);
    let cmd = s.last_lyrics_cmd();
    assert!(cmd.is_finite(), "follow issued no scroll");
    let _ = s.update(Message::DrawerScrolled(cmd, 300.0, 1000.0));
    let _ = s.update(Message::DrawerScrolled(cmd, 300.0, 1012.0));
    assert!(s.lyrics_follow);
    assert!(
        !s.scroll_hint.contains_key("drawer"),
        "auto follow lit the scrollbar"
    );
    // A real scroll lights it (and takes over).
    let _ = s.update(Message::DrawerScrolled(cmd + 200.0, 300.0, 1012.0));
    assert!(!s.lyrics_follow);
    assert!(s.scroll_hint.contains_key("drawer"));
    // While lines resize after a verse change nothing is measured (the
    // layout is mid-way); the first settled frame is.
    s.lyrics_follow = true;
    s.position_secs = 6.0;
    let _ = s.update(Message::NoOp);
    let _ = s.lyric_follow_task();
    assert!(s.verse_gliding(), "verse change did not glide");
    assert!(s.lyric_glide_probe().is_none());
    assert!(s.lyric_glide_probe().is_none());
    s.verse_glide = None;
    assert!(s.lyric_glide_probe().is_some(), "no settle probe");
    assert!(s.lyric_glide_probe().is_none());
}

#[test]
fn lyric_follow_snaps_takeover_and_resumes() {
    let mut s = synced_state(1.0);
    // Opening the drawer arms a fresh follow run.
    s.drawer_open = false;
    let _ = s.update(Message::ToggleDrawer);
    assert!(s.drawer_open);
    assert!(s.lyrics_follow);
    // The open shows the verse, so the same update records its target
    // (the ticker glides there).
    assert_eq!(s.lyrics_follow_at, Some(("m1".into(), 0)));
    let y0 = s.lyrics_target;
    assert!(y0 > 0.0);
    assert!(s.lyrics_gliding());
    // Glide the way the runtime would: each tick commands a step,
    // each echo lands it exactly (never a takeover).
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
        let cmd = s.last_lyrics_cmd();
        let _ = s.update(Message::DrawerScrolled(cmd, 0.0, 0.0));
        if (s.drawer_scroll - s.lyrics_target).abs() <= 1.0 {
            break;
        }
    }
    assert!((s.drawer_scroll - y0).abs() <= 1.5);
    assert!(s.lyrics_follow);
    assert!(!s.lyrics_gliding());
    // Stale echoes never disengage either: commands outpacing
    // echoes under load still match a pending command.
    let _ = s.update(Message::Animate);
    let _ = s.update(Message::Animate);
    let stale = *s.lyrics_cmds.back().expect("a pending command");
    let _ = s.update(Message::DrawerScrolled(stale, 0.0, 0.0));
    assert!(s.lyrics_follow);
    // Same verse next tick: target holds.
    let _ = s.lyric_follow_task();
    assert!((s.lyrics_target - y0).abs() < 0.01);
    // Verse change retargets and glides forward.
    s.position_secs = 11.0;
    let _ = s.lyric_follow_task();
    assert_eq!(s.lyrics_follow_at, Some(("m1".into(), 2)));
    assert!(s.lyrics_target > y0);
    assert!(s.lyrics_gliding());
    // A real scroll away disengages...
    let _ = s.update(Message::DrawerScrolled(900.0, 0.0, 0.0));
    assert!(!s.lyrics_follow);
    assert!(!s.lyrics_gliding());
    // ...and scrolling back near the verse resumes silently.
    let back = s.lyrics_target - 50.0;
    let _ = s.update(Message::DrawerScrolled(back, 0.0, 0.0));
    let _ = s.lyric_follow_task();
    assert!(s.lyrics_follow);
    // Closed drawer and plain lyrics are always a no-op.
    s.drawer_open = false;
    s.lyrics_follow_at = None;
    let _ = s.lyric_follow_task();
    assert!(s.lyrics_follow_at.is_none());
    s.drawer_open = true;
    s.lyrics_cache
        .get_mut(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .synced
        .clear();
    let _ = s.lyric_follow_task();
    assert!(s.lyrics_follow_at.is_none());
}

#[test]
fn back_to_autoscroll_shows_after_a_manual_scroll_and_resumes() {
    let mut s = synced_state(6.0);
    // Let the drawer slide finish (it renders off-screen until then).
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
    let _ = s.lyric_follow_task();
    assert!(s.lyrics_follow);
    assert!(!s.resume_follow_shown("m1"), "hidden while following");
    let size = iced::Size::new(1230.0, 800.0);
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Back to autoscroll").is_err());
    }
    // A manual scroll away takes over: the pill shows up.
    let _ = s.update(Message::DrawerScrolled(900.0, 0.0, 0.0));
    assert!(!s.lyrics_follow);
    assert!(s.resume_follow_shown("m1"));
    let msgs: Vec<Message> = {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        sim.click("Back to autoscroll")
            .expect("the pill is on screen");
        sim.into_messages().collect()
    };
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::LyricsResumeFollow)),
        "pill sent {msgs:?}"
    );
    // Pressing it re-engages follow and retargets the live verse.
    let _ = s.update(Message::LyricsResumeFollow);
    assert!(s.lyrics_follow);
    let live = s.lyric_cursor_at("m1").expect("synced verse");
    assert_eq!(s.lyrics_follow_at, Some(("m1".into(), live)));
    assert!(!s.resume_follow_shown("m1"));
    // It glides from where the user left it (no jump to the top or
    // to the verse), and its own echoes never take over again.
    let target = s.clamp_follow(s.lyrics_target);
    assert!(target < 900.0 && s.lyrics_gliding());
    let mut last = 900.0;
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
        let cmd = s.last_lyrics_cmd();
        assert!(cmd <= last && cmd >= target - 0.5, "{cmd} after {last}");
        assert!(last - cmd < 900.0 - target || last == 900.0 && cmd > target);
        last = cmd;
        let _ = s.update(Message::DrawerScrolled(cmd, 0.0, 0.0));
        assert!(s.lyrics_follow, "own glide echo took over");
        if !s.lyrics_gliding() {
            break;
        }
    }
    assert!((s.drawer_scroll - target).abs() <= 1.5);
    assert!(!s.resume_follow_shown("m1"));
    // Plain (unsynced) lyrics have nothing to follow: never shown.
    s.lyrics_follow = false;
    s.lyrics_cache
        .get_mut(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .synced
        .clear();
    assert!(!s.resume_follow_shown("m1"));
}

/// Tree paths of every scrollable in a view: iced keeps widget state
/// (the scroll offset) by tree position, so these must not move.
fn scrollable_paths(view: &iced::Element<'_, Message>) -> Vec<Vec<usize>> {
    use iced::advanced::widget::Tree;
    fn walk(
        t: &Tree,
        tag: iced::advanced::widget::tree::Tag,
        at: &mut Vec<usize>,
        out: &mut Vec<Vec<usize>>,
    ) {
        if t.tag == tag {
            out.push(at.clone());
        }
        for (i, c) in t.children.iter().enumerate() {
            at.push(i);
            walk(c, tag, at, out);
            at.pop();
        }
    }
    let probe: iced::Element<'_, Message> =
        iced::widget::scrollable(iced::widget::Space::new()).into();
    let tag = Tree::new(probe.as_widget()).tag;
    let mut out = Vec::new();
    walk(&Tree::new(view.as_widget()), tag, &mut Vec::new(), &mut out);
    out
}

#[test]
fn back_to_autoscroll_keeps_the_lyrics_scroll_position() {
    // Showing or hiding the pill must not move the lyrics scrollable
    // in the widget tree: that reset the offset to the top on every
    // manual scroll and on every press.
    for size in [
        iced::Size::new(1230.0, 800.0),
        iced::Size::new(600.0, 800.0),
    ] {
        let mut s = synced_state(6.0);
        let _ = s.update(Message::WindowResized(size));
        for _ in 0..80 {
            let _ = s.update(Message::Animate);
        }
        let following = scrollable_paths(&s.view());
        s.lyrics_follow = false;
        assert!(s.resume_follow_shown("m1"));
        let shown = scrollable_paths(&s.view());
        assert!(!following.is_empty());
        assert_eq!(following, shown, "at {size:?}");
    }
}

#[test]
fn lyric_follow_retargets_on_the_update_that_moves_the_verse() {
    // The karaoke clock moves the position between 500ms Ticks: the
    // scroll must start with the highlight, not trail it to the Tick.
    let mut s = synced_state(1.0);
    s.drawer_open = false;
    let _ = s.update(Message::ToggleDrawer);
    let _ = s.update(Message::NoOp);
    assert_eq!(s.lyrics_follow_at, Some(("m1".into(), 0)));
    let y0 = s.lyrics_target;
    s.position_secs = 11.0;
    let _ = s.update(Message::NoOp);
    assert!(s.verse_gliding(), "highlight did not glide");
    assert_eq!(s.lyrics_follow_at, Some(("m1".into(), 2)));
    assert!(s.lyrics_target > y0, "scroll target trailed the highlight");
    assert!(s.lyrics_gliding());
}

#[test]
fn lyric_follow_survives_a_stall_with_lagging_echoes() {
    // A stalled frame queues many glide ticks before the scrollable
    // reports back: every late echo is still the follow's own scroll,
    // never a takeover (no "Back to autoscroll" pill).
    let mut s = synced_state(1.0);
    s.drawer_open = false;
    let _ = s.update(Message::ToggleDrawer);
    let _ = s.lyric_follow_task();
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
        let cmd = s.last_lyrics_cmd();
        let _ = s.update(Message::DrawerScrolled(cmd, 0.0, 0.0));
    }
    assert!(s.lyrics_follow);
    // Verse change: the scroll rides the verse glide's clock, so each
    // stalled tick commands a new offset while no echo comes back.
    s.position_secs = 11.0;
    let _ = s.update(Message::NoOp);
    let _ = s.lyric_follow_task();
    assert!(s.verse_gliding() && s.lyrics_gliding());
    let mut cmds = Vec::new();
    for ms in [20u64, 40, 60, 80, 100, 120, 140, 160] {
        if let Some(g) = s.verse_glide.as_mut() {
            g.started = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_millis(ms))
                .unwrap();
        }
        let _ = s.update(Message::Animate);
        let c = s.last_lyrics_cmd();
        if cmds.last() != Some(&c) {
            cmds.push(c);
        }
    }
    assert!(cmds.len() > 3, "too few commands to overflow: {cmds:?}");
    // The echoes trail in, oldest first, some skipped.
    for (i, &c) in cmds.iter().enumerate() {
        if i % 2 == 1 {
            continue;
        }
        let _ = s.update(Message::DrawerScrolled(c, 0.0, 0.0));
        assert!(s.lyrics_follow, "late echo {c} (#{i}) took over");
        assert!(!s.resume_follow_shown("m1"));
    }
    // An echo older than one already seen is not a command any more,
    // and a real scroll still takes over.
    let _ = s.update(Message::DrawerScrolled(cmds[0] + 333.0, 0.0, 0.0));
    assert!(!s.lyrics_follow);
}

#[test]
fn lyric_follow_snaps_instantly_without_animations() {
    let mut s = synced_state(1.0);
    s.animations_enabled = false;
    let _ = s.lyric_follow_task();
    assert_eq!(s.lyrics_follow_at, Some(("m1".into(), 0)));
    // No glide: the command is the target, and no ticker runs.
    assert_eq!(s.last_lyrics_cmd(), s.lyrics_target);
    assert!(s.lyrics_target > 0.0);
    assert!(!s.lyrics_gliding());
}

#[test]
fn track_change_resets_open_drawer_to_top() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::PlayNow("m1".into()));
    // Drawer open with a stale deep scroll (the user read far down
    // the old lyrics, disengaging follow).
    let _ = s.update(Message::ToggleDrawer);
    let _ = s.update(Message::DrawerScrolled(500.0, 0.0, 0.0));
    assert!(!s.lyrics_follow);
    // Changing song snaps back to the hero and re-arms follow.
    let _ = s.update(Message::PlayNow("m2".into()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    assert_eq!(s.drawer_scroll, 0.0);
    assert!(s.lyrics_follow);
    assert!(s.lyrics_follow_at.is_none());
    // The 0.0 echo matches the command ring, so no takeover fires.
    let _ = s.update(Message::DrawerScrolled(0.0, 0.0, 0.0));
    assert!(s.lyrics_follow);
    // Closed drawer: stale offsets are untouched, nothing re-arms.
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::PlayNow("m1".into()));
    s.drawer_scroll = 500.0;
    s.lyrics_follow = false;
    let _ = s.update(Message::PlayNow("m2".into()));
    assert_eq!(s.drawer_scroll, 500.0);
    assert!(!s.lyrics_follow);
}

#[test]
fn sweep_backpressures_past_the_inflight_cap() {
    redirect_art_cache();
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    s.route = Route::Search;
    s.search_filter = SearchFilter::Songs;
    s.results.tracks = (0..30).map(|i| art_track(&format!("bp{i}"))).collect();
    for i in 0..60 {
        s.artwork_loading
            .insert(format!("https://example.invalid/x{i}"));
    }
    // Forced or not, a deep backlog pauses instead of piling on.
    let _ = s.update(Message::Scrolled("body", 0.0));
    assert!(!s.artwork_loading.iter().any(|u| u.contains("bp0")));
}

#[test]
fn popup_warms_top_tracks_on_suggest() {
    redirect_art_cache();
    let mut s = test_state();
    // Live top-track rows back the open popup: their art warms.
    let _ = s.update(Message::HomeSearchChanged("come".into()));
    assert!(s.show_suggest);
    let _ = s.update(Message::SearchCompleted {
        query: "come".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![art_track("come-1")],
            albums: Vec::new(),
            artists: Vec::new(),
            playlists: Vec::new(),
            ..Default::default()
        }))),
    });
    let _ = s.update(Message::SuggestCompleted {
        gen: s.suggest_gen,
        result: Ok(vec!["come together".into()]),
    });
    assert!(s.show_suggest);
    assert!(
        !s.artwork_loading.is_empty(),
        "open popup must warm its visible rows"
    );
}

/// Full click-to-play path (minus audible sound): catalog insert →
/// EnqueueTrack marks loading → resolve+fetch real bytes → StreamResolved
/// hands them to the backend → status flips to playing.
#[tokio::test]
#[ignore = "live: needs yt-dlp + network + an audio backend (mpv loads headless)"]
async fn live_click_to_play_real_song() {
    let Some(_) = yutu_core::find_yt_dlp() else {
        eprintln!("SKIP: yt-dlp not installed (or set YUTU_YTDLP_BIN)");
        return;
    };
    let video = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "JWW8KK8kd1I".into());
    let mut s = test_state();
    let Some(_) = &s.audio else {
        eprintln!("SKIP: no audio backend on this machine");
        return;
    };
    s.catalog.insert(
        video.clone(),
        Track {
            id: video.clone(),
            title: "live-proof".into(),
            artist: "yutu".into(),
            album: None,
            album_id: None,
            duration_secs: 200,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        },
    );
    let _ = s.update(Message::EnqueueTrack(video.clone()));
    assert_eq!(s.loading_track.as_deref(), Some(video.as_str()));
    let bytes = super::resolve_and_fetch(&video)
        .await
        .expect("yt-dlp resolve + chunked fetch");
    assert!(bytes.len() > 100_000, "suspiciously small stream");
    let _ = s.update(Message::StreamResolved {
        video_id: video,
        result: Ok(bytes),
    });
    assert_eq!(s.loading_track, None);
    assert!(
        s.status.contains("Playing:"),
        "expected playing status, got: {}",
        s.status
    );
    assert!(s.audio_position() >= 0.0);
    assert!(s.audio_duration() > 0.0);
}

#[test]
fn lyrics_ready_caches_and_open_lyrics_fetches_once() {
    #[allow(unused_imports)]
    use yutu_core::{LyricLine, LyricsResult};
    let mut s = test_state();
    // Unknown id: hydration kicked off, no lyrics fetch.
    let _ = s.update(Message::OpenLyrics("ghost".into()));
    assert_eq!(s.route, Route::Lyrics("ghost".into()));
    assert!(s.lyrics_loading.is_empty());
    // Known track: every provider fetches in parallel (tasks run on
    // the runtime; the test only observes the in-flight markers).
    let _ = s.update(Message::OpenLyrics("m1".into()));
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    {
        assert!(s.lyrics_fetch_pending("m1"));
        assert_eq!(s.lyrics_loading.len(), 3);
    }
    #[cfg(not(any(feature = "lyrics", feature = "innertube")))]
    assert!(s.lyrics_loading.is_empty());
    // Second open while loading: no duplicate fetch.
    let _ = s.update(Message::OpenLyrics("m1".into()));
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    assert_eq!(s.lyrics_loading.len(), 3);
    // First arrival caches; line-timed lyrics wait (up to
    // `LYRICS_AUTO_WAIT`) for a richer provider still in flight.
    let _ = s.update(Message::LyricsReady {
        track_id: "m1".into(),
        provider: LyricsProvider::Lrclib,
        result: Ok(LyricsResult {
            plain: "la\nla".into(),
            synced: vec![LyricLine {
                start_ms: 0,
                text: "la".into(),
                ..Default::default()
            }],
            instrumental: false,
        }),
    });
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    assert!(s.lyrics_fetch_pending("m1"));
    #[cfg(not(any(feature = "lyrics", feature = "innertube")))]
    assert!(s.lyrics_loading.is_empty());
    let lrclib_key = ("m1".to_string(), LyricsProvider::Lrclib);
    assert_eq!(s.lyrics_cache[&lrclib_key].synced.len(), 1);
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    assert_eq!(s.lyrics_display_entry("m1"), None);
    #[cfg(not(any(feature = "lyrics", feature = "innertube")))]
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::Lrclib)
    );
    // The last arrivals clear the pending set.
    let _ = s.update(Message::LyricsReady {
        track_id: "m1".into(),
        provider: LyricsProvider::YouTubeMusic,
        result: Err("offline".into()),
    });
    let _ = s.update(Message::LyricsReady {
        track_id: "m1".into(),
        provider: LyricsProvider::BetterLyrics,
        result: Err("offline".into()),
    });
    assert!(!s.lyrics_fetch_pending("m1"));
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::Lrclib)
    );
    let _ = s.update(Message::LyricsReady {
        track_id: "m2".into(),
        provider: LyricsProvider::Lrclib,
        result: Err("offline".into()),
    });
    #[cfg(feature = "debug-panel")]
    assert!(s.status.contains("Lyrics failed"));
}

#[test]
fn url_expiry_parses_googlevideo_param() {
    assert_eq!(
        url_expiry("https://x.googlevideo.com/v?expire=1791411186&ei=abc"),
        Some(1791411186)
    );
    assert_eq!(url_expiry("https://example.invalid/audio.webm"), None);
    assert_eq!(url_expiry("https://x/?expire=notanumber"), None);
}

#[test]
fn browser_back_forward_walk_history() {
    let mut s = test_state();
    assert!(s.nav_back.is_empty());
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Home);
    let _ = s.update(Message::Navigate(Route::Search));
    let _ = s.update(Message::Navigate(Route::Discovery));
    assert_eq!(s.route, Route::Discovery);
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Search);
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Home);
    // Exhausted: stays put.
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Home);
    let _ = s.update(Message::NavForward);
    assert_eq!(s.route, Route::Search);
    // New navigation clears the forward stack.
    let _ = s.update(Message::Navigate(Route::History));
    let _ = s.update(Message::NavForward);
    assert_eq!(s.route, Route::History);
}

#[test]
fn navigation_scroll_is_per_page_like_a_browser() {
    let mut s = test_state();
    let _ = s.update(Message::Scrolled("body", 800.0));
    // A new page opens at the top, never at the old page's offset.
    let _ = s.update(Message::Navigate(Route::Search));
    assert_eq!(s.body_scroll(), 0.0);
    assert!(s.body_scroll_to.is_none(), "update applies the jump");
    let _ = s.update(Message::Scrolled("body", 300.0));
    let _ = s.update(Message::Navigate(Route::Discovery));
    assert_eq!(s.body_scroll(), 0.0);
    // Back/Forward restore each page's own offset.
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Search);
    assert_eq!(s.body_scroll(), 300.0);
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Home);
    assert_eq!(s.body_scroll(), 800.0);
    let _ = s.update(Message::NavForward);
    assert_eq!(s.body_scroll(), 300.0);
    let _ = s.update(Message::NavForward);
    assert_eq!(s.route, Route::Discovery);
    assert_eq!(s.body_scroll(), 0.0);
    // Re-selecting the page already shown keeps its scroll.
    let _ = s.update(Message::Scrolled("body", 120.0));
    let _ = s.update(Message::Navigate(Route::Discovery));
    assert_eq!(s.body_scroll(), 120.0);
    assert_eq!(s.nav_back.len(), s.nav_back_scroll.len());
    assert_eq!(s.nav_forward.len(), s.nav_forward_scroll.len());
}

#[test]
fn home_search_stays_home_until_navigation() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("beatles".into()));
    assert_eq!(s.search_query, "beatles");
    assert_eq!(s.route, Route::Home);
    // Completion never kicks the user to another page.
    let _ = s.update(Message::SearchCompleted {
        query: "beatles".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![mk_track("v1", "Yesterday", "The Beatles")],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    assert_eq!(s.route, Route::Home);
    assert_eq!(s.results.tracks.len(), 1);
}

#[cfg(feature = "innertube")]
#[test]
fn live_search_waits_longer_than_suggestions() {
    // Signed-in searches land in the account's search history: a slow
    // typist's mid-word pause must not record a half-typed query, while
    // suggestions (never recorded) stay quick.
    assert!(crate::tasks::SEARCH_DEBOUNCE >= std::time::Duration::from_millis(900));
    assert!(crate::tasks::SUGGEST_DEBOUNCE < crate::tasks::SEARCH_DEBOUNCE);
}

#[test]
fn stale_search_completion_never_clobbers_newer_query() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("bonobo".into()));
    let gen = s.search_gen;
    // User kept typing: newer generation wins, stale debounce drops.
    let _ = s.update(Message::SearchDebounced {
        gen: gen.wrapping_sub(1),
        query: "bon".into(),
    });
    assert!(!s.status.contains("Searching"));
    // Out-of-order payload registers tracks but keeps newer results.
    let _ = s.update(Message::SearchCompleted {
        query: "bon".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![mk_track("old", "Old Song", "Someone")],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    assert!(s.find_track("old").is_some());
    assert!(s.results.tracks.is_empty());
    // Current payload lands normally.
    let _ = s.update(Message::SearchCompleted {
        query: "bonobo".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![mk_track("new", "Rosewood", "Bonobo")],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    assert_eq!(s.results.tracks.len(), 1);
    assert_eq!(s.results.tracks[0].id, "new");
}

#[test]
fn stale_search_completion_fetches_no_art_and_persists_off_thread() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("bonobo".into()));
    let mut old = mk_track("stale-art", "Old Song", "Someone");
    old.thumbnail_url = Some("https://lh3.googleusercontent.com/stale=w60-h60".into());
    let _ = s.update(Message::SearchCompleted {
        query: "bon".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![old],
            albums: vec![],
            artists: vec![],
            playlists: vec![],
            ..Default::default()
        }))),
    });
    // Nobody sees stale rows: no artwork fetches queued for them.
    assert!(s.artwork_loading.is_empty());
    assert!(s.find_track("stale-art").is_some());
    // The SQLite write-through lands from the background thread.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let store = LibraryStore::open(&s.library_path).unwrap();
        if store.cached_track("stale-art").unwrap().is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "background track cache write never landed"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn sidebar_and_right_tabs_switch() {
    let mut s = test_state();
    assert!(s.sidebar_pinned);
    let _ = s.update(Message::ToggleSidebarPin);
    assert!(!s.sidebar_pinned);
    assert!(s.right_pinned);
    let _ = s.update(Message::ToggleRightPin);
    assert!(!s.right_pinned);
}

#[test]
fn panel_pins_survive_restarts() {
    let mut s = test_state();
    let _ = s.update(Message::ToggleSidebarPin);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reopened.sidebar_pinned && !reopened.sidebar_latched);
    assert!(reopened.right_pinned && reopened.right_latched);
    let _ = s.update(Message::ToggleSidebarPin);
    let _ = s.update(Message::ToggleRightPin);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reopened.sidebar_pinned && reopened.sidebar_latched);
    assert!(!reopened.right_pinned && !reopened.right_latched);
}

#[cfg(feature = "innertube")]
#[test]
fn google_login_flow_reports_honestly() {
    let mut s = test_state();
    assert!(!s.logged_in);
    // No flow yet: polling says so.
    let _ = s.update(Message::GoogleLoginPoll);
    assert!(s.status.contains("Sign in"));
    // Start marks busy (network runs on the runtime).
    let _ = s.update(Message::GoogleLoginStart);
    assert!(s.login_busy);
    // Begin failure (no client id in test env) clears busy + reports.
    let _ = s.update(Message::GoogleLoginBegan {
        result: Err("no client".into()),
    });
    assert!(!s.login_busy);
    assert!(s.status.contains("Sign-in failed"));
    // Still-pending poll keeps the flow alive.
    let _ = s.update(Message::GoogleLoginPoll);
    assert!(s.status.contains("Sign in"));
    // Import without sign-in refuses; logout resets.
    let _ = s.update(Message::LibraryImport);
    assert!(s.status.contains("Sign in"));
    let _ = s.update(Message::GoogleLogout);
    assert!(!s.logged_in);
    assert!(s.status.contains("Signed out"));
    // Staged base merges catalog + likes at once (playlists stream next).
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Library,
        result: Ok(staged(
            vec![mk_track("lib1", "Lied", "Someone")],
            vec!["lib1".into()],
            vec![],
        )),
    });
    assert!(!s.login_busy);
    assert!(s.find_track("lib1").is_some());
    assert!(s.liked.contains("lib1"));
    assert!(s.status.contains("Import: 1"));
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Library,
        result: Err("403".into()),
    });
    assert!(s.status.contains("failed"), "{}", s.status);
}

#[test]
fn play_now_replaces_queue_and_autoplay_appends() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    assert_eq!(s.queue.len(), 2);
    // Click-to-play: queue replaced by the single, no source line.
    let _ = s.update(Message::PlayNow("m3".into()));
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m3"));
    assert_eq!(s.autoplay_for.as_deref(), Some("m3"));
    // Unknown id: fetch kicked off, queue untouched.
    let _ = s.update(Message::PlayNow("ghost".into()));
    assert_eq!(s.queue.len(), 1);
    // Stale autoplay (user moved on): catalog only.
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("old", "Old", "Someone")]),
    });
    assert_eq!(s.queue.len(), 1);
    assert!(s.find_track("old").is_some());
    // Current seed: seed + dupes filtered, tail appended (manual
    // queue untouched: Spotify split).
    let _ = s.update(Message::AutoplayReady {
        seed: "m3".into(),
        result: Ok(vec![
            mk_track("m3", "Dup", "X"),
            mk_track("m4", "Fresh", "Y"),
        ]),
    });
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.autoplay.len(), 1);
    assert_eq!(s.autoplay[0].id, "m4");
    // Peek sees the tail past the manual end (prefetch crosses over).
    assert_eq!(s.peek_next_id().as_deref(), Some("m4"));
    // Failures log without touching either list.
    let _ = s.update(Message::AutoplayReady {
        seed: "m3".into(),
        result: Err("offline".into()),
    });
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.autoplay.len(), 1);
    assert!(s.error_log.iter().any(|e| e.contains("Autoplay")));
}

#[test]
fn shuffle_reorders_visibly_and_restores_on_off() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    let _ = s.update(Message::EnqueueTrack("m4".into()));
    let _ = s.update(Message::QueueJump(1)); // current m2
    let _ = s.update(Message::ToggleShuffle);
    assert!(s.queue.shuffle);
    // Current leads at index 0; the rest is a permutation of the others.
    assert_eq!(s.queue.position(), Some(0));
    assert_eq!(s.queue.current().unwrap().id, "m2");
    let mut rest: Vec<&str> = s.queue.items()[1..].iter().map(|t| t.id.as_str()).collect();
    rest.sort_unstable();
    assert_eq!(rest, vec!["m1", "m3", "m4"]);
    assert!(s.pre_shuffle.is_some());
    // The walk visits every song exactly once, then ends.
    let mut seen = vec![s.queue.current().unwrap().id.clone()];
    while s.advance_queue() {
        seen.push(s.queue.current().unwrap().id.clone());
    }
    let mut sorted = seen.clone();
    sorted.sort();
    assert_eq!(sorted, vec!["m1", "m2", "m3", "m4"]);
    assert!(!s.advance_queue());
    // Toggle off: the exact original order returns, same song playing.
    let playing = s.queue.current().unwrap().id.clone();
    let _ = s.update(Message::ToggleShuffle);
    assert!(!s.queue.shuffle);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3", "m4"]);
    assert_eq!(s.queue.current().unwrap().id, playing);
    assert!(s.pre_shuffle.is_none());
    // Edits while shuffled survive the restore (appended at the end).
    let _ = s.update(Message::ToggleShuffle);
    let _ = s.update(Message::QueueTrack("m5".into()));
    let _ = s.update(Message::ToggleShuffle);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids[..4], ["m1", "m2", "m3", "m4"]);
    assert_eq!(ids[4], "m5");
}

#[test]
fn shuffle_puts_current_first_from_middle_and_last() {
    for jump in [1, 3] {
        let mut s = test_state();
        for m in ["m1", "m2", "m3", "m4"] {
            let _ = s.update(Message::EnqueueTrack(m.into()));
        }
        let _ = s.update(Message::QueueJump(jump));
        let cur = s.queue.current().unwrap().id.clone();
        let _ = s.update(Message::ToggleShuffle);
        assert_eq!(s.queue.position(), Some(0));
        assert_eq!(s.queue.current().unwrap().id, cur);
        assert_eq!(s.queue.len(), 4);
        let _ = s.update(Message::ToggleShuffle);
        let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["m1", "m2", "m3", "m4"]);
    }
}

#[test]
fn shuffle_empty_and_single_are_noops() {
    let mut s = test_state();
    let _ = s.update(Message::ToggleShuffle);
    assert!(s.queue.shuffle);
    assert!(s.queue.items().is_empty());
    let _ = s.update(Message::ToggleShuffle);
    assert!(!s.queue.shuffle);
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::ToggleShuffle);
    assert_eq!(s.queue.position(), Some(0));
    assert_eq!(s.queue.len(), 1);
    let _ = s.update(Message::ToggleShuffle);
    assert_eq!(s.queue.items()[0].id, "m1");
}

#[test]
fn shuffle_duplicate_ids_restore() {
    let mut s = test_state();
    for m in ["m1", "m2", "m1"] {
        let _ = s.update(Message::EnqueueTrack(m.into()));
    }
    // Snapshot on the second `m1`: restore must re-seat it, not the first.
    let _ = s.update(Message::QueueJump(2));
    assert_eq!(s.queue.position(), Some(2));
    let _ = s.update(Message::ToggleShuffle);
    assert_eq!(s.queue.len(), 3);
    assert_eq!(s.queue.position(), Some(0));
    assert_eq!(s.queue.current().unwrap().id, "m1");
    let _ = s.update(Message::ToggleShuffle);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m1"]);
    assert_eq!(s.queue.position(), Some(2));
}

#[test]
fn shuffle_end_continues_into_autoplay() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m4", "Fresh", "Y")]),
    });
    let _ = s.update(Message::ToggleShuffle);
    // Single-song order ends at once → autoplay head shifts in.
    assert!(s.advance_queue());
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m4"));
    assert!(s.autoplay.is_empty());
}

#[test]
fn next_bypasses_repeat_one_but_end_replays() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(0));
    let _ = s.update(Message::CycleRepeat);
    let _ = s.update(Message::CycleRepeat);
    assert_eq!(s.queue.repeat, yutu_player::RepeatMode::One);
    // Manual Next always advances, even under Repeat One.
    let _ = s.update(Message::Next);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    // Natural end-of-track path still replays under Repeat One.
    assert!(s.advance_queue());
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    assert!(s.autoplay.is_empty());
    // Manual Next at the tail under Repeat One: silent no-op (no
    // replay, no autoplay, position unchanged).
    let _ = s.update(Message::Next);
    assert_eq!(s.queue.position(), Some(1));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
}

#[test]
fn queue_track_appends_without_playing() {
    let mut s = test_state();
    // Empty queue: appends, nothing loads or plays.
    let _ = s.update(Message::QueueTrack("m1".into()));
    assert_eq!(s.queue.len(), 1);
    assert!(s.loading_track.is_none());
    assert!(s.status.contains("Added to queue"));
    // Playing something: appends to the end, current untouched.
    let _ = s.update(Message::PlayNow("m2".into()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    let _ = s.update(Message::QueueTrack("m3".into()));
    assert_eq!(s.queue.len(), 2);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    assert_eq!(s.queue.items()[1].id, "m3");
    assert_eq!(s.loading_track.as_deref(), Some("m2"));
    assert!(s.status.contains("Added to queue"));
    // Unknown id: fetch kicked off, queue untouched.
    let _ = s.update(Message::QueueTrack("ghost".into()));
    assert!(s.status.contains("Fetching info"));
    assert_eq!(s.queue.len(), 2);
}

#[test]
fn new_load_resets_position_and_marks_loading() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    assert_eq!(s.position_secs, 0.0);
    assert!(s.status.contains("Loading"));
}

#[test]
fn loading_song_keeps_its_title_and_spins_the_play_button() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    assert!(s.loading_track.is_some());
    // The bar names the loading song: no "Loading…" stand-in title.
    let title = s.queue.current().map(|t| t.title.clone()).unwrap();
    let size = iced::Size::new(1280.0, 800.0);
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find(title.as_str()).is_ok(), "{title}");
        assert!(sim.find("Loading…").is_err());
    }
    // The play button's loader turns on Animate ticks, one step each.
    assert!(s.spinner_running() && s.animating());
    let f0 = s.spin_frame;
    let _ = s.update(Message::Animate);
    assert_eq!(s.spin_frame, f0 + 1);
    // Loaded: the spinner stops (play/pause glyph is back).
    s.loading_track = None;
    assert!(!s.spinner_running());
}

#[test]
fn play_next_inserts_after_current() {
    let mut s = test_state();
    // Empty queue: behaves like enqueue-and-play.
    let _ = s.update(Message::PlayNext("m1".into()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(0));
    let _ = s.update(Message::PlayNext("m3".into()));
    assert_eq!(s.queue.items()[1].id, "m3");
    assert_eq!(s.queue.position(), Some(0));
    assert!(s.status.contains("Queued next"));
    let _ = s.update(Message::PlayNext("ghost".into()));
    assert!(s.status.contains("Fetching info"));
}

#[test]
fn play_next_moves_a_queued_song_instead_of_copying() {
    let mut s = test_state();
    for id in ["m1", "m2", "m3", "m4"] {
        let _ = s.update(Message::EnqueueTrack(id.into()));
    }
    let _ = s.update(Message::QueueJump(0));
    let _ = s.update(Message::PlayNext("m4".into()));
    let ids: Vec<_> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["m1", "m4", "m2", "m3"]);
    assert_eq!(s.queue.position(), Some(0));
}

#[test]
fn row_remove_drops_the_clicked_row_not_the_first_match() {
    let mut s = test_state();
    // m1 m2 m3 m2, playing m1: the same song queued twice.
    for id in ["m1", "m2", "m3", "m2"] {
        let t = s.find_track(id).unwrap();
        s.queue.push(t);
    }
    assert!(s.queue.jump_to(0));
    let _ = s.update(Message::RemoveQueueAt(3));
    let ids: Vec<_> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["m1", "m2", "m3"]);
    assert_eq!(s.queue.position(), Some(0));
    assert!(s.status.contains("Removed m2"));
    // Out of range: honest error, queue untouched.
    let _ = s.update(Message::RemoveQueueAt(9));
    assert_eq!(s.queue.len(), 3);
    assert!(s.status.contains("Not in queue"));
}

#[test]
fn context_menu_opens_navigates_and_closes() {
    let mut s = test_state();
    assert!(s.context_menu.is_none());
    let _ = s.update(Message::OpenContext("m1".into()));
    assert_eq!(s.context_menu.as_deref(), Some("m1"));
    let _ = s.update(Message::CloseContext);
    assert!(s.context_menu.is_none());
    // Album/artist jump from the menu (m1 carries both).
    let _ = s.update(Message::OpenContext("m1".into()));
    let _ = s.update(Message::OpenTrackArtist("m1".into()));
    assert!(matches!(s.route, Route::Artist(_)));
    assert!(s.context_menu.is_none());
    // Unknown track: fetch kicked off.
    let _ = s.update(Message::OpenTrackAlbum("ghost".into()));
    assert!(s.status.contains("Fetching info"));
}

#[test]
fn context_menu_header_trims_long_titles() {
    let height = |title: &str| {
        let art = iced::widget::Space::new().width(56.0).height(1.0).into();
        let header = menu_header(art, title, "Eagles".into(), MENU_MIN_W);
        let mut ui = iced_test::simulator(iced::widget::container(header).width(MENU_MIN_W - 32.0));
        ui.find("Eagles").expect("subtitle").bounds().y
    };
    let long = "Hotel California (Live at the Millennium Concert, Staples Center, \
                Los Angeles, CA, 12/31/1999; 2013 Remaster)";
    // The subtitle sits right under the second title line, never lower.
    assert_eq!(height(long), height("Hotel\nCalifornia"));
    assert!(height("Hotel California") < height(long));
}

#[test]
fn search_popup_rows_hover_and_survive_their_menu() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("bon".into()));
    assert!(s.show_suggest);
    // Popup rows light up; rows behind the popup stay frozen.
    let key = track_hover_key("suggest", "m1");
    let _ = s.update(Message::TrackHover(Some(key.clone())));
    assert_eq!(s.hovered_track.as_deref(), Some(key.as_str()));
    let link = track_hover_key("suggest-link", "m1");
    let _ = s.update(Message::TrackHover(Some(link.clone())));
    assert_eq!(s.hovered_track.as_deref(), Some(link.as_str()));
    let _ = s.update(Message::TrackHover(Some(track_hover_key("search", "m1"))));
    assert!(s.hovered_track.is_none());
    // Right-click keeps the popup under the song menu; dismissing the
    // menu leaves it open.
    let _ = s.update(Message::OpenContext("m1".into()));
    assert_eq!(s.context_menu.as_deref(), Some("m1"));
    assert!(s.show_suggest);
    // The menu freezes the popup rows too.
    let _ = s.update(Message::TrackHover(Some(key.clone())));
    assert!(s.hovered_track.is_none());
    let _ = s.update(Message::CloseContext);
    assert!(s.context_menu.is_none());
    assert!(s.show_suggest);
    // A picked action closes both.
    let _ = s.update(Message::OpenContext("m1".into()));
    let _ = s.update(Message::PlayNext("m1".into()));
    assert!(s.context_menu.is_none());
    assert!(!s.show_suggest);
}

#[test]
fn suggestions_store_and_drop_stale() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("bon".into()));
    let gen = s.suggest_gen;
    assert!(s.show_suggest);
    let _ = s.update(Message::SuggestCompleted {
        gen: gen.wrapping_sub(1),
        result: Ok(vec!["stale".into()]),
    });
    assert!(s.suggest.is_empty());
    let _ = s.update(Message::SuggestCompleted {
        gen,
        result: Ok(vec!["bonobo".into(), "bon iver".into()]),
    });
    assert_eq!(s.suggest.len(), 2);
    // Enter hides the popup and lands on Search.
    let _ = s.update(Message::SearchStay);
    assert!(!s.show_suggest);
    assert_eq!(s.route, Route::Search);
}

#[cfg(feature = "innertube")]
fn history_row(text: &str, token: &str) -> yutu_core::Suggestion {
    yutu_core::Suggestion {
        text: text.into(),
        history_token: Some(token.into()),
    }
}

#[cfg(feature = "innertube")]
#[test]
fn focusing_the_empty_box_lists_and_removes_search_history() {
    let mut s = test_state();
    s.logged_in = false;
    s.cookie_logged_in = false;
    // Signed out: no synced history, focusing opens nothing.
    let _ = s.update(Message::SearchFocused(true));
    assert!(!s.show_suggest);
    let _ = s.update(Message::SearchFocused(false));

    s.cookie_logged_in = true;
    let gen0 = s.suggest_gen;
    let _ = s.update(Message::SearchFocused(true));
    assert!(s.show_suggest);
    assert_ne!(s.suggest_gen, gen0);
    // Re-probing an already focused box never refetches.
    let gen = s.suggest_gen;
    let _ = s.update(Message::SearchFocused(true));
    assert_eq!(s.suggest_gen, gen);
    assert!(!s.suggest_open(), "nothing to show until history lands");

    let _ = s.update(Message::SuggestCompleted {
        gen,
        result: Ok(vec![
            history_row("old yellow bricks", "t1"),
            history_row("queen", "t2"),
            history_row("sugar", "t3"),
        ]),
    });
    assert!(s.suggest_open());
    assert_eq!(s.suggest, vec!["old yellow bricks", "queen", "sugar"]);
    assert_eq!(s.suggest_count(), 3);
    assert!(s.suggest_popup().is_some());

    // Trash: gone at once, token spent, kept out of later answers.
    let _ = s.update(Message::SuggestMoveDown);
    let _ = s.update(Message::RemoveSearchHistory("queen".into()));
    assert_eq!(s.suggest, vec!["old yellow bricks", "sugar"]);
    assert!(!s.history_tokens.contains_key("queen"));
    assert!(s.suggest_idx.is_none());
    let _ = s.update(Message::SuggestCompleted {
        gen: s.suggest_gen,
        result: Ok(vec![history_row("queen", "t2"), history_row("sugar", "t3")]),
    });
    assert_eq!(s.suggest, vec!["sugar"]);

    // The account refused: the next answer may show it again.
    let _ = s.update(Message::SearchHistoryRemoved {
        text: "queen".into(),
        result: Err("feedback was not processed".into()),
    });
    assert!(!s.history_removed.contains("queen"));
    assert!(s.status.contains("queen"));

    // Picking a recent search searches it, like a suggestion.
    let _ = s.update(Message::SuggestMoveDown);
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.search_query, "sugar");
    assert!(!s.show_suggest);
}

#[cfg(feature = "innertube")]
#[test]
fn typed_suggestions_mark_history_rows_and_clearing_shows_history() {
    let mut s = test_state();
    s.cookie_logged_in = true;
    let _ = s.update(Message::HomeSearchChanged("siames".into()));
    let _ = s.update(Message::SuggestCompleted {
        gen: s.suggest_gen,
        result: Ok(vec![
            history_row("siames", "t1"),
            "siamese dream".into(),
            "siames the wolf".into(),
            "siamese".into(),
            "siames summer nights".into(),
            "siames my way".into(),
            "siames extra".into(),
        ]),
    });
    // Typed queries keep six rows; only history rows are removable.
    assert_eq!(s.suggest.len(), 6);
    assert!(s.history_tokens.contains_key("siames"));
    assert!(!s.history_tokens.contains_key("siamese dream"));
    // Deleting the query back to empty lists recent searches again.
    let gen = s.suggest_gen;
    let _ = s.update(Message::HomeSearchChanged(String::new()));
    assert!(s.show_suggest);
    assert_ne!(s.suggest_gen, gen);
    assert!(s.suggest.is_empty());
    // Signed out, clearing just closes the popup.
    s.logged_in = false;
    s.cookie_logged_in = false;
    let _ = s.update(Message::HomeSearchChanged("ab".into()));
    let _ = s.update(Message::HomeSearchChanged(String::new()));
    assert!(!s.show_suggest);
}

#[test]
fn suggest_popup_pick_and_keyboard_flow() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("bon".into()));
    let gen = s.suggest_gen;
    let _ = s.update(Message::SuggestCompleted {
        gen,
        result: Ok(vec!["bonobo".into(), "bon iver".into()]),
    });
    // Popup text rows come from the suggestion payload.
    assert!(s.suggest_open());
    // Arrows walk text suggestions first, then track rows, wrapping.
    let n = s.suggest_count();
    assert!(n >= 2);
    let _ = s.update(Message::SuggestMoveDown);
    assert_eq!(s.suggest_idx, Some(0));
    let _ = s.update(Message::SuggestMoveUp);
    assert_eq!(s.suggest_idx, Some(n - 1));
    let _ = s.update(Message::SuggestMoveDown);
    assert_eq!(s.suggest_idx, Some(0));
    // Highlighted rows render with no panic.
    let _ = s.view();
    // Enter on a text suggestion searches it and closes the popup.
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.search_query, "bonobo");
    assert!(!s.show_suggest);
    assert!(s.suggest_idx.is_none());
    // Reopen with a landed live payload ("come" searches once,
    // the completion paints the track row), arrow to it, Enter
    // plays it.
    let _ = s.update(Message::HomeSearchChanged("come".into()));
    let _ = s.update(Message::SearchCompleted {
        query: "come".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: vec![mk_track("m1", "Come Together", "The Beatles")],
            albums: Vec::new(),
            artists: Vec::new(),
            playlists: Vec::new(),
            ..Default::default()
        }))),
    });
    let _ = s.update(Message::SuggestCompleted {
        gen: s.suggest_gen,
        result: Ok(vec!["come together".into()]),
    });
    assert!(s.suggest_open());
    assert!(!s.results.tracks.is_empty());
    let _ = s.update(Message::SuggestMoveUp);
    let last = s.suggest_count() - 1;
    assert_eq!(s.suggest_idx, Some(last));
    assert!(last >= s.suggest.len());
    let want = s.results.tracks[last - s.suggest.len()].id.clone();
    let _ = s.update(Message::SuggestPick);
    assert!(!s.show_suggest);
    assert_eq!(
        s.queue.current().map(|t| t.id.as_str()),
        Some(want.as_str())
    );
    // Dead arrows with a closed popup, and scrim clears the rest.
    let _ = s.update(Message::SuggestMoveDown);
    assert!(s.suggest_idx.is_none());
    let _ = s.update(Message::HomeSearchChanged("bon".into()));
    let _ = s.update(Message::SuggestMoveDown);
    assert!(s.suggest_idx.is_some());
    let _ = s.update(Message::CloseSuggest);
    assert!(!s.show_suggest);
    assert!(s.suggest_idx.is_none());
}

#[test]
fn search_submit_closes_the_now_playing_drawer() {
    let mut s = test_state();
    // Now playing open over the Search page: typing, highlighting
    // a text suggestion, Enter must drop the drawer so results
    // take focus (same landing as SearchStay).
    s.route = Route::Search;
    s.drawer_open = true;
    let _ = s.update(Message::HomeSearchChanged("bon".into()));
    let gen = s.suggest_gen;
    let _ = s.update(Message::SuggestCompleted {
        gen,
        result: Ok(vec!["bonobo".into()]),
    });
    assert!(s.suggest_open());
    let _ = s.update(Message::SuggestMoveDown);
    assert_eq!(s.suggest_idx, Some(0));
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.search_query, "bonobo");
    assert_eq!(s.route, Route::Search);
    assert!(!s.drawer_open);
    // Clicking a suggestion submits the same way.
    s.drawer_open = true;
    let _ = s.update(Message::PickSuggestion("bon iver".into()));
    assert_eq!(s.route, Route::Search);
    assert!(!s.drawer_open);
    // Per-keystroke typing is not a submit: the drawer stays put.
    s.drawer_open = true;
    let _ = s.update(Message::HomeSearchChanged("bonobo".into()));
    assert!(s.drawer_open);
}

#[test]
fn pill_search_button_matches_enter() {
    // The pill magnifier sends SuggestPick, exactly like Enter:
    // empty lands on Search with a type-something hint, typed
    // submits the query there.
    let mut s = test_state();
    s.navigate(Route::Home);
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Search);
    let mut s = test_state();
    s.navigate(Route::Home);
    let _ = s.update(Message::HomeSearchChanged("bonobo".into()));
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Search);
    assert_eq!(s.search_query, "bonobo");
}

#[cfg(feature = "innertube")]
#[test]
fn cookie_import_validates_and_merges() {
    let mut s = test_state();
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Ok(staged(
            vec![mk_track("c1", "Cookie Song", "Someone")],
            vec!["c1".into()],
            vec![],
        )),
    });
    assert!(s.find_track("c1").is_some());
    assert!(s.liked.contains("c1"));
    assert!(s.status.contains("Cookie import"));
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Err("bad cookies".into()),
    });
    #[cfg(feature = "debug-panel")]
    assert!(s.status.contains("Cookie import failed: bad cookies"));
    #[cfg(not(feature = "debug-panel"))]
    assert_eq!(s.status, "Cookie import failed");
}

#[cfg(feature = "innertube")]
#[test]
fn sync_remembers_songs_youtube_music_counts_but_cannot_play() {
    use yutu_core::Playlist;
    let mut s = test_state();
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(staged(Vec::new(), Vec::new(), vec![("PLgap", "Gap")])),
    });
    let gen = s.import_gen;
    let imported = |tracks: Vec<Track>, count: Option<usize>| Message::PlaylistImported {
        kind: ImportKind::Sync,
        gen,
        title: "Gap".into(),
        index: 0,
        total: 1,
        count,
        result: Ok(Playlist {
            id: "PLgap".into(),
            title: "Gap".into(),
            tracks,
        }),
    };
    // Header says 5, only 3 playable rows came back: 2 unavailable.
    let three: Vec<Track> = (0..3)
        .map(|i| mk_track(&format!("g{i}"), "Song", "Band"))
        .collect();
    let _ = s.update(imported(three.clone(), Some(5)));
    assert_eq!(s.playlist_unavailable.get("PLgap"), Some(&2));
    // Saved: a fresh state on the same library reads it back.
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(again.playlist_unavailable.get("PLgap"), Some(&2));
    // A later sync where the counts agree clears it (and the pref).
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(staged(Vec::new(), Vec::new(), vec![("PLgap", "Gap")])),
    });
    let gen2 = s.import_gen;
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Sync,
        gen: gen2,
        title: "Gap".into(),
        index: 0,
        total: 1,
        count: Some(3),
        result: Ok(Playlist {
            id: "PLgap".into(),
            title: "Gap".into(),
            tracks: three,
        }),
    });
    assert!(s.playlist_unavailable.is_empty());
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.playlist_unavailable.is_empty());
}

#[cfg(feature = "innertube")]
#[test]
fn unknown_server_count_keeps_the_last_known_gap() {
    use yutu_core::Playlist;
    let mut s = test_state();
    s.playlist_unavailable.insert("PLgap".into(), 4);
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(staged(Vec::new(), Vec::new(), vec![("PLgap", "Gap")])),
    });
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Sync,
        gen: s.import_gen,
        title: "Gap".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(Playlist {
            id: "PLgap".into(),
            title: "Gap".into(),
            tracks: vec![mk_track("g0", "Song", "Band")],
        }),
    });
    assert_eq!(s.playlist_unavailable.get("PLgap"), Some(&4));
}

#[test]
fn playlist_header_keeps_its_count_beside_the_unavailable_icon() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    for tid in ["m1", "m2"] {
        let _ = s.update(Message::AddToPlaylist {
            playlist_id: pid.clone(),
            track_id: tid.into(),
        });
    }
    s.playlist_unavailable.insert(pid.clone(), 5);
    s.route = Route::PlaylistDetail(pid);
    let size = iced::Size::new(1280.0, 800.0);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    let p = &s.user_playlists[0];
    let total: u64 = p.tracks.iter().map(|t| u64::from(s.track_secs(t))).sum();
    let meta = s.language.playlist_meta(p.tracks.len(), &fmt_total(total));
    assert!(sim.find(meta.as_str()).is_ok(), "{meta}");
}

#[test]
fn playlist_unavailable_pref_parses_and_skips_junk() {
    let map = AppState::parse_playlist_unavailable("PLa\t5\nbroken\nPLb\t0\nPLc\tx\nPLd\t1");
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("PLa"), Some(&5));
    assert_eq!(map.get("PLd"), Some(&1));
}

#[test]
fn playlist_unavailable_tooltip_counts_in_both_languages() {
    assert!(Language::English
        .playlist_unavailable(1)
        .starts_with("1 more song in this playlist"));
    let en = Language::English.playlist_unavailable(5);
    assert!(en.contains("5 more songs") && en.contains("private"));
    let es = Language::Spanish.playlist_unavailable(5);
    assert!(es.contains("5 canciones más") && es.contains("privados"));
}

#[cfg(feature = "innertube")]
#[test]
fn staged_import_streams_playlists_with_progress() {
    use yutu_core::Playlist;
    let mut s = test_state();
    // Base stage: songs land immediately, playlists fan out next.
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Ok(staged(
            vec![mk_track("c1", "Cookie Song", "Someone")],
            vec!["c1".into()],
            vec![("PLserver1", "Road Trip"), ("PLserver2", "Chill")],
        )),
    });
    assert!(s.find_track("c1").is_some());
    assert!(s.login_busy);
    assert!(s.status.contains("fetching 2 playlists"));
    assert_eq!((s.import_done, s.import_total), (0, 2));
    let gen = s.import_gen;
    // First playlist arrives: merged under its real id, still busy.
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "Road Trip".into(),
        index: 0,
        total: 2,
        count: None,
        result: Ok(Playlist {
            id: "PLserver1".into(),
            title: "Road Trip".into(),
            tracks: vec![mk_track("p1", "Pl Song", "Someone")],
        }),
    });
    assert!(s.user_playlists.iter().any(|p| p.id == "PLserver1"));
    assert!(s.find_track("p1").is_some());
    assert!(s.login_busy);
    assert!(s.status.contains("1/2"));
    // A failed list reports but does not stall the import.
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "Chill".into(),
        index: 1,
        total: 2,
        count: None,
        result: Err("400".into()),
    });
    assert!(!s.login_busy);
    // Release builds only surface failures: the terminal line must
    // carry "fail" (see `status_text`).
    assert!(s.status.contains("complete with failures"));
    assert!(s.status.to_lowercase().contains("fail"));
    assert!(s.status.contains("2/2"));
}

#[cfg(feature = "innertube")]
#[tokio::test]
async fn tick_forward_stream_preserves_order_and_ends() {
    use futures::StreamExt as _;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tx.send((0usize, Some(248))).unwrap();
    tx.send((100, Some(248))).unwrap();
    tx.send((248, Some(248))).unwrap();
    drop(tx);
    let out: Vec<Message> = AppState::tick_forward_stream(rx, 7, 0).collect().await;
    let arrived: Vec<usize> = out
        .iter()
        .map(|m| match m {
            Message::PlaylistTick {
                gen,
                index,
                arrived,
                count,
            } => {
                assert_eq!((*gen, *index), (7, 0));
                assert_eq!(*count, Some(248));
                *arrived
            }
            other => panic!("expected PlaylistTick, got {other:?}"),
        })
        .collect();
    assert_eq!(arrived, vec![0, 100, 248]);
}

#[cfg(feature = "innertube")]
#[test]
fn playlist_ticks_move_song_counters() {
    let mut s = test_state();
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Ok(staged(
            vec![mk_track("c1", "Cookie Song", "Someone")],
            vec![],
            vec![
                ("PLbig", "Big"),
                ("PLmystery", "Mystery"),
                ("PLdoomed", "Doomed"),
            ],
        )),
    });
    let gen = s.import_gen;
    // Base songs seed the expected total; nothing arrived yet.
    assert_eq!(s.import_expected, 1);
    assert!(s.import_banner_view().is_some());
    // Page ticks accumulate per list plus the details total.
    let tick = |index: usize, arrived: usize, count: Option<usize>| Message::PlaylistTick {
        gen,
        index,
        arrived,
        count,
    };
    let _ = s.update(tick(0, 100, Some(248)));
    assert_eq!(s.import_expected, 1 + 248);
    let _ = s.update(tick(0, 200, Some(248)));
    let _ = s.update(tick(1, 50, None));
    // Unknown-total lists stay out of the bar math (no denominator).
    assert_eq!(s.import_expected, 1 + 248);
    // Display eases toward the truth instead of teleporting: pages
    // land ~100 songs apart microseconds from each other.
    assert_eq!(s.import_shown, 1);
    assert_eq!(s.import_song_target(), 1 + 200);
    s.ease_import_shown();
    assert_eq!(s.import_shown, 1 + 100);
    s.ease_import_shown();
    assert_eq!(s.import_shown, 1 + 150);
    for _ in 0..20 {
        s.ease_import_shown();
    }
    assert_eq!(s.import_shown, s.import_song_target());
    // Overshoot snaps back down (failed lists shrink the target).
    s.import_shown = 9999;
    s.ease_import_shown();
    assert_eq!(s.import_shown, s.import_song_target());
    // Late ticks for finished lists are ignored (channel vs Done race).
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "Big".into(),
        index: 0,
        total: 3,
        count: Some(248),
        result: Ok(yutu_core::Playlist {
            id: "PLbig".into(),
            title: "Big".into(),
            tracks: vec![mk_track("b1", "Big Song", "Someone")],
        }),
    });
    assert!(s.login_busy);
    assert_eq!(s.import_songs, 2);
    assert!(!s.import_live.contains_key(&0));
    let _ = s.update(tick(0, 248, Some(248)));
    assert!(!s.import_live.contains_key(&0));
    assert_eq!(s.import_songs, 2);
    // Failed lists drop their expected share so the bar can still finish.
    // (Mystery had no known total: nothing was ever added.)
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "Mystery".into(),
        index: 1,
        total: 3,
        count: None,
        result: Err("400".into()),
    });
    assert!(s.login_busy);
    assert_eq!(s.import_expected, 1 + 248);
    // Known-total failure subtracts its share.
    let _ = s.update(tick(2, 10, Some(60)));
    assert_eq!(s.import_expected, 1 + 248 + 60);
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "Doomed".into(),
        index: 2,
        total: 3,
        count: Some(60),
        result: Err("500".into()),
    });
    assert!(!s.login_busy);
    assert!(!s.import_active);
    assert!(s.import_banner_view().is_none());
    assert_eq!(s.import_expected, 1 + 248);
}

#[cfg(feature = "innertube")]
#[test]
fn stale_playlist_arrivals_are_ignored() {
    let mut s = test_state();
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Ok(staged(vec![], vec![], vec![("PLnew", "New")])),
    });
    // Straggler from a previous run (old generation): no merge,
    // no counter movement, no status change.
    s.status = "steady".into();
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen: s.import_gen.wrapping_sub(1),
        title: "Ghost".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(yutu_core::Playlist {
            id: "PLghost".into(),
            title: "Ghost".into(),
            tracks: vec![mk_track("g1", "Ghost Song", "No One")],
        }),
    });
    assert!(!s.user_playlists.iter().any(|p| p.id == "PLghost"));
    assert!(s.find_track("g1").is_none());
    assert_eq!(s.import_done, 0);
    assert_eq!(s.status, "steady");
    assert!(s.login_busy);
    // Out-of-order arrivals (index 1 before 0) both merge and finish.
    let gen = s.import_gen;
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "New".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(yutu_core::Playlist {
            id: "PLnew".into(),
            title: "New".into(),
            tracks: vec![],
        }),
    });
    assert!(!s.login_busy);
    assert!(s.user_playlists.iter().any(|p| p.id == "PLnew"));
}

#[cfg(feature = "innertube")]
#[test]
fn persist_imported_writes_store_without_state() {
    // The background-task half of an import: needs no AppState, so it
    // never runs on the GUI thread.
    let dir = std::env::temp_dir();
    let path = dir.join(format!(
        "yutu-persist-test-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path_str = path.to_string_lossy().into_owned();
    let tracks = vec![mk_track("w1", "W Song", "Someone")];
    let liked = vec!["w1".into(), "bare-id".into()];
    let playlists = vec![yutu_core::Playlist {
        id: "PLw".into(),
        title: "W List".into(),
        tracks: tracks.clone(),
    }];
    AppState::persist_imported(&path_str, &tracks, &liked, &playlists);
    let store = yutu_core::LibraryStore::open(&path_str).unwrap();
    assert!(store.cached_track("w1").unwrap().is_some());
    assert!(store.liked_ids().unwrap().contains(&"w1".to_string()));
    assert!(store.liked_ids().unwrap().contains(&"bare-id".to_string()));
    let lists = store.user_playlists().unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].tracks.len(), 1);
    let _ = std::fs::remove_file(&path);
}

#[cfg(feature = "innertube")]
#[test]
fn import_banner_tracks_active_imports() {
    let mut s = test_state();
    // Idle: no banner, layout untouched.
    assert!(s.import_banner_view().is_none());
    // Trigger shows the banner in base stage (totals unknown yet).
    let _ = s.update(Message::SignInWindowClosed(
        yutu_core::sign_in_window::Outcome::Signed("SID=a; SAPISID=b".into()),
    ));
    assert!(s.import_active);
    assert!(s.import_banner_view().is_some());
    // Base stage with playlists keeps it up with counts.
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Ok(staged(vec![], vec![], vec![("PL1", "One")])),
    });
    assert!(s.import_active);
    assert!(s.import_banner_view().is_some());
    assert_eq!((s.import_done, s.import_total), (0, 1));
    // Final arrival hides it again.
    let gen = s.import_gen;
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "One".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(yutu_core::Playlist {
            id: "PL1".into(),
            title: "One".into(),
            tracks: vec![],
        }),
    });
    assert!(!s.import_active);
    assert!(s.import_banner_view().is_none());
}

#[test]
fn button_helpers_build() {
    // Labels and icons share one construction path for every
    // button; smoke-build both states (int and float sizes).
    let _ = AppState::hover_remove_slot(Message::RemoveQueueAt(0));
    // The app logo renders its own colors (no tint surgery).
    let _ = logo_mark(26.0);
    let _ = btn_text("Sync now", 12);
    let _ = btn_text(format!("Clear queue ({})", 3), 12.0);
    let _ = btn_icon("play", 14.0, tk().text);
    // Twice: cache hit on the second call, plus a variable name.
    let name = if true { "play" } else { "pause" };
    let _ = btn_icon(name, 14.0, tk().text);
    let _ = btn_icon("ghost-name", 14.0, tk().text);
    // The stroke surgery fires on real assets (and only there).
    let raw = thicken_svg(include_bytes!("../assets/icons/play.svg"));
    let thick = String::from_utf8_lossy(&raw);
    assert!(thick.contains("stroke-width=\"2.5\""));
    assert!(!thick.contains("stroke-width=\"2\""));
    // The play triangle is optically centered at runtime (verbatim
    // asset stays pinned): Lucide spans 5-19 (geometric center 12)
    // but the centroid sits ~2.3 left, so +2 right puts visual mass
    // on center without touching the file.
    let optical = optical_play(thicken_svg(include_bytes!("../assets/icons/play.svg")));
    assert!(String::from_utf8_lossy(&optical).contains("points=\"7 3 21 12 7 21 7 3\""));
    // Filled transport glyphs stay optically centered in their
    // 18px boxes: the play file spans 5-19 (geometric center 12,
    // matching pause), and the skip bars are filled rects (a stroked
    // line with stroke none paints nothing, leaving a one-sided
    // triangle that reads as off-center).
    let play = include_str!("../assets/icons/play.svg");
    assert!(play.contains("points=\"5 3 19 12 5 21 5 3\""));
    assert!(include_str!("../assets/icons/skip-back.svg").contains("<rect"));
    assert!(include_str!("../assets/icons/skip-forward.svg").contains("<rect"));
    assert!(!include_str!("../assets/icons/skip-back.svg").contains("<line"));
    assert!(!include_str!("../assets/icons/skip-forward.svg").contains("<line"));
    // The repeat button is icon-only (no text badge): Repeat Off
    // renders the muted glyph, All/One render the white glyph on the
    // red CTA, and One uses the repeat-1 asset (the 1 is in the icon).
    let _ = repeat_button("repeat", false, false, 6);
    let _ = repeat_button("repeat-1", true, false, 6);
    assert_eq!(iced::font::Weight::Medium, medium_font().weight);
}

#[cfg(feature = "innertube")]
#[test]
fn sync_stays_quiet_with_spinner_state() {
    let mut s = test_state();
    // A sync pull stages through the same pipeline as an import,
    // but stays quiet: no top banner. Spinner visibility is exactly
    // `syncing()` (Elements are not comparable, so the state bit is
    // the assertion; building the element locks the render path).
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(staged(vec![], vec![], vec![("PL1", "One")])),
    });
    assert!(s.import_active);
    assert!(s.syncing());
    assert!(s.import_banner_view().is_none());
    let _ = s.sync_spinner();
    // The spinner turns while a sync runs: one frame per tick.
    let f0 = s.spin_frame;
    let _ = s.update(Message::Animate);
    assert_eq!(s.spin_frame, f0 + 1);
    let _ = s.sync_spinner();
    // Final arrival ends the sync (spinner drops, still no banner).
    let gen = s.import_gen;
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Sync,
        gen,
        title: "One".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(yutu_core::Playlist {
            id: "PL1".into(),
            title: "One".into(),
            tracks: vec![],
        }),
    });
    assert!(!s.import_active);
    assert!(!s.syncing());
    assert!(s.import_banner_view().is_none());
    let _ = s.sync_spinner();
    // Idle ticks never advance the spinner.
    let f1 = s.spin_frame;
    let _ = s.update(Message::Animate);
    assert_eq!(s.spin_frame, f1);
    // Error paths clear the pair too: a failed stage must never
    // wedge the UI into a silent stuck sync.
    s.import_active = true;
    s.sync_active = true;
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Err("boom".into()),
    });
    assert!(!s.import_active);
    assert!(!s.syncing());
    assert!(s.import_banner_view().is_none());
    // Login-only busy (no import yet) still turns the button
    // spinners: the ticker runs on any pipeline busy.
    s.login_busy = true;
    assert!(s.pipeline_busy());
    let f2 = s.spin_frame;
    let _ = s.update(Message::Animate);
    assert_eq!(s.spin_frame, f2 + 1);
    let _ = s.busy_content("Sync now", 12.0);
    s.login_busy = false;
    assert!(!s.pipeline_busy());
}

#[cfg(feature = "innertube")]
#[test]
fn import_merges_server_playlists_with_real_ids() {
    let mut s = test_state();
    // Base stage first (sets the run generation + totals).
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Ok(staged(vec![], vec![], vec![("PLserver1", "Road Trip")])),
    });
    let gen = s.import_gen;
    // One playlist arriving through the staged flow.
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "Road Trip".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(yutu_core::Playlist {
            id: "PLserver1".into(),
            title: "Road Trip".into(),
            tracks: vec![mk_track("p1", "Pl Song", "Someone")],
        }),
    });
    // Server list lands in memory under its real id (syncable).
    let pl = s.user_playlists.iter().find(|p| p.id == "PLserver1");
    assert!(pl.is_some());
    assert!(AppState::is_server_playlist("PLserver1"));
    assert!(!AppState::is_server_playlist("u7"));
    assert!(!AppState::is_server_playlist("LM"));
    assert!(!AppState::is_server_playlist("u"));
    assert!(!AppState::is_server_playlist(AppState::FAVORITES_ID));
    // Tracks register into the catalog + SQLite track cache.
    assert!(s.find_track("p1").is_some());
    assert!(s.status.contains("1 playlists"));
    // Re-import refreshes in place (no duplicate list).
    let _ = s.update(Message::PlaylistImported {
        kind: ImportKind::Cookie,
        gen,
        title: "Road Trip Renamed".into(),
        index: 0,
        total: 1,
        count: None,
        result: Ok(yutu_core::Playlist {
            id: "PLserver1".into(),
            title: "Road Trip Renamed".into(),
            tracks: vec![],
        }),
    });
    assert_eq!(
        s.user_playlists
            .iter()
            .filter(|p| p.id == "PLserver1")
            .count(),
        1
    );
    assert_eq!(
        s.user_playlists
            .iter()
            .find(|p| p.id == "PLserver1")
            .unwrap()
            .title,
        "Road Trip Renamed"
    );
}

#[cfg(feature = "innertube")]
#[test]
fn server_sync_results_report_honestly() {
    let mut s = test_state();
    // Like failure reports but keeps the local state.
    s.like_id("m1");
    let _ = s.update(Message::LikeSynced {
        track_id: "m1".into(),
        liked: true,
        result: Err("403".into()),
    });
    assert!(s.status.contains("failed"));
    assert!(s.liked.contains("m1"));
    // Success stays silent.
    s.status = "quiet".into();
    let _ = s.update(Message::LikeSynced {
        track_id: "m1".into(),
        liked: true,
        result: Ok(()),
    });
    assert_eq!(s.status, "quiet");
    // Server create migrates the local shell to the server id.
    let _ = s.update(Message::CreatePlaylist("Trip".into()));
    let local = s.user_playlists.last().unwrap().id.clone();
    assert!(local.starts_with('u'));
    let _ = s.update(Message::ServerPlaylistCreated {
        local_id: local.clone(),
        title: "Trip".into(),
        seeded: Vec::new(),
        result: Ok("PLnew1".into()),
    });
    assert!(s.user_playlists.iter().any(|p| p.id == "PLnew1"));
    assert!(!s.user_playlists.iter().any(|p| p.id == local));
    assert!(s.status.contains("synced to YouTube"));
    // Create failure keeps the local shell and says so.
    let _ = s.update(Message::CreatePlaylist("Local".into()));
    let local2 = s.user_playlists.last().unwrap().id.clone();
    let _ = s.update(Message::ServerPlaylistCreated {
        local_id: local2.clone(),
        title: "Local".into(),
        seeded: Vec::new(),
        result: Err("500".into()),
    });
    assert!(s.user_playlists.iter().any(|p| p.id == local2));
    assert!(s.status.contains("locally"));
    // Unknown shell (deleted mid-flight): orphan reports, no panic.
    let _ = s.update(Message::ServerPlaylistCreated {
        local_id: "u999".into(),
        title: "Ghost".into(),
        seeded: Vec::new(),
        result: Ok("PLghost1".into()),
    });
    assert!(s.status.contains("PLghost1"));
    assert!(!s.user_playlists.iter().any(|p| p.id == "PLghost1"));
    // Failed import never flips the session flag by itself.
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Cookie,
        result: Err("boom".into()),
    });
    #[cfg(feature = "debug-panel")]
    assert!(s.status.contains("Cookie import failed: boom"));
    #[cfg(not(feature = "debug-panel"))]
    assert_eq!(s.status, "Cookie import failed");
}

#[test]
fn eq_selection_reports_backend_honestly() {
    let mut s = test_state();
    let _ = s.update(Message::SelectEqPreset("Rock".into()));
    assert_eq!(s.eq_preset, "Rock");
    assert!(s.status.contains("EQ: Rock"));
}

#[test]
fn menu_origin_prefers_below_then_above_then_fits() {
    use crate::menu_anchor::menu_origin;
    let slot = iced::Size::new(1280.0, 800.0);
    let menu = iced::Size::new(300.0, 600.0);
    let at = |x, y| iced::Point::new(x, y);
    // Room below: opens down from the cursor.
    assert_eq!(menu_origin(at(100.0, 120.0), menu, slot), at(100.0, 120.0));
    // Player bar click: opens up from the cursor.
    assert_eq!(menu_origin(at(100.0, 760.0), menu, slot), at(100.0, 160.0));
    // Fits neither side: shifted to stay whole (bottom margin kept).
    assert_eq!(menu_origin(at(100.0, 400.0), menu, slot), at(100.0, 192.0));
    // Right edge: shifted left.
    assert_eq!(menu_origin(at(1200.0, 120.0), menu, slot), at(972.0, 120.0));
    // Taller than the window: pinned to the top (it scrolls).
    let tall = iced::Size::new(300.0, 800.0);
    assert_eq!(menu_origin(at(100.0, 400.0), tall, slot), at(100.0, 0.0));
}

#[test]
fn autoplay_tail_shifts_in_when_queue_ends() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m4", "Fresh", "Y")]),
    });
    assert_eq!(s.queue.len(), 1);
    // Manual end → head of the tail becomes the current song.
    let _ = s.update(Message::Next);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m4"));
    assert!(s.autoplay.is_empty());
    // Playing a tail item directly moves it into the manual queue.
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m5", "Other", "Z")]),
    });
    let _ = s.update(Message::PlayAutoplay(0));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m5"));
    assert!(s.autoplay.is_empty());
    let _ = s.update(Message::PlayAutoplay(9));
    assert!(s.status.contains("Nothing at autoplay"));
}

#[test]
fn queue_remove_advances_when_current_goes() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(0));
    // Upcoming instance goes; current untouched.
    let _ = s.update(Message::RemoveFromQueue("m2".into()));
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert!(s.status.contains("Removed m2"));
    // Removing the current song moves playback on.
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(0));
    let _ = s.update(Message::RemoveFromQueue("m1".into()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    // Absent id: honest error.
    let _ = s.update(Message::RemoveFromQueue("ghost".into()));
    assert!(s.status.contains("Not in queue"));
    // Tail removal by index.
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m4", "Fresh", "Y")]),
    });
    let _ = s.update(Message::RemoveAutoplay(0));
    assert!(s.autoplay.is_empty());
    assert!(s.status.contains("autoplay"));
    let _ = s.update(Message::RemoveAutoplay(9));
    assert!(s.status.contains("Nothing at autoplay"));
}

#[test]
fn bulk_queue_absorbs_matching_autoplay() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m4", "Fresh", "Y")]),
    });
    assert_eq!(s.autoplay.len(), 1);
    let _ = s.queue_many(vec![mk_track("m4", "Fresh", "Y")], "Radio");
    assert!(s.autoplay.is_empty());
    assert!(s.queue.items().iter().any(|t| t.id == "m4"));
}

#[test]
fn drag_slot_commit_maps_and_previews() {
    // Identity: no slot, own slot, adjacent slot, out-of-range.
    assert_eq!(drag_slot_preview(5, 0, None), vec![0, 1, 2, 3, 4]);
    assert_eq!(drag_slot_preview(5, 2, Some(2)), vec![0, 1, 2, 3, 4]);
    assert_eq!(drag_slot_preview(5, 2, Some(3)), vec![0, 1, 2, 3, 4]);
    assert_eq!(drag_slot_preview(5, 9, Some(1)), vec![0, 1, 2, 3, 4]);
    assert_eq!(drag_slot_preview(5, 0, Some(9)), vec![0, 1, 2, 3, 4]);
    // Edge slots included: top and bottom moves commit.
    assert_eq!(drag_slot_preview(5, 4, Some(0)), vec![4, 0, 1, 2, 3]);
    assert_eq!(drag_slot_preview(5, 0, Some(5)), vec![1, 2, 3, 4, 0]);
    assert_eq!(drag_slot_preview(5, 4, Some(5)), vec![0, 1, 2, 3, 4]);
    // Interior moves still work.
    assert_eq!(drag_slot_preview(5, 0, Some(2)), vec![1, 0, 2, 3, 4]);
    assert_eq!(drag_slot_preview(4, 3, Some(1)), vec![0, 3, 1, 2]);
    assert_eq!(drag_slot_preview(5, 0, Some(1)), vec![0, 1, 2, 3, 4]);
    assert_eq!(drag_slot_preview(5, 3, Some(4)), vec![0, 1, 2, 3, 4]);
    assert_eq!(drag_slot_preview(5, 4, Some(2)), vec![0, 1, 4, 2, 3]);
    assert_eq!(drag_slot_preview(5, 1, Some(4)), vec![0, 2, 3, 1, 4]);
    assert_eq!(drag_slot_preview(5, 0, Some(4)), vec![1, 2, 3, 0, 4]);
    // Middle of 3 always has a move (edges included).
    assert_eq!(drag_slot_preview(3, 1, Some(0)), vec![1, 0, 2]);
    assert_eq!(drag_slot_preview(3, 1, Some(3)), vec![0, 2, 1]);
    // Two-row lists reorder via the trailing edge slot.
    assert_eq!(drag_slot_preview(2, 0, Some(1)), vec![0, 1]);
    assert_eq!(drag_slot_preview(2, 0, Some(2)), vec![1, 0]);
}

#[test]
fn drag_display_order_opens_gap_at_commit_target() {
    // Origin held by the ghost: the list shows the other rows plus one
    // gap (None) at the commit target.
    assert_eq!(
        drag_display_order(5, 1, 3),
        vec![Some(0), Some(2), Some(3), None, Some(4)]
    );
    // Own spot: gap sits where the origin was (rest layout, content held).
    assert_eq!(drag_display_order(3, 0, 0), vec![None, Some(1), Some(2)]);
    // Dragging the last row to the top.
    assert_eq!(
        drag_display_order(4, 3, 0),
        vec![None, Some(0), Some(1), Some(2)]
    );
    // Always the list's length with exactly one gap.
    for len in 2..=6 {
        for from in 0..len {
            for to in 0..len {
                let seq = drag_display_order(len, from, to);
                assert_eq!(seq.len(), len);
                assert_eq!(seq.iter().filter(|s| s.is_none()).count(), 1);
            }
        }
    }
}

#[test]
fn drag_ghost_follows_cursor_and_clamps() {
    use iced::Size;
    let win = Some(Size::new(1280.0, 800.0));
    // Grab offset preserved: pressing 30px into the row keeps the cursor
    // 30px into the ghost (no jump on grab).
    assert_eq!(
        drag_ghost_pos(
            Some(iced::Point::new(500.0, 400.0)),
            win,
            300.0,
            64.0,
            Some(130.0),
            100.0,
        ),
        Some((470.0, 368.0))
    );
    // Unknown press: centered under the cursor.
    assert_eq!(
        drag_ghost_pos(
            Some(iced::Point::new(500.0, 400.0)),
            win,
            300.0,
            64.0,
            None,
            100.0
        ),
        Some((472.0, 368.0))
    );
    // Clamped to the window on every edge.
    assert_eq!(
        drag_ghost_pos(
            Some(iced::Point::new(10.0, 10.0)),
            win,
            300.0,
            64.0,
            Some(0.0),
            0.0
        ),
        Some((10.0, 0.0))
    );
    assert_eq!(
        drag_ghost_pos(
            Some(iced::Point::new(1270.0, 790.0)),
            win,
            300.0,
            64.0,
            Some(290.0),
            900.0,
        ),
        Some((980.0, 736.0))
    );
    // No cursor, no ghost.
    assert_eq!(drag_ghost_pos(None, win, 300.0, 64.0, None, 100.0), None);
}

#[test]
fn sidebars_pin_and_reveal() {
    let mut s = test_state();
    assert!(s.sidebar_open());
    assert!(s.right_open());
    // Unpinned + cursor far away: both collapse.
    let _ = s.update(Message::ToggleSidebarPin);
    let _ = s.update(Message::ToggleRightPin);
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 400.0)));
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    assert!(!s.sidebar_open());
    assert!(!s.right_open());
    // Hover the left edge: sidebar reveals.
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 400.0)));
    assert!(s.sidebar_open());
    // Hysteresis: it stays open while the cursor roams inside the
    // panel, and collapses only outside panel + grace.
    let _ = s.update(Message::CursorMoved(iced::Point::new(150.0, 400.0)));
    assert!(s.sidebar_open());
    let _ = s.update(Message::CursorMoved(iced::Point::new(400.0, 400.0)));
    assert!(!s.sidebar_open());
    // Same contract on the right edge.
    let _ = s.update(Message::CursorMoved(iced::Point::new(1270.0, 400.0)));
    assert!(s.right_open());
    let _ = s.update(Message::CursorMoved(iced::Point::new(1130.0, 400.0)));
    assert!(s.right_open());
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 400.0)));
    assert!(!s.right_open());
    // Expand zone starts outside the collapsed rail (ww - 64), not at
    // the screen edge.
    let _ = s.update(Message::CursorMoved(iced::Point::new(1210.0, 400.0)));
    assert!(!s.right_open());
    let _ = s.update(Message::CursorMoved(iced::Point::new(1225.0, 400.0)));
    assert!(s.right_open());
}

/// A hover-expanded rail collapses once the pointer leaves the window
/// or another window takes focus (no motion event would close it), in
/// push and overlay modes alike; pins and Narrow drawers stay put.
#[test]
fn hover_rails_collapse_when_the_window_loses_the_pointer() {
    use iced::mouse::Event as Mouse;
    use iced::window::Event as Win;
    for lost in [
        iced::Event::Mouse(Mouse::CursorLeft),
        iced::Event::Window(Win::Unfocused),
    ] {
        let msg = || AppState::main_event_message(lost.clone()).expect("mapped");
        assert!(matches!(
            msg(),
            Message::HoverLost | Message::MainFocus(false)
        ));
        for width in [1280.0, 1000.0] {
            let mut s = test_state();
            let _ = s.update(Message::ToggleSidebarPin);
            let _ = s.update(Message::ToggleRightPin);
            let _ = s.update(Message::WindowResized(iced::Size::new(width, 800.0)));
            let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 400.0)));
            assert!(s.sidebar_open());
            let _ = s.update(msg());
            assert!(!s.sidebar_open(), "{width}: {lost:?}");
            let _ = s.update(Message::CursorMoved(iced::Point::new(width - 10.0, 400.0)));
            assert!(s.right_open());
            let _ = s.update(msg());
            assert!(!s.right_open(), "{width}: {lost:?}");
        }
        // Pinned panels ignore it.
        let mut s = test_state();
        let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
        let _ = s.update(msg());
        assert!(s.sidebar_open() && s.right_open());
        // Narrow drawers opened by their button stay open.
        let _ = s.update(Message::WindowResized(iced::Size::new(600.0, 800.0)));
        let _ = s.update(Message::ToggleLibraryDrawer);
        let _ = s.update(msg());
        assert!(s.sidebar_open());
    }
}

#[test]
fn empty_collapsed_rail_stays_visible() {
    let mut s = test_state();
    let _ = s.update(Message::ToggleRightPin);
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 400.0)));
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    assert!(!s.right_open());
    assert_eq!(s.right_target(), RIGHT_RAIL_W);
    // One queued song keeps the same rail while still collapsed.
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    assert_eq!(s.right_target(), RIGHT_RAIL_W);
    assert!(!s.right_open());
}

#[test]
fn collapsed_rail_window_pins_live_song() {
    // First song: live sits 1st.
    assert_eq!(collapsed_rail_window(Some(0), 10, 6), (0, 6));
    // One previous song: live stays 2nd while scrolling.
    assert_eq!(collapsed_rail_window(Some(1), 10, 6), (0, 6));
    assert_eq!(collapsed_rail_window(Some(5), 10, 6), (4, 10));
    // Tail cannot fill below: live sinks to 3rd+.
    assert_eq!(collapsed_rail_window(Some(9), 10, 6), (4, 10));
    assert_eq!(collapsed_rail_window(Some(8), 10, 6), (4, 10));
    // Short queue: everything shows.
    assert_eq!(collapsed_rail_window(Some(2), 4, 6), (0, 4));
    assert_eq!(collapsed_rail_window(None, 10, 6), (0, 6));
    assert_eq!(collapsed_rail_window(Some(0), 0, 6), (0, 0));
}

#[test]
fn collapsed_rail_capacity_fills_tall_windows() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    // 800px window minus player reserve fills well past the old 6.
    assert!(s.collapsed_rail_capacity() > 6);
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 400.0)));
    // Tiny windows keep the old minimum instead of vanishing.
    assert_eq!(s.collapsed_rail_capacity(), RAIL_MIN_CAP);
}

#[test]
fn replaying_the_live_song_is_a_noop() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    // Same song again: no restart, loading untouched.
    let _ = s.update(Message::PlayNow("m1".into()));
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    assert_eq!(s.queue.len(), 1);
    // Jumping to the live index is a no-op too.
    let _ = s.update(Message::QueueJump(0));
    assert_eq!(s.queue.position(), Some(0));
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
}

#[test]
fn drawer_toggles_and_eases() {
    let mut s = test_state();
    assert!(!s.drawer_open);
    assert_eq!(s.drawer_anim, 0.0);
    let _ = s.update(Message::ToggleDrawer);
    assert!(s.drawer_open);
    assert!(s.animating());
    for _ in 0..20 {
        let _ = s.update(Message::Animate);
    }
    assert!(!s.animating());
    assert_eq!(s.drawer_anim, 1.0);
    // Disabled animations snap mid-flight in a single tick.
    s.drawer_anim = 0.5;
    s.drawer_open = true;
    assert!(s.animating());
    let _ = s.update(Message::AnimationsToggled(false));
    let _ = s.update(Message::Animate);
    assert!(!s.animating());
    assert_eq!(s.drawer_anim, 1.0);
    // Esc closes the drawer when no menu is open.
    let _ = s.update(Message::CloseContext);
    assert!(!s.drawer_open);
}

#[test]
fn drawer_open_fetches_lyrics() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    // Track start already fetches; the drawer keeps it in flight.
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    assert!(s.lyrics_fetch_pending("m1"));
    #[cfg(not(any(feature = "lyrics", feature = "innertube")))]
    assert!(s.lyrics_loading.is_empty());
    let _ = s.update(Message::ToggleDrawer);
    assert!(s.drawer_open);
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    assert!(s.lyrics_fetch_pending("m1"));
    #[cfg(not(any(feature = "lyrics", feature = "innertube")))]
    assert!(s.lyrics_loading.is_empty());
    // Re-open while loading does not double-fetch.
    let _ = s.update(Message::ToggleDrawer);
    let _ = s.update(Message::ToggleDrawer);
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    assert!(s.lyrics_fetch_pending("m1"));
}

#[test]
fn heart_icon_fills_when_liked() {
    pub(crate) const HEART: &str = include_str!("../assets/icons/heart.svg");
    assert!(HEART.contains("fill=\"none\""));
    let filled = HEART.replace("fill=\"none\"", "fill=\"currentColor\"");
    assert!(filled.contains("fill=\"currentColor\""));
    assert!(!filled.contains("fill=\"none\""));
    assert!(filled.contains("M19 14c1.49"));
}

#[test]
fn lyrics_follow_every_track_start() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    assert!(s.lyrics_fetch_pending("m1"));
    #[cfg(not(any(feature = "lyrics", feature = "innertube")))]
    assert!(s.lyrics_loading.is_empty());
    // A late arrival only clears its own provider key, never the
    // other provider's in-flight fetch for another track.
    s.lyrics_loading
        .insert(("m2".into(), LyricsProvider::Lrclib));
    let _ = s.update(Message::LyricsReady {
        track_id: "m1".into(),
        provider: LyricsProvider::Lrclib,
        result: Err("gone".into()),
    });
    assert!(s.lyrics_fetch_pending("m2"));
    let _ = s.update(Message::LyricsReady {
        track_id: "m2".into(),
        provider: LyricsProvider::YouTubeMusic,
        result: Err("gone".into()),
    });
    assert!(s.lyrics_fetch_pending("m2"));
    let _ = s.update(Message::LyricsReady {
        track_id: "m2".into(),
        provider: LyricsProvider::Lrclib,
        result: Err("gone".into()),
    });
    assert!(!s.lyrics_fetch_pending("m2"));
}

fn plain_lyrics(text: &str) -> LyricsResult {
    LyricsResult {
        plain: text.into(),
        synced: vec![],
        instrumental: false,
    }
}

fn line_synced_lyrics(text: &str) -> LyricsResult {
    LyricsResult {
        plain: text.into(),
        synced: vec![yutu_core::LyricLine {
            start_ms: 1000,
            text: text.into(),
            ..Default::default()
        }],
        instrumental: false,
    }
}

fn word_synced_lyrics(text: &str) -> LyricsResult {
    LyricsResult {
        plain: text.into(),
        synced: vec![yutu_core::LyricLine {
            start_ms: 1000,
            text: text.into(),
            words: vec![yutu_core::LyricWord {
                start_ms: 1000,
                end_ms: 1500,
                text: text.into(),
            }],
            ..Default::default()
        }],
        instrumental: false,
    }
}

/// `m1` with every provider in flight, as at song start.
fn lyrics_all_loading() -> AppState {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    for p in LyricsProvider::all() {
        s.lyrics_loading.insert(("m1".into(), p));
    }
    s.lyrics_started
        .insert("m1".into(), std::time::Instant::now());
    s
}

fn lyrics_answer(s: &mut AppState, provider: LyricsProvider, result: Result<LyricsResult, String>) {
    let _ = s.update(Message::LyricsReady {
        track_id: "m1".into(),
        provider,
        result,
    });
}

#[test]
fn lyrics_richness_ranks_word_timing_first() {
    let romanized = LyricsResult {
        plain: String::new(),
        synced: vec![yutu_core::LyricLine {
            start_ms: 0,
            text: "a".into(),
            romanized: Some("a".into()),
            ..Default::default()
        }],
        instrumental: false,
    };
    let empty = plain_lyrics("");
    assert_eq!(empty.richness(), 0);
    assert!(plain_lyrics("x").richness() > empty.richness());
    assert!(line_synced_lyrics("x").richness() > plain_lyrics("x").richness());
    assert!(romanized.richness() > line_synced_lyrics("x").richness());
    assert!(word_synced_lyrics("x").richness() > romanized.richness());
    assert!(word_synced_lyrics("x").is_richest());
    assert!(!romanized.is_richest());
}

#[test]
fn lyrics_auto_pick_shows_the_richest_provider() {
    let mut s = lyrics_all_loading();
    // A poorer answer first: loading while richer ones may come.
    lyrics_answer(
        &mut s,
        LyricsProvider::YouTubeMusic,
        Ok(plain_lyrics("plain")),
    );
    assert_eq!(s.lyrics_display_entry("m1"), None);
    lyrics_answer(
        &mut s,
        LyricsProvider::Lrclib,
        Ok(line_synced_lyrics("synced")),
    );
    assert_eq!(s.lyrics_display_entry("m1"), None);
    // Everyone settled: line timing beats plain text.
    lyrics_answer(&mut s, LyricsProvider::BetterLyrics, Err("none".into()));
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::Lrclib)
    );
    assert_eq!(s.lyrics_shown_provider("m1"), LyricsProvider::Lrclib);
}

#[test]
fn lyrics_auto_pick_word_timing_shows_without_waiting() {
    let mut s = lyrics_all_loading();
    lyrics_answer(
        &mut s,
        LyricsProvider::BetterLyrics,
        Ok(word_synced_lyrics("w")),
    );
    // Nothing can beat it: shows while the others are in flight.
    assert!(s.lyrics_fetch_pending("m1"));
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::BetterLyrics)
    );
    // A later line-timed answer never takes over.
    lyrics_answer(&mut s, LyricsProvider::Lrclib, Ok(line_synced_lyrics("l")));
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::BetterLyrics)
    );
}

#[test]
fn lyrics_auto_pick_stops_waiting_for_slow_providers() {
    let mut s = lyrics_all_loading();
    lyrics_answer(&mut s, LyricsProvider::Lrclib, Ok(line_synced_lyrics("l")));
    assert_eq!(s.lyrics_display_entry("m1"), None);
    assert_eq!(s.lyrics_shown_provider("m1"), LyricsProvider::BetterLyrics);
    // Past the wait, the best so far shows...
    s.lyrics_started.insert(
        "m1".into(),
        std::time::Instant::now() - LYRICS_AUTO_WAIT - std::time::Duration::from_millis(10),
    );
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::Lrclib)
    );
    // ...and a richer late answer takes over.
    lyrics_answer(
        &mut s,
        LyricsProvider::BetterLyrics,
        Ok(word_synced_lyrics("w")),
    );
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::BetterLyrics)
    );
}

#[test]
fn lyrics_auto_pick_ties_prefer_better_lyrics() {
    let mut s = lyrics_all_loading();
    lyrics_answer(&mut s, LyricsProvider::Lrclib, Ok(line_synced_lyrics("l")));
    lyrics_answer(
        &mut s,
        LyricsProvider::YouTubeMusic,
        Ok(line_synced_lyrics("y")),
    );
    lyrics_answer(
        &mut s,
        LyricsProvider::BetterLyrics,
        Ok(line_synced_lyrics("b")),
    );
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::BetterLyrics)
    );
    // Empty answers everywhere: the empty state, never loading.
    let mut s = lyrics_all_loading();
    for p in LyricsProvider::all() {
        lyrics_answer(&mut s, p, Ok(plain_lyrics("")));
    }
    assert!(!s.lyrics_fetch_pending("m1"));
    assert!(s
        .lyrics_display_entry("m1")
        .is_some_and(|(_, l)| l.richness() == 0));
}

#[test]
fn lyrics_stepper_pins_the_track_to_one_provider() {
    let mut s = lyrics_all_loading();
    lyrics_answer(
        &mut s,
        LyricsProvider::BetterLyrics,
        Ok(word_synced_lyrics("w")),
    );
    lyrics_answer(&mut s, LyricsProvider::YouTubeMusic, Ok(plain_lyrics("y")));
    assert_eq!(s.lyrics_shown_provider("m1"), LyricsProvider::BetterLyrics);
    // Stepping from the shown provider: Better Lyrics -> YouTube Music.
    let pending_before = s.lyrics_loading.len();
    let _ = s.update(Message::CycleLyricsProvider(1));
    assert_eq!(s.lyrics_shown_provider("m1"), LyricsProvider::YouTubeMusic);
    assert_eq!(
        s.lyrics_display_entry("m1").map(|(p, _)| p),
        Some(LyricsProvider::YouTubeMusic)
    );
    // Preloaded: nothing new is fetched.
    assert_eq!(s.lyrics_loading.len(), pending_before);
    // Back to LRCLIB, still in flight: loading, never the richer one.
    let _ = s.update(Message::CycleLyricsProvider(1));
    assert_eq!(s.lyrics_shown_provider("m1"), LyricsProvider::Lrclib);
    assert_eq!(s.lyrics_display_entry("m1"), None);
    lyrics_answer(
        &mut s,
        LyricsProvider::Lrclib,
        Err("no lyrics found".into()),
    );
    assert_eq!(s.lyrics_display_entry("m1"), None);
    assert!(!s.lyrics_fetch_pending("m1"));
    // Nothing about the pick is saved as a pref.
    let stored = LibraryStore::open(&s.library_path)
        .expect("test store")
        .get_pref("lyrics_provider")
        .expect("pref read");
    assert_eq!(stored, None);
}

#[test]
fn lyric_click_highlights_exact_verse() {
    use yutu_core::LyricLine;
    // f32 routing would truncate 2345ms below the boundary; the ms
    // path plus the +1ms guard must land exactly on the verse.
    let ms = 2345_u64;
    let pos = ms as f64 / 1000.0;
    assert!((pos * 1000.0 - 2345.0).abs() < 0.001);
    let lines = vec![
        LyricLine {
            start_ms: 1000,
            text: "one".into(),
            ..Default::default()
        },
        LyricLine {
            start_ms: 2345,
            text: "two".into(),
            ..Default::default()
        },
        LyricLine {
            start_ms: 5000,
            text: "three".into(),
            ..Default::default()
        },
    ];
    let pos_ms = (pos * 1000.0 + 1.0) as u64;
    assert_eq!(yutu_core::line_at(&lines, pos_ms), Some(1));
    // Stanza markers never steal the highlight: the visible index
    // after a marker still resolves to the next verse.
    let parsed = yutu_core::parse_lrc("[00:01.00]one\n\n[00:05.00]two\n");
    let visible: Vec<LyricLine> = parsed
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .cloned()
        .collect();
    assert_eq!(visible.len(), 2);
    assert_eq!(yutu_core::line_at(&visible, 5001), Some(1));
}

#[test]
fn favorites_leads_and_maps_to_likes() {
    let mut s = test_state();
    assert_eq!(s.playlist_heads()[0].id, "__favorites");
    assert_eq!(s.playlist_heads()[0].len, 0);
    assert!(s.playlist_heads()[0].first.is_none());
    let _ = s.update(Message::Like("m1".into()));
    assert_eq!(s.playlist_heads()[0].len, 1);
    assert_eq!(
        s.playlist_heads()[0].first.map(|t| t.id.as_str()),
        Some("m1")
    );
    assert!(s.playlist_has("__favorites", "m1"));
    // Flyout add maps to like, remove maps to unlike.
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: "__favorites".into(),
        track_id: "m2".into(),
    });
    assert!(s.liked.contains("m2"));
    assert!(s.playlist_has("__favorites", "m2"));
    // Add order, not alphabetical: m1 liked before m2.
    let fav_ids: Vec<String> = s.favorite_tracks().into_iter().map(|t| t.id).collect();
    assert_eq!(fav_ids, vec!["m1", "m2"]);
    assert_eq!(s.playlist_heads()[0].len, 2);
    assert_eq!(
        s.playlist_heads()[0].first.map(|t| t.id.as_str()),
        Some("m1")
    );
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: "__favorites".into(),
        track_id: "m2".into(),
    });
    assert!(s.status.contains("Already in Favorites"));
    let _ = s.update(Message::RemoveFromPlaylist {
        playlist_id: "__favorites".into(),
        track_id: "m2".into(),
    });
    assert!(!s.liked.contains("m2"));
    // Deleting Favorites is a no-op.
    let _ = s.update(Message::DeletePlaylist("__favorites".into()));
    assert!(s.user_playlists.is_empty());
    assert_eq!(s.playlist_heads()[0].id, "__favorites");
    // Play Favorites queues exactly the resolved likes.
    let _ = s.update(Message::PlayPlaylist("__favorites".into()));
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
}

#[test]
fn single_queue_absorbs_matching_autoplay() {
    let mut s = test_state();
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m4", "Four", "Y")]),
    });
    assert_eq!(s.autoplay.len(), 1);
    let _ = s.update(Message::PlayNext("m4".into()));
    assert!(s.autoplay.iter().all(|t| t.id != "m4"));
    assert!(s.queue.items().iter().any(|t| t.id == "m4"));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m5", "Five", "Y")]),
    });
    let _ = s.update(Message::QueueTrack("m5".into()));
    assert!(s.autoplay.iter().all(|t| t.id != "m5"));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("m6", "Six", "Y")]),
    });
    let _ = s.update(Message::EnqueueTrack("m6".into()));
    assert!(s.autoplay.iter().all(|t| t.id != "m6"));
}

#[test]
fn shuffle_playlist_plays_shuffled_from_top() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    for id in ["m1", "m2", "m3", "m4"] {
        s.user_playlists[0].tracks.push(Track {
            id: id.into(),
            title: id.into(),
            artist: "A".into(),
            album: None,
            album_id: None,
            duration_secs: 1,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        });
    }
    let _ = s.update(Message::ShufflePlaylist(pid.clone()));
    assert_eq!(s.queue.len(), 4);
    assert!(s.queue.shuffle);
    assert_eq!(s.queue.position(), Some(0));
    // Same path as the page pill: the fetch targets the shuffled
    // head and the snapshot is the playlist order.
    let head = s.queue.current().unwrap().id.clone();
    assert_eq!(s.loading_track.as_deref(), Some(head.as_str()));
    let ordered: Vec<String> = ["m1", "m2", "m3", "m4"]
        .iter()
        .map(|id| id.to_string())
        .collect();
    assert_eq!(s.pre_shuffle, Some(ordered.clone()));
    // Shuffle-play while already on reshuffles (no early-return).
    let _ = s.update(Message::ShufflePlaylist(pid));
    assert!(s.queue.shuffle);
    assert_eq!(s.queue.len(), 4);
    assert_eq!(s.pre_shuffle, Some(ordered));
}

#[test]
fn same_titled_albums_by_different_artists_stay_apart() {
    let mut s = test_state();
    for (id, artist) in [
        ("p1", "The Police"),
        ("p2", "The Police"),
        ("c1", "The Cure"),
    ] {
        let mut t = mk_track(id, id, artist);
        t.album = Some("Greatest Hits".into());
        s.catalog.insert(id.into(), t);
    }
    // Songs: each artist's page lists only that artist's songs.
    let police = AppState::album_route("Greatest Hits", "The Police");
    let cure = AppState::album_route("Greatest Hits", "The Cure");
    let ids = |s: &AppState, r: &str| -> Vec<String> {
        let mut v: Vec<String> = s.album_tracks(r).into_iter().map(|t| t.id).collect();
        v.sort();
        v
    };
    assert_eq!(ids(&s, &police), ["p1", "p2"]);
    assert_eq!(ids(&s, &cure), ["c1"]);
    assert_eq!(s.resolve_album_title(&police), "Greatest Hits");
    // Lookup: searched albums match on artist, never the first title hit.
    s.page_albums = vec![
        Album {
            id: "MPRE_cure".into(),
            title: "Greatest Hits".into(),
            artist: "The Cure".into(),
            year: Some(2001),
            thumbnail_url: None,
        },
        Album {
            id: "MPRE_police".into(),
            title: "Greatest Hits".into(),
            artist: "The Police".into(),
            year: Some(1992),
            thumbnail_url: None,
        },
    ];
    assert_eq!(s.album_browse_id(&police).as_deref(), Some("MPRE_police"));
    assert_eq!(s.album_browse_id(&cure).as_deref(), Some("MPRE_cure"));
    // Cache: opening one artist's album never answers for the other's.
    let _ = s.update(Message::OpenAlbum(cure.clone()));
    s.page_albums.clear();
    assert_eq!(s.album_browse_id(&cure).as_deref(), Some("MPRE_cure"));
    assert_eq!(s.album_browse_id(&police), None);
    let _ = s.update(Message::OpenAlbum(police.clone()));
    assert_eq!(s.route, Route::Album(police));
    let _ = s.view();
}

#[test]
fn album_page_cover_matches_the_card_not_a_video_frame() {
    let mut s = test_state();
    // Library holds the album's music video (video-frame thumbnail).
    let mut v = mk_track("vid", "Every Breath You Take", "The Police");
    v.album = Some("Greatest Hits".into());
    v.is_video = true;
    v.thumbnail_url = Some("https://example.invalid/video-frame.jpg".into());
    s.catalog.insert(v.id.clone(), v);
    let route = AppState::album_route("Greatest Hits", "The Police");
    // Video art only stands in when nothing better exists.
    assert_eq!(
        s.album_header_cover(&route).as_deref(),
        Some("https://example.invalid/video-frame.jpg")
    );
    // A song from the album beats the video.
    let mut song = mk_track("song", "Roxanne", "The Police");
    song.album = Some("Greatest Hits".into());
    song.thumbnail_url = Some("https://example.invalid/song.jpg".into());
    s.catalog.insert(song.id.clone(), song);
    assert_eq!(
        s.album_header_cover(&route).as_deref(),
        Some("https://example.invalid/song.jpg")
    );
    // The searched album's own art (what the card shows) wins.
    s.page_albums = vec![Album {
        id: "MPRE_police".into(),
        title: "Greatest Hits".into(),
        artist: "The Police".into(),
        year: Some(1992),
        thumbnail_url: Some("https://example.invalid/cover.jpg".into()),
    }];
    let card = s.album_cover(&s.page_albums[0].clone());
    assert_eq!(s.album_header_cover(&route), card);
    assert_eq!(s.album_header_cover("MPRE_police"), card);
    // A same-titled album by someone else never lends its art.
    let cure = Album {
        id: AppState::album_route("Greatest Hits", "The Cure"),
        title: "Greatest Hits".into(),
        artist: "The Cure".into(),
        year: None,
        thumbnail_url: None,
    };
    assert_eq!(s.album_cover(&cure), None);
}

#[test]
fn track_album_owner_accepts_featured_credits() {
    assert!(AppState::artist_matches_owner("Queen", "Queen"));
    assert!(AppState::artist_matches_owner(
        "Queen & David Bowie",
        "Queen"
    ));
    assert!(AppState::artist_matches_owner(
        "Queen, David Bowie",
        "Queen"
    ));
    assert!(!AppState::artist_matches_owner("Queensryche", "Queen"));
    assert!(!AppState::artist_matches_owner("The Cure", "The Police"));
}

#[test]
fn album_ax_id_resolves_tracks() {
    let mut s = test_state();
    s.catalog.insert(
        "t1".into(),
        Track {
            id: "t1".into(),
            title: "One".into(),
            artist: "A".into(),
            album: Some("Test Album XYZ".into()),
            album_id: None,
            duration_secs: 1,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        },
    );
    s.catalog.insert(
        "t2".into(),
        Track {
            id: "t2".into(),
            title: "Two".into(),
            artist: "A".into(),
            album: Some("Test Album XYZ".into()),
            album_id: None,
            duration_secs: 1,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        },
    );
    assert_eq!(s.resolve_album_title("ax-Test Album XYZ"), "Test Album XYZ");
    assert_eq!(s.album_tracks("ax-Test Album XYZ").len(), 2);
}

#[test]
fn hero_uses_catalog_art_when_row_is_stale() {
    let mut s = test_state();
    s.catalog.insert(
        "m1".into(),
        Track {
            id: "m1".into(),
            title: "M1".into(),
            artist: "A".into(),
            album: None,
            album_id: None,
            duration_secs: 1,
            thumbnail_url: Some("https://example.invalid/s".into()),
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        },
    );
    let stale = Track {
        id: "m1".into(),
        title: "M1".into(),
        artist: "A".into(),
        album: None,
        album_id: None,
        duration_secs: 1,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    assert!(s.hero_art_for(&stale).is_some());
}

#[test]
fn clear_hovers_resets_all() {
    let mut s = test_state();
    let _ = s.update(Message::TrackHover(Some("m1".into())));
    let _ = s.update(Message::PlaylistHover(Some("u1".into())));
    let _ = s.update(Message::PanelHover(2));
    // Queue and autoplay hovers are mutually exclusive by design
    // (entering one list drops the other, so presses never arm off
    // stale state).
    assert!(s.hovered_queue.is_some());
    assert!(s.hovered_auto.is_none());
    let _ = s.update(Message::AutoHover(Some(1)));
    assert!(s.hovered_track.is_some());
    assert!(s.hovered_playlist.is_some());
    assert!(s.hovered_queue.is_none());
    assert!(s.hovered_auto.is_some());
    let _ = s.update(Message::ClearHovers);
    assert!(s.hovered_track.is_none());
    assert!(s.hovered_playlist.is_none());
    assert!(s.hovered_queue.is_none());
    assert!(s.hovered_auto.is_none());
    assert!(s.hover_remove.is_none());
}

#[test]
fn cursor_in_player_zone_never_expands() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let _ = s.update(Message::ToggleSidebarPin);
    let _ = s.update(Message::ToggleRightPin);
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 780.0)));
    assert!(!s.sidebar_latched);
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 100.0)));
    assert!(s.sidebar_latched);
    let _ = s.update(Message::CursorMoved(iced::Point::new(1270.0, 780.0)));
    assert!(!s.right_latched);
    let _ = s.update(Message::CursorMoved(iced::Point::new(1270.0, 100.0)));
    assert!(s.right_latched);
}

#[test]
fn search_geometry_tracks_sidebar() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    s.sidebar_w = 56.0;
    let left = s.search_pill_left();
    // Rail + gap + back, forward and reload (46px each).
    assert!((left - 210.0).abs() < 1.0);
    let w = s.search_width();
    assert!((w - 537.6).abs() < 1.0);
    let pop = left.clamp(0.0, (1280.0 - w).max(0.0));
    assert!(pop + w <= 1280.0);
    // Wide window: popup sits exactly at the pill left edge.
    assert_eq!(pop, left);
}

#[test]
fn search_fields_grow_while_focused() {
    let mut s = test_state();
    // Signed out: focusing an empty box opens no history popup (an
    // open popup keeps the pill wide).
    #[cfg(feature = "innertube")]
    {
        s.logged_in = false;
        s.cookie_logged_in = false;
    }
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let settle = |s: &mut AppState| {
        for _ in 0..200 {
            if !s.animating() {
                break;
            }
            let _ = s.update(Message::Animate);
        }
    };
    settle(&mut s);
    // Collapsed at rest: narrower than the full pill.
    let (_, rest) = s.search_pill_geom();
    let full = s.search_width();
    assert!(rest < full);
    // Collapsed widths fit the whole placeholder (measured text plus
    // the field chrome), never a share of the expanded width.
    let ph = text_line_width(&s.language.search_placeholder());
    assert!(ph > 50.0, "placeholder measured {ph}");
    assert!((rest - (ph + SEARCH_PILL_CHROME)).abs() < 0.5);
    let pl_ph = text_line_width(&s.language.playlist_filter_placeholder());
    assert!((s.pl_search_width() - (pl_ph + PL_SEARCH_CHROME)).abs() < 0.5);
    // Focus grows it to full width; blur collapses it again.
    let _ = s.update(Message::SearchFocused(true));
    assert!(s.animating());
    // Fixed clock, independent of the Settings speed: one tick moves
    // exactly tick/duration, and the eased width starts gently.
    s.anim_ms = ANIM_MAX_MS;
    let _ = s.update(Message::Animate);
    assert!((s.search_expand - ANIM_TICK_MS as f32 / SEARCH_ANIM_MS).abs() < 1e-4);
    let (_, first) = s.search_pill_geom();
    assert!(first > rest && first - rest < (full - rest) * s.search_expand);
    settle(&mut s);
    let (_, open) = s.search_pill_geom();
    assert!((open - full).abs() < 0.5);
    let _ = s.update(Message::SearchFocused(false));
    settle(&mut s);
    assert!((s.search_pill_geom().1 - rest).abs() < 0.5);
    // Typing in the top search counts as focus.
    let _ = s.update(Message::HomeSearchChanged("a".into()));
    assert!(s.search_focused);
    // Playlist search: focus expands, navigation drops the flag.
    let _ = s.update(Message::PlaylistSearchFocused(true));
    settle(&mut s);
    assert_eq!(s.pl_search_expand, 1.0);
    // It grows past its placeholder width but never past the header
    // pill's max (and its own action row caps it further).
    assert!(s.pl_search_width() > pl_ph + PL_SEARCH_CHROME);
    assert!(s.pl_search_width() <= s.search_full_width() + 0.5);
    assert!((s.search_full_width() - full).abs() < 0.5);
    s.navigate(Route::History);
    assert!(!s.pl_search_focused);
    settle(&mut s);
    assert_eq!(s.pl_search_expand, 0.0);
}

#[test]
fn clean_release_clicks_the_row() {
    // Press + release without moving over the same unmutated row
    // plays it (the whole row is one press path now).
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    assert_eq!(s.queue.position(), Some(2));
    let at = iced::Point::new(10.0, 10.0);
    let _ = s.update(Message::CursorMoved(at));
    assert_eq!(s.cursor, Some(at));
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::DragStart(0));
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.queue.position(), Some(0));
    // Order untouched by a click.
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3"]);
    // Tiny tremor inside slop still clicks.
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::CursorMoved(iced::Point::new(20.0, 20.0)));
    let _ = s.update(Message::PanelHover(2));
    let _ = s.update(Message::DragStart(2));
    let _ = s.update(Message::CursorMoved(iced::Point::new(22.0, 21.0)));
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.queue.position(), Some(2));
    // Menu open at release: no click behind the menu.
    let _ = s.update(Message::CursorMoved(iced::Point::new(30.0, 30.0)));
    let _ = s.update(Message::PanelHover(1));
    let _ = s.update(Message::DragStart(1));
    let _ = s.update(Message::OpenContext("m2".into()));
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.queue.position(), Some(2));
}

#[test]
fn click_suppressed_after_mutation_or_move() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    // Removal mutates the queue: no jump.
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::DragStart(0));
    let _ = s.update(Message::RemoveFromQueue("m1".into()));
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.queue.position(), Some(1));
    // Cursor moved away: no jump.
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::DragStart(0));
    let _ = s.update(Message::CursorMoved(iced::Point::new(600.0, 100.0)));
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.queue.position(), Some(1));
}

#[test]
fn press_on_remove_never_arms_drag() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::RemoveHover(Some(0)));
    let _ = s.update(Message::DragStart(0));
    assert!(s.drag.is_none());
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_none());
    let _ = s.update(Message::RemoveHover(None));
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_some());
}

#[test]
fn list_titles_cap_at_two_lines() {
    assert_eq!(truncate_title("Short", 55), "Short");
    assert_eq!(truncate_title("", 55), "");
    let exact: String = "x".repeat(55);
    assert_eq!(truncate_title(&exact, 55), exact);
    let over: String = "y".repeat(57);
    let cut = truncate_title(&over, 55);
    assert!(cut.ends_with("…"));
    assert_eq!(cut.chars().count(), 56);
    let uni = "é".repeat(60);
    let ucut = truncate_title(&uni, 55);
    assert_eq!(ucut.chars().count(), 56);
    // Drawer and player bypass track_text (full titles kept): they
    // call text(t.title) directly, never truncate_title.
}

#[test]
fn layout_mode_breakpoints() {
    assert_eq!(layout_mode(360.0), LayoutMode::Narrow);
    assert_eq!(layout_mode(799.0), LayoutMode::Narrow);
    assert_eq!(layout_mode(800.0), LayoutMode::Medium);
    assert_eq!(layout_mode(1099.0), LayoutMode::Medium);
    assert_eq!(layout_mode(1100.0), LayoutMode::Normal);
    assert_eq!(layout_mode(1599.0), LayoutMode::Normal);
    assert_eq!(layout_mode(1600.0), LayoutMode::Wide);
    assert_eq!(layout_mode(2560.0), LayoutMode::Wide);
    assert!(LayoutMode::Narrow.panels_overlay());
    assert!(LayoutMode::Medium.panels_overlay());
    assert!(!LayoutMode::Normal.panels_overlay());
    assert!(!LayoutMode::Wide.panels_overlay());
}

#[test]
fn center_width_is_window_minus_panels_and_gaps() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    s.sidebar_w = 235.0;
    s.right_w = 285.0;
    // 1280 - 16 pad - (235 + 8) - (285 + 8)
    assert!((s.center_width() - 728.0).abs() < 0.01);
    // Body: capped center minus 2 x 20 padding.
    assert!((s.content_width() - 688.0).abs() < 0.01);
    // Two-column Now Playing: 64px gaps around the cover (sheet edge,
    // lyrics) and on the right, the cover 40% of the sheet less them.
    let w = 728.0 - 2.0 * NP_SHEET_PAD;
    let art = w * NP_HERO_SHARE - 48.0 - 60.0;
    assert!((s.np_art_size() - art).abs() < 0.01);
    assert!((s.lyrics_col_w() - (w - (48.0 + art + 60.0) - 48.0)).abs() < 0.01);
}

fn settle(s: &mut AppState) {
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
}

#[test]
fn medium_mode_rails_ignore_pins_and_expand_over_content() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    assert!(s.sidebar_pinned && s.right_pinned);
    let _ = s.update(Message::WindowResized(iced::Size::new(900.0, 800.0)));
    settle(&mut s);
    // Pinned, but Medium collapses both panels to rails.
    assert!(!s.sidebar_open());
    assert!(!s.right_open());
    assert!((s.sidebar_slot_w() - SIDEBAR_RAIL_W).abs() < 0.01);
    assert!((s.right_slot_w() - RIGHT_RAIL_W).abs() < 0.01);
    assert!(s.sidebar_overlay_w().is_none());
    // Hovering the rail expands the panel above the content: the slot
    // (and so the center width) never moves.
    let center = s.center_width();
    let _ = s.update(Message::CursorMoved(iced::Point::new(20.0, 200.0)));
    settle(&mut s);
    assert!(s.sidebar_open());
    assert_eq!(s.sidebar_overlay_w(), Some(SIDEBAR_FULL_W));
    assert!((s.center_width() - center).abs() < 0.01);
    // Leaving the panel collapses it again.
    let _ = s.update(Message::CursorMoved(iced::Point::new(600.0, 200.0)));
    assert!(!s.sidebar_open());
    // Wide again: the saved pins come back.
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    settle(&mut s);
    assert!(s.sidebar_open() && s.right_open());
    assert!((s.sidebar_slot_w() - SIDEBAR_FULL_W).abs() < 0.01);
}

#[test]
fn narrow_mode_uses_drawers() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(420.0, 800.0)));
    settle(&mut s);
    assert_eq!(s.layout(), LayoutMode::Narrow);
    // No rails: the center gets the whole window.
    assert_eq!(s.sidebar_slot_w(), 0.0);
    assert_eq!(s.right_slot_w(), 0.0);
    assert!((s.center_width() - (420.0 - WINDOW_PAD_X)).abs() < 0.01);
    // Hover never opens a drawer.
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 200.0)));
    assert!(!s.sidebar_open());
    // Menu button opens the library drawer; the queue button swaps.
    let _ = s.update(Message::ToggleLibraryDrawer);
    assert!(s.sidebar_open() && s.drawers_open());
    let _ = s.update(Message::ToggleQueueDrawer);
    assert!(!s.sidebar_open() && s.right_open());
    settle(&mut s);
    // The queue drawer goes full width under 500px.
    assert_eq!(s.right_overlay_w(), Some(420.0 - WINDOW_PAD_X));
    // Esc closes it.
    let _ = s.update(Message::CloseContext);
    assert!(!s.drawers_open());
    // Picking a page from the library drawer closes it.
    let _ = s.update(Message::ToggleLibraryDrawer);
    let _ = s.update(Message::Navigate(Route::History));
    assert!(!s.sidebar_open());
    assert_eq!(s.route, Route::History);
}

/// Click at `at` on the real view (headless) and return the messages.
pub(crate) fn click_view(s: &AppState, size: iced::Size, at: iced::Point) -> Vec<Message> {
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    sim.point_at(at);
    let _ = sim.simulate(iced_test::simulator::click());
    sim.into_messages().collect()
}

#[test]
fn player_bar_blank_space_toggles_now_playing() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let size = iced::Size::new(1280.0, 90.0);
    let click_bar = |s: &AppState, at: iced::Point| -> Vec<Message> {
        let mut sim =
            iced_test::Simulator::with_size(iced::Settings::default(), size, s.player_view());
        sim.point_at(at);
        let _ = sim.simulate(iced_test::simulator::click());
        sim.into_messages().collect()
    };
    let toggles = |m: &[Message]| m.iter().any(|m| matches!(m, Message::ToggleDrawer));
    // Nothing playing: the bar is inert.
    assert!(!toggles(&click_bar(&s, iced::Point::new(640.0, 3.0))));
    s.queue.push(mk_track("m1", "T", "A"));
    // Blank padding under the seek line opens Now Playing.
    let msgs = click_bar(&s, iced::Point::new(480.0, 13.0));
    assert!(toggles(&msgs), "blank click missed: {msgs:?}");
    // The play button keeps its own press: pause only, no drawer.
    let play = (0..90)
        .map(|y| click_bar(&s, iced::Point::new(640.0, y as f32)))
        .find(|m| m.iter().any(|m| matches!(m, Message::TogglePause)))
        .expect("play button found down the bar's center");
    assert!(!toggles(&play), "play click leaked: {play:?}");
}

#[test]
fn narrow_window_stays_clickable_without_a_drawer() {
    let mut s = test_state();
    let size = iced::Size::new(420.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    settle(&mut s);
    assert!(!s.drawers_open());
    // Header menu button (left edge, header row): with no drawer open
    // the click reaches it instead of a leftover scrim.
    let menu = iced::Point::new(8.0 + 21.0, 16.0 + 21.0);
    let msgs = click_view(&s, size, menu);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::ToggleLibraryDrawer)),
        "menu click swallowed: {msgs:?}"
    );
    assert!(!msgs.iter().any(|m| matches!(m, Message::CloseDrawers)));
    // With the drawer open, the dimmed content closes it.
    let _ = s.update(Message::ToggleLibraryDrawer);
    settle(&mut s);
    let msgs = click_view(&s, size, iced::Point::new(400.0, 300.0));
    assert!(
        msgs.iter().any(|m| matches!(m, Message::CloseDrawers)),
        "scrim click missed: {msgs:?}"
    );
}

#[test]
fn tiny_windows_compact_the_library_and_rows() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    assert!(!s.sidebar_short());
    // Smallest window: the library panel scrolls as a whole, and song
    // rows drop the play count so the title keeps its room.
    let _ = s.update(Message::WindowResized(iced::Size::new(
        MIN_WINDOW_W,
        MIN_WINDOW_H,
    )));
    assert!(s.sidebar_short());
    let mut t = mk_track("pc1", "Song", "A");
    t.plays = Some("220K plays".into());
    assert_eq!(s.row_plays(&t), None);
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    assert_eq!(s.row_plays(&t), Some("220K plays"));
}

#[test]
fn narrow_header_swaps_gear_for_drawer_buttons() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    settle(&mut s);
    assert!(s.header_nav_arrows());
    let wide_lead = s.header_lead_w();
    let _ = s.update(Message::WindowResized(iced::Size::new(360.0, 720.0)));
    settle(&mut s);
    // Menu button only: the arrows have no room at 360px.
    assert!(!s.header_nav_arrows());
    assert!(s.header_lead_w() < wide_lead);
    // The pill starts right after the menu button and always keeps a
    // usable width.
    assert!((s.search_pill_left() - (8.0 + s.header_lead_w())).abs() < 0.01);
    let (_, w) = s.search_pill_geom();
    assert!(w >= 140.0, "pill too narrow: {w}");
}

#[test]
fn content_adapts_to_width() {
    let mut s = test_state();
    // Narrow phone-sized window: no row
    // heart, stacked headers, short titles, stacked Now Playing.
    let _ = s.update(Message::WindowResized(iced::Size::new(360.0, 720.0)));
    settle(&mut s);
    assert!(!s.rows_show_heart());
    assert!(s.hero_stacked());
    assert!(!s.np_two_col());
    assert!(row_title_budget(s.content_width()) < 45);
    // Normal window with both panels pinned: today's layout.
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    settle(&mut s);
    assert!(s.rows_show_heart());
    assert!(!s.hero_stacked());
    // Art and lyrics already fit side by side here.
    assert!(s.np_two_col());
    assert!(s.lyrics_col_w() >= NP_LYRICS_MIN_W);
    assert_eq!(row_title_budget(s.content_width()), 45);
    assert_eq!(s.content_cap(), CENTER_MAX_W);
    // Too short for the fixed hero: stacked again.
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 560.0)));
    settle(&mut s);
    assert!(!s.np_two_col());
    // Wide: raised cap, side-by-side Now Playing.
    let _ = s.update(Message::WindowResized(iced::Size::new(1920.0, 1000.0)));
    settle(&mut s);
    assert_eq!(s.content_cap(), CENTER_MAX_W_WIDE);
    assert!(s.np_two_col());
    // Now Playing grows to fill the room: cover, gap and lyrics
    // column scale together, and the three always fit the content.
    let k = s.np_scale();
    assert!((1.0..=NP_SCALE_MAX).contains(&k));
    assert!(s.lyrics_col_w() >= NP_LYRICS_MIN_W);
    // Fixed gaps at every size: cover column and lyrics share fill the
    // sheet, the cover sits 64px from the edge and the lyric text (the
    // rows pad 4px), and the lyrics column ends 64px from the right.
    assert!((s.np_hero_w() + s.np_lyrics_region_w() - s.np_width()).abs() < 0.01);
    assert_eq!(s.np_art_margins(), (48.0, 60.0));
    assert!((s.np_hero_w() - (48.0 + s.np_art_size() + 60.0)).abs() < 0.01);
    assert_eq!(s.lyrics_align(Some(0.0)), iced::alignment::Horizontal::Left);
    assert_eq!(s.lyrics_align(None), iced::alignment::Horizontal::Center);
    assert!((s.np_lyrics_region_w() - s.lyrics_col_w() - 48.0).abs() < 0.01);
    assert!(
        s.np_art_size() > NP_ART * k,
        "cover grows past the old size"
    );
    let _ = s.update(Message::WindowResized(iced::Size::new(2560.0, 1080.0)));
    settle(&mut s);
    assert!((s.content_width() - (CENTER_MAX_W_WIDE - 2.0 * BODY_PAD_X)).abs() < 0.01);
    let wide = s.np_scale();
    assert!(wide > 1.0 && wide >= k, "{wide} vs {k}");
    assert!(s.lyrics_col_w() <= s.np_lyrics_region_w() + 0.5);
    // Taller windows grow it further (height was the limit), capped.
    let _ = s.update(Message::WindowResized(iced::Size::new(2560.0, 1600.0)));
    settle(&mut s);
    assert!(s.np_scale() >= wide && s.np_scale() <= NP_SCALE_MAX);
    // The base size keeps the old look exactly.
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    settle(&mut s);
    assert_eq!(s.np_scale(), 1.0);
    assert_eq!(s.lyric_text_scale(), LYRICS_VIEW_SCALE);
}

#[test]
fn now_playing_backdrop_caches_and_caps() {
    let mut s = test_state();
    let px = ART_BLUR_PX as usize;
    let rgba = vec![128u8; px * px * 4];
    // A decode failure stores nothing and clears the in-flight mark.
    s.art_blur_loading.insert("u0".into());
    let _ = s.update(Message::ArtBlurReady {
        url: "u0".into(),
        rgba: None,
    });
    assert!(s.art_blur.is_empty());
    assert!(!s.art_blur_loading.contains("u0"));
    for i in 0..ART_BLUR_CAP + 1 {
        let _ = s.update(Message::ArtBlurReady {
            url: format!("u{i}"),
            rgba: Some(rgba.clone()),
        });
    }
    // Never grows past the cap; the latest cover is always kept.
    assert!(s.art_blur.len() <= ART_BLUR_CAP);
    assert!(s.art_blur.contains_key(&format!("u{ART_BLUR_CAP}")));
}

#[test]
fn backdrop_only_decodes_while_now_playing_is_open() {
    let mut s = test_state();
    let mut t = mk_track("bd1", "Song", "A");
    t.thumbnail_url = Some("https://example.invalid/bd1.jpg".into());
    s.queue.push(t);
    s.drawer_open = false;
    let _ = s.art_blur_task();
    assert!(s.art_blur_loading.is_empty());
    // Open but the cover is not on disk yet: nothing to decode.
    s.drawer_open = true;
    let _ = s.art_blur_task();
    assert!(s.art_blur_loading.is_empty());
}

#[test]
fn playlist_cover_is_the_first_song() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Covers".into()));
    let i = s
        .user_playlists
        .iter()
        .position(|p| p.title == "Covers")
        .unwrap();
    let pid = s.user_playlists[i].id.clone();
    assert!(s.playlist_cover_track(&pid).is_none());
    s.user_playlists[i].tracks = vec![mk_track("c1", "First", "A"), mk_track("c2", "Second", "B")];
    assert_eq!(s.playlist_cover_track(&pid).unwrap().id, "c1");
}

#[test]
fn playlist_cover_is_a_mosaic_of_four_different_albums() {
    let s = test_state();
    let art = |id: &str, album: Option<&str>, url: &str| {
        let mut t = mk_track(id, id, "A");
        t.album_id = album.map(Into::into);
        t.thumbnail_url = Some(format!("https://example.invalid/{url}.jpg"));
        t
    };
    let ids = |v: Vec<Track>| v.into_iter().map(|t| t.id).collect::<Vec<_>>();
    // Same album or same cover never takes a second tile; songs
    // without art are skipped.
    let rows = vec![
        art("a1", Some("MPREa"), "a"),
        art("a2", Some("MPREa"), "a2"),
        art("b1", None, "b"),
        art("b2", None, "b"),
        mk_track("none", "none", "A"),
        art("c1", Some("MPREc"), "c"),
        art("d1", Some("MPREd"), "d"),
        art("e1", Some("MPREe"), "e"),
    ];
    assert_eq!(ids(s.mosaic_tracks(&rows)), ["a1", "b1", "c1", "d1"]);
    // Fewer than four different covers: the first song alone.
    assert_eq!(ids(s.mosaic_tracks(&rows[..4])), ["a1"]);
    assert!(s.mosaic_tracks(&[]).is_empty());
    // Header-size tiles show the large art, sidebar tiles the row art.
    assert_eq!(s.cover_tile_url(&rows[0], 90.0), s.hero_art_for(&rows[0]));
    assert_eq!(
        s.cover_tile_url(&rows[0], 20.0),
        s.art_url_for(&rows[0], 20.0)
    );
}

#[test]
fn page_backdrop_follows_collection_pages() {
    let mut s = test_state();
    assert!(s.page_backdrop_url().is_none());
    let _ = s.update(Message::CreatePlaylist("Glow".into()));
    let i = s
        .user_playlists
        .iter()
        .position(|p| p.title == "Glow")
        .unwrap();
    let mut t = mk_track("g1", "First", "A");
    t.thumbnail_url = Some("https://example.invalid/g1.jpg".into());
    s.user_playlists[i].tracks = vec![t.clone()];
    let pid = s.user_playlists[i].id.clone();
    let _ = s.update(Message::OpenPlaylist(pid));
    // The playlist page glows with its cover (the first song's hero art).
    assert_eq!(s.page_backdrop_url(), s.hero_art_for(&t));
    assert!(s.page_backdrop_url().is_some());
    // Other pages have no backdrop.
    s.navigate(Route::History);
    assert!(s.page_backdrop_url().is_none());
}

#[test]
fn page_backdrop_scrolls_away_with_the_page() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let _ = s.update(Message::CreatePlaylist("Glow".into()));
    let i = s
        .user_playlists
        .iter()
        .position(|p| p.title == "Glow")
        .unwrap();
    let mut t = mk_track("g2", "First", "A");
    t.thumbnail_url = Some("https://example.invalid/g2.jpg".into());
    s.user_playlists[i].tracks = vec![t];
    let pid = s.user_playlists[i].id.clone();
    let _ = s.update(Message::OpenPlaylist(pid));
    // Nothing decoded yet: no layer.
    assert!(s.page_backdrop_layer().is_none());
    let url = s.page_backdrop_url().unwrap();
    s.art_blur.insert(
        url,
        iced::widget::image::Handle::from_rgba(1, 1, vec![200, 40, 40, 255]),
    );
    assert!(s.page_backdrop_layer().is_some());
    // Scrolled past the band: the layer is gone.
    let _ = s.update(Message::Scrolled("body", PAGE_BACKDROP_H + 1.0));
    assert!(s.page_backdrop_layer().is_none());
}

#[test]
fn home_glow_moves_only_while_it_can_be_seen() {
    let mut s = test_state();
    s.route = Route::Home;
    assert!(s.lava_running());
    assert!(s.page_backdrop_layer().is_some());
    // Clock: real time between ticks, capped so a pause never jumps.
    let t0 = std::time::Instant::now();
    s.lava_tick(t0);
    assert_eq!(s.lava_t, 0.0);
    s.lava_tick(t0 + std::time::Duration::from_millis(40));
    assert!((s.lava_t - 0.04).abs() < 1e-4);
    s.lava_tick(t0 + std::time::Duration::from_secs(60));
    assert!(s.lava_t < 0.25, "{}", s.lava_t);
    // Window focus pauses it (and still drops the hover latch path).
    let _ = s.update(Message::MainFocus(false));
    assert!(!s.lava_running());
    let _ = s.update(Message::MainFocus(true));
    assert!(s.lava_running());
    // Animations off, scrolled away, Now Playing open, other pages.
    s.animations_enabled = false;
    assert!(!s.lava_running());
    s.animations_enabled = true;
    let _ = s.update(Message::Scrolled("body", PAGE_BACKDROP_H + 1.0));
    assert!(!s.lava_running());
    let _ = s.update(Message::Scrolled("body", 0.0));
    s.drawer_anim = 1.0;
    assert!(!s.lava_running());
    s.drawer_anim = 0.0;
    s.route = Route::Search;
    assert!(!s.lava_running());
}

#[test]
fn playlist_cover_falls_back_to_row_art() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Fallback".into()));
    let i = s
        .user_playlists
        .iter()
        .position(|p| p.title == "Fallback")
        .unwrap();
    let mut t = mk_track("f1", "First", "A");
    t.thumbnail_url = Some("https://example.invalid/f1.jpg".into());
    s.user_playlists[i].tracks = vec![t.clone()];
    // Neither loaded: the large URL (placeholder until it lands).
    assert_eq!(s.cover_tile_url(&t, 180.0), s.hero_art_for(&t));
    // Only the row art is cached: the header uses it meanwhile.
    let small = s.art_url_for(&t, 40.0).unwrap();
    s.artwork.insert(
        small.clone(),
        (
            iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 255]),
            std::time::Instant::now(),
        ),
    );
    assert_eq!(s.cover_tile_url(&t, 180.0), Some(small));
}

#[test]
fn playlist_search_never_outgrows_its_row() {
    // Every layout width (Medium rails included) and both languages:
    // fully expanded (focused) the search still leaves room for play,
    // Shuffle and the menu (Narrow: menu on its own line), measured the
    // way the pills render.
    for lang in [Language::English, Language::Spanish] {
        for w in (360..=2600).step_by(20) {
            let mut s = test_state();
            s.language = lang;
            let _ = s.update(Message::WindowResized(iced::Size::new(w as f32, 800.0)));
            settle(&mut s);
            s.pl_search_expand = 1.0;
            let row = if s.hero_stacked() {
                s.content_width()
            } else {
                s.content_width() - PLAYLIST_COVER_PX - 20.0
            };
            let shuffle = icon_pill_width(&s.language.shuffle_label());
            // Narrow puts the menu on its own line: the row holds play,
            // Shuffle and the search only.
            let menu = if s.pl_menu_own_line() {
                0.0
            } else {
                PILL_H + 8.0
            };
            let used = s.pl_search_width() + PILL_H + shuffle + 2.0 * 8.0 + menu;
            assert!(used <= row, "{lang:?} w={w}: row overflows: {used} > {row}");
        }
    }
}

#[test]
fn song_glow_uses_row_art_when_hero_is_missing() {
    let mut s = test_state();
    let mut t = mk_track("gl1", "Song", "A");
    t.thumbnail_url = Some("https://example.invalid/gl1.jpg".into());
    assert!(s.track_blur(&t).is_none());
    let small = s.art_url_for(&t, 40.0).unwrap();
    s.art_blur.insert(
        small,
        iced::widget::image::Handle::from_rgba(1, 1, vec![9, 9, 9, 255]),
    );
    assert!(s.track_blur(&t).is_some());
}

#[test]
fn playlist_glow_is_ready_on_open() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Ready".into()));
    let i = s
        .user_playlists
        .iter()
        .position(|p| p.title == "Ready")
        .unwrap();
    let mut t = mk_track("rd1", "First", "A");
    t.thumbnail_url = Some("https://example.invalid/rd1.jpg".into());
    s.user_playlists[i].tracks = vec![t.clone()];
    let pid = s.user_playlists[i].id.clone();
    // Decoded ahead (here: from the row art) before the page opens.
    let small = s.art_url_for(&t, 40.0).unwrap();
    s.art_blur.insert(
        small,
        iced::widget::image::Handle::from_rgba(1, 1, vec![1, 2, 3, 255]),
    );
    let _ = s.update(Message::OpenPlaylist(pid));
    // The first frame already has the glow.
    assert!(s.page_backdrop_handle().is_some());
    assert!(s.page_backdrop_layer().is_some());
}

#[test]
fn history_search_follows_the_playlist_search_rules() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    s.navigate(Route::History);
    settle(&mut s);
    // Compact at rest: just the placeholder plus field chrome.
    let ph = text_line_width(&s.language.history_filter_placeholder());
    let rest = s.history_search_width();
    assert!((rest - (ph + PL_SEARCH_CHROME)).abs() < 0.5);
    // Typing counts as focus and grows it, within the content width.
    let _ = s.update(Message::HistoryFilterChanged("a".into()));
    settle(&mut s);
    let open = s.history_search_width();
    assert!(open > rest);
    assert!(open <= s.content_width() + 0.5);
    // Leaving the page drops the focus, so it starts compact next time.
    s.navigate(Route::Home);
    settle(&mut s);
    assert_eq!(s.pl_search_expand, 0.0);
}

#[test]
fn collection_total_length_format() {
    assert_eq!(fmt_total(0), "0 min");
    assert_eq!(fmt_total(20), "1 min");
    assert_eq!(fmt_total(46 * 60 + 40), "46 min");
    assert_eq!(fmt_total(2 * 3600 + 51 * 60), "2 h 51 min");
}

#[test]
fn row_title_budget_bounds() {
    assert_eq!(row_title_budget(0.0), 12);
    assert_eq!(row_title_budget(2000.0), 45);
    let mid = row_title_budget(400.0);
    assert!(mid > 12 && mid < 45);
}

#[test]
fn window_has_a_minimum_size() {
    let settings = window_settings();
    assert_eq!(
        settings.min_size,
        Some(iced::Size::new(MIN_WINDOW_W, MIN_WINDOW_H))
    );
}

/// Fake cover backdrop for screenshots (no network): a warm-to-cool
/// 8x8 ramp stored under `url`.
fn fake_backdrop(s: &mut AppState, url: String) {
    let px = ART_BLUR_PX as usize;
    // `YUTU_SNAPSHOT_COVER=cover.jpg`: a real picture, backdrop and
    // cover.
    if let Ok(path) = std::env::var("YUTU_SNAPSHOT_COVER") {
        let img = image::open(&path).unwrap();
        // Pixels, not a path: those are decoded on another thread.
        let handle = iced::widget::image::Handle::from_rgba(
            img.width(),
            img.height(),
            img.to_rgba8().into_raw(),
        );
        let thumb = s.queue.current().and_then(|t| t.thumbnail_url.clone());
        for url in thumb.into_iter().chain([url.clone()]) {
            s.artwork
                .insert(url, (handle.clone(), std::time::Instant::now()));
        }
        let small = img.resize_exact(
            ART_BLUR_PX,
            ART_BLUR_PX,
            image::imageops::FilterType::Triangle,
        );
        let _ = s.update(Message::ArtBlurReady {
            url,
            rgba: Some(small.to_rgba8().into_raw()),
        });
        return;
    }
    let mut rgba = Vec::with_capacity(px * px * 4);
    for y in 0..px {
        for x in 0..px {
            let fx = x as f32 / (px - 1) as f32;
            let fy = y as f32 / (px - 1) as f32;
            // `YUTU_SNAPSHOT_BRIGHT_ART=1`: a pale, near-white cover
            // (the hard case for light text on the veils).
            if std::env::var_os("YUTU_SNAPSHOT_BRIGHT_ART").is_some() {
                rgba.extend_from_slice(&[
                    (215.0 + 30.0 * fx) as u8,
                    (205.0 + 35.0 * fy) as u8,
                    (225.0 + 20.0 * (1.0 - fx)) as u8,
                    255,
                ]);
            } else {
                rgba.extend_from_slice(&[
                    (230.0 * (1.0 - fx)) as u8,
                    (60.0 + 120.0 * fy) as u8,
                    (200.0 * fx) as u8,
                    255,
                ]);
            }
        }
    }
    // Through the real decode path, so the veil sees the cover tones.
    let _ = s.update(Message::ArtBlurReady {
        url,
        rgba: Some(rgba),
    });
}

/// Made-up artist page for the layout snapshots: every card kind.
fn snapshot_artist_page() -> yutu_core::ArtistPage {
    use yutu_core::{ArtistShelf, ShelfItem, ShelfItemKind, ShelfMore};
    let cards = |kind: ShelfItemKind, prefix: &str, sub: &str| -> Vec<ShelfItem> {
        (0..8)
            .map(|i| ShelfItem {
                kind,
                id: format!("{prefix}{i}"),
                title: format!("{prefix} card number {i} with a long title"),
                subtitle: sub.to_string(),
                year: None,
                thumbnail_url: Some(format!("https://example.invalid/{prefix}{i}.jpg")),
                artist: None,
            })
            .collect()
    };
    yutu_core::ArtistPage {
        about: Default::default(),
        actions: Default::default(),
        name: "Queen".into(),
        thumbnail_url: Some("https://example.invalid/banner=w2880-h1200-p-l90-rj".into()),
        shelves: vec![
            ArtistShelf {
                title: "Albums".into(),
                items: cards(ShelfItemKind::Album, "MPRE", "2026"),
                more: Some(ShelfMore::Grid {
                    browse_id: "MPADq".into(),
                    params: "p=".into(),
                }),
            },
            ArtistShelf {
                title: "Singles & EPs".into(),
                items: cards(ShelfItemKind::Album, "MPRS", "EP \u{b7} 2026"),
                more: Some(ShelfMore::Grid {
                    browse_id: "MPADq".into(),
                    params: "s=".into(),
                }),
            },
            ArtistShelf {
                title: "Videos".into(),
                items: cards(ShelfItemKind::Video, "vid", "Queen \u{b7} 1.2M views"),
                more: Some(ShelfMore::Playlist("OLAKv".into())),
            },
            ArtistShelf {
                title: "Featured on".into(),
                items: cards(
                    ShelfItemKind::Playlist,
                    "RDCLAK",
                    "Playlist \u{b7} YouTube Music",
                ),
                more: None,
            },
            ArtistShelf {
                title: "Fans might also like".into(),
                items: cards(ShelfItemKind::Artist, "UC", "294K subscribers"),
                more: None,
            },
        ],
    }
}

/// Headless layout screenshots (no display, no network): renders the
/// whole window for each page and panel state at every layout width
/// and writes PNGs to `YUTU_SNAPSHOT_DIR` (default
/// `target/layout-snapshots`). Art stays on placeholders. Run with
/// `cargo test -p yutu-ui --lib layout_snapshots -- --ignored`.
#[test]
#[ignore]
fn layout_snapshots() {
    fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            let to = dst.join(e.file_name());
            if e.path().is_dir() {
                copy_dir(&e.path(), &to);
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }
    let dir = std::env::var("YUTU_SNAPSHOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/layout-snapshots")
        });
    std::fs::create_dir_all(&dir).unwrap();
    let only = std::env::var("YUTU_SNAPSHOT_ONLY").unwrap_or_default();
    let sizes: [(f32, f32); 14] = [
        // Smallest allowed window (short: the library panel scrolls).
        (MIN_WINDOW_W, MIN_WINDOW_H),
        (360.0, 720.0),
        (420.0, 800.0),
        // Widest stacked player bar.
        (590.0, 800.0),
        // Tight single-row bar: its narrowest, middle and widest.
        (600.0, 800.0),
        (650.0, 800.0),
        (690.0, 800.0),
        // Narrow layout with the full-width player bar (tightest bar).
        (720.0, 800.0),
        (760.0, 800.0),
        (900.0, 800.0),
        (1000.0, 800.0),
        (1280.0, 800.0),
        (1920.0, 1000.0),
        (2560.0, 1080.0),
    ];
    let names = [
        "home",
        "homefeed",
        "explore",
        "exploremoods",
        "search",
        "playlist",
        "album",
        "artist",
        "artistmore",
        "artistmenu",
        "songmenu",
        "settings",
        "settingssearch",
        "settingskaraoke",
        "settingsequalizer",
        "settingsconnections",
        "settingsdownloads",
        "settingskeys",
        "keyhints",
        "accountmenu",
        "offline",
        "fontmenu",
        "themegrid",
        "themegridstore",
        "themegridskins",
        "themegridloading",
        "themegridsystem",
        "nowplaying",
        "nprelated",
        "npkaraoke",
        "npvocals",
        "npswitch",
        "npvideo",
        "npinpip",
        "videofull",
        "videopip",
        "npfullscreen",
        "npcover",
        "npfscover",
        "npfsmid",
        "romaji",
        "karaoke",
        "karaokeromaji",
        "history",
        "librarypage",
        "librarydownloads",
        "downloadsaving",
        "library",
        "queue",
        "newplaylist",
        "newplaylistsignedin",
        "update",
        "signout",
        "queueoffer",
        "savetoplaylist",
        "savenewplaylist",
        "importplaylist",
        "importsummary",
        "favorites",
        "importchoice",
        "deleteplaylist",
        "renameplaylist",
        "cast",
        "recognize",
        "searchpopup",
        "linkloading",
        "pending",
        "searchloading",
        "albumloading",
        "artistloading",
        "playlistloading",
        "volume",
    ];
    // `YUTU_SNAPSHOT_WIDTHS=1280,1920`: these sizes only.
    let widths = std::env::var("YUTU_SNAPSHOT_WIDTHS").unwrap_or_default();
    for (w, h) in sizes {
        if !widths.is_empty() && !widths.split(',').any(|o| o == format!("{w}")) {
            continue;
        }
        for name in names {
            if !only.is_empty() && !only.split(',').any(|o| o == name) {
                continue;
            }
            let mut s = test_state();
            // A themes folder to test with (`YUTU_SNAPSHOT_THEME_DIR`:
            // theme files plus their pictures, icons and fonts).
            // Copied into a folder of this run's own (test states
            // share the temp dir's `themes` folder otherwise).
            if let Ok(src) = std::env::var("YUTU_SNAPSHOT_THEME_DIR") {
                let own = std::env::temp_dir()
                    .join(format!("yutu-snapshot-themes-{}", std::process::id()));
                s.library_path = own.join("library.db").to_string_lossy().into_owned();
                let dst = themes_dir(&s.library_path);
                let _ = std::fs::remove_dir_all(&dst);
                copy_dir(std::path::Path::new(&src), &dst);
                let _ = s.update(Message::ReloadThemes);
            }
            // Home glow: a fixed pick (random per launch in the app),
            // or `YUTU_SNAPSHOT_HOME_GRADIENT=mono:220` / `duo:270:160`.
            s.set_home_gradient(
                std::env::var("YUTU_SNAPSHOT_HOME_GRADIENT")
                    .ok()
                    .and_then(|v| crate::home_backdrop::parse_override(&v))
                    .unwrap_or_else(|| crate::home_backdrop::HomeGradient::duo(232.0, 0)),
            );
            // Lava lamp moment in seconds (`YUTU_SNAPSHOT_LAVA_T=12`).
            // Bars mid-motion (uneven heights) in every snapshot.
            s.live_vis_t = 1.3;
            s.lava_t = std::env::var("YUTU_SNAPSHOT_LAVA_T")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            // Theme under test (`YUTU_SNAPSHOT_THEME=light`, any id).
            if let Ok(theme) = std::env::var("YUTU_SNAPSHOT_THEME") {
                let _ = s.update(Message::ThemeSelected(theme));
            }
            // UI language under test (`YUTU_SNAPSHOT_LANG=de`, any code).
            if let Ok(lang) = std::env::var("YUTU_SNAPSHOT_LANG") {
                s.language = Language::parse(&lang);
            }
            let tracks: Vec<Track> = (0..14)
                .map(|i| {
                    let mut t = mk_track(
                        &format!("t{i}"),
                        &format!("Song title number {i} with a longer name"),
                        &format!("Artist {i}"),
                    );
                    t.album = Some("A Rather Long Album Title".into());
                    t.thumbnail_url = Some(format!("https://example.invalid/t{i}.jpg"));
                    t.plays = Some("220K plays".into());
                    // A few explicit rows show the "E" label.
                    t.explicit = i % 5 == 1;
                    t
                })
                .collect();
            for t in &tracks {
                s.queue.push(t.clone());
            }
            s.queue.jump_to(2);
            s.results.tracks = tracks.clone();
            s.all_results.tracks = tracks.clone();
            s.all_results.mixed.clear();
            for pl in [
                "Favorites mix",
                "Rave",
                "Chill music",
                "Rock en espa\u{f1}ol",
            ] {
                let _ = s.update(Message::CreatePlaylist(pl.into()));
            }
            let _ = s.update(Message::WindowResized(iced::Size::new(w, h)));
            match name {
                "songmenu" => {
                    // Opened from the player bar's menu button: the
                    // menu grows up from the cursor, fully on screen.
                    // A long title: the header trims it to two lines.
                    let mut long = tracks[0].clone();
                    long.id = "longtitle".into();
                    long.title = "Hotel California (Live at the Millennium Concert, \
                                  Staples Center, Los Angeles, CA, 12/31/1999)"
                        .into();
                    let id = long.id.clone();
                    s.merge_live_tracks(tracks.clone());
                    s.merge_live_tracks(vec![long]);
                    s.cursor = Some(iced::Point::new(w * 0.25, h - 40.0));
                    let _ = s.update(Message::OpenContext(id));
                }
                #[cfg(feature = "innertube")]
                "explore" => crate::explore_tests::open_sample(&mut s),
                #[cfg(feature = "innertube")]
                "exploremoods" => {
                    // The sections below the fold: moods, artists, genres.
                    let _ = s.update(Message::Navigate(Route::Explore(Default::default())));
                    let mut page = crate::explore_tests::sample_page();
                    page.title = "Moods & genres".into();
                    page.sections.drain(..3);
                    let gen = s.explore.gen;
                    let _ = s.update(Message::ExploreLoaded {
                        gen,
                        target: Default::default(),
                        result: Ok(page),
                    });
                }
                "homefeed" => {
                    // The YouTube Music home: chips, a song grid with a
                    // strapline, and a card strip with header art.
                    use yutu_core::{HomeChip, HomePage, HomeShelf, ShelfItem, ShelfItemKind};
                    let card = |kind, id: &str, title: &str, sub: &str| ShelfItem {
                        kind,
                        id: id.into(),
                        title: title.into(),
                        subtitle: sub.into(),
                        year: None,
                        thumbnail_url: Some(format!("https://example.invalid/{id}.jpg")),
                        artist: None,
                    };
                    let shelf = |title: &str, strap: Option<&str>, cards, songs| HomeShelf {
                        title: title.into(),
                        strapline: strap.map(str::to_string),
                        thumbnail_url: None,
                        cards,
                        songs,
                        rows: 4,
                        more: None,
                    };
                    let albums = (0..8)
                        .map(|i| {
                            card(
                                ShelfItemKind::Album,
                                &format!("MPRE{i}"),
                                &format!("Album number {i}"),
                                "Album \u{b7} Queen",
                            )
                        })
                        .collect();
                    let mixes = (0..6)
                        .map(|i| {
                            card(
                                ShelfItemKind::Playlist,
                                &format!("RDTMAK{i}"),
                                &format!("My Mix {i}"),
                                "Queen, ABBA, Bee Gees",
                            )
                        })
                        .collect();
                    let page = HomePage {
                        chips: ["Relax", "Sleep", "Energize", "Sad", "Romance", "Party"]
                            .iter()
                            .map(|t| HomeChip {
                                title: (*t).into(),
                                params: format!("p{t}"),
                            })
                            .collect(),
                        shelves: vec![
                            shelf(
                                "Quick picks",
                                Some("START RADIO FROM A SONG"),
                                Vec::new(),
                                tracks[..10].to_vec(),
                            ),
                            // Song cards: the live song (t2) shows the
                            // visualizer on its art.
                            HomeShelf {
                                more: yutu_core::ExploreTarget::new("FEmusic_listen_again", None)
                                    .map(yutu_core::ExploreMore::Page),
                                ..shelf(
                                    "Listen again",
                                    None,
                                    (0..6)
                                        .map(|i| {
                                            card(
                                                ShelfItemKind::Video,
                                                &format!("t{i}"),
                                                &format!("Song title number {i}"),
                                                "Song \u{b7} Queen",
                                            )
                                        })
                                        .collect(),
                                    Vec::new(),
                                )
                            },
                            HomeShelf {
                                thumbnail_url: Some("https://example.invalid/queen.jpg".into()),
                                ..shelf("Queen", Some("SIMILAR TO"), albums, Vec::new())
                            },
                            shelf(
                                "Artists you might like",
                                None,
                                (0..6)
                                    .map(|i| {
                                        card(
                                            ShelfItemKind::Artist,
                                            &format!("UCart{i}"),
                                            &format!("Artist {i}"),
                                            "1.2M subscribers",
                                        )
                                    })
                                    .collect(),
                                Vec::new(),
                            ),
                            shelf("Mixed for you", None, mixes, Vec::new()),
                        ],
                        continuation: None,
                        visitor: None,
                    };
                    let _ = s.home_feed_reload();
                    let gen = s.home_feed.gen;
                    let _ = s.update(Message::HomeFeedLoaded {
                        gen,
                        more: false,
                        result: Ok(page),
                    });
                    s.home_feed.chip = Some("pRelax".into());
                    // Solid covers for one artist and one album: the
                    // artist photo clips to a circle, the album stays
                    // square.
                    for id in ["UCart0", "MPRE0"] {
                        let url = yutu_core::hires_thumb_url(
                            &format!("https://example.invalid/{id}.jpg"),
                            544,
                        );
                        s.artwork.insert(
                            url,
                            (
                                iced::widget::image::Handle::from_rgba(
                                    4,
                                    4,
                                    [200u8, 60, 60, 255].repeat(16),
                                ),
                                std::time::Instant::now(),
                            ),
                        );
                    }
                    s.navigate(Route::Home);
                }
                "search" => {
                    // A Queen-like All response: artist top result with
                    // its own songs, then every section kind, under
                    // YouTube's chips (artists first for this query).
                    s.search_query = "queen".into();
                    let mut all = queen_all();
                    for t in all.top_tracks.iter_mut().chain(all.tracks.iter_mut()) {
                        t.title = format!("{} with a longer title", t.id);
                        t.artist = "Queen".into();
                        t.plays = Some("1.1B plays".into());
                    }
                    let extra: Vec<Track> = (0..4)
                        .map(|i| {
                            let mut v = art_track(&format!("vid{i}"));
                            v.title = format!("Live performance number {i}");
                            v.plays = Some("54M views".into());
                            v.is_video = true;
                            v
                        })
                        .collect();
                    for v in &extra {
                        all.mixed.push(yutu_core::MixedRef {
                            kind: 0,
                            id: v.id.clone(),
                        });
                    }
                    all.tracks.extend(extra);
                    for i in 0..5 {
                        let id = format!("MPREx{i}");
                        all.albums.push(Album {
                            id: id.clone(),
                            title: format!("Album number {i}"),
                            artist: "Queen".into(),
                            year: Some(1975 + i),
                            thumbnail_url: None,
                        });
                        all.mixed.push(yutu_core::MixedRef { kind: 2, id });
                    }
                    s.all_results = all.clone();
                    s.search_all_base = all;
                    s.navigate(Route::Search);
                    let url = s.page_backdrop_url().unwrap();
                    fake_backdrop(&mut s, url);
                }
                "searchpopup" => {
                    // Mixed top results: the artist leads, an album and
                    // songs follow, under two text suggestions.
                    let _ = s.update(Message::HomeSearchChanged("queen".into()));
                    s.suggest = vec![
                        "queen bohemian rhapsody".into(),
                        "queen greatest hits".into(),
                    ];
                    s.all_results.top = Some(yutu_core::TopHit {
                        kind: TopKind::Artist,
                        id: "UCq".into(),
                        title: "Queen".into(),
                        artist: String::new(),
                        thumbnail_url: None,
                        plays: None,
                    });
                    s.all_results.artists = vec![Artist {
                        id: "UCq".into(),
                        name: "Queen".into(),
                        thumbnail_url: None,
                    }];
                    s.all_results.albums = vec![Album {
                        id: "MPREb_q".into(),
                        title: "A Night at the Opera".into(),
                        artist: "Queen".into(),
                        year: Some(1975),
                        thumbnail_url: None,
                    }];
                    s.all_results.tracks = tracks[..3].to_vec();
                    s.all_results.mixed = [(1, "UCq"), (0, "t0"), (2, "MPREb_q"), (0, "t1")]
                        .into_iter()
                        .map(|(kind, id)| yutu_core::MixedRef {
                            kind,
                            id: id.into(),
                        })
                        .collect();
                    s.searching = false;
                }
                "linkloading" => {
                    // An `@name` artist search still loading: skeletons.
                    let _ = s.update(Message::HomeSearchChanged("@queen".into()));
                }
                // Pulsing placeholders while each page's data fetches.
                "searchloading" => {
                    s.search_query = "queen".into();
                    s.navigate(Route::Search);
                    s.results = Default::default();
                    s.all_results = Default::default();
                    s.searching = true;
                }
                "albumloading" => {
                    s.navigate(Route::Album("A Night at the Opera".into()));
                    s.album_resolving = Some("A Night at the Opera".into());
                }
                "artistloading" => {
                    s.page_artists.push(Artist {
                        id: "UCqueen".into(),
                        name: "Queen".into(),
                        thumbnail_url: None,
                    });
                    s.navigate(Route::Artist("UCqueen".into()));
                    s.artist_resolving = Some("UCqueen".into());
                    s.artist_page_loading = Some("UCqueen".into());
                }
                "playlistloading" => {
                    s.navigate(Route::RemotePlaylist("PLmix".into()));
                    s.remote_playlist_loading = Some("PLmix".into());
                }
                "pending" => {
                    // A mix loading from a search row: its art, the
                    // play button and Autoplay placeholders.
                    s.user_playlists[1].tracks = tracks.clone();
                    let pid = s.user_playlists[1].id.clone();
                    let _ = s.update(Message::OpenPlaylist(pid));
                    while s.queue.len() > 3 {
                        s.queue.remove_id(&format!("t{}", s.queue.len() - 1));
                    }
                    s.begin_pending(PendingKind::Mix, "t3", true);
                    s.spin_frame = 3;
                    age_pending(&mut s, PENDING_SHOW_DELAY_MS);
                }
                "playlist" => {
                    s.user_playlists[1].tracks = tracks.clone();
                    let pid = s.user_playlists[1].id.clone();
                    let _ = s.update(Message::OpenPlaylist(pid));
                }
                "album" => {
                    for t in &tracks {
                        s.catalog.insert(t.id.clone(), t.clone());
                    }
                    let _ = s.update(Message::OpenAlbum("A Rather Long Album Title".into()));
                    // Offline: the title resolve never lands, so show
                    // the catalog rows instead of the loading line.
                    s.album_resolving = None;
                    s.hovered_track = Some(track_hover_key("album", "t4"));
                }
                "artist" | "artistmore" | "artistmenu" => {
                    // Live top songs plus every server shelf (offline:
                    // the page lands by hand).
                    let ids: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
                    s.merge_live_tracks(tracks.clone());
                    s.artist_alias.insert("Queen".into(), "UCq".into());
                    s.artist_top.insert("UCq".into(), ids);
                    let _ = s.update(Message::OpenArtist("Queen".into()));
                    s.artist_loading = None;
                    s.artist_page_loading = None;
                    let _ = s.update(Message::ArtistPageLoaded {
                        channel_id: "UCq".into(),
                        result: Ok(snapshot_artist_page()),
                    });
                    // A made-up banner photo (dark and bright bands),
                    // so the fade under the name shows.
                    if let Some(url) = s.artist_banner_url("Queen") {
                        // Half the URL's size: the headless renderer drops
                        // raw images this wide (the crop then clamps to
                        // the whole image; `banner_crop` has unit tests).
                        let (bw, bh) = (720u32, 300u32);
                        let mut px = Vec::with_capacity((bw * bh * 4) as usize);
                        for y in 0..bh {
                            for x in 0..bw {
                                let v = (110.0
                                    + 90.0 * ((x as f32 / 54.0).sin() * (y as f32 / 69.0).cos()))
                                    as u8;
                                px.extend_from_slice(&[v, v, v.saturating_add(10), 255]);
                            }
                        }
                        s.artwork.insert(
                            url,
                            (
                                iced::widget::image::Handle::from_rgba(bw, bh, px),
                                std::time::Instant::now(),
                            ),
                        );
                    }
                    // Signed in: Subscribe pill plus the header menu
                    // (Copy link, Don't recommend) open.
                    #[cfg(feature = "innertube")]
                    if name == "artistmenu" {
                        s.cookie_logged_in = true;
                        if let Some(page) = s.artist_pages.get_mut("UCq") {
                            page.actions = yutu_core::ArtistActions {
                                subscribed: Some(false),
                                subscribers: Some("19.2M".into()),
                                recs: Some(yutu_core::ArtistRecs::default()),
                            };
                        }
                        s.cursor = Some(iced::Point::new(w * 0.45, 260.0));
                        let _ = s.update(Message::OpenArtistMenu("UCq".into()));
                    }
                    if name == "artistmore" {
                        let _ = s.update(Message::OpenArtistShelfMore {
                            channel: "UCq".into(),
                            shelf: 0,
                        });
                        s.artist_grid_loading = None;
                        let grid: Vec<_> = snapshot_artist_page().shelves[0]
                            .items
                            .iter()
                            .cycle()
                            .take(24)
                            .cloned()
                            .collect();
                        let _ = s.update(Message::ArtistGridLoaded {
                            key: "MPADq|p=".into(),
                            result: Ok(grid),
                        });
                    }
                }
                "settings" => {
                    // Signed in: the account block shows the profile and
                    // the sync settings (the busiest section).
                    #[cfg(feature = "innertube")]
                    {
                        s.cookie_logged_in = true;
                        s.account.profile = Some(crate::account::Profile {
                            name: "Listener".into(),
                            handle: Some("@listener".into()),
                            photo_url: None,
                        });
                    }
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(Some(
                        crate::settings::SettingsSection::Account,
                    ))));
                }
                "keyhints" => {
                    // Alt held: every control with a shortcut shows it
                    // (History for the in-page search's).
                    s.navigate(Route::History);
                    let _ = s.update(Message::Keybinds(crate::keybinds::KeybindMsg::Modifiers(
                        iced::keyboard::Modifiers::ALT,
                    )));
                }
                "settingskeys" => {
                    // The shortcuts list (a search puts it on top): one
                    // changed row with its reset, one box listening.
                    use crate::keybinds::{Chord, KeyAction, KeybindMsg};
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Query(
                        "keyboard".into(),
                    )));
                    let _ = s.update(Message::Keybinds(KeybindMsg::Set(
                        KeyAction::MiniPlayer,
                        [Chord::parse("ctrl+shift+pagedown"), None],
                    )));
                    let _ = s.update(Message::Keybinds(KeybindMsg::Record(KeyAction::Next, 1)));
                }
                "settingskaraoke" => {
                    // The karaoke CPU switch after the GPU failed: on,
                    // with its alert.
                    s.karaoke_gpu_alert = true;
                    s.karaoke_cpu = true;
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(Some(
                        crate::settings::SettingsSection::Playback,
                    ))));
                }
                "settingsconnections" => {
                    s.scrobble_lb_token = "token".into();
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Query(
                        "listenbrainz".into(),
                    )));
                }
                "settingsequalizer" => {
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Query(
                        "bass boost".into(),
                    )));
                }
                #[cfg(feature = "innertube")]
                "newplaylistsignedin" => {
                    s.cookie_logged_in = true;
                    let _ = s.update(Message::OpenNewPlaylist);
                }
                "settingssearch" => {
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Query(
                        "theme".into(),
                    )));
                }
                "offline" => {
                    let _ = s.set_offline(true);
                }
                "accountmenu" => {
                    let _ = s.update(Message::Account(crate::account::AccountMsg::Menu(Some(
                        true,
                    ))));
                }
                // Font pick open: the list hangs past the dialog over
                // its edge, every row drawn.
                "fontmenu" => {
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(Some(
                        crate::settings::SettingsSection::Appearance,
                    ))));
                    s.font_rows = (0..30).map(|i| format!("Font family {i}")).collect();
                    s.sort_menu = Some(SelectMenu::FontFamily);
                }
                // The theme cards: each list, and the system pair.
                "themegrid" | "themegridstore" | "themegridskins" | "themegridloading"
                | "themegridsystem" => {
                    use crate::ThemeGridMsg as G;
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
                    let words = s.language.theme_reload();
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Query(
                        words,
                    )));
                    match name {
                        "themegridstore" => {
                            let _ = s.update(Message::ThemeGrid(G::List(
                                crate::ThemeList::BetterLyrics,
                            )));
                            let _ = s.update(Message::StoreTheme(crate::StoreThemeMsg::Listed(
                                Ok(store_themes(30)),
                            )));
                        }
                        "themegridskins" => {
                            let _ = s.update(Message::ThemeGrid(G::List(crate::ThemeList::Winamp)));
                            let seq = s.museum_seq();
                            let _ = s.update(Message::ThemeGrid(G::Skins(
                                seq,
                                Ok(museum_page(0, 24, false)),
                            )));
                        }
                        "themegridloading" => {
                            let _ = s.update(Message::ThemeGrid(G::List(crate::ThemeList::Winamp)));
                        }
                        "themegridsystem" => {
                            let _ = s.update(Message::ThemeGrid(G::FollowSystem(true)));
                        }
                        _ => {
                            let _ = s.update(Message::ThemeGrid(G::More));
                            s.load_theme_pictures_now();
                        }
                    }
                }
                "history" => s.navigate(Route::History),
                "settingsdownloads" => {
                    s.merge_live_tracks(tracks.clone());
                    s.user_playlists[0].tracks = tracks.clone();
                    let id = s.user_playlists[0].id.clone();
                    s.fake_downloads(&id, 14);
                    s.downloads.lyrics_bytes = 84_000;
                    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
                    s.settings.query = s.language.downloads_tab();
                    s.downloads.listed = true;
                    s.downloads.songs_open = true;
                    s.fake_storage(&tracks[0].id, 48_000_000, 220_000_000);
                    s.downloads.videos_on = true;
                    s.downloads.hold_hint = true;
                }
                "librarypage" | "librarydownloads" | "downloadsaving" => {
                    s.merge_live_tracks(tracks.clone());
                    for t in &tracks[..9] {
                        s.like_id(&t.id);
                    }
                    s.user_playlists[0].tracks = tracks.clone();
                    let id = s.user_playlists[0].id.clone();
                    s.fake_downloads(&id, if name == "downloadsaving" { 6 } else { 14 });
                    if name == "downloadsaving" {
                        let _ = s.update(Message::OpenPlaylist(id));
                    } else {
                        s.navigate(Route::Library);
                        if name == "librarydownloads" {
                            s.library_page.tab = LibraryTab::Downloads;
                        }
                    }
                }
                "nowplaying" | "npkaraoke" | "npvocals" | "npfullscreen" | "npfsmid"
                | "npcover" | "npfscover" | "npswitch" | "npvideo" | "npinpip" | "videofull"
                | "videopip" => {
                    s.drawer_open = true;
                    let plain = matches!(name, "nowplaying" | "npkaraoke" | "npvocals" | "npcover");
                    // The tab panel closed, the controls revealed.
                    if matches!(name, "npcover" | "npfscover") {
                        s.np_tabs.hidden = true;
                        s.cursor = Some(iced::Point::new(w * 0.7, h - 20.0));
                    }
                    // Fullscreen, or halfway there (chrome sliding off).
                    s.np_fullscreen = !plain;
                    // The cursor is over the cover: the switch shows.
                    s.np_tabs.near_face = name == "npswitch";
                    s.np_fs_anim = match name {
                        "npfullscreen" | "npfscover" => 1.0,
                        "npfsmid" => 0.5,
                        _ => 0.0,
                    };
                    let url = s.queue.current().and_then(|t| s.hero_art_for(t)).unwrap();
                    fake_backdrop(&mut s, url);
                    // Made-up synced lyrics: the mini player's look in
                    // the drawer (current line on the third verse).
                    let id = s.queue.current().unwrap().id.clone();
                    let verses = [
                        "We left the porch light burning",
                        "for the ones who find their way",
                        "",
                        "Paper lanterns on the water",
                        "carry everything we could not say",
                        "Hold the river, hold it steady",
                        "till the morning pulls us in",
                    ];
                    s.lyrics_cache.insert(
                        (id, LyricsProvider::Lrclib),
                        yutu_core::LyricsResult {
                            plain: String::new(),
                            synced: verses
                                .iter()
                                .enumerate()
                                .map(|(i, v)| yutu_core::LyricLine {
                                    start_ms: i as u64 * 8_000,
                                    text: (*v).into(),
                                    ..Default::default()
                                })
                                .collect(),
                            instrumental: false,
                        },
                    );
                    // `YUTU_SNAPSHOT_AT=9`: another moment of the song
                    // (the list stays at its top: early verses only).
                    s.position_secs = std::env::var("YUTU_SNAPSHOT_AT")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(25.0);
                    // Opening Now Playing engages follow (the fade
                    // centers on the live verse).
                    s.lyrics_follow = true;
                    // The song has a music video: the Song / Video
                    // switch on top (npvideo: the Video face, still
                    // buffering).
                    // The options menu with Karaoke on (its level on
                    // the row) while the song is being prepared;
                    // npvocals: the Vocals page with its slider.
                    if matches!(name, "npkaraoke" | "npvocals") {
                        s.karaoke = true;
                        s.karaoke_vocals = 0.25;
                        s.karaoke_engine = crate::KaraokeEngineState::Preparing;
                        let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
                        if name == "npvocals" {
                            let _ = s.update(Message::KaraokeShowVocals(true));
                        }
                    }
                    if !plain {
                        let song = s.queue.current().unwrap().id.clone();
                        let _ = s.update(Message::Video(crate::video_view::VideoMsg::Found(
                            song.clone(),
                            Some(yutu_core::video_version::VideoVersion {
                                song_id: song,
                                video_id: "dQw4w9WgXcQ".into(),
                                segments: Vec::new(),
                                source: yutu_core::video_version::VersionSource::Server,
                            }),
                        )));
                        if name == "npvideo" {
                            let _ =
                                s.update(Message::Video(crate::video_view::VideoMsg::Show(true)));
                        }
                        // The video in the PiP window (npinpip: Now
                        // Playing's note; videopip: the window, hovered).
                        if name == "npinpip" || name == "videopip" {
                            let _ =
                                s.update(Message::Video(crate::video_view::VideoMsg::Pip(true)));
                            s.video.pip_hovered = true;
                        }
                        // Full screen with its controls and quality list.
                        if name == "videofull" {
                            let _ = s.update(Message::Video(
                                crate::video_view::VideoMsg::Fullscreen(true),
                            ));
                            let _ = s.update(Message::Video(crate::video_view::VideoMsg::Motion));
                            let _ = s.update(Message::Video(
                                crate::video_view::VideoMsg::QualityMenu(true),
                            ));
                        }
                        // Drawers fully in.
                        s.step_video_drawers(false);
                    }
                }
                "karaoke" => {
                    s.drawer_open = true;
                    let url = s.queue.current().and_then(|t| s.hero_art_for(t)).unwrap();
                    fake_backdrop(&mut s, url);
                    // Word-timed verses (Better Lyrics), the current one
                    // halfway through its sweep.
                    let id = s.queue.current().unwrap().id.clone();
                    let verses = [
                        "We left the porch light burning",
                        "for the ones who find their way",
                        "",
                        "Paper lanterns on the water",
                        "carry everything we could not say",
                        "Hold the river, hold it steady",
                    ];
                    let synced = verses
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            let start = i as u64 * 8_000;
                            let parts: Vec<&str> = v.split_inclusive(' ').collect();
                            let step = 8_000 / parts.len().max(1) as u64;
                            yutu_core::LyricLine {
                                start_ms: start,
                                text: (*v).into(),
                                translations: Default::default(),
                                words: parts
                                    .iter()
                                    .enumerate()
                                    .map(|(k, w)| yutu_core::LyricWord {
                                        start_ms: start + k as u64 * step,
                                        end_ms: start + (k as u64 + 1) * step,
                                        text: (*w).into(),
                                    })
                                    .collect(),
                                romanized: None,
                                romanized_words: Vec::new(),
                            }
                        })
                        .collect();
                    s.lyrics_cache.insert(
                        (id, LyricsProvider::Lrclib),
                        yutu_core::LyricsResult {
                            plain: String::new(),
                            synced,
                            instrumental: false,
                        },
                    );
                    // Midway through "lanterns": the soft edge shows.
                    s.position_secs = 26.4;
                }
                "karaokeromaji" => {
                    use crate::romaji::{RomajiLine, RomajiSource};
                    s.drawer_open = true;
                    s.lyrics_romaji = true;
                    let url = s.queue.current().and_then(|t| s.hero_art_for(t)).unwrap();
                    fake_backdrop(&mut s, url);
                    // Word-timed Japanese: the first verse carries Better
                    // Lyrics' own timed romaji, the others generated
                    // romaji that follows the verse. The current verse
                    // (generated) is midway.
                    let id = s.queue.current().unwrap().id.clone();
                    type Verse<'a> = (&'a [&'a str], &'a [(&'a str, usize, usize)]);
                    let verses: [Verse; 3] = [
                        (
                            &["無敵の", "笑顔で"],
                            &[("muteki no ", 0, 3), ("egao de", 3, 6)],
                        ),
                        (
                            &["知りたい", "その", "秘密"],
                            &[("shiritai ", 0, 4), ("sono ", 4, 6), ("himitsu", 6, 8)],
                        ),
                        (
                            &["完璧で", "嘘つきな", "君は"],
                            &[
                                ("kanpeki ", 0, 2),
                                ("de ", 2, 3),
                                ("usotsuki ", 3, 6),
                                ("na ", 6, 7),
                                ("kimi ", 7, 8),
                                ("wa", 8, 9),
                            ],
                        ),
                    ];
                    let mut synced = Vec::new();
                    for (i, (jp, roma)) in verses.iter().enumerate() {
                        let start = i as u64 * 8_000;
                        let step = 6_000 / jp.len() as u64;
                        let timed = |k: usize, t: &str| yutu_core::LyricWord {
                            start_ms: start + k as u64 * step,
                            end_ms: start + (k as u64 + 1) * step,
                            text: t.into(),
                        };
                        let text: String = jp.concat();
                        let romaji: String = roma.iter().map(|r| r.0).collect();
                        let provider = i == 0;
                        synced.push(yutu_core::LyricLine {
                            start_ms: start,
                            text: text.clone(),
                            translations: Default::default(),
                            words: jp.iter().enumerate().map(|(k, w)| timed(k, w)).collect(),
                            romanized: provider.then(|| romaji.clone()),
                            romanized_words: if provider {
                                roma.iter()
                                    .enumerate()
                                    .map(|(k, r)| timed(k, r.0))
                                    .collect()
                            } else {
                                Vec::new()
                            },
                        });
                        s.romaji_lines.insert(
                            text,
                            Some(RomajiLine {
                                text: romaji,
                                source: if provider {
                                    RomajiSource::Provider
                                } else {
                                    RomajiSource::Dictionary
                                },
                                words: roma
                                    .iter()
                                    .map(|(t, from, to)| yutu_core::romaji::RomajiWord {
                                        text: (*t).into(),
                                        from: *from,
                                        to: *to,
                                    })
                                    .collect(),
                            }),
                        );
                    }
                    s.lyrics_cache.insert(
                        (id, LyricsProvider::Lrclib),
                        yutu_core::LyricsResult {
                            plain: String::new(),
                            synced,
                            instrumental: false,
                        },
                    );
                    // Midway through その.
                    s.position_secs = 11.0;
                }
                "romaji" => {
                    s.drawer_open = true;
                    let url = s.queue.current().and_then(|t| s.hero_art_for(t)).unwrap();
                    fake_backdrop(&mut s, url);
                    // Japanese synced lyrics with romaji under each
                    // Japanese verse (the English one has none).
                    let id = s.queue.current().unwrap().id.clone();
                    let verses = [
                        ("夜に駆ける", Some("yoru ni kakeru")),
                        (
                            "沈むように溶けてゆくように",
                            Some("shizumu you ni toketeyuku you ni"),
                        ),
                        ("", None),
                        (
                            "僕はずっと君を待っていた",
                            Some("boku wa zutto kimi o matteita"),
                        ),
                        ("Oh yeah", None),
                        (
                            "夢ならばどれほどよかったでしょう",
                            Some("yume naraba dorehodo yokatta deshou"),
                        ),
                    ];
                    for (v, r) in verses {
                        s.romaji_lines.insert(v.into(), r.map(Into::into));
                    }
                    s.lyrics_romaji = true;
                    s.lyrics_cache.insert(
                        (id, LyricsProvider::Lrclib),
                        yutu_core::LyricsResult {
                            plain: String::new(),
                            synced: verses
                                .iter()
                                .enumerate()
                                .map(|(i, (v, _))| yutu_core::LyricLine {
                                    start_ms: i as u64 * 8_000,
                                    text: (*v).into(),
                                    ..Default::default()
                                })
                                .collect(),
                            instrumental: false,
                        },
                    );
                    s.position_secs = 25.0;
                }
                "library" => {
                    if s.layout().panels_overlay() {
                        s.sidebar_latched = true;
                    }
                    // Hovered row shows its play button.
                    s.user_playlists[1].tracks = tracks.clone();
                    s.hovered_playlist = Some(s.user_playlists[1].id.clone());
                }
                "queue" => {
                    if s.layout().panels_overlay() {
                        s.right_latched = true;
                    }
                    // Short queue so the autoplay list shows; one row
                    // hovered (remove and the menu button).
                    for t in &tracks[5..] {
                        s.queue.remove_id(&t.id);
                    }
                    s.autoplay = tracks[5..].to_vec();
                    s.hovered_queue = Some(1);
                }
                "nprelated" => {
                    use crate::np_tabs::{NpTab, NpTabsMsg};
                    s.drawer_open = true;
                    s.drawer_anim = 1.0;
                    let _ = s.update(Message::NpTabs(NpTabsMsg::Select(NpTab::Related)));
                    s.np_tabs.related =
                        Some(crate::info::Fetch::Ready(vec![yutu_core::HomeShelf {
                            title: "You might also like".into(),
                            strapline: None,
                            thumbnail_url: None,
                            cards: Vec::new(),
                            songs: tracks.clone(),
                            rows: 4,
                            more: None,
                        }]));
                }
                "favorites" => {
                    for t in &tracks[..5] {
                        s.like_id(&t.id);
                    }
                    let _ = s.update(Message::OpenPlaylist(AppState::FAVORITES_ID.into()));
                }
                #[cfg(feature = "innertube")]
                "importchoice" => {
                    for t in &tracks[..5] {
                        s.like_id(&t.id);
                    }
                    s.cookie_logged_in = false;
                    s.sign_in_helper = Some("/nonexistent/yutu-mux-login".into());
                    let _ = s.update(Message::SignInWithGoogle);
                }
                "deleteplaylist" | "renameplaylist" => {
                    let _ = s.update(Message::CreatePlaylist("Road trip".into()));
                    let id = s
                        .user_playlists
                        .iter()
                        .find(|p| p.title == "Road trip")
                        .map(|p| p.id.clone())
                        .unwrap();
                    let _ = s.update(if name == "deleteplaylist" {
                        Message::RequestDeletePlaylist(id)
                    } else {
                        Message::RequestRenamePlaylist(id)
                    });
                }
                // Cast picker: casting to one fake speaker, another listed.
                #[cfg(feature = "cast")]
                "cast" => {
                    s.navigate(Route::Home);
                    let (kitchen, _k) = yutu_cast::fake::sink("Kitchen speaker", Some(0.4));
                    let (living, _l) = yutu_cast::fake::sink("Living Room TV", None);
                    let living = living.device().clone();
                    let id = kitchen.device().id.clone();
                    s.cast.devices = vec![kitchen.device().clone(), living];
                    s.cast.connecting = Some(id.clone());
                    let _ = s.update(Message::Cast(crate::cast::CastMsg::Connected(
                        id,
                        Ok(std::sync::Arc::new(kitchen)),
                    )));
                    s.cast.open = true;
                    s.modal_anim = 1.0;
                }
                // Recognize song: listening, meter mid-run.
                #[cfg(feature = "recognize")]
                "recognize" => {
                    s.navigate(Route::Home);
                    s.recognize.open = true;
                    s.modal_anim = 1.0;
                    s.recognize.phase = crate::recognize::Phase::Listening;
                    s.recognize.paused_playback = true;
                    s.recognize.levels = (0..24)
                        .map(|i| 0.35 + 0.3 * ((i as f32) * 0.9).sin().abs())
                        .collect();
                }
                "savetoplaylist" | "savenewplaylist" => {
                    use crate::save_to_playlist::{SaveMsg, SaveTarget};
                    s.navigate(Route::Home);
                    let _ = s.register_tracks_mem(tracks.clone());
                    let rave = s.user_playlists[1].id.clone();
                    let _ = s.update(Message::AddToPlaylist {
                        playlist_id: rave,
                        track_id: "t2".into(),
                    });
                    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Song("t2".into()))));
                    if name == "savenewplaylist" {
                        let _ = s.update(Message::Save(SaveMsg::NewStart));
                        let _ = s.update(Message::Save(SaveMsg::NewTitle("Gym mix".into())));
                    }
                    s.modal_anim = 1.0;
                }
                "update" => {
                    s.navigate(Route::Home);
                    // Real notes: the changelog's newest release.
                    let log = include_str!("../../../CHANGELOG.md");
                    let notes = log.split("\n## ").nth(2).unwrap_or_default();
                    let notes = notes.split_once('\n').map_or("", |(_, n)| n);
                    s.open_update_modal(yutu_core::UpdateInfo {
                        latest_tag: "v9.9.9".into(),
                        html_url: "https://example.test/r".into(),
                        notes: notes.trim().into(),
                        newer: true,
                    });
                    s.modal_anim = 1.0;
                }
                #[cfg(feature = "innertube")]
                "signout" => {
                    s.navigate(Route::Home);
                    s.pending_signout = true;
                    s.modal_anim = 1.0;
                }
                #[cfg(feature = "innertube")]
                "queueoffer" => {
                    s.navigate(Route::Home);
                    s.offer_queue_for_tests(tracks.clone());
                    s.modal_anim = 1.0;
                }
                "newplaylist" => {
                    s.navigate(Route::Home);
                    let _ = s.update(Message::OpenNewPlaylist);
                    let _ = s.update(Message::NewPlaylistTitleChanged("Road trip".into()));
                }
                "importplaylist" => {
                    s.navigate(Route::Home);
                    let _ = s.update(Message::OpenNewPlaylist);
                    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
                    let _ = s.update(Message::NewPlaylistLinkChanged(
                        "https://music.youtube.com/watch?v=x".into(),
                    ));
                    let _ = s.update(Message::SubmitNewPlaylist);
                }
                #[cfg(feature = "innertube")]
                "importsummary" => {
                    s.navigate(Route::Home);
                    let _ = s.update(Message::OpenNewPlaylist);
                    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
                    let _ = s.update(Message::NewPlaylistLinkChanged(
                        "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into(),
                    ));
                    let _ = s.update(Message::SubmitNewPlaylist);
                    let gen = s.new_playlist_gen;
                    let _ = s.update(Message::PlaylistImportFetched {
                        generation: gen,
                        platform: "Spotify".into(),
                        result: Ok(LinkImport {
                            title: "Salsita".into(),
                            tracks: tracks.clone(),
                            swapped: 0,
                            missing: (0..1)
                                .map(|i| format!("Some Artist {i} - A song that was not found"))
                                .collect(),
                            limit: None,
                            source_rows: 138,
                            repeats: 123,
                        }),
                    });
                }
                _ => s.navigate(Route::Home),
            }
            if let Some(url) = s.page_backdrop_url() {
                fake_backdrop(&mut s, url);
            }
            // Optional body scroll (px) to check the backdrop scrolls away.
            if let Some(y) = std::env::var("YUTU_SNAPSHOT_SCROLL")
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
            {
                s.scroll_offsets.insert("body", y);
            }
            // A real cover shows on every surface, not only Now Playing.
            if std::env::var_os("YUTU_SNAPSHOT_COVER").is_some() {
                if let Some(url) = s.queue.current().and_then(|t| s.hero_art_for(t)) {
                    fake_backdrop(&mut s, url);
                }
            }
            for _ in 0..80 {
                let _ = s.update(Message::Animate);
            }
            // The line change glides in real time: let it arrive.
            if std::env::var_os("YUTU_SNAPSHOT_AT").is_some() {
                std::thread::sleep(std::time::Duration::from_millis(2100));
                let _ = s.update(Message::Animate);
            }
            // Fullscreen caught halfway (the ticks above settle it).
            if name == "npfsmid" {
                s.np_fs_anim = 0.5;
            }
            // Clear all, held halfway (the ticks would complete it).
            if name == "settingsdownloads" {
                s.downloads.holding = Some((crate::DownloadGroup::Everything, 0.5));
            }
            let settings = iced::Settings {
                fonts: crate::fonts::bundled_fonts(),
                default_font: crate::fonts::body_font(),
                ..iced::Settings::default()
            };
            let theme = s.theme();
            // The player bar's volume card, open (no cursor to hover).
            crate::volume_popup::set_snapshot_open(name == "volume");
            let root = match name {
                "videofull" => s.video_fullscreen_view(),
                "videopip" => s.video_pip_view(),
                _ => s.view(),
            };
            let (w, h) = if name == "videopip" {
                (
                    crate::video_view::PIP_SIZE.width,
                    crate::video_view::PIP_SIZE.height,
                )
            } else {
                (w, h)
            };
            let mut sim = iced_test::Simulator::with_size(settings, iced::Size::new(w, h), root);
            let snap = sim.snapshot(&theme).unwrap();
            // The renderer suffixes the file name (e.g. `-wgpu`), and an
            // existing file is compared instead of rewritten: clear both.
            let tag = if h < 600.0 {
                format!("{w}x{h}")
            } else {
                format!("{w}")
            };
            let path = dir.join(format!("{name}-{tag}.png"));
            for f in std::fs::read_dir(&dir).unwrap().flatten() {
                let n = f.file_name().to_string_lossy().into_owned();
                if n.starts_with(&format!("{name}-{tag}-")) || n == format!("{name}-{tag}.png") {
                    let _ = std::fs::remove_file(f.path());
                }
            }
            snap.matches_image(&path).unwrap();
        }
    }
}

#[test]
fn player_layout_breakpoints() {
    assert_eq!(player_layout_mode(599.0), PlayerLayout::Minimal);
    assert_eq!(player_layout_mode(600.0), PlayerLayout::Compact);
    assert_eq!(player_layout_mode(699.0), PlayerLayout::Compact);
    assert_eq!(player_layout_mode(700.0), PlayerLayout::Wide);
    assert_eq!(player_layout_mode(1280.0), PlayerLayout::Wide);
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    // The seek line on the bar's edge takes no row.
    let one_row = PLAYER_ZONE_H - crate::seek_bar::SEEK_HEIGHT;
    assert_eq!(s.player_zone_h(), one_row);
    let _ = s.update(Message::WindowResized(iced::Size::new(400.0, 800.0)));
    assert_eq!(s.player_zone_h(), PLAYER_ZONE_MINIMAL_H);
    let _ = s.update(Message::WindowResized(iced::Size::new(650.0, 800.0)));
    assert_eq!(s.player_zone_h(), one_row);
}

#[test]
fn player_view_builds_at_all_widths() {
    let mut s = test_state();
    for w in [1280.0, 650.0, 400.0] {
        let _ = s.update(Message::WindowResized(iced::Size::new(w, 800.0)));
        let _ = s.view();
    }
    // Minimal keeps shuffle state visible (no silent restyle).
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(400.0, 800.0)));
    let _ = s.update(Message::ToggleShuffle);
    assert!(s.queue.shuffle);
    let _ = s.view();
}

#[test]
fn mute_toggle_keeps_level_and_persists() {
    let mut s = test_state();
    assert!(!s.muted);
    // Muting keeps the slider level (backend output goes silent).
    let _ = s.update(Message::SetVolume(0.6));
    let _ = s.update(Message::ToggleMute);
    assert!(s.muted);
    assert_eq!(s.volume, 0.6);
    let _ = s.update(Message::ToggleMute);
    assert!(!s.muted);
    assert_eq!(s.volume, 0.6);
    // Dragging the slider always unmutes.
    let _ = s.update(Message::ToggleMute);
    let _ = s.update(Message::SetVolume(0.3));
    assert!(!s.muted);
    assert_eq!(s.volume, 0.3);
    // The flag survives in the session snapshot.
    let snap = s.queue_snapshot();
    assert!(!snap.muted);
    s.muted = true;
    let snap = s.queue_snapshot();
    assert!(snap.muted);
    assert_eq!(snap.volume, 0.3);
    // Both player layouts build with the button in place.
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let _ = s.view();
    let _ = s.update(Message::WindowResized(iced::Size::new(400.0, 800.0)));
    let _ = s.view();
    let _ = s.mute_button();
}

#[test]
fn mouse_backdismisses_menu_before_navigating() {
    let mut s = test_state();
    s.navigate(Route::Search);
    s.navigate(Route::Discovery);
    let _ = s.update(Message::OpenContext("m1".into()));
    assert!(s.context_menu.is_some());
    let _ = s.update(Message::NavBack);
    assert!(s.context_menu.is_none());
    assert_eq!(s.route, Route::Discovery);
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Search);
}

#[test]
fn mouse_back_ignores_drag() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    s.navigate(Route::Search);
    let _ = s.update(Message::DragStart(0));
    assert!(s.drag.is_some());
    let _ = s.update(Message::NavBack);
    assert_eq!(s.route, Route::Search);
    assert!(s.drag.is_some());
}

#[test]
fn art_url_threshold_picks_hero_above_64() {
    let mut s = test_state();
    let t = Track {
        id: "m1".into(),
        title: "M1".into(),
        artist: "A".into(),
        album: None,
        album_id: None,
        duration_secs: 1,
        thumbnail_url: Some("https://example.invalid/s".into()),
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.catalog.insert("m1".into(), t.clone());
    let small = s.art_url_for(&t, 40.0).expect("small");
    assert_eq!(small, "https://example.invalid/s");
    // example.invalid passes hires through unchanged, so assert via
    // a YTM-style URL for the hero rewrite.
    let ytm = Track {
        thumbnail_url: Some("https://x=w60-h60-l90-rj".into()),
        ..t.clone()
    };
    s.catalog.insert("m1".into(), ytm.clone());
    let hero = s.art_url_for(&ytm, 96.0).expect("hero");
    assert!(hero.contains("=w544-h544"), "{hero}");
    // Rows take the small display raster, not the raw upstream URL
    // (bounds per-image decode cost on long lists).
    let row = s.art_url_for(&ytm, 40.0).expect("row");
    assert!(row.contains("=w120-h120"), "{row}");
}

#[test]
fn hero_url_derives_hires() {
    let t = Track {
        id: "v".into(),
        title: "T".into(),
        artist: "A".into(),
        album: None,
        album_id: None,
        duration_secs: 1,
        thumbnail_url: Some("https://yt3.googleusercontent.com/x=w60-h60-l90-rj".into()),
        thumbnail_large_url: Some("https://yt3.googleusercontent.com/x=w120-h120-l90-rj".into()),
        plays: None,
        is_video: false,
        explicit: false,
    };
    let url = AppState::hero_art_url(&t).expect("hero");
    assert!(url.contains("=w544-h544"), "{url}");
}

#[test]
fn animation_prefs_clamp_and_default() {
    let s = test_state();
    assert!(s.animations_enabled);
    assert_eq!(s.anim_ms, ANIM_DEFAULT_MS);
    let mut s = s;
    let _ = s.update(Message::AnimMsChanged(9999.0));
    assert_eq!(s.anim_ms, ANIM_MAX_MS);
    let _ = s.update(Message::AnimMsChanged(0.0));
    assert_eq!(s.anim_ms, ANIM_MIN_MS);
    // The choice persists: a fresh state on the same library path
    // reopens with it (garbage falls back to the default).
    let _ = s.update(Message::AnimMsChanged(250.0));
    assert_eq!(s.anim_ms, 250);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(reopened.anim_ms, 250);
    let Ok(store) = LibraryStore::open(&s.library_path) else {
        panic!("test library must open");
    };
    let _ = store.set_pref("anim_ms", "junk");
    let (fallback, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(fallback.anim_ms, ANIM_DEFAULT_MS);
}

#[test]
fn text_boost_only_on_low_dpi_macos_unless_forced() {
    // 1x macOS gets heavier text (no Core Text smoothing in iced);
    // Retina, unknown screens and other platforms keep normal weights.
    assert!(text_boost_for(true, Some(1.0), None));
    assert!(!text_boost_for(true, Some(2.0), None));
    assert!(!text_boost_for(true, Some(TEXT_BOOST_MAX_SCALE), None));
    assert!(!text_boost_for(true, None, None));
    assert!(!text_boost_for(false, Some(1.0), None));
    // The env override wins both ways; junk is ignored.
    assert!(text_boost_for(false, None, Some("1")));
    assert!(text_boost_for(true, Some(2.0), Some(" ON ")));
    assert!(!text_boost_for(true, Some(1.0), Some("0")));
    assert!(!text_boost_for(true, Some(1.0), Some("off")));
    assert!(text_boost_for(true, Some(1.0), Some("maybe")));
}

#[test]
fn boosted_weight_steps_body_and_medium_but_keeps_bold() {
    use iced::font::Weight;
    assert_eq!(boosted_weight(Weight::Normal, true), Weight::Medium);
    assert_eq!(boosted_weight(Weight::Medium, true), Weight::Semibold);
    assert_eq!(boosted_weight(Weight::Bold, true), Weight::Bold);
    for w in [Weight::Normal, Weight::Medium, Weight::Bold] {
        assert_eq!(boosted_weight(w, false), w);
    }
    // Off by default (Linux test runs): body text stays Regular.
    assert_eq!(body_font().weight, Weight::Normal);
}

#[test]
fn font_prefs_default_parse_and_persist() {
    // Adwaita Sans renders the same outlines on Linux and macOS, so it is
    // the default; System keeps the old platform-sans behavior.
    let s = test_state();
    assert_eq!(s.font_family, FontFamily::Adwaita);
    assert_eq!(FontFamily::parse("system"), FontFamily::System);
    assert_eq!(FontFamily::parse("SYSTEM "), FontFamily::System);
    assert_eq!(FontFamily::parse("junk"), FontFamily::Adwaita);
    assert_eq!(FontFamily::parse(""), FontFamily::Adwaita);
    assert_eq!(FontFamily::parse("name:"), FontFamily::Adwaita);
    assert_eq!(
        FontFamily::parse("NAME:DejaVu Sans"),
        FontFamily::parse("name:DejaVu Sans")
    );
    // Custom families round-trip through storage.
    let custom = FontFamily::parse("name:DejaVu Sans");
    assert_eq!(custom, FontFamily::Custom(intern_font_name("DejaVu Sans")));
    assert_eq!(FontFamily::parse(&custom.stored()), custom);
    assert_eq!(custom.label(), "DejaVu Sans");
    // Picker rows map back: heads are special, the rest is raw.
    assert_eq!(
        FontFamily::from_label("Adwaita Sans (bundled)"),
        FontFamily::Adwaita
    );
    assert_eq!(FontFamily::from_label("System default"), FontFamily::System);
    assert_eq!(FontFamily::from_label("DejaVu Sans"), custom);
    // Interning leaks once: the same name returns one pointer.
    let (a, b) = (
        intern_font_name("DejaVu Sans"),
        intern_font_name("DejaVu Sans"),
    );
    assert!(std::ptr::eq(a, b));
    // The choice persists: a fresh state on the same library path
    // reopens with it (garbage falls back to the default).
    let mut s = s;
    let _ = s.update(Message::FontFamilyChanged(custom));
    assert_eq!(s.font_family, custom);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(reopened.font_family, custom);
    let Ok(store) = LibraryStore::open(&s.library_path) else {
        panic!("test library must open");
    };
    let _ = store.set_pref("font_family", "junk");
    let (fallback, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(fallback.font_family, FontFamily::Adwaita);
}

#[test]
fn system_family_rows_come_sorted_and_deduped() {
    // Memory-loaded database (no system scan): the bundled variable
    // face loads as one family.
    let mut db = fontdb::Database::new();
    let bytes = include_bytes!("../assets/fonts/AdwaitaSans-Regular.ttf").as_slice();
    db.load_font_data(bytes.to_vec());
    assert_eq!(family_names_of(&db), vec!["Adwaita Sans".to_string()]);
    assert!(family_names_of(&fontdb::Database::new()).is_empty());
    // The picker heads the list with the two pinned rows; an
    // installed Adwaita Sans stays covered by the bundled head.
    let rows = font_option_rows(&[
        "DejaVu Sans".to_string(),
        "Adwaita Sans".to_string(),
        "DejaVu Sans".to_string(),
    ]);
    assert_eq!(rows[0], "Adwaita Sans (bundled)");
    assert_eq!(rows[1], "System default");
    assert!(rows.contains(&"DejaVu Sans".to_string()));
    assert!(!rows.iter().any(|r| r == "Adwaita Sans"));
    // The async scan lands through the message (heads only until
    // then, since tests never run the startup task).
    let mut s = test_state();
    assert_eq!(
        s.font_rows,
        vec![
            "Adwaita Sans (bundled)".to_string(),
            "System default".to_string()
        ]
    );
    let _ = s.update(Message::SystemFontsLoaded(vec![
        "B".to_string(),
        "A".to_string(),
        "A".to_string(),
    ]));
    assert_eq!(s.system_font_rows, vec!["A".to_string(), "B".to_string()]);
    assert_eq!(s.font_rows[2..], ["A".to_string(), "B".to_string()]);
}

#[test]
fn missing_font_note_only_for_gone_custom_families() {
    let system = vec!["DejaVu Sans".to_string()];
    assert!(!is_font_missing(FontFamily::Adwaita, &system));
    assert!(!is_font_missing(FontFamily::System, &system));
    // Bundled Adwaita Sans renders without any installed namesake.
    assert!(!is_font_missing(
        FontFamily::Custom(intern_font_name("Adwaita Sans")),
        &system
    ));
    assert!(!is_font_missing(
        FontFamily::Custom(intern_font_name("Gone")),
        &[]
    ));
    assert!(is_font_missing(
        FontFamily::Custom(intern_font_name("Gone")),
        &system
    ));
    assert!(!is_font_missing(
        FontFamily::Custom(intern_font_name("DejaVu Sans")),
        &system
    ));
}

#[test]
fn font_pick_applies_at_once() {
    let mut s = test_state();
    let wide = body_text_width("Now playing", 14.0);
    let _ = s.update(Message::FontFamilyChanged(FontFamily::Custom(
        intern_font_name("DejaVu Sans Mono"),
    )));
    assert_eq!(
        body_font().family,
        iced::font::Family::Name("DejaVu Sans Mono")
    );
    let _ = body_text_width("Now playing", 14.0);
    let _ = s.update(Message::FontFamilyChanged(FontFamily::Adwaita));
    assert_eq!(body_font().family, iced::font::Family::Name("Adwaita Sans"));
    // Widths are kept per font.
    assert_eq!(body_text_width("Now playing", 14.0), wide);
}

#[test]
fn ui_scale_clamp_persist_and_nan_fallback() {
    let s = test_state();
    assert_eq!(s.ui_scale, UI_SCALE_DEFAULT);
    assert_eq!(clamp_scale(99.0), UI_SCALE_MAX);
    assert_eq!(clamp_scale(0.01), UI_SCALE_MIN);
    assert_eq!(clamp_scale(f32::NAN), UI_SCALE_DEFAULT);
    assert_eq!(clamp_scale(f32::INFINITY), UI_SCALE_DEFAULT);
    // The slider clamps into range and persists across restarts.
    let mut s = s;
    let _ = s.update(Message::UiScaleChanged(99.0));
    assert_eq!(s.ui_scale, UI_SCALE_MAX);
    let _ = s.update(Message::UiScaleChanged(0.01));
    assert_eq!(s.ui_scale, UI_SCALE_MIN);
    let _ = s.update(Message::UiScaleChanged(1.25));
    assert_eq!(s.ui_scale, 1.25);
    let (reopened, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(reopened.ui_scale, 1.25);
    let Ok(store) = LibraryStore::open(&s.library_path) else {
        panic!("test library must open");
    };
    let _ = store.set_pref("ui_scale", "junk");
    let (fallback, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(fallback.ui_scale, UI_SCALE_DEFAULT);
    let _ = store.set_pref("ui_scale", "NaN");
    let (nan_fallback, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(nan_fallback.ui_scale, UI_SCALE_DEFAULT);
}

#[test]
fn button_fonts_follow_the_effective_family() {
    // Explicit-weight fonts must share the body family (a pinned
    // SansSerif here would split buttons from Adwaita Sans body text).
    assert_eq!(medium_font().weight, iced::font::Weight::Medium);
    assert_eq!(bold_font().weight, iced::font::Weight::Bold);
    assert_eq!(medium_font().family, effective_font().to_iced_font().family);
    assert_eq!(bold_font().family, effective_font().to_iced_font().family);
}

#[test]
fn anim_frames_math() {
    // 100ms at a 16ms tick: 6 frames, ~30px sidebar steps.
    let (sidebar, right, unit) = anim_steps(100);
    assert!((sidebar - 29.8).abs() < 0.2);
    assert!((right - 47.5).abs() < 0.2);
    assert!((unit - 1.0 / 6.0).abs() < 0.001);
    // 1px floor binds only for tiny distances, never for glides.
    let (small, _, _) = anim_steps(400);
    assert!(small > 1.0);
}

#[test]
fn search_cache_hit_miss_and_normalization() {
    let mut s = test_state();
    assert!(s.search_cache_get("beatles").is_none());
    s.search_cache_put(
        "  Beatles ",
        bundle_of(SearchResults {
            tracks: vec![mk_track("v1", "Hey Jude", "The Beatles")],
            ..Default::default()
        }),
    );
    let hit = s.search_cache_get("beatles").expect("normalized hit");
    assert_eq!(hit.filtered.tracks.len(), 1);
    assert_eq!(hit.filtered.tracks[0].id, "v1");
    // TTL expiry reads as a miss.
    if let Some((at, _)) = s.search_cache.get_mut("beatles") {
        *at = std::time::Instant::now() - std::time::Duration::from_secs(3600);
    }
    assert!(s.search_cache_get("beatles").is_none());
}

#[test]
#[cfg(feature = "debug-panel")]
fn status_text_is_full_log_in_debug() {
    let mut s = test_state();
    s.status = "Loading x".into();
    assert_eq!(s.status_text(), "Loading x");
}

#[test]
#[cfg(not(feature = "debug-panel"))]
fn status_text_without_flag_shows_failures_only() {
    let mut s = test_state();
    s.status = "Loading x".into();
    assert_eq!(s.status_text(), "");
    s.status = "Search failed".into();
    assert_eq!(s.status_text(), "Search failed");
}

#[test]
#[cfg(feature = "debug-panel")]
fn failure_status_keeps_detail_in_debug() {
    // The flag shows the full line (release label shape is pinned
    // by the test below).
    assert_eq!(
        AppState::failure_status("Search failed".into(), "boom"),
        "Search failed: boom"
    );
    // End to end: a search failure still reports the line here.
    let mut s = test_state();
    s.search_query = "x".into();
    let _ = s.update(Message::SearchCompleted {
        query: "x".into(),
        result: Err("boom".into()),
    });
    assert_eq!(s.status, "Search failed: boom");
}

#[test]
#[cfg(not(feature = "debug-panel"))]
fn failure_status_without_flag_shows_label_only() {
    assert_eq!(
        AppState::failure_status("Search failed".into(), "boom"),
        "Search failed"
    );
    let mut s = test_state();
    s.search_query = "x".into();
    let _ = s.update(Message::SearchCompleted {
        query: "x".into(),
        result: Err("boom".into()),
    });
    assert_eq!(s.status, "Search failed");
}

#[test]
#[cfg(feature = "debug-panel")]
fn status_row_collapses_when_empty() {
    let mut s = test_state();
    s.status.clear();
    assert!(s.status_row().is_none());
    s.status = "Loading x".into();
    assert!(s.status_row().is_some());
}

#[test]
#[cfg(not(feature = "debug-panel"))]
fn status_row_without_flag_hides_chatter() {
    let mut s = test_state();
    s.status.clear();
    assert!(s.status_row().is_none());
    s.status = "Loading x".into();
    assert!(s.status_row().is_none());
    s.status = "Search failed".into();
    assert!(s.status_row().is_some());
}

#[test]
fn panel_drag_reorders_then_releases() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    assert!(s.drag.is_none());
    // Release with no drag: no-op.
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.queue.items()[0].id, "m1");
    // Hover without drag: no slot latched.
    let _ = s.update(Message::DragSlot(2));
    assert!(s.drag.is_none());
    // Row press → slot hover → release elsewhere reorders.
    let _ = s.update(Message::DragStart(0));
    assert!(s.drag.is_some());
    let _ = s.update(Message::DragSlot(2));
    let _ = s.update(Message::DragEnd);
    assert!(s.drag.is_none());
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m2", "m1", "m3"]);
    assert!(s.status.contains("reordered"));
    // Own-spot edge slot: no move, no gap.
    let _ = s.update(Message::DragStart(0));
    let _ = s.update(Message::DragSlot(0));
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m2", "m1", "m3"]);
    assert_eq!(s.drag_gap, 0.0);
    // Middle of 3 moves via edges: to front, then to back.
    let _ = s.update(Message::DragStart(1));
    let _ = s.update(Message::DragSlot(0));
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3"]);
    let _ = s.update(Message::DragStart(1));
    let _ = s.update(Message::DragSlot(3));
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m3", "m2"]);
    // Out-of-range slot ignored.
    let _ = s.update(Message::DragStart(0));
    let _ = s.update(Message::DragSlot(9));
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m3", "m2"]);
    // Between-positions: last item lands between the first two.
    let _ = s.update(Message::DragStart(2));
    let _ = s.update(Message::DragSlot(1));
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3"]);
    // Same/adjacent slot: no move, no noise.
    let _ = s.update(Message::DragStart(1));
    let _ = s.update(Message::DragSlot(2));
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3"]);
    // Esc cancels the drag without touching the order.
    let _ = s.update(Message::DragStart(0));
    let _ = s.update(Message::DragSlot(1));
    let _ = s.update(Message::CloseContext);
    assert!(s.drag.is_none());
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3"]);
    // Press + release on the same row: no move, no noise.
    let _ = s.update(Message::DragStart(1));
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3"]);
    // Out-of-range press ignored.
    let _ = s.update(Message::DragStart(99));
    assert!(s.drag.is_none());
}

#[test]
fn global_press_arms_drag_from_hovered_row() {
    // Text/art presses never reach the row area (inner buttons own
    // them), so the global press covers the whole row via hover.
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    let _ = s.update(Message::GlobalPress);
    assert!(s.drag.is_none());
    let _ = s.update(Message::PanelHover(1));
    let _ = s.update(Message::GlobalPress);
    assert_eq!(s.drag.map(|d| d.from), Some(1));
    // A normal click still works after: release with no slot is a
    // no-op, then the row button jumps.
    let _ = s.update(Message::DragEnd);
    assert!(s.drag.is_none());
    let _ = s.update(Message::QueueJump(1));
    assert_eq!(s.queue.position(), Some(1));
}

#[test]
fn drag_arms_invisible_until_moved() {
    // A press arms without going live: no lanes, no slot, no gap,
    // so a plain click never shifts rows under the cursor.
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    let at = iced::Point::new(10.0, 10.0);
    let _ = s.update(Message::CursorMoved(at));
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::DragStart(0));
    assert!(s.drag.is_some());
    assert!(!s.dragging());
    assert_eq!(s.effective_drag_slot(), None);
    assert_eq!(s.drag_gap_target(), 0.0);
    // Tremor inside slop stays armed (still a click on release).
    let _ = s.update(Message::CursorMoved(iced::Point::new(12.0, 11.0)));
    assert!(!s.dragging());
    // Past slop goes live and the lanes appear.
    let _ = s.update(Message::CursorMoved(iced::Point::new(40.0, 40.0)));
    assert!(s.dragging());
}

#[test]
fn armed_slot_without_move_never_reorders() {
    // A stale slot latched on an armed (unmoved) press must not
    // commit: only live drags reorder. Direct field write keeps
    // `live` false the way the DragSlot message never can.
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::DragStart(0));
    assert!(!s.dragging());
    if let Some(drag) = s.drag.as_mut() {
        drag.slot = Some(2);
    }
    assert_eq!(s.effective_drag_slot(), None);
    assert_eq!(s.drag_gap_target(), 0.0);
    let _ = s.update(Message::DragEnd);
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["m1", "m2", "m3"]);
}

#[test]
fn live_drag_extra_height_is_constant() {
    // Rest height = rows + dividers; live drag reuses the dividers
    // for middle slots and adds only the two 10px edge lanes, so the
    // delta is a constant 20px for any queue length (never O(n)).
    let rest = |n: usize| {
        if n == 0 {
            0.0
        } else {
            n as f32 * QUEUE_ROW_H + (n as f32 - 1.0) * DIVIDER_PX
        }
    };
    let live_idle = |n: usize| rest(n) + 20.0;
    for n in [2usize, 3, 10, 100] {
        assert_eq!(live_idle(n) - rest(n), 20.0, "n = {n}");
    }
    // The constants behind the math: dividers stay 5px, edges 10px.
    assert_eq!(DIVIDER_PX, 5.0);
    assert_eq!(QUEUE_ROW_H, 64.0);
}

#[test]
fn panel_hover_tracks_cursor() {
    let mut s = test_state();
    assert!(s.hovered_queue.is_none());
    let _ = s.update(Message::PanelHover(2));
    assert_eq!(s.hovered_queue, Some(2));
    let _ = s.update(Message::QueueExit(2));
    assert!(s.hovered_queue.is_none());
    // Id-keyed row hover for non-index lists (payloads carry the
    // scope-joined key; see `track_hover_key`).
    assert!(s.hovered_track.is_none());
    let _ = s.update(Message::TrackHover(Some("m1".into())));
    assert_eq!(s.hovered_track.as_deref(), Some("m1"));
    let _ = s.update(Message::TrackHover(None));
    assert!(s.hovered_track.is_none());
}

#[test]
fn stale_exit_never_wipes_fresh_hover() {
    // Iced publishes enter/exit in tree order per event, so a fast
    // multi-row jump emits enter(new) before exit(old). The exit
    // must only clear when it still names the hovered row.
    let mut s = test_state();
    // Index-keyed (queue): enter row 1, then the stale exit for
    // row 5 from the same batch arrives late.
    let _ = s.update(Message::PanelHover(1));
    let _ = s.update(Message::QueueExit(5));
    assert_eq!(s.hovered_queue, Some(1));
    // Matching exit still clears.
    let _ = s.update(Message::QueueExit(1));
    assert!(s.hovered_queue.is_none());
    // Scope-keyed (track rows across the whole app).
    let _ = s.update(Message::TrackHover(Some("m2".into())));
    let _ = s.update(Message::TrackExit("m1".into()));
    assert_eq!(s.hovered_track.as_deref(), Some("m2"));
    let _ = s.update(Message::TrackExit("m2".into()));
    assert!(s.hovered_track.is_none());
    // Cross-family: leaving an autoplay row must not wipe a fresh
    // queue hover latched earlier in the same batch.
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::AutoExit(3));
    assert_eq!(s.hovered_queue, Some(0));
    // Remove-button hover: a stale exit must not disarm the × the
    // cursor sits on (a press there must delete, never drag).
    let _ = s.update(Message::RemoveHover(Some(2)));
    let _ = s.update(Message::RemoveExit(0));
    assert_eq!(s.hover_remove, Some(2));
    let _ = s.update(Message::RemoveExit(2));
    assert!(s.hover_remove.is_none());
}

#[test]
fn desktop_shuffle_and_loop_apply() {
    use std::sync::{Arc, Mutex};
    let mut s = test_state();
    let handle: yutu_desktop::SharedPlayer =
        Arc::new(Mutex::new(yutu_desktop::MprisPlayer::default()));
    s.mpris = Some(handle.clone());
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    // Widget shuffle flips the app order + publishes it back.
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::SetShuffle(true));
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    assert!(s.queue.shuffle);
    assert!(s.pre_shuffle.is_some());
    assert!(handle.lock().unwrap().shuffle());
    // Widget loop lands on the repeat mode + publishes back.
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::SetLoop(
            yutu_desktop::LoopStatus::Track,
        ));
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(s.queue.repeat, yutu_player::RepeatMode::One);
    assert_eq!(
        handle.lock().unwrap().loop_status(),
        yutu_desktop::LoopStatus::Track
    );
}

#[test]
fn desktop_commands_drive_playback() {
    use std::sync::{Arc, Mutex};
    let mut s = test_state();
    let handle: yutu_desktop::SharedPlayer =
        Arc::new(Mutex::new(yutu_desktop::MprisPlayer::default()));
    s.mpris = Some(handle.clone());
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(0));
    // Widget pause flips the app within one tick.
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::Pause);
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    assert!(s.paused);
    assert!(s.status.contains("desktop"));
    // Widget next advances the real queue.
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::Next);
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    // Widget volume lands too.
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::SetVolume(0.5));
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    assert!((s.volume - 0.5).abs() < 0.001);
}

#[test]
fn seek_hold_advances_manually_then_resyncs() {
    use std::time::{Duration, Instant};
    let mut s = test_state();
    s.position_secs = 10.0;
    let t0 = Instant::now();
    s.last_tick = Some(t0);
    s.seek_hold_until = Some(t0 + Duration::from_secs(5));
    let _ = s.update(Message::Tick(t0 + Duration::from_millis(500)));
    assert!((s.position_secs - 10.5).abs() < 0.05);
    // Expired hold: backend clock wins again.
    s.seek_hold_until = Some(t0);
    s.position_secs = 99.0;
    let _ = s.update(Message::Tick(t0 + Duration::from_secs(10)));
    assert!(s.seek_hold_until.is_none());
    assert!(s.position_secs < 50.0);
}

#[test]
fn playback_failures_land_in_the_error_log() {
    let mut s = test_state();
    assert!(s.error_log.is_empty());
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    // Retries stay quiet; only the give-up is logged.
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Err("403 Forbidden".into()),
    });
    assert!(s.error_log.is_empty());
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Err("403 Forbidden".into()),
    });
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Err("403 Forbidden".into()),
    });
    assert_eq!(s.error_log.len(), 1);
    assert!(s.error_log[0].contains("m1"));
}

#[test]
fn context_menu_freezes_position_while_open() {
    let mut s = test_state();
    let _ = s.update(Message::CursorMoved(iced::Point::new(100.0, 120.0)));
    let _ = s.update(Message::OpenContext("m1".into()));
    assert_eq!(s.menu_at, Some(iced::Point::new(100.0, 120.0)));
    // Mouse keeps moving (aiming at the menu): the anchor holds.
    let _ = s.update(Message::CursorMoved(iced::Point::new(900.0, 700.0)));
    assert_eq!(s.menu_at, Some(iced::Point::new(100.0, 120.0)));
    assert_eq!(s.context_menu.as_deref(), Some("m1"));
    // Closing drops the anchor.
    let _ = s.update(Message::CloseContext);
    assert!(s.menu_at.is_none());
    assert!(s.context_menu.is_none());
}

#[test]
fn cursor_and_window_tracking_store() {
    let mut s = test_state();
    assert!(s.cursor.is_none());
    let _ = s.update(Message::CursorMoved(iced::Point::new(11.0, 22.0)));
    assert_eq!(s.cursor, Some(iced::Point::new(11.0, 22.0)));
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 900.0)));
    assert_eq!(s.window, Some(iced::Size::new(1600.0, 900.0)));
    // Right-click opens the menu for the row's track.
    let _ = s.update(Message::OpenContext("m1".into()));
    assert_eq!(s.context_menu.as_deref(), Some("m1"));
}

#[test]
fn lyrics_page_follows_track_changes() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::OpenLyrics("m1".into()));
    assert_eq!(s.route, Route::Lyrics("m1".into()));
    // Advancing while on the lyrics page swaps the id in place.
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    assert_eq!(s.route, Route::Lyrics("m2".into()));
    // No back-stack spam from the follow.
    assert!(!s.nav_back.iter().any(|r| *r == Route::Lyrics("m1".into())));
}

#[test]
fn peek_next_id_walks_and_wraps_on_repeat_all() {
    let mut s = test_state();
    assert_eq!(s.peek_next_id(), None);
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    // Current is m2 (last enqueued); nothing after it, no repeat.
    assert_eq!(s.peek_next_id(), None);
    let _ = s.update(Message::QueueJump(0));
    assert_eq!(s.peek_next_id().as_deref(), Some("m2"));
    // Repeat-all wraps the tail back to the head.
    let _ = s.update(Message::CycleRepeat);
    let _ = s.update(Message::QueueJump(1));
    assert_eq!(s.peek_next_id().as_deref(), Some("m1"));
}

#[test]
fn prefetch_is_kept_only_for_the_upcoming_track() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(0));
    let _ = s.update(Message::UrlPrefetched {
        track_id: "m2".into(),
        result: Ok("https://example.invalid/m2".into()),
    });
    assert_eq!(
        s.prefetched,
        Some(("m2".into(), "https://example.invalid/m2".into()))
    );
    // A late arrival for any other track is dropped.
    let _ = s.update(Message::UrlPrefetched {
        track_id: "zzz".into(),
        result: Ok("https://example.invalid/z".into()),
    });
    assert_eq!(
        s.prefetched,
        Some(("m2".into(), "https://example.invalid/m2".into()))
    );
    // Failures never poison the slot.
    let _ = s.update(Message::UrlPrefetched {
        track_id: "m2".into(),
        result: Err("boom".into()),
    });
    assert_eq!(
        s.prefetched,
        Some(("m2".into(), "https://example.invalid/m2".into()))
    );
}

#[test]
fn karaoke_prepares_the_next_song_from_a_cached_url_too() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.heard_audio = true;
    // No URL known: nothing to prepare (the prefetch handles it).
    assert_eq!(s.next_known_url(), None);
    // A fresh cached URL (no prefetch will run): prepared from it.
    let far = now_unix() as u64 + 3600;
    s.url_cache
        .insert("m2".into(), ("https://example.invalid/m2".into(), far));
    assert_eq!(
        s.next_known_url(),
        Some(("m2".into(), "https://example.invalid/m2".into()))
    );
    // The prefetch slot wins.
    s.prefetched = Some(("m2".into(), "https://example.invalid/p".into()));
    assert_eq!(
        s.next_known_url(),
        Some(("m2".into(), "https://example.invalid/p".into()))
    );
    // Not while a song loads.
    s.loading_track = Some("m1".into());
    assert_eq!(s.next_known_url(), None);
}

#[test]
fn prefetch_due_fires_early_in_the_song() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    // Due once the song has played a few seconds, not near its end.
    assert_eq!(s.prefetch_due(PREFETCH_AFTER_SECS).as_deref(), Some("m2"));
    assert_eq!(s.prefetch_due(PREFETCH_AFTER_SECS - 0.1), None);
    // Busy states hold their fire.
    s.paused = true;
    assert_eq!(s.prefetch_due(30.0), None);
    s.paused = false;
    s.loading_track = Some("m1".into());
    assert_eq!(s.prefetch_due(30.0), None);
    s.loading_track = None;
    // Already warm: in the slot or freshly cached.
    s.prefetched = Some(("m2".into(), "https://example.invalid/x".into()));
    assert_eq!(s.prefetch_due(30.0), None);
    s.prefetched = None;
    let far = now_unix() as u64 + 3600;
    s.url_cache
        .insert("m2".into(), ("https://example.invalid/m2".into(), far));
    assert_eq!(s.prefetch_due(30.0), None);
    // A nearly expired cache entry does not count as warm.
    let soon = now_unix() as u64 + 10;
    s.url_cache
        .insert("m2".into(), ("https://example.invalid/m2".into(), soon));
    assert_eq!(s.prefetch_due(30.0).as_deref(), Some("m2"));
}

#[test]
fn prefetch_reaims_when_the_next_song_changes() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::EnqueueTrack("m3".into()));
    let _ = s.update(Message::QueueJump(0));
    s.loading_track = None;
    s.prefetched = Some(("m2".into(), "https://example.invalid/m2".into()));
    assert_eq!(s.prefetch_due(30.0), None);
    // m2 leaves the queue: m3 is next now and gets its own prefetch.
    s.queue.remove_id("m2");
    assert_eq!(s.prefetch_due(30.0).as_deref(), Some("m3"));
}

#[test]
fn prefetched_urls_land_in_the_url_cache() {
    let mut s = test_state();
    let _ = s.update(Message::EnqueueTrack("m1".into()));
    let _ = s.update(Message::EnqueueTrack("m2".into()));
    let _ = s.update(Message::QueueJump(0));
    let exp = now_unix() as u64 + 3600;
    let url = format!("https://rr1.googlevideo.com/videoplayback?expire={exp}");
    // Not the upcoming track (queue changed mid-prefetch): cached only.
    let _ = s.update(Message::UrlPrefetched {
        track_id: "zzz".into(),
        result: Ok(url.clone()),
    });
    assert_eq!(s.url_cache.get("zzz"), Some(&(url.clone(), exp)));
    assert!(s.prefetched.is_none());
}

/// Failed loads retry the same track, then skip forward.
/// Returns the task so tests prove a refetch actually fires.
fn failed_load(s: &mut AppState) -> iced::Task<Message> {
    let id = s.loading_track.clone().expect("a load is in flight");
    s.update(Message::UrlResolved {
        track_id: id,
        result: Err("boom".into()),
    })
}

#[test]
fn failed_resolve_retries_then_skips() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.loading_track = Some("m1".into());
    // Two failures retry the same load (never stuck, never moved).
    let t = failed_load(&mut s);
    assert!(t.units() > 0, "retry must refetch");
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    assert_eq!(s.resolve_attempts, 1);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    let t = failed_load(&mut s);
    assert!(t.units() > 0, "retry must refetch");
    assert_eq!(s.resolve_attempts, 2);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    // The third failure skips to the next song with a fresh budget.
    let t = failed_load(&mut s);
    assert!(t.units() > 0, "skip must start the next load");
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    assert_eq!(s.loading_track.as_deref(), Some("m2"));
    assert_eq!(s.resolve_attempts, 0);
    // The skip note is permanent in the error log (the loading
    // status takes over the line immediately).
    assert!(s.error_log.iter().any(|l| l.contains("Giving up on m1")));
}

#[test]
#[cfg(feature = "mpv")]
fn pause_mid_load_holds_when_the_stream_lands() {
    // Play/pause pressed while "Loading...": the landing must keep
    // the song paused (not start it); toggled back, it plays.
    for (presses, want_paused) in [(1, true), (2, false)] {
        let backend = match MpvBackend::new() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("SKIP: mpv unavailable in this environment: {e}");
                return;
            }
        };
        let mut s = test_state();
        s.audio = Some(AudioOut::Mpv(backend));
        s.queue.push(mk_track("m1", "One", "A"));
        let _ = s.play_current_task();
        assert_eq!(s.loading_track.as_deref(), Some("m1"));
        for _ in 0..presses {
            let _ = s.update(Message::TogglePause);
        }
        let _ = s.update(Message::UrlResolved {
            track_id: "m1".into(),
            result: Ok("https://r1.googlevideo.com/audio".into()),
        });
        assert!(s.loading_track.is_none(), "the stream landed");
        assert_eq!(s.paused, want_paused, "{presses} press(es)");
        let word = if want_paused { "Paused" } else { "Playing" };
        assert!(s.status.contains(word), "{}", s.status);
    }
}

#[test]
fn stop_mid_load_drops_the_arrival() {
    // Stop while the song resolves: the URL or bytes landing later
    // are stale and must never start playback (UI and MPRIS Stop).
    for desktop in [false, true] {
        let mut s = test_state();
        s.queue.push(mk_track("m1", "One", "A"));
        s.loading_track = Some("m1".into());
        s.resolve_attempts = 1;
        if desktop {
            let handle =
                std::sync::Arc::new(std::sync::Mutex::new(yutu_desktop::MprisPlayer::default()));
            s.mpris = Some(handle.clone());
            handle
                .lock()
                .unwrap()
                .push_command(yutu_desktop::PlayerCommand::Stop);
            let _ = s.update(Message::Tick(std::time::Instant::now()));
        } else {
            let _ = s.update(Message::Stop);
        }
        assert!(s.loading_track.is_none(), "Stop cancels the load");
        assert_eq!(s.resolve_attempts, 0);
        let before = s.status.clone();
        let t = s.update(Message::UrlResolved {
            track_id: "m1".into(),
            result: Ok("https://example.invalid/a.m4a".into()),
        });
        assert_eq!(t.units(), 0, "stale URL issues no work");
        assert!(!s.url_cache.contains_key("m1"));
        let t = s.update(Message::StreamResolved {
            video_id: "m1".into(),
            result: Ok(vec![0u8; 16]),
        });
        assert_eq!(t.units(), 0, "stale bytes issue no work");
        // A late failure must not retry or skip either.
        let t = s.update(Message::UrlResolved {
            track_id: "m1".into(),
            result: Err("boom".into()),
        });
        assert_eq!(t.units(), 0);
        assert_eq!(s.status, before, "nothing landed");
        assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    }
}

#[test]
fn resolve_gives_up_at_end_of_queue() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.loading_track = Some("m1".into());
    let _ = failed_load(&mut s);
    let _ = failed_load(&mut s);
    let t = failed_load(&mut s);
    assert_eq!(t.units(), 0, "give-up issues no work");
    // Nowhere to go: honest error, loader cleared, no retry loop.
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert!(s.loading_track.is_none());
    assert!(s.status.contains("end of queue"));
    // A fourth failure cannot arrive (nothing loading): silent.
    let before = s.status.clone();
    let _ = s.update(Message::UrlResolved {
        track_id: "m1".into(),
        result: Err("boom".into()),
    });
    assert_eq!(s.status, before);
}

#[test]
fn eof_idle_advances_a_silenced_track() {
    use std::time::Instant;
    // Predicate shape: silent backend + heard playback qualifies;
    // every other state stays put. Pinned to no audio device so the
    // clock-only shape is deterministic with or without libmpv.
    let mut s = test_state();
    s.audio = None;
    s.queue.push(mk_track("m1", "One", "A"));
    assert!(!s.eof_idle(0.0, 0.0), "load gap never qualifies");
    s.heard_audio = true;
    assert!(s.eof_idle(0.0, 0.0));
    s.paused = true;
    assert!(!s.eof_idle(0.0, 0.0), "paused holds");
    s.paused = false;
    s.loading_track = Some("m1".into());
    assert!(!s.eof_idle(0.0, 0.0), "loading holds");
    s.loading_track = None;
    s.end_advanced = true;
    assert!(!s.eof_idle(0.0, 0.0), "already advanced holds");
    s.end_advanced = false;
    assert!(!s.eof_idle(3.0, 200.0), "live clock holds");
    assert!(!s.eof_idle(0.0, 200.0), "known duration holds");
    // Full tick: no audio device reads 0/0 (the EOF-idle shape),
    // so a heard track advances exactly once.
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.heard_audio = true;
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    // The next load is in flight (its flag pins the net until audio).
    assert_eq!(s.loading_track.as_deref(), Some("m2"));
    // Unheard (a load that never started) never advances.
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    // Stop disarms even with nothing heard since.
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.heard_audio = true;
    let _ = s.update(Message::Stop);
    assert!(!s.heard_audio);
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
}

#[test]
#[cfg(feature = "mpv")]
fn eof_idle_advances_on_idle_backend_with_stale_duration() {
    // The duration property can outlive the file on some builds, so
    // 0/0 alone can miss the end: an idle backend (no file) is the
    // second witness. Needs real libmpv; skipped without it.
    let backend = match MpvBackend::new() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("SKIP: mpv unavailable in this environment: {e}");
            return;
        }
    };
    assert!(backend.is_idle(), "fresh backend holds no file");
    let mut s = test_state();
    s.audio = Some(AudioOut::Mpv(backend));
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    assert!(!s.eof_idle(0.0, 200.0), "unheard load never qualifies");
    s.heard_audio = true;
    assert!(
        s.eof_idle(0.0, 200.0),
        "idle backend advances despite stale duration"
    );
    s.paused = true;
    assert!(!s.eof_idle(0.0, 200.0), "paused holds");
    s.paused = false;
    s.loading_track = Some("m1".into());
    assert!(!s.eof_idle(0.0, 200.0), "loading holds");
    s.loading_track = None;
    s.end_advanced = true;
    assert!(!s.eof_idle(0.0, 200.0), "already advanced holds");
    s.end_advanced = false;
    // Full tick advances exactly once on the idle witness.
    use std::time::Instant;
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
}

#[test]
fn mpris_pause_during_drag_cancels_resume() {
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.paused = false;
    let _ = s.update(Message::SeekPreview(50.0));
    assert!(s.seek_paused);
    let handle: yutu_desktop::SharedPlayer =
        Arc::new(Mutex::new(yutu_desktop::MprisPlayer::default()));
    s.mpris = Some(handle.clone());
    // Explicit headset pause wins: release must not resume.
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::Pause);
    let _ = s.update(Message::Tick(Instant::now()));
    assert!(!s.seek_paused);
    let _ = s.update(Message::SeekRelease);
    assert!(s.paused);
}

#[test]
fn mpris_stop_then_play_does_not_skip() {
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.heard_audio = true;
    let handle: yutu_desktop::SharedPlayer =
        Arc::new(Mutex::new(yutu_desktop::MprisPlayer::default()));
    s.mpris = Some(handle.clone());
    // Widget stop disarms the net...
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::Stop);
    let _ = s.update(Message::Tick(Instant::now()));
    assert!(!s.heard_audio);
    // ...so a later resume on the silent backend holds instead of
    // skipping to the next track.
    handle
        .lock()
        .unwrap()
        .push_command(yutu_desktop::PlayerCommand::Play);
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
}

#[test]
fn seek_drag_pauses_and_commits_on_release() {
    use std::time::Instant;
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.paused = false;
    // Preview: display follows, live playback pauses exactly once.
    let _ = s.update(Message::SeekPreview(50.0));
    assert_eq!(s.seek_drag, Some(50.0));
    assert_eq!(s.position_secs, 50.0);
    assert!(s.paused);
    assert!(s.seek_paused);
    let _ = s.update(Message::SeekPreview(60.0));
    assert!(s.seek_paused, "second preview keeps the pause source");
    // Tick holds the preview (no backend reads, no advance).
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.position_secs, 50.0 + 10.0);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    // Release commits + resumes (idle backend reports the seek
    // honestly; the state transitions are what matter here).
    let _ = s.update(Message::SeekRelease);
    assert_eq!(s.seek_drag, None);
    assert!(!s.seek_paused);
    assert!(!s.paused);
    // A pre-paused song stays paused through the whole gesture.
    s.paused = true;
    let _ = s.update(Message::SeekPreview(30.0));
    assert!(!s.seek_paused);
    let _ = s.update(Message::SeekRelease);
    assert!(s.paused);
}

#[test]
fn seek_intents_preview_while_held() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.paused = false;
    let _ = s.update(Message::SeekPreview(50.0));
    // Keyboard/lyrics/MPRIS seeks become preview, never commits.
    let _ = s.update(Message::SeekTo(60.0));
    assert_eq!(s.seek_drag, Some(60.0));
    assert_eq!(s.position_secs, 60.0);
    let _ = s.update(Message::SeekToMs(70_000));
    assert_eq!(s.seek_drag, Some(70.0));
}

#[test]
fn orphaned_drags_expire_from_tick() {
    use std::time::{Duration, Instant};
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.paused = false;
    let _ = s.update(Message::SeekPreview(50.0));
    assert!(s.seek_paused);
    // Motionless for 10s (canvas flag lost): cancel + resume.
    s.seek_drag_at = Some(Instant::now() - Duration::from_secs(11));
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.seek_drag, None);
    assert!(!s.seek_paused);
    assert!(!s.paused);
}

#[test]
fn stop_clears_a_held_drag() {
    use std::time::Instant;
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.paused = false;
    let _ = s.update(Message::SeekPreview(50.0));
    let _ = s.update(Message::Stop);
    assert_eq!(s.seek_drag, None);
    assert!(!s.seek_paused);
    // Nothing held: the tick cannot advance or resume anything.
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
}

#[test]
fn seek_drag_to_the_end_never_advances_mid_drag() {
    use std::time::Instant;
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.heard_audio = true;
    // Preview parked at the end: both advance paths hold fire.
    let _ = s.update(Message::SeekPreview(199.0));
    assert_eq!(s.position_secs, 199.0);
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert!(s.loading_track.is_none());
}

#[test]
fn prev_restarts_past_threshold_otherwise_steps_back() {
    // Past 3s: restart in place, no new load starts.
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    assert!(s.queue.jump_to(1));
    s.position_secs = 5.0;
    let _ = s.update(Message::Prev);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    assert!(s.loading_track.is_none());
    // Boundary is exclusive: exactly 3.0 steps back instead.
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    assert!(s.queue.jump_to(1));
    s.position_secs = 3.0;
    let _ = s.update(Message::Prev);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    // Head with no previous song restarts instead of reloading.
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    s.position_secs = 1.0;
    let _ = s.update(Message::Prev);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert!(s.loading_track.is_none());
}

#[test]
fn stream_open_watchdog_needs_an_idle_stream_backend() {
    use std::time::{Duration, Instant};
    // No device (and rodio) never reports idle: the watchdog can
    // never fire there, whatever the clock says.
    let mut s = test_state();
    s.audio = None;
    s.queue.push(mk_track("m1", "One", "A"));
    let t0 = Instant::now();
    s.stream_opened_at = Some((t0, "m1".into()));
    assert!(!s.stream_open_failed(t0 + Duration::from_secs(60)));
}

#[test]
#[cfg(feature = "mpv")]
fn stream_open_watchdog_catches_a_load_that_never_opened() {
    use std::time::{Duration, Instant};
    // `loadfile` is async: a URL the edge refuses (HTTP 403) leaves
    // mpv idle with no error at the call site. A fresh backend is
    // exactly that shape (idle, nothing heard). Needs real libmpv.
    let backend = match MpvBackend::new() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("SKIP: mpv unavailable in this environment: {e}");
            return;
        }
    };
    let mut s = test_state();
    s.audio = Some(AudioOut::Mpv(backend));
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    let t0 = Instant::now();
    let late = t0 + STREAM_OPEN_GRACE + Duration::from_millis(100);
    assert!(!s.stream_open_failed(late), "no load handed over yet");
    s.stream_opened_at = Some((t0, "m2".into()));
    assert!(
        !s.stream_open_failed(late),
        "armed for another track: never retargets the current one"
    );
    s.stream_opened_at = Some((t0, "m1".into()));
    assert!(
        !s.stream_open_failed(t0 + Duration::from_millis(500)),
        "inside the grace mpv may not have picked the file up"
    );
    assert!(s.stream_open_failed(late));
    s.paused = true;
    assert!(
        !s.stream_open_failed(late),
        "paused holds (caught on resume)"
    );
    s.paused = false;
    s.heard_audio = true;
    assert!(
        !s.stream_open_failed(late),
        "heard audio is the EOF net's job"
    );
    s.heard_audio = false;
    s.loading_track = Some("m1".into());
    assert!(!s.stream_open_failed(late), "a resolve in flight holds");
    s.loading_track = None;
    // Full tick: the dead URL is dropped and the same track
    // re-resolves through the normal retry budget.
    s.url_cache.insert(
        "m1".into(),
        ("https://example.invalid/dead".into(), u64::MAX),
    );
    s.prefetched = Some(("m1".into(), "https://example.invalid/dead".into()));
    let _ = s.update(Message::Tick(late));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert_eq!(s.loading_track.as_deref(), Some("m1"), "retrying");
    assert_eq!(s.resolve_attempts, 1);
    assert!(s.stream_opened_at.is_none(), "one retry per failed open");
    assert!(!s.url_cache.contains_key("m1"), "dead URL never reused");
    assert!(s.prefetched.is_none());
}

#[test]
#[cfg(feature = "mpv")]
fn stream_handoff_arms_the_watchdog_and_new_loads_disarm_it() {
    let backend = match MpvBackend::new() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("SKIP: mpv unavailable in this environment: {e}");
            return;
        }
    };
    let mut s = test_state();
    s.audio = Some(AudioOut::Mpv(backend));
    let t = mk_track("m1", "One", "A");
    s.queue.push(t.clone());
    assert!(s.try_play_url("https://r1.googlevideo.com/audio", &t));
    assert!(s.stream_opened_at.is_some(), "handoff arms the watchdog");
    let _ = s.update(Message::Stop);
    assert!(s.stream_opened_at.is_none(), "Stop disarms it");
    assert!(s.try_play_url("https://r1.googlevideo.com/audio", &t));
    // No cached/prefetched URL: the new load resolves, disarmed.
    let _ = s.play_current_task();
    assert_eq!(s.loading_track.as_deref(), Some("m1"));
    assert!(s.stream_opened_at.is_none(), "new loads disarm it");
}

#[test]
#[cfg(feature = "mpv")]
fn removing_a_stuck_last_song_never_restarts_the_previous_one() {
    use std::time::{Duration, Instant};
    let backend = match MpvBackend::new() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("SKIP: mpv unavailable in this environment: {e}");
            return;
        }
    };
    let mut s = test_state();
    s.audio = Some(AudioOut::Mpv(backend));
    s.queue.push(mk_track("m1", "One", "A"));
    let t2 = mk_track("m2", "Two", "A");
    s.queue.push(t2.clone());
    s.queue.jump_to(1);
    assert!(s.try_play_url("https://r1.googlevideo.com/stuck", &t2));
    // Remove the stuck last song: no next one, so playback stops
    // and the index falls back to m1. The user stopped: nothing
    // may re-resolve m1 behind their back.
    let _ = s.update(Message::RemoveFromQueue("m2".into()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    let late = Instant::now() + STREAM_OPEN_GRACE + Duration::from_millis(100);
    assert!(!s.stream_open_failed(late));
    let _ = s.update(Message::Tick(late));
    assert!(s.loading_track.is_none(), "no retry of the previous song");
    assert_eq!(s.resolve_attempts, 0);
}

#[test]
fn eof_idle_holds_at_end_of_queue() {
    use std::time::Instant;
    // Nowhere to go: the net fires the predicate but the queue
    // holds silently (no advance loop, no tick spam).
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.heard_audio = true;
    assert!(s.eof_idle(0.0, 0.0));
    let before = s.status.clone();
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert!(s.loading_track.is_none());
    let _ = s.update(Message::Tick(Instant::now()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert_eq!(s.status, before, "holding must not spam status");
}

#[test]
fn repeat_one_never_loops_on_failure() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.repeat = yutu_player::RepeatMode::One;
    s.loading_track = Some("m1".into());
    let _ = failed_load(&mut s);
    let _ = failed_load(&mut s);
    let _ = failed_load(&mut s);
    // Repeat would replay the same dead track: stop instead.
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    assert!(s.loading_track.is_none());
    assert!(s.status.contains("end of queue"));
}

#[test]
fn stale_stream_errors_are_ignored() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    // The user moved on mid-fetch: the old error must not retry
    // or skip the new song.
    s.loading_track = Some("m2".into());
    let _ = s.update(Message::StreamResolved {
        video_id: "m1".into(),
        result: Err("boom".into()),
    });
    assert_eq!(s.resolve_attempts, 0);
    assert_eq!(s.loading_track.as_deref(), Some("m2"));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
}

/// Live composition check: the UI's `live_search` over the real API.
#[cfg(feature = "innertube")]
#[tokio::test]
#[ignore = "live network: UI search composition over core Innertube queries"]
async fn live_ui_search_returns_tracks() {
    let r = super::live_search("Beatles").await.expect("live UI search");
    assert!(!r.all.tracks.is_empty(), "expected real tracks for Beatles");
    assert!(
        r.all
            .tracks
            .iter()
            .all(|t| !t.id.is_empty() && !t.title.is_empty()),
        "tracks must carry playable ids + titles"
    );
}

#[test]
fn tick_skips_discovery_ranking_until_inputs_change() {
    let mut s = test_state();
    s.route = Route::Discovery;
    let t0 = std::time::Instant::now();
    let _ = s.update(Message::Tick(t0));
    let key = s
        .discovery_shelves_key
        .expect("first tick ranks the shelves");
    // Nothing changed: the next tick keeps the memo (same stamp).
    let _ = s.update(Message::Tick(t0 + std::time::Duration::from_millis(500)));
    assert_eq!(s.discovery_shelves_key.map(|(_, at)| at), Some(key.1));
    // A new play moves the fingerprint: the next tick re-ranks.
    s.history.push("fresh-play".into());
    let _ = s.update(Message::Tick(t0 + std::time::Duration::from_millis(1000)));
    let (k2, _) = s.discovery_shelves_key.unwrap();
    assert_ne!(k2, key.0);
    assert_eq!(k2, s.discovery_shelves_fingerprint());
}

#[test]
fn durationless_rows_never_erase_a_known_length() {
    let mut s = test_state();
    let _ = s.register_tracks(vec![mk_track("len-1", "Song", "A")]);
    let mut flat = mk_track("len-1", "Song", "A");
    flat.duration_secs = 0;
    let out = s.register_tracks_mem(vec![flat]);
    assert_eq!(out[0].duration_secs, 200);
    assert_eq!(s.find_track("len-1").unwrap().duration_secs, 200);
}

#[test]
fn stored_rows_borrow_the_catalog_length_and_unknown_is_blank() {
    let mut s = test_state();
    let _ = s.register_tracks(vec![mk_track("len-2", "Song", "A")]);
    // A playlist/history row saved before the length was known.
    let mut stored = mk_track("len-2", "Song", "A");
    stored.duration_secs = 0;
    assert_eq!(s.track_secs(&stored), 200);
    let mut unknown = mk_track("len-none", "Video", "B");
    unknown.duration_secs = 0;
    assert_eq!(s.track_secs(&unknown), 0);
    assert_eq!(fmt_len(0), "");
    assert_eq!(fmt_len(301), "5:01");
}

#[test]
fn lengthless_search_rows_get_probed_and_filled() {
    let mut s = test_state();
    let mut a = mk_track("dur-a", "Holy Thunderforce", "Rhapsody");
    a.duration_secs = 0;
    let mut b = mk_track("dur-b", "Blocked", "X");
    b.duration_secs = 0;
    let known = mk_track("dur-c", "Known", "Y");
    s.all_results.tracks = vec![a.clone(), b.clone(), known];
    s.route = Route::Search;
    // Only rows with no known length are asked for, once each.
    assert_eq!(s.duration_candidates(), vec!["dur-a", "dur-b"]);
    s.duration_probing
        .extend(["dur-a".to_string(), "dur-b".to_string()]);
    assert!(s.duration_candidates().is_empty());
    s.apply_durations(
        vec!["dur-a".into(), "dur-b".into()],
        vec![("dur-a".into(), 289)],
    );
    // The answered row shows its length; the silent one cools down
    // instead of being re-asked on every scan.
    assert_eq!(s.track_secs(&a), 289);
    assert_eq!(s.track_secs(&b), 0);
    assert!(s.duration_probing.is_empty());
    assert!(s.duration_candidates().is_empty());
}

#[test]
fn playback_teaches_a_missing_length_once() {
    let mut s = test_state();
    let mut video = mk_track("len-3", "Video", "B");
    video.duration_secs = 0;
    let _ = s.register_tracks(vec![video.clone()]);
    s.learn_duration(&video, 143.4);
    assert_eq!(s.find_track("len-3").unwrap().duration_secs, 143);
    assert_eq!(s.track_secs(&video), 143);
    // A known length is never overwritten by a later backend report.
    s.learn_duration(&video, 999.0);
    assert_eq!(s.find_track("len-3").unwrap().duration_secs, 143);
    // Persisted for the next launch (background write).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let store = LibraryStore::open(&s.library_path).unwrap();
        if store
            .cached_track("len-3")
            .unwrap()
            .is_some_and(|t| t.duration_secs == 143)
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "learned length never persisted"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
/// Selector that runs [`LyricRowProbe`]-equivalent logic over the
/// headless simulator tree (iced_test exposes selectors, not raw ops).
struct ProbeSel {
    row_id: iced::widget::Id,
    scroll: Option<(iced::Rectangle, iced::Rectangle)>,
}

impl iced_test::Selector for ProbeSel {
    type Output = (iced::Rectangle, iced::Rectangle, iced::Rectangle);
    fn select(&mut self, c: iced_test::selector::Candidate<'_>) -> Option<Self::Output> {
        use iced_test::selector::Candidate;
        match c {
            Candidate::Scrollable {
                id,
                bounds,
                content_bounds,
                ..
            } if id == Some(&iced::widget::Id::new(LYRICS_SCROLL_ID)) => {
                self.scroll = Some((bounds, content_bounds));
                None
            }
            Candidate::Container { id, bounds, .. } if id == Some(&self.row_id) => {
                self.scroll.map(|(b, cb)| (b, cb, bounds))
            }
            _ => None,
        }
    }
    fn description(&self) -> String {
        "lyric row probe".into()
    }
}

/// Short windows: the live drawer layout puts the followed verse in
/// the middle of the measured viewport, and the estimate alone does
/// not (wrapping drift). Run with `--ignored` (needs the renderer).
#[test]
#[ignore]
fn lyric_probe_measures_live_layout_in_short_window() {
    let mut s = synced_state(0.0);
    let line = "Ni perder el vigor, ni decir sin rigor que todo tiempo";
    let synced: Vec<yutu_core::LyricLine> = (0..40)
        .map(|i| yutu_core::LyricLine {
            start_ms: i * 3000,
            text: if i % 5 == 4 {
                String::new()
            } else {
                format!("{line} {i}")
            },
            ..Default::default()
        })
        .collect();
    s.lyrics_cache
        .get_mut(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .synced = synced;
    let (w, h) = (370.0, 490.0);
    let _ = s.update(Message::WindowResized(iced::Size::new(w, h)));
    s.position_secs = 70.0;
    s.drawer_open = true;
    s.lyrics_follow = true;
    // Let the drawer slide finish (it renders off-screen until then).
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
    let at = s.lyric_cursor_at("m1").unwrap();
    let _ = s.lyric_follow_task();
    let estimate = s.lyrics_target;
    let settings = iced::Settings {
        fonts: crate::fonts::bundled_fonts(),
        default_font: crate::fonts::body_font(),
        ..iced::Settings::default()
    };
    let mut sim = iced_test::Simulator::with_size(settings, iced::Size::new(w, h), s.view());
    let (b, cb, row) = sim
        .find(ProbeSel {
            row_id: lyric_row_id(at),
            scroll: None,
        })
        .expect("probe finds the followed row");
    drop(sim);
    let g = LyricRowGeom {
        track: "m1".into(),
        at,
        top: row.y - cb.y,
        h: row.height,
        view_h: b.height,
        max_y: cb.height - b.height,
    };
    eprintln!(
        "at={at} estimate={estimate:.1} measured={:.1} view_h={:.1} row_top={:.1} row_h={:.1}",
        g.center_y(),
        g.view_h,
        g.top,
        g.h
    );
    let _ = s.update(Message::LyricRowMeasured(g.clone()));
    assert!((s.lyrics_target - g.raw_center_y()).abs() < 0.01);
    // At the measured target the row sits fully inside the viewport.
    let row_top_on_screen = g.top - s.lyrics_target;
    assert!(row_top_on_screen >= 0.0 && row_top_on_screen + g.h <= g.view_h);
}

/// Verse change in the drawer, frame by frame on the real layout: the
/// follow scroll moves one way only (no overshoot then settle back as
/// lines resize) and lands on the new verse's settled center, mid-list
/// and for the first verses, whose centers sit above the top (stepping
/// from the clamped target overshot there). Run with `--ignored` (needs
/// the renderer).
#[test]
#[ignore]
fn lyric_follow_never_bounces_on_verse_change() {
    for (w, h, text) in [
        (1280.0, 800.0, "Paper lanterns drifting over the harbor"),
        // Two-column Now Playing: the first verses center above the top.
        (1920.0, 1000.0, "Paper lanterns drifting over the harbor"),
        (
            420.0,
            700.0,
            "Paper lanterns drifting over the harbor while the tide keeps every promise",
        ),
    ] {
        for from in [0, 1, 2, 3, 8, 16] {
            never_bounces_at(w, h, text, from);
        }
    }
}

fn never_bounces_at(w: f32, h: f32, text: &str, from: u64) {
    let mut s = synced_state(0.0);
    let _ = s.update(Message::WindowResized(iced::Size::new(w, h)));
    let synced: Vec<yutu_core::LyricLine> = (0..30)
        .map(|i| yutu_core::LyricLine {
            start_ms: i * 3000,
            text: format!("{text} {i}"),
            ..Default::default()
        })
        .collect();
    s.lyrics_cache
        .get_mut(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .synced = synced;
    let settings = iced::Settings {
        fonts: crate::fonts::bundled_fonts(),
        default_font: crate::fonts::body_font(),
        ..iced::Settings::default()
    };
    let measure = |s: &AppState| -> Option<LyricRowGeom> {
        let (track, at) = s.lyrics_follow_at.clone()?;
        let mut sim =
            iced_test::Simulator::with_size(settings.clone(), iced::Size::new(w, h), s.view());
        let (b, cb, row) = sim
            .find(ProbeSel {
                row_id: lyric_row_id(at),
                scroll: None,
            })
            .ok()?;
        Some(LyricRowGeom {
            track,
            at,
            top: row.y - cb.y,
            h: row.height,
            view_h: b.height,
            max_y: cb.height - b.height,
        })
    };
    // One frame of the runtime: probe (when asked), one glide step, its
    // echo. `ms` = time since the verse changed.
    let frame = |s: &mut AppState, ms: u64, probe: bool| {
        if let Some(g) = s.verse_glide.as_mut() {
            g.started = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_millis(ms))
                .unwrap();
        }
        if probe {
            if let Some(g) = measure(s) {
                let _ = s.update(Message::LyricRowMeasured(g));
            }
        }
        let _ = s.lyrics_glide_task();
        let y = s.last_lyrics_cmd();
        let (vh, ch) = (
            s.drawer_view_h.unwrap_or(0.0),
            s.drawer_content_h.unwrap_or(0.0),
        );
        if y.is_finite() {
            let _ = s.update(Message::DrawerScrolled(y, vh, ch));
        }
    };
    // Let the drawer slide finish (it renders off-screen until then).
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
    // Settle on verse `from` first.
    s.position_secs = from as f64 * 3.0 + 0.5;
    let _ = s.update(Message::NoOp);
    s.verse_glide = None;
    let _ = s.lyric_follow_task();
    for _ in 0..120 {
        frame(&mut s, 10_000, true);
    }
    assert!(s.lyrics_follow);
    let start = s.drawer_scroll;
    // The next verse starts: the Tick path (target + probe), then frames.
    s.position_secs = (from + 1) as f64 * 3.0 + 0.5;
    let _ = s.update(Message::NoOp);
    assert!(s.verse_gliding());
    let _ = s.lyric_follow_task();
    let mut ys = vec![start];
    for f in 0..60u64 {
        let ms = f * ANIM_TICK_MS;
        let probe = s.lyric_glide_probe().is_some();
        frame(&mut s, ms, probe);
        ys.push(s.drawer_scroll);
    }
    let settled = measure(&s).expect("row on screen").center_y();
    eprintln!("{w}x{h} verse {from} start {start:.1} settled {settled:.1} path {ys:.1?}");
    assert!(s.lyrics_follow, "follow disengaged");
    for pair in ys.windows(2) {
        assert!(pair[1] >= pair[0] - 0.5, "scroll moved back: {ys:.1?}");
    }
    assert!(
        (s.drawer_scroll - settled).abs() <= 1.5,
        "did not settle: {ys:.1?}"
    );
}

#[test]
fn volume_lives_in_a_card_above_the_bar_at_every_width() {
    for w in [1786.0, 1000.0, 650.0, 420.0] {
        let mut s = test_state();
        s.queue.push(mk_track("v1", "T", "A"));
        s.volume = 0.37;
        let size = iced::Size::new(w, 900.0);
        let _ = s.update(Message::WindowResized(size));
        settle(&mut s);
        fn sim(s: &AppState, size: iced::Size) -> iced_test::Simulator<'_, Message> {
            iced_test::Simulator::with_size(iced::Settings::default(), size, s.view())
        }
        // Closed: only the button (the card shows the level, "37").
        assert!(
            sim(&s, size).find("37").is_err(),
            "card open at rest at {w}"
        );
        crate::volume_popup::set_snapshot_open(true);
        let mut open = sim(&s, size);
        crate::volume_popup::set_snapshot_open(false);
        let level = open
            .find("37")
            .unwrap_or_else(|_| panic!("no volume card at {w}"))
            .visible_bounds()
            .unwrap();
        let bar_top = size.height - s.player_zone_h();
        if player_layout_mode(w) != PlayerLayout::Minimal {
            assert!(level.y < bar_top, "card not above the bar at {w}");
        }
        // The slider sits under the level and answers.
        open.point_at(iced::Point::new(
            level.center_x(),
            level.y + level.height + 50.0,
        ));
        let _ = open.simulate(iced_test::simulator::click());
        let msgs: Vec<Message> = open.into_messages().collect();
        assert!(
            msgs.iter().any(|m| matches!(m, Message::SetVolume(_))),
            "slider missed at {w}: {msgs:?}"
        );
    }
}

#[test]
fn volume_card_keeps_its_width_at_every_level() {
    // The level reads 89, then 100: the card (and the slider in it)
    // must not move or widen.
    let size = iced::Size::new(1000.0, 900.0);
    let level_box = |vol: f32, label: &'static str| {
        let mut s = test_state();
        s.queue.push(mk_track("v1", "T", "A"));
        s.volume = vol;
        let _ = s.update(Message::WindowResized(size));
        settle(&mut s);
        crate::volume_popup::set_snapshot_open(true);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        crate::volume_popup::set_snapshot_open(false);
        sim.find(label).unwrap().visible_bounds().unwrap()
    };
    let narrow = level_box(0.89, "89");
    let wide = level_box(1.0, "100");
    assert!(
        (narrow.center_x() - wide.center_x()).abs() < 0.5,
        "card moved: {narrow:?} vs {wide:?}"
    );
    assert!(
        crate::views_main::volume_card_width() - 12.0 >= wide.width,
        "100 overflows the card"
    );
}

#[test]
fn new_playlist_dialog_creates_and_opens_the_list() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    assert!(s.new_playlist.is_some());
    assert!(s.modal_open());
    // Empty title: the dialog stays open with an inline error.
    let _ = s.update(Message::SubmitNewPlaylist);
    let form = s.new_playlist.as_ref().unwrap();
    assert!(form.error.is_some());
    assert!(s.user_playlists.is_empty());
    // Editing clears the error.
    let _ = s.update(Message::NewPlaylistTitleChanged("Road Trip".into()));
    assert!(s.new_playlist.as_ref().unwrap().error.is_none());
    let _ = s.update(Message::NewPlaylistDescriptionChanged("Long drives".into()));
    let _ = s.update(Message::NewPlaylistPrivacyChanged(PlaylistPrivacy::Public));
    assert_eq!(
        s.new_playlist.as_ref().unwrap().privacy,
        PlaylistPrivacy::Public
    );
    let _ = s.update(Message::SubmitNewPlaylist);
    assert!(s.new_playlist.is_none());
    assert_eq!(s.user_playlists.len(), 1);
    let id = s.user_playlists[0].id.clone();
    assert_eq!(s.user_playlists[0].title, "Road Trip");
    assert_eq!(s.route, Route::PlaylistDetail(id));
}

#[test]
fn save_queue_dialog_saves_the_mix_with_its_autoplay_tail() {
    let mut s = test_state();
    // Nothing queued: no dialog, just a failure line.
    let _ = s.update(Message::OpenSaveQueue);
    assert!(s.new_playlist.is_none());
    let a = mk_track("aaaaaaaaaaa", "A", "X");
    let b = mk_track("bbbbbbbbbbb", "B", "X");
    let c = mk_track("ccccccccccc", "C", "Y");
    s.queue.push(a.clone());
    s.queue.push(b.clone());
    s.queue.jump_to(0);
    // A repeat of a queued song in autoplay is saved once.
    s.autoplay = vec![c.clone(), b.clone()];
    s.playing_from = Some("Mix of A".into());
    let _ = s.update(Message::OpenSaveQueue);
    let form = s.new_playlist.as_ref().unwrap();
    assert_eq!(form.title, "Mix of A");
    assert!(form.include_autoplay);
    assert_eq!(form.seed_tracks().len(), 3);
    // Create only: the Import tab cannot be picked.
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    assert_eq!(
        s.new_playlist.as_ref().unwrap().mode,
        NewPlaylistMode::Create
    );
    let _ = s.update(Message::SubmitNewPlaylist);
    assert!(s.new_playlist.is_none());
    assert_eq!(s.user_playlists.len(), 1);
    let pl = &s.user_playlists[0];
    assert_eq!(pl.title, "Mix of A");
    let ids: Vec<&str> = pl.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, [a.id.as_str(), b.id.as_str(), c.id.as_str()]);
    // Saving never touches playback.
    assert_eq!(s.queue.len(), 2);
    assert_eq!(s.autoplay.len(), 2);
}

#[test]
fn save_queue_can_leave_the_autoplay_tail_out() {
    let mut s = test_state();
    s.queue.push(mk_track("aaaaaaaaaaa", "A", "X"));
    s.queue.jump_to(0);
    s.autoplay = vec![mk_track("ccccccccccc", "C", "Y")];
    let _ = s.update(Message::OpenSaveQueue);
    let _ = s.update(Message::NewPlaylistTitleChanged("Just A".into()));
    let _ = s.update(Message::SaveQueueIncludeAutoplay(false));
    assert_eq!(s.new_playlist.as_ref().unwrap().seed_tracks().len(), 1);
    let _ = s.update(Message::SubmitNewPlaylist);
    let ids: Vec<&str> = s.user_playlists[0]
        .tracks
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ids, ["aaaaaaaaaaa"]);
}

#[test]
fn save_queue_is_not_offered_for_a_playlist_queue() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = s.user_playlists[0].id.clone();
    s.user_playlists[0]
        .tracks
        .push(mk_track("aaaaaaaaaaa", "A", "X"));
    let _ = s.update(Message::PlayPlaylist(pid));
    assert!(!s.queue.is_empty());
    assert!(s.playing_from_playlist);
    assert!(!s.queue_saveable());
    // Neither the dialog nor the ctl path copies it.
    let _ = s.update(Message::OpenSaveQueue);
    assert!(s.new_playlist.is_none());
    let _ = s.update(Message::SaveQueueAsPlaylist("Copy".into()));
    assert_eq!(s.user_playlists.len(), 1);
    // The tag survives a restart.
    assert!(s.queue_snapshot().playing_from_playlist);
    // Replacing the queue drops the tag: a mix played next can be saved.
    let _ = s.update(Message::QueueClear);
    assert!(!s.playing_from_playlist);
    s.queue.push(mk_track("bbbbbbbbbbb", "B", "X"));
    s.queue.jump_to(0);
    assert!(s.queue_saveable());
}

#[test]
fn save_queue_with_a_title_creates_right_away() {
    let mut s = test_state();
    s.queue.push(mk_track("aaaaaaaaaaa", "A", "X"));
    s.queue.jump_to(0);
    let _ = s.update(Message::SaveQueueAsPlaylist("Kept".into()));
    assert!(s.new_playlist.is_none());
    assert_eq!(s.user_playlists.len(), 1);
    assert_eq!(s.user_playlists[0].tracks.len(), 1);
}

#[test]
fn new_playlist_dialog_closes_on_esc_and_cancel() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::CloseContext);
    assert!(s.new_playlist.is_none());
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistTitleChanged("Kept?".into()));
    let _ = s.update(Message::CloseNewPlaylist);
    assert!(s.new_playlist.is_none());
    assert!(s.user_playlists.is_empty());
    // Reopening starts from a blank form.
    let _ = s.update(Message::OpenNewPlaylist);
    assert_eq!(s.new_playlist.as_ref().unwrap().title, "");
}

#[test]
fn import_rejects_links_that_name_no_playlist() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    let _ = s.update(Message::NewPlaylistLinkChanged(
        "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
    ));
    let gen = s.new_playlist_gen;
    let _ = s.update(Message::SubmitNewPlaylist);
    let form = s.new_playlist.as_ref().unwrap();
    assert!(!form.busy);
    assert_eq!(
        form.error.as_deref(),
        Some(s.language.new_playlist_bad_link().as_str())
    );
    assert_eq!(s.new_playlist_gen, gen);
}

#[cfg(feature = "innertube")]
#[test]
fn import_from_link_copies_the_source_playlist() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    let _ = s.update(Message::NewPlaylistLinkChanged(
        "https://music.youtube.com/playlist?list=PLsource1234567&si=abc".into(),
    ));
    let _ = s.update(Message::SubmitNewPlaylist);
    assert!(s.new_playlist.as_ref().unwrap().busy);
    let gen = s.new_playlist_gen;
    let tracks = vec![
        mk_track("i1", "One", "A"),
        mk_track("i2", "Two", "B"),
        mk_track("i1", "One", "A"),
    ];
    // A stale arrival (older generation) is dropped.
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen - 1,
        platform: "YouTube Music".into(),
        result: Ok(LinkImport {
            title: "Stale".into(),
            tracks: tracks.clone(),
            swapped: 0,
            missing: Vec::new(),
            limit: None,
            source_rows: 0,
            repeats: 0,
        }),
    });
    assert!(s.user_playlists.is_empty());
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "YouTube Music".into(),
        result: Ok(LinkImport {
            title: "Summer Hits".into(),
            tracks,
            swapped: 0,
            missing: Vec::new(),
            limit: None,
            source_rows: 3,
            repeats: 0,
        }),
    });
    // The repeated song is explained, so the dialog ends on a summary.
    let sum = s.new_playlist.as_ref().unwrap().summary.clone().unwrap();
    assert_eq!((sum.total, sum.imported, sum.repeats), (3, 2, 1));
    let _ = s.update(Message::CloseNewPlaylist);
    assert!(s.new_playlist.is_none());
    assert_eq!(s.user_playlists.len(), 1);
    let pl = &s.user_playlists[0];
    // Source title by default, duplicates collapsed.
    assert_eq!(pl.title, "Summer Hits");
    let ids: Vec<&str> = pl.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["i1", "i2"]);
    assert_eq!(s.route, Route::PlaylistDetail(pl.id.clone()));
    // Persisted: a fresh load sees the copy with its songs.
    let store = LibraryStore::open(&s.library_path).unwrap();
    let saved = store.user_playlists().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].tracks.len(), 2);
}

#[cfg(feature = "innertube")]
#[test]
fn import_keeps_a_typed_title_and_reports_failures_inline() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    let _ = s.update(Message::NewPlaylistLinkChanged("PLsource1234567".into()));
    let _ = s.update(Message::NewPlaylistTitleChanged("Mine".into()));
    let _ = s.update(Message::SubmitNewPlaylist);
    let gen = s.new_playlist_gen;
    // Fetch failure: the dialog stays, unlocked, with a human error.
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "YouTube Music".into(),
        result: Err("HTTP 404".into()),
    });
    let form = s.new_playlist.as_ref().unwrap();
    assert!(!form.busy);
    assert_eq!(
        form.error.as_deref(),
        Some(s.language.new_playlist_import_failed().as_str())
    );
    // Retry succeeds and the typed title wins over the source's.
    let _ = s.update(Message::SubmitNewPlaylist);
    let gen = s.new_playlist_gen;
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "YouTube Music".into(),
        result: Ok(LinkImport {
            title: "Source".into(),
            tracks: vec![mk_track("i1", "One", "A")],
            swapped: 0,
            missing: Vec::new(),
            limit: None,
            source_rows: 0,
            repeats: 0,
        }),
    });
    assert_eq!(s.user_playlists[0].title, "Mine");
}

#[cfg(feature = "innertube")]
#[test]
fn closing_the_dialog_drops_a_running_import() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    let _ = s.update(Message::NewPlaylistLinkChanged("PLsource1234567".into()));
    let _ = s.update(Message::SubmitNewPlaylist);
    let gen = s.new_playlist_gen;
    let _ = s.update(Message::CloseNewPlaylist);
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "YouTube Music".into(),
        result: Ok(LinkImport {
            title: "Late".into(),
            tracks: vec![mk_track("i1", "One", "A")],
            swapped: 0,
            missing: Vec::new(),
            limit: None,
            source_rows: 0,
            repeats: 0,
        }),
    });
    assert!(s.user_playlists.is_empty());
    assert!(s.new_playlist.is_none());
}

#[cfg(feature = "innertube")]
#[test]
fn import_shows_song_search_progress_and_reports_swaps() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    let _ = s.update(Message::NewPlaylistLinkChanged("PLsource1234567".into()));
    let _ = s.update(Message::SubmitNewPlaylist);
    let gen = s.new_playlist_gen;
    // Stale ticks are ignored, live ones land on the dialog.
    let _ = s.update(Message::PlaylistImportProgress {
        generation: gen - 1,
        done: 9,
        total: 9,
    });
    assert_eq!(s.new_playlist.as_ref().unwrap().progress, None);
    let _ = s.update(Message::PlaylistImportProgress {
        generation: gen,
        done: 3,
        total: 8,
    });
    assert_eq!(s.new_playlist.as_ref().unwrap().progress, Some((3, 8)));
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "YouTube Music".into(),
        result: Ok(LinkImport {
            title: "Mixed".into(),
            tracks: vec![mk_track("s1", "One", "A"), mk_track("s2", "Two", "B")],
            swapped: 2,
            missing: Vec::new(),
            limit: None,
            source_rows: 0,
            repeats: 0,
        }),
    });
    assert!(s.new_playlist.is_none());
    assert_eq!(
        s.status,
        "Imported Mixed (2 songs, 2 videos swapped for their song version)"
    );
}

#[test]
fn clicking_inside_a_dialog_card_never_dismisses_it() {
    let mut s = test_state();
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    let _ = s.update(Message::OpenNewPlaylist);
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
    // A plain label inside the card: no widget of its own claims the
    // press, so it used to fall through to the scrim and close the card.
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    sim.click("Visibility")
        .or_else(|_| sim.click("Title"))
        .expect("a card label is on screen");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        !msgs.iter().any(|m| matches!(m, Message::CloseNewPlaylist)),
        "inside click dismissed: {msgs:?}"
    );
    // The backdrop outside the card still dismisses.
    let msgs = click_view(&s, size, iced::Point::new(8.0, 400.0));
    assert!(
        msgs.iter().any(|m| matches!(m, Message::CloseNewPlaylist)),
        "outside click kept it open: {msgs:?}"
    );
}

#[cfg(feature = "innertube")]
fn start_import(s: &mut AppState, link: &str) -> u64 {
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    let _ = s.update(Message::NewPlaylistLinkChanged(link.into()));
    let _ = s.update(Message::SubmitNewPlaylist);
    assert!(
        s.new_playlist.as_ref().unwrap().busy,
        "{link} did not start"
    );
    s.new_playlist_gen
}

#[cfg(feature = "innertube")]
#[test]
fn every_platform_link_and_csv_path_starts_an_import() {
    for link in [
        "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=x",
        "https://www.deezer.com/en/playlist/3155776842",
        "https://music.apple.com/us/playlist/todays-hits/pl.f4d106fed2bd41149aaacabb233eb5eb",
        "/home/me/export.csv",
    ] {
        let mut s = test_state();
        let _ = start_import(&mut s, link);
    }
}

#[cfg(feature = "innertube")]
#[test]
fn picked_files_fill_the_link_field() {
    let mut s = test_state();
    let _ = s.update(Message::OpenNewPlaylist);
    let _ = s.update(Message::NewPlaylistModeChanged(NewPlaylistMode::Import));
    let _ = s.update(Message::ImportFilePicked(None));
    assert_eq!(s.new_playlist.as_ref().unwrap().link, "");
    let _ = s.update(Message::ImportFilePicked(Some("/tmp/mix.csv".into())));
    assert_eq!(s.new_playlist.as_ref().unwrap().link, "/tmp/mix.csv");
}

#[cfg(feature = "innertube")]
#[test]
fn foreign_imports_with_misses_end_on_a_summary() {
    let mut s = test_state();
    let gen = start_import(
        &mut s,
        "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
    );
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "Spotify".into(),
        result: Ok(LinkImport {
            title: "Top Hits".into(),
            tracks: vec![mk_track("s1", "One", "A"), mk_track("s2", "Two", "B")],
            swapped: 0,
            missing: vec!["C - Three".into()],
            limit: Some(yutu_core::playlist_sources::ReadLimit::SpotifyCap(100)),
            source_rows: 0,
            repeats: 0,
        }),
    });
    // The playlist exists and is open behind the dialog...
    assert_eq!(s.user_playlists.len(), 1);
    assert_eq!(
        s.route,
        Route::PlaylistDetail(s.user_playlists[0].id.clone())
    );
    // ...and the dialog stays on the summary until Done.
    let sum = s.new_playlist.as_ref().unwrap().summary.clone().unwrap();
    assert_eq!(sum.imported, 2);
    assert_eq!(sum.missing, ["C - Three"]);
    let _ = s.update(Message::CloseNewPlaylist);
    assert!(s.new_playlist.is_none());
    assert_eq!(s.user_playlists.len(), 1);
}

#[cfg(feature = "innertube")]
#[test]
fn foreign_import_failures_name_the_platform() {
    let mut s = test_state();
    let gen = start_import(&mut s, "https://www.deezer.com/en/playlist/3155776842");
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "Deezer".into(),
        result: Err("deezer: no data".into()),
    });
    let form = s.new_playlist.as_ref().unwrap();
    assert!(!form.busy);
    assert!(form.error.as_deref().unwrap().contains("Deezer"));
    // Nothing matched at all: an error, no empty playlist.
    let _ = s.update(Message::SubmitNewPlaylist);
    let gen = s.new_playlist_gen;
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "Deezer".into(),
        result: Ok(LinkImport {
            title: "X".into(),
            tracks: Vec::new(),
            swapped: 0,
            missing: vec!["A - B".into()],
            limit: None,
            source_rows: 0,
            repeats: 0,
        }),
    });
    assert_eq!(
        s.new_playlist.as_ref().unwrap().error.as_deref(),
        Some(s.language.new_playlist_none_found().as_str())
    );
    assert!(s.user_playlists.is_empty());
}

#[cfg(feature = "innertube")]
#[test]
fn import_summary_numbers_add_up_to_the_source() {
    let mut s = test_state();
    let gen = start_import(
        &mut s,
        "https://music.apple.com/co/playlist/salsita/pl.u-r2yBDVETePo6xWV",
    );
    // 10 source rows: 3 dropped as repeats before searching, 7 searched;
    // 5 found (two of them the same YouTube Music song), 2 not found.
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "Apple Music".into(),
        result: Ok(LinkImport {
            title: "Salsita".into(),
            tracks: vec![
                mk_track("a", "A", "X"),
                mk_track("b", "B", "X"),
                mk_track("c", "C", "X"),
                mk_track("d", "D", "X"),
                mk_track("a", "A", "X"),
            ],
            swapped: 0,
            missing: vec!["Y - E".into(), "Y - F".into()],
            limit: None,
            source_rows: 10,
            repeats: 3,
        }),
    });
    let sum = s.new_playlist.as_ref().unwrap().summary.clone().unwrap();
    assert_eq!(sum.total, 10);
    assert_eq!(sum.imported, 4);
    assert_eq!(sum.repeats, 4);
    assert_eq!(sum.imported + sum.repeats + sum.missing.len(), sum.total);
    assert_eq!(s.user_playlists[0].tracks.len(), 4);
}

#[cfg(feature = "innertube")]
#[test]
fn repeats_alone_still_explain_the_count() {
    let mut s = test_state();
    let gen = start_import(&mut s, "https://www.deezer.com/en/playlist/3155776842");
    let _ = s.update(Message::PlaylistImportFetched {
        generation: gen,
        platform: "Deezer".into(),
        result: Ok(LinkImport {
            title: "Twice".into(),
            tracks: vec![mk_track("a", "A", "X")],
            swapped: 0,
            missing: Vec::new(),
            limit: None,
            source_rows: 2,
            repeats: 1,
        }),
    });
    let sum = s.new_playlist.as_ref().unwrap().summary.clone().unwrap();
    assert_eq!((sum.total, sum.imported, sum.repeats), (2, 1, 1));
}

/// Headless right click (press + release) at the simulator's pointer.
fn right_click() -> Vec<iced::Event> {
    use iced::mouse::{Button, Event as M};
    vec![
        iced::Event::Mouse(M::ButtonPressed(Button::Right)),
        iced::Event::Mouse(M::ButtonReleased(Button::Right)),
    ]
}

#[test]
fn right_click_menu_selects_and_cuts_input_text() {
    let mut s = test_state();
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    s.search_query = "hello world".into();
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    let input = sim
        .find(iced::advanced::widget::Id::new(SEARCH_INPUT_ID))
        .expect("search input on screen")
        .bounds();
    let at = iced::Point::new(input.x + 40.0, input.center_y());
    // Menu rows sit just below-right of the right-click point:
    // card top = point + 2, then 4px padding, 30px rows.
    let row = |i: f32| iced::Point::new(at.x + 40.0, at.y + 2.0 + 4.0 + 30.0 * i + 15.0);
    // Right click opens the menu; "Select all" (row 3) selects the text.
    sim.point_at(at);
    let _ = sim.simulate(right_click());
    sim.point_at(row(3.0));
    let _ = sim.simulate(iced_test::simulator::click());
    // Right click again keeps that selection; "Cut" (row 0) empties it.
    sim.point_at(at);
    let _ = sim.simulate(right_click());
    sim.point_at(row(0.0));
    let _ = sim.simulate(iced_test::simulator::click());
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::HomeSearchChanged(v) if v.is_empty())),
        "cut never edited the field: {msgs:?}"
    );
}

#[test]
fn right_click_menu_rows_are_disabled_without_a_selection() {
    let mut s = test_state();
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    s.search_query = "hello".into();
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    let input = sim
        .find(iced::advanced::widget::Id::new(SEARCH_INPUT_ID))
        .unwrap()
        .bounds();
    let at = iced::Point::new(input.x + 40.0, input.center_y());
    sim.point_at(at);
    let _ = sim.simulate(right_click());
    // Cut with nothing selected does nothing.
    sim.point_at(iced::Point::new(at.x + 40.0, at.y + 2.0 + 4.0 + 15.0));
    let _ = sim.simulate(iced_test::simulator::click());
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, Message::HomeSearchChanged(_))),
        "{msgs:?}"
    );
}

#[test]
fn playlist_menu_gets_its_own_line_only_in_narrow_windows() {
    for (w, own) in [
        (360.0, true),
        (620.0, true),
        (799.0, true),
        (800.0, false),
        (1280.0, false),
    ] {
        let mut s = test_state();
        let _ = s.update(Message::WindowResized(iced::Size::new(w, 800.0)));
        settle(&mut s);
        assert_eq!(s.pl_menu_own_line(), own, "w={w}");
    }
}

#[test]
fn playlist_export_follows_the_on_screen_order() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Mix".into()));
    let pid = s.user_playlists[0].id.clone();
    s.user_playlists[0].tracks = vec![mk_track("b", "Bravo", "Zed"), mk_track("a", "Alpha", "Amy")];
    // Manual order: as stored.
    let (title, csv) = s.playlist_export_csv(&pid).unwrap();
    assert_eq!(title, "Mix");
    let back = yutu_core::playlist_sources::parse_csv(&csv, "x").unwrap();
    let titles: Vec<&str> = back.tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Bravo", "Alpha"]);
    assert_eq!(back.title, "Mix");
    // A title sort reorders the export the same way the page does.
    s.playlist_sorts.insert(pid.clone(), PlaylistSort::Title);
    let (_, csv) = s.playlist_export_csv(&pid).unwrap();
    let back = yutu_core::playlist_sources::parse_csv(&csv, "x").unwrap();
    let titles: Vec<&str> = back.tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Alpha", "Bravo"]);
    assert!(s.playlist_export_csv("u404").is_none());
}

#[test]
fn playlist_export_results_report_honestly() {
    for lang in [Language::English, Language::Spanish] {
        let mut s = test_state();
        s.language = lang;
        s.status = "quiet".into();
        // Cancelled save dialog: nothing to say.
        let _ = s.update(Message::PlaylistExported {
            title: "Mix".into(),
            result: Ok(None),
        });
        assert_eq!(s.status, "quiet");
        let _ = s.update(Message::PlaylistExported {
            title: "Mix".into(),
            result: Ok(Some("/tmp/Mix.csv".into())),
        });
        assert!(s.status.contains("/tmp/Mix.csv"));
        assert!(!s.language.is_failure_line(&s.status));
        // Write errors surface as failures (visible in release builds).
        let _ = s.update(Message::PlaylistExported {
            title: "Mix".into(),
            result: Err("permission denied".into()),
        });
        assert!(
            s.language.is_failure_line(&s.status),
            "{lang:?}: {}",
            s.status
        );
    }
}

#[test]
fn favorites_sort_like_any_playlist() {
    let mut s = test_state();
    let fav = AppState::FAVORITES_ID.to_string();
    for (id, title, artist) in [
        ("b", "Bravo", "Zed"),
        ("a", "Alpha", "Amy"),
        ("c", "Charlie", "Moe"),
    ] {
        s.catalog.insert(id.into(), mk_track(id, title, artist));
        s.like_id(id);
    }
    let titles = |s: &AppState| -> Vec<String> {
        let p = s.find_playlist(AppState::FAVORITES_ID).unwrap();
        s.playlist_ordered_tracks(&p)
            .into_iter()
            .map(|t| t.title)
            .collect()
    };
    // Default: like order (oldest first), as before.
    assert_eq!(s.playlist_sort_cached(&fav), PlaylistSort::OldestFirst);
    assert_eq!(titles(&s), ["Bravo", "Alpha", "Charlie"]);
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: fav.clone(),
        sort: PlaylistSort::NewestFirst,
    });
    assert_eq!(titles(&s), ["Charlie", "Alpha", "Bravo"]);
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: fav.clone(),
        sort: PlaylistSort::Title,
    });
    assert_eq!(titles(&s), ["Alpha", "Bravo", "Charlie"]);
    // Picks Favorites does not offer fall back to its default.
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: fav.clone(),
        sort: PlaylistSort::LikedFirst,
    });
    assert_eq!(s.playlist_sort_cached(&fav), PlaylistSort::OldestFirst);
    // The pick survives a reload of the cache (persisted pref).
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: fav.clone(),
        sort: PlaylistSort::Artist,
    });
    s.playlist_sorts.clear();
    assert_eq!(s.playlist_sort(&fav), PlaylistSort::Artist);
    // Export follows the on-screen order.
    let (_, csv) = s.playlist_export_csv(&fav).unwrap();
    let back = yutu_core::playlist_sources::parse_csv(&csv, "x").unwrap();
    let artists: Vec<&str> = back.tracks.iter().map(|t| t.artist.as_str()).collect();
    assert_eq!(artists, ["Amy", "Moe", "Zed"]);
}

#[test]
fn favorites_sort_picker_lists_only_its_picks() {
    assert!(PlaylistSort::FAVORITES.contains(&PlaylistSort::Manual));
    assert!(!PlaylistSort::FAVORITES.contains(&PlaylistSort::LikedFirst));
    assert_eq!(
        PlaylistSort::LikedFirst.for_favorites(),
        PlaylistSort::OldestFirst
    );
    assert_eq!(PlaylistSort::Album.for_favorites(), PlaylistSort::Album);
}

#[test]
fn favorites_manual_order_is_dragged_and_kept() {
    let mut s = test_state();
    let fav = AppState::FAVORITES_ID.to_string();
    for id in ["f0", "f1", "f2"] {
        s.catalog.insert(id.into(), mk_track(id, id, "X"));
        s.like_id(id);
    }
    let order = |s: &AppState| -> Vec<String> {
        let p = s.find_playlist(AppState::FAVORITES_ID).unwrap();
        s.playlist_ordered_tracks(&p)
            .into_iter()
            .map(|t| t.id)
            .collect()
    };
    let _ = s.update(Message::OpenPlaylist(fav.clone()));
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: fav.clone(),
        sort: PlaylistSort::Manual,
    });
    // No custom order yet: like order.
    assert_eq!(order(&s), ["f0", "f1", "f2"]);
    // Drag the first song to the end.
    let _ = s.update(Message::PlDragStart {
        playlist_id: fav.clone(),
        index: 0,
    });
    let _ = s.update(Message::PlDragSlot(3));
    let _ = s.update(Message::DragEnd);
    assert!(s.status.contains("reordered"));
    assert_eq!(order(&s), ["f1", "f2", "f0"]);
    // Likes themselves are untouched (Oldest first still like order).
    assert_eq!(s.liked_order, ["f0", "f1", "f2"]);
    // A new like lands after the custom order; an unlike drops out.
    s.catalog.insert("f3".into(), mk_track("f3", "f3", "X"));
    s.like_id("f3");
    s.unlike_id("f2");
    assert_eq!(order(&s), ["f1", "f0", "f3"]);
    // The order survives a restart (pref reload).
    let (s2, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(s2.favorites_order, ["f1", "f2", "f0"]);
    // Other sorts ignore it.
    let _ = s.update(Message::PlaylistSortSelected {
        playlist_id: fav.clone(),
        sort: PlaylistSort::OldestFirst,
    });
    assert_eq!(order(&s), ["f0", "f1", "f3"]);
}

#[test]
fn favorites_drag_needs_manual() {
    let mut s = test_state();
    let fav = AppState::FAVORITES_ID.to_string();
    for id in ["f0", "f1"] {
        s.catalog.insert(id.into(), mk_track(id, id, "X"));
        s.like_id(id);
    }
    // Default sort (Oldest first, never picked): a drag never commits.
    let _ = s.update(Message::OpenPlaylist(fav.clone()));
    let _ = s.update(Message::PlDragStart {
        playlist_id: fav.clone(),
        index: 0,
    });
    let _ = s.update(Message::PlDragSlot(2));
    let _ = s.update(Message::DragEnd);
    assert!(s.favorites_order.is_empty());
    assert!(s.pl_drag.is_none());
}

#[test]
fn mini_ticker_window_centers_on_the_current_verse() {
    use crate::mini_player::ticker_window;
    // Middle: two above, two below.
    assert_eq!(
        ticker_window(10, Some(5)),
        vec![(3, -2), (4, -1), (5, 0), (6, 1), (7, 2)]
    );
    // Edges clamp instead of padding with phantom lines.
    assert_eq!(ticker_window(10, Some(0)), vec![(0, 0), (1, 1), (2, 2)]);
    assert_eq!(ticker_window(10, Some(9)), vec![(7, -2), (8, -1), (9, 0)]);
    // Before the first timestamp the opening lines are upcoming.
    assert_eq!(ticker_window(10, None), vec![(0, 1), (1, 2), (2, 3)]);
    assert_eq!(ticker_window(1, None), vec![(0, 1)]);
    // No lines, or a stale cursor past the end: nothing to show.
    assert!(ticker_window(0, None).is_empty());
    assert!(ticker_window(0, Some(0)).is_empty());
    assert_eq!(ticker_window(2, Some(7)), vec![(0, 1), (1, 2)]);
}

#[test]
fn mini_window_size_follows_the_ticker_and_the_ui_scale() {
    use crate::mini_player::*;
    let collapsed = mini_window_size(false, 1.0, MiniPlatform::Hyprland);
    let open = mini_window_size(true, 1.0, MiniPlatform::Hyprland);
    assert_eq!(collapsed.width, MINI_W + 2.0 * MINI_MARGIN);
    assert_eq!(open.width, collapsed.width);
    // The lyrics grow the window downward by exactly the ticker.
    assert_eq!(open.height - collapsed.height, MINI_LYRICS_H);
    // Scaled UI scales the window, so the content never clips.
    let big = mini_window_size(false, 1.5, MiniPlatform::Hyprland);
    assert_eq!(big.width, (collapsed.width * 1.5).ceil());
    assert_eq!(big.height, (collapsed.height * 1.5).ceil());
}

#[test]
fn windows_mini_window_never_resizes_for_the_lyrics() {
    use crate::mini_player::*;
    // Windows clips the window instead of resizing it (DX12 stretches
    // the last frame to a new size): same window either way.
    let closed = mini_window_size(false, 1.0, MiniPlatform::Windows);
    let open = mini_window_size(true, 1.0, MiniPlatform::Windows);
    assert_eq!(closed, open);
    assert_eq!(open, iced::Size::new(MINI_W, MINI_PILL_H + MINI_LYRICS_H));
    // Only the visible capsule follows the toggle (and the UI scale).
    let shown = mini_visible_size(false, 1.5, MiniPlatform::Windows);
    assert_eq!(shown.width, (MINI_W * 1.5).ceil());
    assert_eq!(shown.height, (MINI_PILL_H * 1.5).ceil());
    assert_eq!(
        mini_visible_size(true, 1.0, MiniPlatform::Windows),
        open,
        "lyrics show the whole window"
    );
    // Elsewhere the window is what shows.
    for p in [
        MiniPlatform::Hyprland,
        MiniPlatform::Wayland,
        MiniPlatform::X11,
        MiniPlatform::MacOs,
    ] {
        for lyrics in [false, true] {
            assert_eq!(
                mini_visible_size(lyrics, 1.0, p),
                mini_window_size(lyrics, 1.0, p),
                "{p:?}"
            );
        }
    }
}

#[test]
fn windows_mini_lyrics_toggle_keeps_the_capsule_full_height() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    let _ = s.update(Message::OpenMiniPlayer);
    if let Some(m) = s.mini.as_mut() {
        m.platform = crate::mini_player::MiniPlatform::Windows;
    }
    let _ = s.toggle_mini_lyrics();
    assert!(s.mini.is_some_and(|m| m.lyrics));
    let _ = s.toggle_mini_lyrics();
    assert!(s.mini.is_some_and(|m| !m.lyrics));
    // Collapsed, the capsule still fills the full-height window (the
    // region shows its top), so opening the lyrics only reveals it.
    let size =
        crate::mini_player::mini_window_size(false, 1.0, crate::mini_player::MiniPlatform::Windows);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.mini_view());
    // A press low in the hidden part lands on the capsule (drag).
    sim.point_at(iced::Point::new(size.width / 2.0, size.height - 4.0));
    let _ = sim.simulate(iced_test::simulator::click());
    let got: Vec<String> = sim.into_messages().map(|m| format!("{m:?}")).collect();
    assert!(got.iter().any(|m| m == "MiniDrag"), "{got:?}");
}

#[test]
fn mini_player_opens_once_toggles_lyrics_and_closes() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    assert!(s.mini.is_none());
    let _ = s.update(Message::OpenMiniPlayer);
    let mini = s.mini.expect("mini player open");
    assert!(!mini.lyrics && !mini.hovered);
    // A second open focuses the same window instead of stacking one.
    let _ = s.update(Message::OpenMiniPlayer);
    assert_eq!(s.mini.unwrap().id, mini.id);
    // Hover shows the chips; leaving hides them.
    let _ = s.update(Message::MiniHover(true));
    assert!(s.mini.unwrap().hovered);
    let _ = s.update(Message::MiniHover(false));
    assert!(!s.mini.unwrap().hovered);
    // Lyrics toggle flips and is remembered for the next open.
    let _ = s.update(Message::MiniToggleLyrics);
    assert!(s.mini.unwrap().lyrics);
    assert!(s.mini_lyrics_pref);
    let _ = s.update(Message::MiniClose);
    assert!(s.mini.is_none());
    let _ = s.update(Message::OpenMiniPlayer);
    assert!(s.mini.unwrap().lyrics, "reopens with the ticker open");
    // The pref survives a restart (same library).
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.mini_lyrics_pref);
    // Restore closes the mini window too; drags with none open no-op.
    let _ = s.update(Message::MiniRestore);
    assert!(s.mini.is_none());
    let _ = s.update(Message::MiniDrag);
    let _ = s.update(Message::MiniToggleLyrics);
    assert!(s.mini.is_none());
}

/// Any press on the pill outside a button drags the window (not just
/// the art and title); presses on buttons only send their action.
#[test]
fn mini_pill_drags_from_any_empty_space() {
    use crate::mini_player::{
        MiniPlatform, MINI_CHIPS_GAP, MINI_CHIPS_H, MINI_MARGIN, MINI_PILL_H, MINI_W,
    };
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    let _ = s.update(Message::OpenMiniPlayer);
    s.mini.as_mut().unwrap().platform = MiniPlatform::X11;
    let size = crate::mini_player::mini_content_size(false, MiniPlatform::X11);
    let top = MINI_MARGIN + MINI_CHIPS_H + MINI_CHIPS_GAP;
    let click = |x: f32, y: f32| -> Vec<String> {
        let mut sim =
            iced_test::Simulator::with_size(iced::Settings::default(), size, s.mini_view());
        sim.point_at(iced::Point::new(x, y));
        let _ = sim.simulate(iced_test::simulator::click());
        sim.into_messages()
            .map(|m| format!("{m:?}"))
            .filter(|m| !m.starts_with("MiniHover"))
            .collect()
    };
    let mut seen = std::collections::BTreeSet::new();
    for y in [top + MINI_PILL_H / 2.0] {
        let mut x = MINI_MARGIN + 2.0;
        while x < MINI_MARGIN + MINI_W - 2.0 {
            let got = click(x, y);
            // The progress ring seeks: a click is one preview + release.
            let is_seek =
                got.len() == 2 && got[0].starts_with("SeekPreview(") && got[1] == "SeekRelease";
            if is_seek {
                seen.insert("Seek".to_string());
            } else {
                assert_eq!(got.len(), 1, "({x}, {y}) sent {got:?}");
                seen.insert(got[0].clone());
            }
            x += 4.0;
        }
    }
    for want in [
        "MiniDrag",
        "Seek",
        "Prev",
        "TogglePause",
        "Next",
        "MiniToggleLyrics",
    ] {
        assert!(seen.contains(want), "{want} never sent: {seen:?}");
    }
    // The top and bottom rims of the pill drag too.
    assert_eq!(click(MINI_MARGIN + MINI_W - 40.0, top + 2.0), ["MiniDrag"]);
    assert_eq!(
        click(MINI_MARGIN + 150.0, top + MINI_PILL_H - 2.0),
        ["MiniDrag"]
    );
}

#[test]
fn mini_window_closed_from_outside_is_forgotten() {
    let mut s = test_state();
    let main = iced::window::Id::unique();
    s.main_window = Some(main);
    let _ = s.update(Message::OpenMiniPlayer);
    let id = s.mini.unwrap().id;
    // Another window id closing leaves the mini player alone.
    let _ = s.update(Message::WindowClosed(iced::window::Id::unique()));
    assert!(s.mini.is_some());
    let _ = s.update(Message::WindowClosed(id));
    assert!(s.mini.is_none());
    // The bar button opens a fresh one afterwards.
    let _ = s.update(Message::OpenMiniPlayer);
    assert!(s.mini.is_some_and(|m| m.id != id));
}

#[test]
fn mini_player_renders_every_lyrics_state() {
    // Synced: before, on, and past the verses (collapsed and open).
    let mut s = synced_state(6.0);
    let _ = s.update(Message::OpenMiniPlayer);
    let id = s.mini.unwrap().id;
    let _ = s.view_for(id);
    let _ = s.update(Message::MiniHover(true));
    let _ = s.update(Message::MiniToggleLyrics);
    for pos in [0.0, 6.0, 60.0] {
        s.position_secs = pos;
        let _ = s.view_for(id);
    }
    // Instrumental, plain, loading and missing lyrics.
    let mut entry = s.lyrics_cache[&("m1".to_string(), LyricsProvider::Lrclib)].clone();
    entry.instrumental = true;
    s.lyrics_cache
        .insert(("m1".into(), LyricsProvider::Lrclib), entry.clone());
    let _ = s.view_for(id);
    entry.instrumental = false;
    entry.synced.clear();
    entry.plain = "one\n\ntwo\nthree".into();
    s.lyrics_cache
        .insert(("m1".into(), LyricsProvider::Lrclib), entry);
    let _ = s.view_for(id);
    s.lyrics_cache.clear();
    let _ = s.view_for(id);
    // Empty queue still renders (no song, no ring progress).
    s.queue = Queue::default();
    s.paused = true;
    let _ = s.view_for(id);
    // Any other window id is the app itself.
    let _ = s.view_for(iced::window::Id::unique());
}

#[test]
fn mini_window_is_transparent_and_named() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "Song", "Band"));
    let _ = s.update(Message::OpenMiniPlayer);
    let id = s.mini.unwrap().id;
    let other = iced::window::Id::unique();
    // Only the capsule paints: the window background is clear. The
    // platform is set explicitly (detection follows the test host,
    // and Windows keeps the window opaque on purpose).
    s.mini.as_mut().unwrap().platform = crate::mini_player::MiniPlatform::Wayland;
    assert_eq!(
        s.theme_for(id).palette().background,
        iced::Color::TRANSPARENT
    );
    // Windows: opaque window painted with the capsule surface.
    s.mini.as_mut().unwrap().platform = crate::mini_player::MiniPlatform::Windows;
    assert_eq!(
        s.theme_for(id).palette().background,
        crate::mini_player::MINI_SURFACE
    );
    assert_ne!(
        s.theme_for(other).palette().background,
        iced::Color::TRANSPARENT
    );
    assert_eq!(s.title_for(other), "Song · Band");
    assert_eq!(s.title_for(id), "Mini player · Song · Band");
    s.language = Language::Spanish;
    assert_eq!(s.title_for(id), "Minirreproductor · Song · Band");
}

#[test]
fn mini_ring_uses_the_filtered_hero_cover_of_the_current_song() {
    use crate::mini_player::MINI_COVER_PX;
    let mut s = test_state();
    let mut t = mk_track("cover1", "T", "A");
    t.thumbnail_url = Some("https://example.invalid/cover1.jpg".into());
    s.catalog.remove(&t.id);
    s.queue.push(t.clone());
    // Closed: no downscale work at all.
    let _ = s.mini_cover_task();
    assert!(s.mini_cover_loading.is_none());
    let _ = s.update(Message::OpenMiniPlayer);
    let hero = s.hero_art_for(&t).unwrap();
    let px = MINI_COVER_PX as usize;
    let _ = s.update(Message::MiniCoverReady {
        url: hero.clone(),
        rgba: Some(vec![200; px * px * 4]),
    });
    assert_eq!(
        s.mini_cover.as_ref().map(|(u, _)| u.as_str()),
        Some(hero.as_str())
    );
    // Already decoded for this song: nothing new starts.
    let _ = s.mini_cover_task();
    assert!(s.mini_cover_loading.is_none());
    let id = s.mini.unwrap().id;
    let _ = s.view_for(id);
    // A failed decode keeps the last cover and clears the in-flight mark.
    s.mini_cover_loading = Some("other".into());
    let _ = s.update(Message::MiniCoverReady {
        url: "other".into(),
        rgba: None,
    });
    assert!(s.mini_cover_loading.is_none());
    assert!(s.mini_cover.is_some());
}

#[test]
fn mini_wheel_centers_the_current_line_and_glides_between_slots() {
    use crate::mini_player::{wheel_frame, wheel_layout, MINI_LYRICS_H};
    let visible = [
        "first light",
        "second wave",
        "third bell",
        "fourth gate",
        "fifth door",
    ];
    let center = MINI_LYRICS_H / 2.0;
    // Mid-song: the current line sits on the picker's center band.
    let b = wheel_layout(&visible, &[], Some(2));
    let cur = b.iter().find(|l| l.bold).unwrap();
    assert_eq!(cur.index, 2);
    assert!((cur.top + cur.height / 2.0 - center).abs() < 0.5);
    // Neighbors fade with distance, in index order, above and below.
    let alpha = |i: usize| b.iter().find(|l| l.index == i).unwrap().alpha;
    assert!(alpha(1) < 1.0 && alpha(0) < alpha(1));
    assert!(b.windows(2).all(|w| w[0].top < w[1].top));
    // The first line of a song stays inside the ticker padding.
    let start = wheel_layout(&visible, &[], Some(0));
    assert!(start.first().unwrap().top >= 16.0 - 0.5);
    // Glide from line 1 to line 2: p = 0 is the old wheel, p = 1 the new.
    let a = wheel_layout(&visible, &[], Some(1));
    let at_start = wheel_frame(&a, &b, 0.0);
    let at_end = wheel_frame(&a, &b, 1.0);
    for la in &a {
        let f = at_start.iter().find(|l| l.index == la.index).unwrap();
        assert!((f.top - la.top).abs() < 0.01 && (f.alpha - la.alpha).abs() < 0.01);
    }
    for lb in &b {
        let f = at_end.iter().find(|l| l.index == lb.index).unwrap();
        assert!((f.top - lb.top).abs() < 0.01 && (f.size - lb.size).abs() < 0.01);
    }
    // The wheel turns up: the new current line rises toward center.
    let mid = wheel_frame(&a, &b, 0.5);
    let rising =
        |frame: &[crate::mini_player::WheelLine]| frame.iter().find(|l| l.index == 2).unwrap().top;
    assert!(rising(&at_start) > rising(&mid) && rising(&mid) > rising(&at_end));
    // A line that rolls out fades away; one that rolls in fades up.
    if let Some(gone) = a.iter().find(|la| b.iter().all(|lb| lb.index != la.index)) {
        let f = at_end.iter().find(|l| l.index == gone.index).unwrap();
        assert!(f.alpha.abs() < 0.01);
    }
    if let Some(new) = b.iter().find(|lb| a.iter().all(|la| la.index != lb.index)) {
        let f = at_start.iter().find(|l| l.index == new.index).unwrap();
        assert!(f.alpha.abs() < 0.01);
    }
    // Before the first verse: a centered block of upcoming lines.
    let before = wheel_layout(&visible, &[], None);
    assert!(before.iter().all(|l| !l.bold));
    let top = before.first().unwrap().top;
    let bottom = before.last().map(|l| l.top + l.height).unwrap();
    assert!(((top + bottom) / 2.0 - center).abs() < 0.5);
}

#[test]
fn mini_ticker_glides_on_a_line_change_and_jumps_otherwise() {
    let mut s = synced_state(1.0);
    let _ = s.update(Message::OpenMiniPlayer);
    if !s.mini.unwrap().lyrics {
        let _ = s.update(Message::MiniToggleLyrics);
    }
    let _ = s.update(Message::NoOp);
    assert_eq!(s.verse_at.as_ref().map(|(_, at)| *at), Some(Some(0)));
    assert!(s.verse_glide.is_none());
    // The song reaches the next line: a glide from 0 to 1 starts.
    s.position_secs = 6.0;
    let _ = s.update(Message::NoOp);
    let g = s.verse_glide.expect("glide");
    assert_eq!((g.from, g.to), (Some(0), Some(1)));
    assert!(s.verse_gliding());
    let id = s.mini.unwrap().id;
    let _ = s.view_for(id);
    // Once the glide has run its course it is dropped.
    s.verse_glide.as_mut().unwrap().started = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(2))
        .unwrap();
    assert!(!s.verse_gliding());
    let _ = s.update(Message::NoOp);
    assert!(s.verse_glide.is_none());
    // Animations off: the line changes without a glide.
    s.animations_enabled = false;
    s.position_secs = 11.0;
    let _ = s.update(Message::NoOp);
    assert!(s.verse_glide.is_none());
    assert_eq!(s.verse_at.as_ref().map(|(_, at)| *at), Some(Some(2)));
    // A new song jumps too (no glide across songs).
    s.animations_enabled = true;
    s.queue = Queue::default();
    s.queue.push(mk_track("m2", "Other", "Band"));
    let _ = s.update(Message::NoOp);
    assert!(s.verse_glide.is_none());
}

#[test]
fn now_playing_lyrics_share_the_mini_player_look_and_glide() {
    use crate::mini_player::verse_style;
    // One scale for every lyrics view: current 16.5 bold white, all
    // others 14 (one away at 72%, further at 50%), blended in between.
    assert_eq!(verse_style(0.0), (16.5, 1.0, true));
    assert_eq!(verse_style(1.0), (14.0, 0.72, false));
    assert_eq!(verse_style(-2.0), (14.0, 0.5, false));
    assert_eq!(verse_style(5.0), (14.0, 0.5, false));
    let (mid, _, bold) = verse_style(0.5);
    assert!(mid < 16.5 && mid > 14.0 && !bold);
    // The drawer tracks the current line like the mini player does,
    // even with the mini player closed.
    let mut s = synced_state(1.0);
    assert!(s.mini.is_none() && s.drawer_open);
    let _ = s.update(Message::NoOp);
    assert_eq!(s.verse_focus("m1", Some(0)), 0.0);
    s.position_secs = 6.0;
    let _ = s.update(Message::NoOp);
    let g = s.verse_glide.expect("drawer glide");
    assert_eq!((g.from, g.to), (Some(0), Some(1)));
    // Mid-glide the focus sits between the two lines.
    s.verse_glide.as_mut().unwrap().started = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_millis(100))
        .unwrap();
    let f = s.verse_focus("m1", Some(1));
    assert!(f > 0.0 && f < 1.0, "focus {f}");
    // Another track's lyrics (Lyrics page) never borrow the glide.
    assert_eq!(s.verse_focus("other", Some(1)), 1.0);
    // Rendering every state still works.
    let _ = s.view();
    let _ = s.lyrics_content("m1", 600.0);
    s.verse_glide = None;
    assert_eq!(s.verse_focus("m1", Some(1)), 1.0);
    // Before the first verse the opening lines read as upcoming.
    assert_eq!(s.verse_focus("m1", None), -1.0);
}

#[test]
fn player_bar_button_toggles_the_mini_player() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    let _ = s.update(Message::ToggleMiniPlayer);
    let id = s.mini.expect("opened").id;
    // Same button again closes it (playback untouched).
    let _ = s.update(Message::ToggleMiniPlayer);
    assert!(s.mini.is_none());
    let _ = s.update(Message::ToggleMiniPlayer);
    assert!(s.mini.is_some_and(|m| m.id != id), "a fresh window");
    // Open from the menu or `ctl mini open` never closes it.
    let _ = s.update(Message::OpenMiniPlayer);
    assert!(s.mini.is_some());
}

#[test]
fn mini_platform_gates_each_workaround_to_its_platform() {
    use crate::mini_player::MiniPlatform::*;
    // Hyprland: hyprctl placement + the Wayland fixes.
    // macOS alone pins the Metal layer's gravity (resize stretch).
    assert!(MacOs.pins_layer_gravity());
    // Windows alone clips the lyrics instead of resizing (DX12 stretch).
    assert!(Windows.clips_lyrics());
    for p in [Hyprland, Wayland, X11, MacOs] {
        assert!(!p.clips_lyrics(), "{p:?}");
    }
    for p in [Hyprland, Wayland, X11, Windows] {
        assert!(!p.pins_layer_gravity(), "{p:?}");
    }
    assert!(Hyprland.hyprland() && Hyprland.grab_leave() && Hyprland.pinned_size_hints());
    assert!(!Hyprland.client_positions());
    // Other Wayland: Wayland fixes, no hyprctl, no client positions.
    assert!(!Wayland.hyprland() && Wayland.grab_leave() && Wayland.pinned_size_hints());
    assert!(!Wayland.client_positions());
    // X11, macOS, Windows: none of the Wayland/Hyprland workarounds.
    for p in [X11, MacOs, Windows] {
        assert!(
            !p.hyprland() && !p.grab_leave() && !p.pinned_size_hints(),
            "{p:?}"
        );
        assert!(p.client_positions(), "{p:?}");
    }
    let detected = crate::mini_player::MiniPlatform::detect();
    #[cfg(target_os = "macos")]
    assert_eq!(detected, MacOs);
    #[cfg(target_os = "windows")]
    assert_eq!(detected, Windows);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    assert!(matches!(detected, Hyprland | Wayland | X11));
}

#[test]
fn mini_drag_from_the_held_press_is_macos_only() {
    use crate::mini_player::MiniPlatform::*;
    assert!(MacOs.appkit_drag());
    for p in [Hyprland, Wayland, X11, Windows] {
        assert!(!p.appkit_drag(), "{p:?}");
    }
}

#[test]
fn mini_drag_on_macos_windows_and_x11_never_holds_the_chips() {
    use crate::mini_player::MiniPlatform;
    for p in [
        MiniPlatform::MacOs,
        MiniPlatform::Windows,
        MiniPlatform::X11,
    ] {
        let mut s = test_state();
        s.queue.push(mk_track("m1", "T", "A"));
        let _ = s.update(Message::OpenMiniPlayer);
        s.mini.as_mut().unwrap().platform = p;
        let _ = s.update(Message::MiniHover(true));
        let _ = s.update(Message::MiniDrag);
        assert!(s.mini.unwrap().drag_hold.is_none(), "{p:?}");
        // The pointer leaving right after the drag hides the chips.
        let _ = s.update(Message::MiniHover(false));
        assert!(!s.mini.unwrap().hovered, "{p:?}");
    }
}

#[test]
fn mini_drag_keeps_the_chips_until_a_real_exit() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    let _ = s.update(Message::OpenMiniPlayer);
    // Wayland only (the compositor's move grab sends the leave).
    s.mini.as_mut().unwrap().platform = crate::mini_player::MiniPlatform::Wayland;
    let _ = s.update(Message::MiniHover(true));
    let _ = s.update(Message::MiniDrag);
    let mini = s.mini.unwrap();
    assert!(mini.hovered && mini.drag_hold.is_some());
    // Wayland: the compositor's move grab sends a leave as the drag
    // starts; the chips stay (the pointer is still on the window).
    let _ = s.update(Message::MiniHover(false));
    assert!(s.mini.unwrap().hovered, "chips survive the grab leave");
    assert!(
        s.mini.unwrap().drag_hold.is_none(),
        "only one leave is held"
    );
    // The next leave is a real one.
    let _ = s.update(Message::MiniHover(true));
    let _ = s.update(Message::MiniHover(false));
    assert!(!s.mini.unwrap().hovered);
    // A leave long after the drag started is real.
    let _ = s.update(Message::MiniHover(true));
    let _ = s.update(Message::MiniDrag);
    let earlier = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(2))
        .unwrap();
    s.mini.as_mut().unwrap().drag_hold = Some(earlier);
    let _ = s.update(Message::MiniHover(false));
    assert!(!s.mini.unwrap().hovered, "a late leave is real");
    // A drag that starts without a hover still shows the chips.
    let _ = s.update(Message::MiniDrag);
    assert!(s.mini.unwrap().hovered);
}

#[test]
fn mini_ticker_long_lines_stay_inside_their_slots() {
    use crate::mini_player::{
        ticker_budget, ticker_content_height, ticker_lines, ticker_neighbor_size, ticker_verse,
    };
    let long = "and every word we never said is drifting down the river \
                past the porch light and the lanterns and the morning";
    let longer = "the kettle sang a tune about the harbor and the gulls, \
                  the ferry bells, the salt upon the window and the long \
                  gray afternoons we spent counting boats beyond the pier";
    let mid = "and every word we never said is drifting down";
    let whole = |text: &str, verse: &str| text.split_whitespace().eq(verse.split_whitespace());
    // A long current verse is never cut: whole, bold, wrapped with
    // its own lines, and it fits the ticker by itself.
    let visible = vec![mid, mid, long, mid, mid];
    let lines = ticker_lines(&visible, &[], Some(2));
    let cur = lines.iter().find(|l| l.2 == 0).unwrap();
    assert!(whole(&cur.0, long), "the verse stays whole");
    assert_eq!(cur.0, ticker_verse(long, None).0, "its own lines");
    assert!(cur.0.contains('\n'));
    assert!(ticker_content_height(std::slice::from_ref(cur)) <= ticker_budget());
    // Neighbors are never dropped: whole, smaller, with the very lines
    // they get as the current verse.
    assert_eq!(lines.len(), 5);
    for (text, size, d, _) in lines.iter().filter(|l| l.2 != 0) {
        let i = (2 + d) as usize;
        assert_eq!(*size, ticker_neighbor_size(*d));
        assert!(whole(text, visible[i]), "{d}: {text}");
        assert_eq!(*text, ticker_verse(visible[i], None).0, "{d}");
    }
    // A much longer verse gets smaller, still whole, and still has its
    // neighbors around it.
    let visible = vec![long, long, longer, long, long];
    let lines = ticker_lines(&visible, &[], Some(2));
    let cur = lines.iter().find(|l| l.2 == 0).unwrap();
    assert!(whole(&cur.0, longer), "the verse stays whole");
    assert!(cur.1 < 21.0);
    assert!(ticker_content_height(std::slice::from_ref(cur)) <= ticker_budget());
    assert_eq!(lines.len(), 5);
    // A short current verse keeps the full size.
    let visible = vec![long, long, long, "short", long];
    let lines = ticker_lines(&visible, &[], Some(3));
    let cur = lines.iter().find(|l| l.2 == 0).unwrap();
    assert_eq!((cur.0.as_str(), cur.1), ("short", 21.0));
    // Before the first verse: upcoming lines only, never panics.
    let before = ticker_lines(&visible, &[], None);
    assert_eq!(before.len(), 3);
    assert!(before.iter().all(|l| l.2 > 0));
    // Rendering long lines never panics (synced and plain).
    let mut s = synced_state(6.0);
    let mut entry = s.lyrics_cache[&("m1".to_string(), LyricsProvider::Lrclib)].clone();
    for l in entry.synced.iter_mut() {
        if !l.text.is_empty() {
            l.text = long.into();
        }
    }
    s.lyrics_cache
        .insert(("m1".into(), LyricsProvider::Lrclib), entry.clone());
    let _ = s.update(Message::OpenMiniPlayer);
    let id = s.mini.unwrap().id;
    if !s.mini.unwrap().lyrics {
        let _ = s.update(Message::MiniToggleLyrics);
    }
    for pos in [0.0, 6.0, 60.0] {
        s.position_secs = pos;
        let _ = s.view_for(id);
    }
    entry.synced.clear();
    entry.plain = format!("{long}\n{long}");
    s.lyrics_cache
        .insert(("m1".into(), LyricsProvider::Lrclib), entry);
    let _ = s.view_for(id);
}

#[test]
fn mini_player_always_opens_centered_on_the_main_window() {
    use crate::mini_player::{mini_open_position, mini_window_settings, MiniPlatform};
    let mini = iced::Size::new(380.0, 112.0);
    let main_at = Some(iced::Point::new(100.0, 50.0));
    let main = Some(iced::Size::new(1280.0, 720.0));
    for p in [
        MiniPlatform::X11,
        MiniPlatform::MacOs,
        MiniPlatform::Windows,
    ] {
        assert_eq!(
            mini_open_position(main_at, main, mini, p),
            Some(iced::Point::new(550.0, 354.0))
        );
    }
    // Wayland clients cannot place windows (Hyprland goes via hyprctl).
    assert_eq!(
        mini_open_position(main_at, main, mini, MiniPlatform::Hyprland),
        None
    );
    assert_eq!(
        mini_open_position(main_at, main, mini, MiniPlatform::Wayland),
        None
    );
    // Main window not placed yet: the platform's fallback spot.
    assert_eq!(
        mini_open_position(None, main, mini, MiniPlatform::X11),
        None
    );
    assert!(matches!(
        mini_window_settings(mini, None, MiniPlatform::X11).position,
        iced::window::Position::SpecificWith(_)
    ));
    assert!(matches!(
        mini_window_settings(mini, Some(iced::Point::new(5.0, 6.0)), MiniPlatform::X11).position,
        iced::window::Position::Specific(p) if p == iced::Point::new(5.0, 6.0)
    ));
    // Moving the mini does not change where the next open lands.
    let mut s = test_state();
    s.main_pos = main_at;
    s.window = main;
    let _ = s.update(Message::OpenMiniPlayer);
    let _ = s.update(Message::MiniMoved(iced::Point::new(800.0, 50.0)));
    assert_eq!(s.mini_pos, Some(iced::Point::new(800.0, 50.0)));
    let _ = s.update(Message::MiniRestore);
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(again.mini_pos, None, "never persisted");
}

#[test]
fn closing_mini_window_draws_nothing_until_it_is_gone() {
    let mut s = test_state();
    s.main_window = Some(iced::window::Id::unique());
    let _ = s.update(Message::OpenMiniPlayer);
    let mini = s.mini.unwrap().id;
    let _ = s.update(Message::MiniRestore);
    // Closed but not unmapped yet: blank, not the main view squeezed in.
    assert_eq!(s.mini_closing.map(|(id, _)| id), Some(mini));
    let main = s.main_window.unwrap();
    let _ = s.update(Message::WindowClosed(mini));
    assert_eq!(s.mini_closing, None);
    assert_eq!(s.main_window, Some(main), "the main window stays");
}

#[test]
fn mini_player_closes_the_main_window_and_open_brings_it_back() {
    let mut s = test_state();
    let main = iced::window::Id::unique();
    s.main_window = Some(main);
    s.window = Some(iced::Size::new(1000.0, 700.0));
    let _ = s.update(Message::OpenMiniPlayer);
    assert!(s.mini.is_some());
    assert!(s.main_closed);
    assert_eq!(s.main_window, None);
    // The main window's own close event does not quit: the mini player
    // stays up and the app keeps running.
    let _ = s.update(Message::MainMaximized(true));
    let _ = s.update(Message::WindowClosed(main));
    assert!(s.mini.is_some());
    // Open: the mini player closes, a new main window opens.
    let _ = s.update(Message::MiniRestore);
    assert!(s.mini.is_none());
    assert!(!s.main_closed);
    assert!(s.main_window.is_some_and(|id| id != main));
    assert!(s.main_maximized, "reopens maximized like it was");
    // Close puts the main window back too (never windowless: a Dock
    // click could not bring it back).
    let _ = s.update(Message::OpenMiniPlayer);
    assert!(s.main_closed);
    let _ = s.update(Message::MiniClose);
    assert!(s.mini.is_none());
    assert!(!s.main_closed && s.main_window.is_some());
    // So does the mini window closed from outside (compositor, Alt+F4).
    let _ = s.update(Message::OpenMiniPlayer);
    let mini = s.mini.unwrap().id;
    let _ = s.update(Message::WindowClosed(mini));
    assert!(s.mini.is_none());
    assert!(!s.main_closed && s.main_window.is_some());
    // A second launch (or `ctl show`) shows it with the mini still up.
    let _ = s.update(Message::OpenMiniPlayer);
    let _ = s.update(Message::ShowMainWindow);
    assert!(s.mini.is_some());
    assert!(!s.main_closed && s.main_window.is_some());
    // Showing a visible main window only focuses it (no new window).
    let shown = s.main_window;
    let _ = s.update(Message::ShowMainWindow);
    assert_eq!(s.main_window, shown);
}

#[test]
fn windows_mini_player_hides_the_main_window_and_close_keeps_it_minimized() {
    use crate::mini_player::MiniPlatform;
    let mut s = test_state();
    let main = iced::window::Id::unique();
    s.main_window = Some(main);
    s.window = Some(iced::Size::new(1000.0, 700.0));
    let _ = s.open_mini_player_on(MiniPlatform::Windows);
    assert!(s.mini.is_some());
    // Hidden, not closed: the same window stays, out of reach.
    assert!(s.main_hidden && !s.main_closed);
    assert_eq!(s.main_window, Some(main));
    // Close: only the mini player goes; the main window comes back
    // minimized (no new window).
    let _ = s.update(Message::MiniClose);
    assert!(s.mini.is_none());
    assert!(!s.main_hidden && !s.main_closed);
    assert_eq!(s.main_window, Some(main));
    // Open: the same window comes back shown and focused.
    let _ = s.open_mini_player_on(MiniPlatform::Windows);
    assert!(s.main_hidden);
    let _ = s.update(Message::MiniRestore);
    assert!(s.mini.is_none() && !s.main_hidden);
    assert_eq!(s.main_window, Some(main));
    // Closed from outside (Alt+F4): back minimized, like Close.
    let _ = s.open_mini_player_on(MiniPlatform::Windows);
    let mini = s.mini.unwrap().id;
    let _ = s.update(Message::WindowClosed(mini));
    assert!(s.mini.is_none() && !s.main_hidden);
    // A second launch (or `ctl show`) shows it, the mini stays up.
    let _ = s.open_mini_player_on(MiniPlatform::Windows);
    let _ = s.update(Message::ShowMainWindow);
    assert!(s.mini.is_some() && !s.main_hidden);
}

#[test]
fn mini_player_open_and_close_leave_fullscreen() {
    let mut s = test_state();
    s.main_window = Some(iced::window::Id::unique());
    s.window = Some(iced::Size::new(1000.0, 700.0));
    s.drawer_open = true;
    let _ = s.set_np_fullscreen(true);
    // The fullscreen window reports the screen size.
    let _ = s.update(Message::WindowResized(iced::Size::new(1920.0, 1080.0)));
    let _ = s.update(Message::OpenMiniPlayer);
    assert!(s.main_closed);
    let settings = s.reopen_settings();
    assert!(!settings.fullscreen);
    assert_eq!(
        settings.size,
        iced::Size::new(1000.0, 700.0),
        "windowed size kept"
    );
    // Open: back windowed, the fullscreen layout gone with it.
    let _ = s.update(Message::MiniRestore);
    assert!(!s.np_fullscreen && !s.np_window_full);
    assert_eq!(s.np_fs_anim, 0.0);
    // Close does the same.
    let _ = s.set_np_fullscreen(true);
    s.np_fs_anim = 1.0;
    let _ = s.update(Message::OpenMiniPlayer);
    let _ = s.update(Message::MiniClose);
    assert!(!s.np_fullscreen && !s.np_window_full);
    assert_eq!(s.np_fs_anim, 0.0);
}

#[test]
fn mpris_raise_reopens_the_main_window() {
    let mut s = test_state();
    s.main_window = Some(iced::window::Id::unique());
    let _ = s.update(Message::OpenMiniPlayer);
    assert!(s.main_closed);
    let _ = s.apply_player_command(yutu_desktop::PlayerCommand::Raise);
    assert!(!s.main_closed && s.main_window.is_some());
}

#[test]
fn mini_player_first_open_centers_on_the_main_window() {
    // Pure math: the mini rect's center is the main rect's center.
    let at = crate::mini_player::centered_on(
        iced::Point::new(100.0, 50.0),
        iced::Size::new(1280.0, 720.0),
        iced::Size::new(380.0, 112.0),
    );
    assert_eq!(at, iced::Point::new(550.0, 354.0));
    // Main window moves are tracked for it.
    let mut s = test_state();
    assert_eq!(s.main_pos, None);
    let _ = s.update(Message::MainMoved(iced::Point::new(40.0, 30.0)));
    assert_eq!(s.main_pos, Some(iced::Point::new(40.0, 30.0)));
}

#[cfg(target_os = "linux")]
#[test]
fn mini_window_has_its_own_app_id() {
    // One id: the window's app id is the class the Hyprland helper skips.
    assert_eq!(
        crate::mini_player::MINI_APP_ID,
        yutu_desktop::hyprland::MINI_CLASS
    );
    let mini = crate::mini_player::mini_window_settings(
        iced::Size::new(380.0, 112.0),
        None,
        crate::mini_player::MiniPlatform::Hyprland,
    );
    assert_eq!(mini.platform_specific.application_id, "yutu-mux-mini");
    assert_eq!(
        window_settings().platform_specific.application_id,
        "yutu-mux"
    );
}

#[test]
fn player_bar_shows_the_mini_player_button_in_every_layout() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    for w in [400.0, 700.0, 1280.0] {
        let _ = s.update(Message::WindowResized(iced::Size::new(w, 800.0)));
        let _ = s.player_view();
        let _ = s.update(Message::OpenMiniPlayer);
        let _ = s.player_view();
        let _ = s.update(Message::MiniClose);
    }
}

/// Headless mini player screenshots (collapsed, hovered, lyrics open)
/// with a fake cover glow, written next to the layout snapshots. The
/// window background is transparent, so the PNGs keep alpha. Run with
/// `cargo test -p yutu-ui --lib mini_player_snapshots -- --ignored`.
#[test]
#[ignore]
fn mini_player_snapshots() {
    let dir = std::env::var("YUTU_SNAPSHOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/layout-snapshots")
        });
    std::fs::create_dir_all(&dir).unwrap();
    use crate::mini_player::MiniPlatform;
    for (name, hovered, lyrics, platform) in [
        ("mini-collapsed", false, false, MiniPlatform::Hyprland),
        ("mini-hovered", true, false, MiniPlatform::Hyprland),
        ("mini-lyrics", true, true, MiniPlatform::Hyprland),
        ("mini-long-lyrics", false, true, MiniPlatform::Hyprland),
        ("mini-plain-lyrics", false, true, MiniPlatform::Hyprland),
        ("mini-very-long-verse", false, true, MiniPlatform::Hyprland),
        // Windows: opaque window, the capsule alone, inline Open/Close.
        ("mini-windows", true, false, MiniPlatform::Windows),
        ("mini-windows-lyrics", true, true, MiniPlatform::Windows),
        // A third of the way through a wheel glide to the next line.
        ("mini-wheel-glide", false, true, MiniPlatform::Hyprland),
        // Japanese verses with romaji under each (the option on).
        ("mini-romaji", false, true, MiniPlatform::Hyprland),
    ] {
        let mut s = synced_state(6.0);
        let mut t = mk_track("pip1", "Paper Lanterns", "Mara Vell");
        t.thumbnail_url = Some("https://example.invalid/m1.jpg".into());
        s.queue = Queue::default();
        s.queue.push(t.clone());
        let url = s.hero_art_for(&t).unwrap();
        fake_backdrop(&mut s, url);
        let verses = if name == "mini-very-long-verse" {
            [
                "We left the porch light burning for the ones who never came back home",
                "for the ones who find their way across the water in the dark of night",
                "Paper lanterns on the water, every one a little wish we could not keep, \
                 every one a name we whispered to the tide before the bells began to ring \
                 and the harbor lights went out across the bay",
                "carry everything we could not say before the river took the words away",
                "Hold the river, hold it steady, hold it till the morning pulls us in",
                "till the morning pulls us in",
            ]
        } else if name == "mini-romaji" {
            [
                "夜に駆ける",
                "沈むように溶けてゆくように",
                "二人だけの空が広がる夜に",
                "Oh yeah",
                "僕はずっと君を待っていた",
                "夢ならばどれほどよかったでしょう",
            ]
        } else if name == "mini-long-lyrics" || name == "mini-plain-lyrics" {
            [
                "We left the porch light burning for the ones who never came back home",
                "for the ones who find their way across the water in the dark of night",
                "Paper lanterns on the water, every one a little wish we could not keep",
                "carry everything we could not say before the river took the words away",
                "Hold the river, hold it steady, hold it till the morning pulls us in",
                "till the morning pulls us in",
            ]
        } else {
            [
                "We left the porch light burning",
                "for the ones who find their way",
                "Paper lanterns on the water",
                "carry everything we could not say",
                "Hold the river, hold it steady",
                "till the morning pulls us in",
            ]
        };
        s.lyrics_cache.insert(
            ("pip1".into(), LyricsProvider::Lrclib),
            yutu_core::LyricsResult {
                plain: String::new(),
                synced: verses
                    .iter()
                    .enumerate()
                    .map(|(i, v)| yutu_core::LyricLine {
                        start_ms: 50_000 + i as u64 * 8_000,
                        text: (*v).into(),
                        ..Default::default()
                    })
                    .collect(),
                instrumental: false,
            },
        );
        // Unsynced: the whole text, wrapped, scrollable.
        if name == "mini-plain-lyrics" {
            let plain = verses.join("\n") + "\n\n" + &verses.join("\n");
            s.lyrics_cache.insert(
                ("pip1".into(), LyricsProvider::Lrclib),
                yutu_core::LyricsResult {
                    plain,
                    synced: Vec::new(),
                    instrumental: false,
                },
            );
        }
        if name == "mini-romaji" {
            for (v, r) in verses.iter().zip([
                Some("yoru ni kakeru"),
                Some("shizumu you ni toketeyuku you ni"),
                Some("futari dake no sora ga hirogaru yoru ni"),
                None,
                Some("boku wa zutto kimi o matteita"),
                Some("yume naraba dorehodo yokatta deshou"),
            ]) {
                s.romaji_lines.insert((*v).into(), r.map(Into::into));
            }
            s.lyrics_romaji = true;
        }
        // A third of the way in, on the third verse.
        s.position_secs = 67.0;
        let _ = s.update(Message::OpenMiniPlayer);
        let id = s.mini.unwrap().id;
        s.mini.as_mut().unwrap().platform = platform;
        if hovered {
            let _ = s.update(Message::MiniHover(true));
        }
        if lyrics != s.mini.unwrap().lyrics {
            let _ = s.update(Message::MiniToggleLyrics);
        }
        // Stills show the settled wheel, not the glide's first frame.
        s.verse_glide = None;
        if name == "mini-wheel-glide" {
            s.verse_glide = Some(crate::mini_player::TickerGlide {
                from: Some(1),
                to: Some(2),
                started: std::time::Instant::now()
                    .checked_sub(std::time::Duration::from_millis(90))
                    .unwrap(),
            });
        }
        let settings = iced::Settings {
            fonts: crate::fonts::bundled_fonts(),
            default_font: crate::fonts::body_font(),
            ..iced::Settings::default()
        };
        let theme = s.theme_for(id);
        let size = crate::mini_player::mini_content_size(lyrics, platform);
        let mut sim = iced_test::Simulator::with_size(settings, size, s.view_for(id));
        let snap = sim.snapshot(&theme).unwrap();
        for f in std::fs::read_dir(&dir).unwrap().flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            if n.starts_with(&format!("{name}-")) || n == format!("{name}.png") {
                let _ = std::fs::remove_file(f.path());
            }
        }
        snap.matches_image(dir.join(format!("{name}.png"))).unwrap();
    }
}

/// Send one control command through `update`, return its JSON reply.
pub(crate) fn control_call(s: &mut AppState, words: &str) -> Result<serde_json::Value, String> {
    let args: Vec<String> = words.split_whitespace().map(String::from).collect();
    let command = yutu_core::control::parse_command(&args)?;
    let (tx, mut rx) = futures::channel::oneshot::channel();
    let _ = s.update(Message::Control(ControlCall {
        command,
        reply: ReplySlot::new(tx),
    }));
    match rx.try_recv() {
        Ok(Some(ControlReply::Json(r))) => r,
        Ok(Some(ControlReply::Screenshot { .. })) => Err("unexpected screenshot".into()),
        _ => Err("no reply".into()),
    }
}

#[test]
fn control_state_and_navigation_go_through_messages() {
    let mut s = test_state();
    let st = control_call(&mut s, "state").unwrap();
    assert_eq!(st["route"], "home");
    assert_eq!(st["busy"], false);
    let r = control_call(&mut s, "nav history").unwrap();
    assert_eq!(r["route"], "history");
    assert_eq!(s.route, Route::History);
    control_call(&mut s, "nav back").unwrap();
    assert_eq!(s.route, Route::Home);
    // `nav settings` opens the Settings dialog (no page any more).
    let r = control_call(&mut s, "nav settings").unwrap();
    assert_eq!(r["settings_open"], true);
    assert_eq!(s.route, Route::Home);
    assert!(control_call(&mut s, "nav nowhere").is_err());
}

#[test]
fn control_queue_commands_respect_contracts() {
    let mut s = test_state();
    for i in 0..3 {
        s.queue
            .push(mk_track(&format!("t{i}"), &format!("Song {i}"), "A"));
    }
    s.queue.jump_to(0);
    let q = control_call(&mut s, "queue").unwrap();
    assert_eq!(q["items"].as_array().unwrap().len(), 3);
    assert_eq!(q["index"], 0);
    // Out-of-range jumps are refused, not clamped.
    assert!(control_call(&mut s, "jump 9").is_err());
    // Set-style shuffle/repeat land on the requested value.
    control_call(&mut s, "shuffle on").unwrap();
    assert!(s.queue.shuffle);
    control_call(&mut s, "shuffle on").unwrap();
    assert!(s.queue.shuffle, "set-on twice must not toggle back");
    control_call(&mut s, "repeat one").unwrap();
    assert_eq!(s.queue.repeat, yutu_player::RepeatMode::One);
    control_call(&mut s, "repeat off").unwrap();
    assert_eq!(s.queue.repeat, yutu_player::RepeatMode::Off);
    control_call(&mut s, "volume 0.25").unwrap();
    assert!((s.volume - 0.25).abs() < 1e-6);
}

#[test]
fn control_play_result_needs_a_result() {
    let mut s = test_state();
    assert!(control_call(&mut s, "play-result 0").is_err());
    let p = control_call(&mut s, "playlists").unwrap();
    assert_eq!(p[0]["id"], AppState::FAVORITES_ID);
}

#[test]
fn control_mini_commands_drive_the_mini_player() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    assert_eq!(
        control_call(&mut s, "state").unwrap()["mini"]["open"],
        false
    );
    assert!(control_call(&mut s, "mini lyrics on").is_err(), "closed");
    assert!(control_call(&mut s, "mini screenshot").is_err(), "closed");
    control_call(&mut s, "mini").unwrap();
    assert!(s.mini.is_some());
    control_call(&mut s, "mini lyrics on").unwrap();
    assert!(s.mini.unwrap().lyrics);
    // Already on: no toggle back off.
    control_call(&mut s, "mini lyrics on").unwrap();
    assert!(s.mini.unwrap().lyrics);
    let st = control_call(&mut s, "state").unwrap();
    assert_eq!(st["mini"]["open"], true);
    assert_eq!(st["mini"]["lyrics"], true);
    control_call(&mut s, "mini").unwrap();
    assert!(s.mini.is_none());
    control_call(&mut s, "mini open").unwrap();
    control_call(&mut s, "mini restore").unwrap();
    assert!(s.mini.is_none());
}

/// Borrowed playlist heads mirror the library order (Favorites, then
/// user playlists) with each list's own count and stored first row.
#[test]
fn playlist_heads_follow_library_order() {
    let mut s = test_state();
    let row = |id: &str| mk_track(id, id, "A");
    s.user_playlists = vec![
        Playlist {
            id: "u1".into(),
            title: "Road".into(),
            tracks: vec![row("x1"), row("x2")],
        },
        Playlist {
            id: "u2".into(),
            title: "Empty".into(),
            tracks: Vec::new(),
        },
    ];
    let heads = s.playlist_heads();
    let ids: Vec<&str> = heads.iter().map(|h| h.id).collect();
    assert_eq!(ids, vec!["__favorites", "u1", "u2"]);
    assert_eq!((heads[1].title, heads[1].len), ("Road", 2));
    assert_eq!(heads[1].first.map(|t| t.id.as_str()), Some("x1"));
    assert_eq!((heads[2].len, heads[2].first.is_none()), (0, true));
    // Lookups clone only the asked playlist.
    assert_eq!(s.find_playlist("u1").map(|p| p.tracks.len()), Some(2));
    assert!(s.find_playlist("nope").is_none());
}

/// Japanese synced fixture: one Japanese verse, one English verse.
fn japanese_lyrics_state() -> AppState {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    s.queue.push(mk_track("m1", "T", "A"));
    s.lyrics_cache.insert(
        ("m1".into(), LyricsProvider::Lrclib),
        yutu_core::LyricsResult {
            plain: String::new(),
            synced: vec![
                yutu_core::LyricLine {
                    start_ms: 0,
                    text: "君の名は".into(),
                    ..Default::default()
                },
                yutu_core::LyricLine {
                    start_ms: 5000,
                    text: "Oh yeah".into(),
                    ..Default::default()
                },
            ],
            instrumental: false,
        },
    );
    // What the analyzer computes when lyrics land (no dictionary in
    // unit tests): English lines map to no romaji.
    s.romaji_lines
        .insert("君の名は".into(), Some("kimi no na wa".into()));
    s.romaji_lines.insert("Oh yeah".into(), None);
    s
}

#[test]
fn romaji_shows_only_while_the_option_is_on() {
    let mut s = japanese_lyrics_state();
    assert!(s.lyrics_shown_japanese("m1"));
    assert_eq!(s.romaji_line("君の名は"), None, "off by default");
    let _ = s.update(Message::SetLyricsRomaji(true));
    assert_eq!(s.romaji_line("君の名は"), Some("kimi no na wa"));
    assert_eq!(s.romaji_line(" 君の名は "), Some("kimi no na wa"));
    assert_eq!(s.romaji_line("Oh yeah"), None, "English lines get none");
    let _ = s.update(Message::SetLyricsRomaji(false));
    assert_eq!(s.romaji_line("君の名は"), None);
}

#[test]
fn romaji_line_renders_under_the_verse() {
    let mut s = japanese_lyrics_state();
    let _ = s.update(Message::Navigate(Route::Lyrics("m1".into())));
    let size = iced::Size::new(1280.0, 800.0);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    assert!(sim.find("君の名は").is_ok());
    assert!(sim.find("kimi no na wa").is_err(), "hidden while off");
    drop(sim);
    let _ = s.update(Message::SetLyricsRomaji(true));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    assert!(sim.find("君の名は").is_ok(), "the original stays");
    assert!(sim.find("kimi no na wa").is_ok());
}

#[test]
fn romaji_switch_survives_restart() {
    let s = test_state();
    let path = s.library_path.clone();
    let mut s = s;
    let _ = s.update(Message::SetLyricsRomaji(true));
    let (s2, _) = AppState::with_library_path(path.clone());
    assert!(s2.lyrics_romaji);
    let mut s2 = s2;
    let _ = s2.update(Message::SetLyricsRomaji(false));
    let (s3, _) = AppState::with_library_path(path);
    assert!(!s3.lyrics_romaji);
}

#[test]
fn non_japanese_lyrics_have_no_romaji_toggle() {
    let mut s = japanese_lyrics_state();
    s.lyrics_cache.insert(
        ("m1".into(), LyricsProvider::Lrclib),
        yutu_core::LyricsResult {
            plain: "我爱你\nhello".into(),
            synced: vec![],
            instrumental: false,
        },
    );
    assert!(
        !s.lyrics_shown_japanese("m1"),
        "kanji alone reads as Chinese"
    );
}

#[test]
fn romaji_rows_estimate_taller() {
    let s0 = test_state();
    let plain = s0.lyric_row_h("abcdefghij", None, 0, 600.0);
    let with = s0.lyric_row_h("abcdefghij", Some("abcdefghijkl"), 0, 600.0);
    assert!(with > plain + 10.0, "{with} vs {plain}");
    // The follow math reads romaji only while the option is on.
    let mut s = japanese_lyrics_state();
    let off = s.lyric_center_y("m1", 1).unwrap();
    let _ = s.update(Message::SetLyricsRomaji(true));
    let on = s.lyric_center_y("m1", 1).unwrap();
    assert!(on > off, "romaji under verse 0 pushes verse 1 down");
}

#[cfg(feature = "romaji")]
#[test]
fn enabling_romaji_starts_setup_once() {
    let mut s = test_state();
    let _ = s.update(Message::SetLyricsRomaji(true));
    assert_eq!(s.romaji_setup, RomajiSetup::Preparing);
    // A failure keeps the switch on and shows the retry note.
    let _ = s.update(Message::RomajiReady(Err("offline".into())));
    assert!(s.lyrics_romaji);
    assert_eq!(s.romaji_setup, RomajiSetup::Failed);
    // Flipping it back on retries.
    let _ = s.update(Message::SetLyricsRomaji(false));
    let _ = s.update(Message::SetLyricsRomaji(true));
    assert_eq!(s.romaji_setup, RomajiSetup::Preparing);
}

#[cfg(feature = "romaji")]
#[test]
fn romaji_dictionary_opens_only_for_japanese_lyrics() {
    let s = test_state();
    let path = s.library_path.clone();
    let mut s = s;
    let _ = s.update(Message::SetLyricsRomaji(true));
    let _ = s.update(Message::RomajiReady(Ok(Vec::new())));
    // A restart with the option on starts nothing at boot.
    let (mut s, _) = AppState::with_library_path(path);
    assert!(s.lyrics_romaji);
    let _ = s.update(Message::NoOp);
    assert_eq!(s.romaji_setup, RomajiSetup::Idle, "no job at boot");
    // English lyrics queue nothing.
    let english = yutu_core::LyricsResult {
        plain: "Oh yeah".into(),
        synced: vec![],
        instrumental: false,
    };
    s.cache_lyrics("en".into(), english, LyricsProvider::Lrclib);
    let _ = s.update(Message::NoOp);
    assert_eq!(s.romaji_setup, RomajiSetup::Idle);
    // Japanese lyrics start one job with their lines, deduped.
    let japanese = yutu_core::LyricsResult {
        plain: "君の名は\n君の名は\nOh yeah".into(),
        synced: vec![],
        instrumental: false,
    };
    s.cache_lyrics("jp".into(), japanese, LyricsProvider::Lrclib);
    assert_eq!(
        s.romaji_queue,
        vec!["君の名は".to_string(), "Oh yeah".to_string()]
    );
    let _ = s.update(Message::NoOp);
    assert_eq!(s.romaji_setup, RomajiSetup::Preparing);
    assert!(s.romaji_queue.is_empty(), "the job took the lines");
    let _ = s.update(Message::RomajiReady(Ok(vec![
        ("君の名は".into(), Some("kimi no na wa".into())),
        ("Oh yeah".into(), None),
    ])));
    assert_eq!(s.romaji_setup, RomajiSetup::Idle);
    assert_eq!(s.romaji_line("君の名は"), Some("kimi no na wa"));
    // Known lines never queue again.
    s.romanize_cached("jp", LyricsProvider::Lrclib);
    assert!(s.romaji_queue.is_empty());
}

#[cfg(feature = "mpv")]
#[test]
fn video_buffers_only_after_the_first_video_pick() {
    use crate::video_view::VideoMsg;
    let mut s = japanese_lyrics_state();
    s.drawer_open = true;
    let song = s.queue.current().unwrap().id.clone();
    let _ = s.update(Message::Video(VideoMsg::Found(
        song.clone(),
        Some(yutu_core::video_version::VideoVersion {
            song_id: song.clone(),
            video_id: "dQw4w9WgXcQ".into(),
            segments: Vec::new(),
            source: yutu_core::video_version::VersionSource::Server,
        }),
    )));
    let _ = s.update(Message::NoOp);
    assert!(s.video.resolving.is_none(), "the Song face buffers nothing");
    assert!(s.video.player.is_none(), "no engine before a Video pick");
    // The first pick starts the stream.
    let _ = s.update(Message::Video(VideoMsg::Show(true)));
    assert!(s
        .video
        .resolving
        .as_ref()
        .is_some_and(|(id, _)| *id == song));
    assert!(s.video.picked.contains(&song));
    // Back on the Song face, a picked song keeps buffering (instant
    // switch next time).
    let _ = s.update(Message::Video(VideoMsg::Show(false)));
    s.video.resolving = None;
    let _ = s.update(Message::NoOp);
    assert!(s
        .video
        .resolving
        .as_ref()
        .is_some_and(|(id, _)| *id == song));
}

#[test]
fn mini_ticker_fits_romaji_under_each_verse() {
    use crate::mini_player::{
        ticker_budget, ticker_content_height, ticker_lines, wheel_frame, wheel_layout,
        MINI_LYRICS_H,
    };
    let visible = [
        "夜に駆ける",
        "沈むように",
        "溶けてゆくように",
        "Oh yeah",
        "僕は君を",
    ];
    let romaji = [
        Some("yoru ni kakeru"),
        Some("shizumu you ni"),
        Some("toketeyuku you ni"),
        None,
        Some("boku wa kimi o"),
    ];
    let plain = ticker_lines(&visible, &[], Some(2));
    let lines = ticker_lines(&visible, &romaji, Some(2));
    let cur = lines.iter().find(|l| l.2 == 0).unwrap();
    assert_eq!(cur.0, "溶けてゆくように", "the verse stays whole");
    assert_eq!(cur.3.as_deref(), Some("toketeyuku you ni"));
    assert!(ticker_content_height(std::slice::from_ref(cur)) <= ticker_budget());
    assert_eq!(lines.len(), plain.len(), "every neighbor stays");
    // English neighbors get no second line.
    assert!(lines
        .iter()
        .filter(|l| l.0 == "Oh yeah")
        .all(|l| l.3.is_none()));
    // The wheel slot grows with the romaji and stays centered.
    let with = wheel_layout(&visible, &romaji, Some(2));
    let without = wheel_layout(&visible, &[], Some(2));
    let h = |w: &[crate::mini_player::WheelLine]| w.iter().find(|l| l.bold).unwrap().height;
    assert!(h(&with) > h(&without));
    let c = with.iter().find(|l| l.bold).unwrap();
    assert!((c.top + c.height / 2.0 - MINI_LYRICS_H / 2.0).abs() < 0.5);
    // A glide carries the romaji with its line.
    let a = wheel_layout(&visible, &romaji, Some(1));
    let mid = wheel_frame(&a, &with, 0.5);
    let l1 = mid.iter().find(|l| l.index == 1).unwrap();
    assert_eq!(l1.romaji.as_deref(), Some("shizumu you ni"));
}

/// Album page fixture: a searched album whose live tracklist carries
/// the album cover, one song already known from search as a music
/// video (video-frame art, no count).
fn album_page_state() -> AppState {
    let mut s = test_state();
    s.page_albums.push(Album {
        id: "MPREporf".into(),
        title: "Porfiado".into(),
        artist: "El Cuarteto de Nos".into(),
        year: Some(2012),
        thumbnail_url: Some("https://example.invalid/cover=w60-h60".into()),
    });
    let mut video = mk_track("al2", "Cuando sea grande", "El Cuarteto de Nos");
    video.thumbnail_url = Some("https://i.ytimg.com/vi/al2/frame.jpg".into());
    video.is_video = true;
    s.catalog.insert("al2".into(), video);
    let live: Vec<Track> = ["al1", "al2", "al3"]
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut t = mk_track(id, &format!("Song {i}"), "El Cuarteto de Nos");
            t.album = Some("Porfiado".into());
            t.plays = Some(format!("{}M plays", i + 1));
            t.thumbnail_url = Some("https://example.invalid/cover=w60-h60".into());
            t.thumbnail_large_url = Some("https://example.invalid/cover=w544-h544".into());
            t
        })
        .collect();
    let _ = s.update(Message::OpenAlbum("MPREporf".into()));
    let _ = s.update(Message::AlbumLiveLoaded {
        album_id: "MPREporf".into(),
        result: Ok(live),
    });
    s
}

#[test]
fn album_tracklist_art_wins_and_counts_survive_later_fetches() {
    let mut s = album_page_state();
    // The music-video copy adopts the album cover (rows, queue, and
    // player all read catalog art) and gains its count.
    let known = s.find_track("al2").unwrap();
    assert_eq!(
        known.thumbnail_url.as_deref(),
        Some("https://example.invalid/cover=w60-h60")
    );
    assert_eq!(known.plays.as_deref(), Some("2M plays"));
    // A later count-less, art-less fetch (radio rows) never erases
    // what the catalog knows.
    let mut bare = mk_track("al1", "Song 0", "El Cuarteto de Nos");
    bare.duration_secs = 0;
    let _ = s.register_tracks_mem(vec![bare]);
    let kept = s.find_track("al1").unwrap();
    assert_eq!(kept.plays.as_deref(), Some("1M plays"));
    assert!(kept.thumbnail_url.is_some());
    assert_eq!(kept.album.as_deref(), Some("Porfiado"));
    let shown = s.album_display_tracks("MPREporf");
    assert!(shown.iter().all(|t| t.plays.is_some()));
    // The slim album rows render (idle, hovered, live).
    let _ = s.view();
    s.hovered_track = Some(track_hover_key("album", "al1"));
    let _ = s.view();
}

#[test]
fn album_menu_opens_from_page_and_adds_whole_album_to_playlist() {
    let mut s = album_page_state();
    // Not a search hit any more (results moved on): the album page
    // and artist cards still open the menu.
    s.page_albums.clear();
    let _ = s.update(Message::OpenAlbumMenu("MPREporf".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Album("MPREporf".into())));
    let (title, artist, _) = s.album_menu_info("MPREporf");
    assert_eq!(title, "Porfiado");
    assert_eq!(artist, "El Cuarteto de Nos");
    // The menu's entry opens the Add to playlist dialog for the album.
    let _ = s.update(Message::Save(crate::save_to_playlist::SaveMsg::Open(
        crate::save_to_playlist::SaveTarget::Album("MPREporf".into()),
    )));
    assert!(s.coll_menu.is_none());
    assert!(s.save.open.is_some());
    let _ = s.view();
    // One song already in the list: the rest append in album order,
    // the menu stays open for multi-add.
    let _ = s.update(Message::CreatePlaylist("Road".into()));
    let pid = s.user_playlists[0].id.clone();
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: pid.clone(),
        track_id: "al2".into(),
    });
    let _ = s.update(Message::OpenAlbumMenu("MPREporf".into()));
    let _ = s.update(Message::AddAlbumToPlaylist {
        playlist_id: pid.clone(),
        album_id: "MPREporf".into(),
    });
    let ids: Vec<&str> = s.user_playlists[0]
        .tracks
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ids, vec!["al2", "al1", "al3"]);
    assert!(s.album_in_playlist(&pid, &s.album_display_tracks("MPREporf")));
    // The dialog reads Added for it (nothing left to add).
    assert!(s.save_rows().iter().any(|r| r.id == pid && r.has));
    assert!(s.control_save_press(&pid, true).is_err());
    let _ = s.view();
    // Again: nothing doubles.
    let _ = s.update(Message::AddAlbumToPlaylist {
        playlist_id: pid.clone(),
        album_id: "MPREporf".into(),
    });
    assert_eq!(s.user_playlists[0].tracks.len(), 3);
    // Favorites maps to likes.
    let _ = s.update(Message::AddAlbumToPlaylist {
        playlist_id: AppState::FAVORITES_ID.into(),
        album_id: "MPREporf".into(),
    });
    assert!(["al1", "al2", "al3"].iter().all(|id| s.liked.contains(*id)));
}

#[test]
fn queue_album_appends_without_hijacking_playback() {
    let mut s = album_page_state();
    s.queue.push(mk_track("v1", "Live", "A"));
    s.queue.jump_to(0);
    let _ = s.update(Message::QueueAlbum("MPREporf".into()));
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("v1"));
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["v1", "al1", "al2", "al3"]);
}

#[test]
fn slash_focuses_search_without_leaving_the_page() {
    let mut s = test_state();
    s.route = Route::History;
    let back = s.nav_back.len();
    let _ = s.update(Message::FocusSearch);
    assert_eq!(s.route, Route::History);
    assert_eq!(s.nav_back.len(), back);
}

#[test]
fn queue_list_expands_anchored_on_the_live_song() {
    let mut s = test_state();
    s.queue = Queue::default();
    for i in 0..10 {
        s.queue.push(mk_track(&format!("q{i}"), "Song", "Band"));
    }
    let pitch = QUEUE_ROW_H + DIVIDER_PX;
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    assert!(s.queue_list_visible() && s.queue_list_shown);
    // Unpin + cursor away: the panel collapses to the rail.
    let _ = s.update(Message::ToggleRightPin);
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 400.0)));
    s.right_w = s.right_target();
    assert!(s.queue_scroll_restore().is_none());
    assert!(!s.queue_list_shown);
    // The user scrolled the list earlier: expanding ignores that and
    // puts the live song second, like the rail.
    s.scroll_offsets.insert("queue", 420.0);
    s.queue.jump_to(5);
    let _ = s.update(Message::CursorMoved(iced::Point::new(1270.0, 400.0)));
    s.right_w = s.right_target();
    assert!(s.queue_scroll_restore().is_some());
    assert!(s.queue_scroll_restore().is_none(), "rising edge only");
    assert_eq!(s.scroll_offsets.get("queue").copied(), Some(4.0 * pitch));
    // Still-rail widths (mid-glide below the cutoff) never scroll.
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 400.0)));
    s.right_w = QUEUE_RAIL_CUTOFF_W - 1.0;
    assert!(s.queue_scroll_restore().is_none());
    // Live song heads the queue: the list opens at the top.
    s.queue.jump_to(0);
    s.right_w = QUEUE_RAIL_CUTOFF_W;
    assert!(s.queue_scroll_restore().is_none());
    assert_eq!(s.scroll_offsets.get("queue").copied(), Some(0.0));
    // Second song: still the top row above it.
    s.right_w = QUEUE_RAIL_CUTOFF_W - 1.0;
    let _ = s.queue_scroll_restore();
    s.queue.jump_to(1);
    s.right_w = QUEUE_RAIL_CUTOFF_W;
    assert!(s.queue_scroll_restore().is_none());
    assert_eq!(s.queue_anchor_y(), 0.0);
    s.queue.jump_to(9);
    assert_eq!(s.queue_anchor_y(), 8.0 * pitch);
}

#[test]
fn verse_breaks_fit_every_size_and_keep_the_words() {
    let long = "and every word we never said is drifting down the river \
                past the porch light and the lanterns and the morning";
    let w = 300.0;
    let broken = verse_breaks(long, w, 21.0, bold_font());
    assert!(broken.contains('\n'), "a long verse breaks: {broken}");
    assert!(
        broken.split_whitespace().eq(long.split_whitespace()),
        "breaks only add newlines"
    );
    // Each row still fits one line at the break style and every
    // smaller or lighter one, so no row ever wraps again mid-glide.
    for row in broken.lines() {
        for size in [12.0, 14.0, 16.5, 18.0, 21.0] {
            for font in [body_font(), bold_font()] {
                let one = iced::widget::text::LineHeight::default()
                    .to_absolute(iced::Pixels(size))
                    .0;
                let h = wrapped_height(row, w, size, font);
                assert!(h <= one + 0.5, "{row:?} wraps at {size}px");
            }
        }
    }
    // A verse that fits comes back as is.
    assert_eq!(verse_breaks(" short ", w, 21.0, bold_font()), "short");
}

#[test]
fn lyric_rows_keep_their_line_breaks_at_every_distance() {
    let long = "and every word we never said is drifting down the river \
                past the porch light and the lanterns and the morning";
    let col_w = 360.0;
    let s = test_state();
    let broken = s.lyric_verse_lines(long, col_w);
    let rows = broken.lines().count();
    assert!(rows > 1);
    // Row height counts the same rows at every distance: only the
    // line height scales, so heights shrink monotonically.
    let h: Vec<f32> = (0..4)
        .map(|d| s.lyric_row_h(long, None, d, col_w))
        .collect();
    assert!(h.windows(2).all(|w| w[0] >= w[1]), "{h:?}");
    let pad = LYRIC_BTN_PAD;
    let ratio = (h[0] - pad) / (h[2] - pad);
    assert!((ratio - 16.5 / 14.0).abs() < 0.01, "{ratio}");
}

#[test]
fn mini_wheel_keeps_the_incoming_verse_lines_through_the_glide() {
    use crate::mini_player::{wheel_frame, wheel_layout};
    let long = "and every word we never said is drifting down the river";
    let visible = ["first light", long, "third bell", "fourth gate"];
    let a = wheel_layout(&visible, &[], Some(0));
    let b = wheel_layout(&visible, &[], Some(1));
    let target = b.iter().find(|l| l.bold).unwrap().text.clone();
    assert!(target.contains('\n'), "pre-broken: {target}");
    // Every frame draws the incoming verse with the same rows, from
    // the first frame on (no one-line phase, no reflow while it grows).
    for step in 0..=10 {
        let f = wheel_frame(&a, &b, step as f32 / 10.0);
        let l = f.iter().find(|l| l.index == 1).unwrap();
        assert_eq!(l.text, target, "frame {step}");
    }
}

/// A server list mirrored in memory and on disk (sync-state tests).
#[cfg(feature = "innertube")]
fn seed_server_list(s: &mut AppState, id: &str, title: &str) {
    let tracks = vec![mk_track("m1", "Song", "Someone")];
    LibraryStore::open(&s.library_path)
        .unwrap()
        .sync_server_playlist(id, title, &tracks)
        .unwrap();
    s.user_playlists.push(yutu_core::Playlist {
        id: id.into(),
        title: title.into(),
        tracks,
    });
}

#[cfg(feature = "innertube")]
#[test]
fn sign_in_over_a_local_library_asks_first() {
    let mut s = sign_in_ready();
    s.like_id("m1");
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let _ = s.update(Message::SignInWithGoogle);
    // Nothing opens or clears until the user picks.
    let prompt = s.pending_import_choice.clone().unwrap();
    assert_eq!((prompt.favorites, prompt.playlists), (1, 1));
    assert!(!s.sign_in_open && !s.login_busy);
    assert!(s.modal_open());
    // Esc cancels: the library stays exactly as it was.
    let _ = s.update(Message::CloseContext);
    assert!(s.pending_import_choice.is_none());
    assert!(s.liked.contains("m1"));
    assert_eq!(s.user_playlists.len(), 1);
    assert!(!s.sign_in_open);
}

/// Pick `choice` in the library dialog, then let the window sign in.
#[cfg(feature = "innertube")]
fn sign_in_with_choice(s: &mut AppState, choice: ImportChoice) {
    use yutu_core::sign_in_window::Outcome;
    let _ = s.update(Message::SignInWithGoogle);
    let _ = s.update(Message::ImportChoice(choice));
    assert!(s.pending_import_choice.is_none());
    assert!(s.sign_in_open, "the pick opens the window");
    let _ = s.update(Message::SignInWindowClosed(Outcome::Signed(
        "SID=a; SAPISID=b".into(),
    )));
}

#[cfg(feature = "innertube")]
#[test]
fn cancelled_sign_in_after_a_pick_clears_nothing() {
    use yutu_core::sign_in_window::Outcome;
    let mut s = sign_in_ready();
    s.like_id("m1");
    s.persist_like("m1", true);
    let _ = s.update(Message::SignInWithGoogle);
    let _ = s.update(Message::ImportChoice(ImportChoice::StartFresh));
    let _ = s.update(Message::SignInWindowClosed(Outcome::Cancelled));
    assert!(s.liked.contains("m1"));
    assert!(s.sign_in_choice.is_none(), "the pick dies with the window");
    assert!(LibraryStore::open(&s.library_path)
        .unwrap()
        .liked_ids()
        .unwrap()
        .contains(&"m1".to_string()));
}

#[cfg(feature = "innertube")]
#[test]
fn start_fresh_clears_library_and_stale_pushes_then_imports() {
    let mut s = sign_in_ready();
    s.like_id("m1");
    s.persist_like("m1", true);
    seed_server_list(&mut s, "PLold1", "Old");
    let store = LibraryStore::open(&s.library_path).unwrap();
    // The live failure: queued unlikes and real list deletes replayed
    // against the new sign-in.
    store
        .record_pending("unlike", None, Some("m9"), None)
        .unwrap();
    store
        .record_pending("delete", Some("PLold1"), None, None)
        .unwrap();
    // A list the user once stopped syncing (its copy dies with the
    // reset): the fresh import must bring it back.
    seed_server_list(&mut s, "PLstopped1", "Rave");
    let _ = s.update(Message::StopPlaylistSync("PLstopped1".into()));
    sign_in_with_choice(&mut s, ImportChoice::StartFresh);
    assert!(s.liked.is_empty() && s.liked_order.is_empty());
    assert!(s.user_playlists.is_empty());
    assert!(!s.import_keep_local);
    assert!(s.import_active, "the import starts right after the reset");
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert!(store.pending_ops().unwrap().is_empty());
    assert!(store.liked_ids().unwrap().is_empty());
    assert!(store.user_playlists().unwrap().is_empty());
    assert!(store.unsynced_playlists().unwrap().is_empty());
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::SignIn,
        result: Ok(staged(vec![], vec![], vec![("PLstopped1", "Rave")])),
    });
    // The header passes the skip filter: its fetch is under way.
    assert_eq!(
        s.import_total, 1,
        "a stopped list comes back on a fresh start"
    );
}

#[cfg(feature = "innertube")]
#[test]
fn keep_playlists_turns_lists_missing_from_the_account_into_local_copies() {
    let mut s = sign_in_ready();
    s.like_id("m1");
    seed_server_list(&mut s, "PLgone", "Gone");
    seed_server_list(&mut s, "PLkept", "Kept");
    let _ = s.update(Message::CreatePlaylist("Mine".into()));
    LibraryStore::open(&s.library_path)
        .unwrap()
        .record_pending("remove", Some("PLkept"), Some("m1"), None)
        .unwrap();
    sign_in_with_choice(&mut s, ImportChoice::KeepPlaylists);
    assert!(s.import_keep_local);
    assert!(s.liked.is_empty(), "favorites come from the account");
    assert_eq!(s.user_playlists.len(), 3);
    assert!(LibraryStore::open(&s.library_path)
        .unwrap()
        .pending_ops()
        .unwrap()
        .is_empty());
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::SignIn,
        result: Ok(staged(vec![], vec![], vec![("PLkept", "Kept")])),
    });
    assert!(!s.import_keep_local, "the pick is consumed by this run");
    // Still on the account: stays synced. Gone from it: kept locally.
    assert_eq!(
        s.playlist_sync_state("PLkept"),
        Some(PlaylistSyncState::Synced)
    );
    let gone = s.user_playlists.iter().find(|p| p.title == "Gone").unwrap();
    assert_eq!(
        s.playlist_sync_state(&gone.id),
        Some(PlaylistSyncState::Local)
    );
    assert_eq!(gone.tracks.len(), 1);
    let mine = s.user_playlists.iter().find(|p| p.title == "Mine").unwrap();
    assert_eq!(
        s.playlist_sync_state(&mine.id),
        Some(PlaylistSyncState::Local)
    );
    // Disk agrees (restarts keep the copy).
    let stored = LibraryStore::open(&s.library_path)
        .unwrap()
        .user_playlists()
        .unwrap();
    assert!(stored.iter().any(|p| p.title == "Gone" && p.id == gone.id));
}

#[cfg(feature = "innertube")]
#[test]
fn fresh_sign_in_with_nothing_local_still_drops_stale_pushes() {
    use yutu_core::sign_in_window::Outcome;
    let mut s = sign_in_ready();
    LibraryStore::open(&s.library_path)
        .unwrap()
        .record_pending("delete", Some("PLreal"), None, None)
        .unwrap();
    let _ = s.update(Message::SignInWithGoogle);
    assert!(s.pending_import_choice.is_none(), "nothing to ask about");
    assert!(s.sign_in_open);
    let _ = s.update(Message::SignInWindowClosed(Outcome::Signed(
        "SID=a; SAPISID=b".into(),
    )));
    assert!(s.import_active);
    assert!(LibraryStore::open(&s.library_path)
        .unwrap()
        .pending_ops()
        .unwrap()
        .is_empty());
}

#[cfg(feature = "innertube")]
#[test]
fn ctl_sign_in_answers_the_library_choice() {
    let mut s = sign_in_ready();
    s.like_id("m1");
    control_call(&mut s, "sign-in keep").unwrap();
    assert!(s.pending_import_choice.is_none());
    assert!(s.sign_in_open);
    assert_eq!(s.sign_in_choice, Some(ImportChoice::KeepPlaylists));
}

#[cfg(feature = "innertube")]
#[test]
fn deleting_a_stopped_copy_forgets_its_record_and_pushes() {
    let mut s = test_state();
    seed_server_list(&mut s, "PLserver1", "Road");
    let _ = s.update(Message::StopPlaylistSync("PLserver1".into()));
    let local = s.user_playlists[0].id.clone();
    LibraryStore::open(&s.library_path)
        .unwrap()
        .record_pending("create", Some(&local), None, Some("Road"))
        .unwrap();
    let _ = s.update(Message::DeletePlaylist(local.clone()));
    assert!(s.user_playlists.is_empty());
    assert!(!s.unsynced_playlists.contains("PLserver1"));
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert!(store.unsynced_playlists().unwrap().is_empty());
    assert!(store.pending_ops().unwrap().is_empty(), "nothing replays");
    // The next sync imports the server list again.
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(staged(vec![], vec![], vec![("PLserver1", "Road")])),
    });
    assert_eq!(s.import_total, 1);
}

#[cfg(feature = "innertube")]
#[test]
fn an_uploaded_copy_carries_its_stopped_sync_record() {
    let mut s = test_state();
    seed_server_list(&mut s, "PLserver1", "Road");
    let _ = s.update(Message::StopPlaylistSync("PLserver1".into()));
    let local = s.user_playlists[0].id.clone();
    let _ = s.update(Message::ServerPlaylistCreated {
        local_id: local,
        title: "Road".into(),
        seeded: vec!["m1".into()],
        result: Ok("PLuploaded1".into()),
    });
    // Still skipped while the uploaded copy lives...
    assert!(s.unsynced_playlists.contains("PLserver1"));
    // ...and freed once it is deleted.
    let _ = s.update(Message::DeletePlaylist("PLuploaded1".into()));
    assert!(!s.unsynced_playlists.contains("PLserver1"));
    assert!(LibraryStore::open(&s.library_path)
        .unwrap()
        .unsynced_playlists()
        .unwrap()
        .is_empty());
}

#[cfg(feature = "innertube")]
#[test]
fn stop_syncing_keeps_a_local_copy_and_syncs_skip_the_server_list() {
    let mut s = test_state();
    seed_server_list(&mut s, "PLserver1", "Road");
    s.go(Route::PlaylistDetail("PLserver1".into()));
    let _ = s.update(Message::StopPlaylistSync("PLserver1".into()));
    let copy = s.user_playlists.iter().find(|p| p.title == "Road").unwrap();
    let local = copy.id.clone();
    assert_ne!(local, "PLserver1");
    assert_eq!(copy.tracks.len(), 1);
    assert_eq!(
        s.playlist_sync_state(&local),
        Some(PlaylistSyncState::Local)
    );
    // The open page follows the list (no dead route).
    assert_eq!(s.route, Route::PlaylistDetail(local.clone()));
    assert!(s.unsynced_playlists.contains("PLserver1"));
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(store.unsynced_playlists().unwrap(), vec!["PLserver1"]);
    // A later sync never pulls the server list back as a twin.
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::Sync,
        result: Ok(staged(
            vec![],
            vec![],
            vec![("PLserver1", "Road"), ("PLother1", "A")],
        )),
    });
    assert_eq!(s.import_total, 1);
    assert!(s.user_playlists.iter().all(|p| p.id != "PLserver1"));
    assert!(s.user_playlists.iter().any(|p| p.id == local));
    // Restarts remember the skip list.
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.unsynced_playlists.contains("PLserver1"));
    // Stopping a local list is a no-op.
    let before = s.user_playlists.clone();
    let _ = s.update(Message::StopPlaylistSync(local));
    assert_eq!(s.user_playlists, before);
}

#[cfg(feature = "innertube")]
#[test]
fn upload_state_clears_when_the_create_replies() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Mine".into()));
    let id = s.user_playlists[0].id.clone();
    s.uploading_playlists.insert(id.clone());
    assert_eq!(
        s.playlist_sync_state(&id),
        Some(PlaylistSyncState::Uploading)
    );
    // Uploading lists never upload twice.
    let _ = s.update(Message::UploadPlaylist(id.clone()));
    assert_eq!(s.uploading_playlists.len(), 1);
    let _ = s.update(Message::ServerPlaylistCreated {
        local_id: id.clone(),
        title: "Mine".into(),
        seeded: vec![],
        result: Err("offline".into()),
    });
    assert!(s.uploading_playlists.is_empty());
    assert_eq!(s.playlist_sync_state(&id), Some(PlaylistSyncState::Local));
    let _ = s.update(Message::ServerPlaylistCreated {
        local_id: id.clone(),
        title: "Mine".into(),
        seeded: vec![],
        result: Ok("PLcreated1".into()),
    });
    assert_eq!(
        s.playlist_sync_state("PLcreated1"),
        Some(PlaylistSyncState::Synced)
    );
    // Favorites syncs as likes, never as a list.
    assert_eq!(s.playlist_sync_state(AppState::FAVORITES_ID), None);
}

#[cfg(feature = "innertube")]
#[test]
fn replay_skips_rows_that_would_push_nothing() {
    let mut s = test_state();
    let _ = s.update(Message::CreatePlaylist("Mine".into()));
    let shell = s.user_playlists[0].id.clone();
    let op = |op: &str, pid: Option<&str>, tid: Option<&str>, title: Option<&str>| {
        yutu_core::PendingOp {
            op: op.into(),
            playlist_id: pid.map(String::from),
            track_id: tid.map(String::from),
            title: title.map(String::from),
        }
    };
    assert!(s.replayable(&op("unlike", None, Some("m1"), None)));
    assert!(s.replayable(&op("remove", Some("PLremote1"), Some("m1"), None)));
    assert!(s.replayable(&op("create", Some(&shell), None, Some("Mine"))));
    // Local shells never take list edits; gone shells never create.
    assert!(!s.replayable(&op("add", Some(&shell), Some("m1"), None)));
    assert!(!s.replayable(&op("create", Some("u999"), None, Some("Gone"))));
    assert!(!s.replayable(&op("rename", Some("PLremote1"), None, Some("T"))));
    assert!(!s.replayable(&op("bogus", None, None, None)));
}

#[cfg(feature = "innertube")]
#[test]
fn control_playlist_sync_reports_state_and_refuses_honestly() {
    let mut s = test_state();
    seed_server_list(&mut s, "PLserver1", "Road");
    let _ = s.update(Message::CreatePlaylist("Mine".into()));
    let local = s.user_playlists[1].id.clone();
    let lists = control_call(&mut s, "playlists").unwrap();
    let sync_of = |lists: &serde_json::Value, id: &str| {
        lists
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .map(|p| p["sync"].clone())
    };
    assert_eq!(sync_of(&lists, "PLserver1").unwrap(), "synced");
    assert_eq!(sync_of(&lists, &local).unwrap(), "local");
    s.cookie_logged_in = false;
    s.logged_in = false;
    assert!(control_call(&mut s, &format!("playlist-sync {local} upload")).is_err());
    assert!(control_call(&mut s, &format!("playlist-sync {local} stop")).is_err());
    assert!(control_call(&mut s, "playlist-sync nope stop").is_err());
    control_call(&mut s, "playlist-sync PLserver1 stop").unwrap();
    assert!(s.unsynced_playlists.contains("PLserver1"));
}

#[test]
fn mini_wheel_verses_keep_their_lines_highlighted_or_not() {
    use crate::mini_player::{ticker_verse, wheel_frame, wheel_layout};
    let long = "and every word we never said is drifting down the river";
    let other = "past the porch light and the lanterns and the morning";
    let visible = ["first light", long, other, "fourth gate", long];
    // Each verse is drawn with the lines it gets as the current one,
    // in every wheel and every glide frame: only its size changes, no
    // word moves to another line.
    for at in 0..visible.len() - 1 {
        let a = wheel_layout(&visible, &[], Some(at));
        let b = wheel_layout(&visible, &[], Some(at + 1));
        for step in 0..=10 {
            for l in wheel_frame(&a, &b, step as f32 / 10.0) {
                assert_eq!(
                    l.text,
                    ticker_verse(visible[l.index], None).0,
                    "{at} {step}"
                );
            }
        }
    }
    assert!(ticker_verse(long, None).0.contains('\n'));
}

#[test]
fn mini_wheel_long_verses_fade_their_neighbors_at_the_edges() {
    use crate::mini_player::{wheel_layout, wheel_rows, MINI_LYRICS_H};
    let long = "I am the bread that feeds a starving man upon the street";
    let visible = [long, long, long, long, long];
    let wheel = wheel_layout(&visible, &[], Some(2));
    let rows = wheel_rows(&wheel);
    // The verses before and after a long one still peek in.
    assert!(rows.iter().any(|r| r.index == 1), "previous verse shows");
    assert!(rows.iter().any(|r| r.index == 3), "next verse shows");
    // Rows near the edges fade, more the closer they are; the current
    // verse sits clear of the fade at full opacity.
    for r in &rows {
        assert!(r.top < MINI_LYRICS_H && r.top + r.size * 1.3 > 0.0);
        if r.index == 2 {
            assert!((r.alpha - 1.0).abs() < 0.01, "{r:?}");
        }
    }
    let edge = rows
        .iter()
        .filter(|r| r.index == 1)
        .min_by(|a, b| a.top.total_cmp(&b.top))
        .unwrap();
    let inner = rows
        .iter()
        .filter(|r| r.index == 1)
        .max_by(|a, b| a.top.total_cmp(&b.top))
        .unwrap();
    assert!(edge.top < inner.top && edge.alpha < inner.alpha);
    assert!(rows.iter().all(|r| r.alpha <= 1.0 && r.alpha > 0.0));
    // At a song's first verse the wheel sits on the top padding (inside
    // the fade zone): the current verse still shows at full strength.
    let start = wheel_rows(&wheel_layout(&visible, &[], Some(0)));
    assert!(start
        .iter()
        .filter(|r| r.index == 0)
        .all(|r| (r.alpha - 1.0).abs() < 0.01));
    // ...while what spills past the bottom trails off.
    let last = start.iter().max_by(|a, b| a.top.total_cmp(&b.top)).unwrap();
    assert!(last.index > 0 && last.alpha < 0.5, "{last:?}");
    // Before the first verse the next line to sing reads clearly too.
    let before = wheel_rows(&wheel_layout(&visible, &[], None));
    let first = before
        .iter()
        .min_by(|a, b| a.top.total_cmp(&b.top))
        .unwrap();
    assert!(
        first.index == 0 && (first.alpha - 0.72).abs() < 0.01,
        "{first:?}"
    );
    // Rows are ordered top to bottom and never overlap.
    let mut sorted = rows.clone();
    sorted.sort_by(|a, b| a.top.total_cmp(&b.top));
    assert!(sorted
        .windows(2)
        .all(|w| w[0].top + w[0].size * 1.2 <= w[1].top + 0.5));
}

/// Theme guard: views name colors through `tk()` tokens, never raw
/// literals, so every theme reaches every pixel. Allowed: the palette
/// conversion (`to_color`) and named `const` colors in `theme.rs` (art
/// overlays) and `mini_player.rs` (the pill's fixed art palette).
#[test]
fn views_use_theme_tokens_not_raw_colors() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let raw = [
        "Color::from_rgb",
        "Color::from_rgba",
        "Color::WHITE",
        "Color::BLACK",
    ];
    let mut bad = Vec::new();
    for entry in std::fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name == "app_tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let mut in_tokens = false;
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start();
            if name == "theme.rs" && t.starts_with("pub(crate) const DARK: Tokens") {
                in_tokens = true;
            }
            let named_const = (name == "theme.rs" || name == "mini_player.rs")
                && (t.starts_with("const ") || t.starts_with("pub(crate) const "));
            // The one palette-to-iced conversion (`to_color`).
            let converter = name == "theme.rs" && t.starts_with("iced::Color::from_rgba8(c.r");
            if !in_tokens && !named_const && !converter && raw.iter().any(|r| line.contains(r)) {
                bad.push(format!("{name}:{}: {}", i + 1, t));
            }
            if in_tokens && t == "};" {
                in_tokens = false;
            }
        }
    }
    assert!(
        bad.is_empty(),
        "raw colors outside the theme:\n{}",
        bad.join("\n")
    );
}

/// Test state with its own data folder, so a themes folder written by a
/// theme test never leaks into other tests.
fn theme_test_state() -> (AppState, std::path::PathBuf) {
    let n = TEST_DB_SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("yutu-theme-test-{}-{}", std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut s, _) =
        AppState::with_library_path(dir.join("library.db").to_string_lossy().into_owned());
    s.language = Language::English;
    s.update_checking = false;
    (s, dir)
}

/// A Better Lyrics store list of `n` themes.
fn store_themes(n: usize) -> Vec<yutu_core::better_lyrics_theme::StoreTheme> {
    (0..n)
        .map(|i| yutu_core::better_lyrics_theme::StoreTheme {
            id: format!("theme-{i}"),
            title: format!("Lyrics theme {i}"),
            creators: "Author".into(),
            image: None,
        })
        .collect()
}

/// [`theme_test_state`] with Settings open on a list of the theme grid.
fn theme_grid_state(list: crate::ThemeList) -> (AppState, std::path::PathBuf) {
    let (mut s, dir) = theme_test_state();
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
    let _ = s.update(Message::ThemeGrid(crate::ThemeGridMsg::List(list)));
    (s, dir)
}

/// `n` museum skins, numbered from `from`.
fn museum_page(from: usize, n: usize, end: bool) -> yutu_core::skin_museum::MuseumPage {
    yutu_core::skin_museum::MuseumPage {
        skins: (from..from + n)
            .map(|i| yutu_core::skin_museum::MuseumSkin {
                md5: format!("{i:032x}"),
                name: format!("Skin {i}"),
            })
            .collect(),
        taken: n,
        end,
    }
}

#[test]
fn better_lyrics_list_loads_searches_and_retries() {
    use crate::{StoreThemeMsg as M, ThemeGridMsg as G};
    // Opening the list asks for it, and says so meanwhile.
    let (mut s, dir) = theme_grid_state(crate::ThemeList::BetterLyrics);
    assert!(s.theme_store.loading);
    let _ = s.theme_settings();
    // A failure waits for the button.
    let _ = s.update(Message::StoreTheme(M::Listed(Err("down".into()))));
    assert!(s.theme_store.failed && !s.theme_store.loading);
    let _ = s.theme_settings();
    let _ = s.update(Message::ThemeGrid(G::Retry));
    assert!(s.theme_store.loading && !s.theme_store.failed);
    let _ = s.update(Message::StoreTheme(M::Listed(Ok(store_themes(30)))));
    let (names, more) = s.theme_card_names();
    assert!(names.len() < 30 && more);
    let _ = s.update(Message::ThemeGrid(G::More));
    assert!(s.theme_card_names().0.len() > names.len());
    // Titles and authors are searched here.
    let _ = s.update(Message::ThemeGrid(G::Query("theme 29 author".into())));
    assert_eq!(
        s.theme_card_names(),
        (vec!["Lyrics theme 29".to_string()], false)
    );
    let _ = s.update(Message::ThemeGrid(G::Query("nothing like it".into())));
    assert!(s.theme_card_names().0.is_empty());
    let _ = s.theme_settings();
    // The list stays for the session, the rest starts over.
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Close));
    assert_eq!(s.theme_grid.list, crate::ThemeList::Installed);
    assert!(s.theme_grid.query.is_empty());
    assert_eq!(s.theme_store.themes.len(), 30);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn installed_themes_are_searched_and_picked() {
    use crate::ThemeGridMsg as G;
    let (mut s, dir) = theme_grid_state(crate::ThemeList::Installed);
    let all = s.themes.len();
    let (names, more) = s.theme_card_names();
    assert!(names.len() <= all);
    assert_eq!(more, names.len() < all);
    let _ = s.update(Message::ThemeGrid(G::Query("NOR".into())));
    assert_eq!(s.theme_card_names(), (vec!["Nord".to_string()], false));
    assert_eq!(s.theme_card_marked(), None);
    let _ = s.update(Message::ThemeSelected("nord".into()));
    assert_eq!(s.theme_card_marked().as_deref(), Some("Nord"));
    // No request ever leaves for this list.
    assert!(!s.theme_store.loading);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn winamp_skins_page_search_and_drop_stale_answers() {
    use crate::ThemeGridMsg as G;
    let (mut s, dir) = theme_grid_state(crate::ThemeList::Winamp);
    let first = s.museum_seq();
    // Placeholder cards pulse until the list and its pictures arrive.
    assert!(s.theme_grid_pending() && s.skeleton_showing());
    let _ = s.theme_settings();
    let _ = s.update(Message::ThemeGrid(G::Skins(
        first,
        Ok(museum_page(0, 24, false)),
    )));
    let (names, more) = s.theme_card_names();
    assert!(names.len() < 24 && more);
    // "Show more" reveals what is there, then asks for the next page.
    for _ in 0..3 {
        let _ = s.update(Message::ThemeGrid(G::More));
    }
    assert!(!s.theme_card_names().1, "loading: no second button press");
    // A new search makes the page on its way worthless.
    let _ = s.update(Message::ThemeGrid(G::Query("zelda".into())));
    assert_ne!(s.museum_seq(), first);
    let _ = s.update(Message::ThemeGrid(G::Skins(
        first,
        Ok(museum_page(24, 24, false)),
    )));
    assert!(s.theme_card_names().0.is_empty());
    let _ = s.update(Message::ThemeGrid(G::SearchDue(first)));
    let now = s.museum_seq();
    let _ = s.update(Message::ThemeGrid(G::Skins(
        now,
        Ok(museum_page(50, 2, true)),
    )));
    assert_eq!(
        s.theme_card_names(),
        (vec!["Skin 50".to_string(), "Skin 51".to_string()], false)
    );
    let _ = s.theme_settings();
    // A failure keeps what came and offers another try.
    let _ = s.update(Message::ThemeGrid(G::Query("".into())));
    let now = s.museum_seq();
    let _ = s.update(Message::ThemeGrid(G::Skins(now, Err("down".into()))));
    let _ = s.theme_settings();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_museum_skin_is_saved_with_its_picture_and_selected() {
    use crate::theme_grid::{skin_id, SkinFile};
    use crate::ThemeGridMsg as G;
    let (mut s, dir) = theme_grid_state(crate::ThemeList::Winamp);
    let skin = museum_page(7, 1, true).skins.remove(0);
    let file = SkinFile {
        skin: skin.clone(),
        wsz: yutu_core::winamp::fixture_wsz(),
        preview: Some(vec![1, 2, 3]),
    };
    let _ = s.update(Message::ThemeGrid(G::ImportSkin(skin.clone())));
    let _ = s.update(Message::ThemeGrid(G::SkinReady(1, Ok(file))));
    let id = skin_id(&skin);
    assert_eq!(s.theme_pick, id);
    let theme = s.active_theme();
    assert!(theme.warnings.is_empty(), "{:?}", theme.warnings);
    assert_eq!(theme.name, "Skin 7");
    let folder = themes_dir(&s.library_path);
    for name in [theme.skin.as_ref(), theme.preview.as_ref()] {
        assert!(folder.join(name.expect("named in the file")).exists());
    }
    // A broken download says why where the cards are.
    let other = museum_page(8, 1, true).skins.remove(0);
    let _ = s.update(Message::ThemeGrid(G::ImportSkin(other.clone())));
    let _ = s.update(Message::ThemeGrid(G::SkinReady(
        2,
        Ok(SkinFile {
            skin: other,
            wsz: vec![0; 9],
            preview: None,
        }),
    )));
    assert!(s.theme_grid.error.is_some());
    assert_eq!(s.theme_pick, id);
    // Picking it again downloads nothing.
    let _ = s.update(Message::ThemeSelected("dark".into()));
    let _ = s.update(Message::ThemeGrid(G::ImportSkin(skin)));
    assert!(s.theme_store.importing.is_none());
    assert_eq!(s.theme_pick, id);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn follow_system_keeps_the_theme_and_cards_set_one_half() {
    use crate::ThemeGridMsg as G;
    let (mut s, dir) = theme_grid_state(crate::ThemeList::Installed);
    let _ = s.update(Message::ThemeSelected("nord".into()));
    let _ = s.update(Message::ThemeGrid(G::FollowSystem(true)));
    assert_eq!(
        (s.theme_pick.as_str(), s.theme_dark.as_str()),
        (THEME_SYSTEM, "nord")
    );
    assert_eq!(s.active_theme().id, "nord");
    assert_eq!(s.theme_chosen(), "nord");
    assert!(!s.theme_card_names().0.contains(&"Light".to_string()));
    let _ = s.update(Message::ThemeGrid(G::Slot(true)));
    assert_eq!(s.theme_card_marked().as_deref(), Some("Light"));
    let _ = s.theme_settings();
    // An import lands in the half it is made for.
    let _ = s.use_theme("tokyo-night".into());
    assert_eq!(
        (s.theme_pick.as_str(), s.theme_dark.as_str()),
        (THEME_SYSTEM, "tokyo-night")
    );
    let _ = s.update(Message::ThemeGrid(G::FollowSystem(false)));
    assert_eq!(s.theme_pick, "tokyo-night");
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn better_lyrics_import_is_saved_and_selected() {
    use crate::StoreThemeMsg as M;
    use yutu_core::better_lyrics_theme::{AssetFile, Imported};
    let theme = |accent: &str, file: &str| Imported {
        id: "better-lyrics-theme-1".into(),
        toml: format!("name = \"One\"\n[colors]\naccent = \"{accent}\"\n"),
        files: vec![
            AssetFile {
                folder: Some("better-lyrics-theme-1-icons".into()),
                name: "play.svg".into(),
                bytes: vec![4],
            },
            AssetFile {
                folder: None,
                name: file.into(),
                bytes: vec![1, 2, 3],
            },
        ],
    };
    let (mut s, dir) = theme_grid_state(crate::ThemeList::BetterLyrics);
    let themes = themes_dir(&s.library_path);
    let before = s.theme_pick.clone();
    // Two picks: the first one's answer comes too late.
    let _ = s.update(Message::StoreTheme(M::Import("theme-0".into())));
    let _ = s.update(Message::StoreTheme(M::Import("theme-1".into())));
    let _ = s.update(Message::StoreTheme(M::Ready(
        1,
        Ok(theme("#1ED760", "a.ttf")),
    )));
    assert!(s.theme_store.importing.is_some());
    assert_eq!(s.theme_pick, before);
    let _ = s.update(Message::StoreTheme(M::Ready(
        2,
        Ok(theme("#1ED760", "a.ttf")),
    )));
    assert!(s.theme_store.importing.is_none());
    assert_eq!(s.active_theme().id, "better-lyrics-theme-1");
    assert_eq!(std::fs::read(themes.join("a.ttf")).unwrap(), [1, 2, 3]);
    assert!(themes.join("better-lyrics-theme-1-icons/play.svg").exists());
    // Its card is the marked one.
    let _ = s.update(Message::StoreTheme(M::Listed(Ok(store_themes(3)))));
    assert_eq!(s.theme_card_marked().as_deref(), Some("Lyrics theme 1"));
    // A file name that leaves the folder writes nothing.
    let _ = s.update(Message::StoreTheme(M::Import("theme-1".into())));
    let _ = s.update(Message::StoreTheme(M::Ready(
        3,
        Ok(theme("#FFFFFF", "../b.ttf")),
    )));
    assert!(!dir.join("b.ttf").exists());
    assert!(s.status.contains("../b.ttf"), "{}", s.status);
    assert!(
        std::fs::read_to_string(themes.join("better-lyrics-theme-1.toml"))
            .unwrap()
            .contains("#1ED760")
    );
    // A failed import says why and keeps the theme.
    let _ = s.update(Message::StoreTheme(M::Import("theme-1".into())));
    let _ = s.update(Message::StoreTheme(M::Ready(4, Err("nope".into()))));
    assert!(s.status.contains("nope"));
    assert_eq!(s.active_theme().id, "better-lyrics-theme-1");
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_css_file_goes_through_the_better_lyrics_import() {
    let (mut s, dir) = theme_test_state();
    let _ = s.update(Message::ThemeImportPicked(Some(dir.join("Mine.css"))));
    assert!(s.theme_store.importing.is_some());
    let _ = s.update(Message::ThemeImportPicked(Some(dir.join("Mine.RICS"))));
    assert!(s.theme_store.importing.is_some());
    #[cfg(feature = "file-picker")]
    for ext in ["css", "rics"] {
        assert!(THEME_PICKER_EXTENSIONS.contains(&ext));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_lyrics_section_changes_the_lyrics_look() {
    use crate::mini_player::verse_style;
    // The app's own look when the theme says nothing.
    set_tokens(Tokens::DARK);
    assert_eq!(lyric_font(true), bold_font());
    assert_eq!(lyric_font(false), medium_font());
    assert_eq!(lyric_row_spacing(), 40.0);
    let white = tk().text;
    assert_eq!(lyric_color(0.0), white);
    assert_eq!(lyric_color(3.0), white);
    assert_eq!(
        lyric_rest_color(white),
        white.scale_alpha(crate::karaoke::KARAOKE_REST_ALPHA)
    );
    let (s, dir) = styled_state(
        "[lyrics]\nsize = 1.5\nactive_scale = 1.2\nsung_opacity = 0.3\nspacing = 20\n\
         align = \"right\"\nactive_weight = 800\nglide_ms = 900\n\
         active_color = \"#FFEE00\"\ncolor = \"#CCCCCC\"\n",
        &[],
    );
    assert!(
        s.active_theme().warnings.is_empty(),
        "{:?}",
        s.active_theme().warnings
    );
    let (size, alpha, bold) = verse_style(0.0);
    assert!((size - 25.2).abs() < 0.01 && alpha == 1.0 && bold);
    assert_eq!(verse_style(1.0), (21.0, 0.72, false));
    assert_eq!(verse_style(-1.0), (21.0, 0.3, false));
    assert_eq!(verse_style(-4.0), (21.0, 0.3, false));
    assert_eq!(lyric_row_spacing(), 20.0);
    assert_eq!(s.lyrics_align(None), iced::alignment::Horizontal::Right);
    assert_eq!(lyric_font(true).weight, iced::font::Weight::ExtraBold);
    assert_eq!(lyric_color(0.0), iced::Color::from_rgb8(0xFF, 0xEE, 0x00));
    assert_eq!(lyric_color(2.0), iced::Color::from_rgb8(0xCC, 0xCC, 0xCC));
    let glide = crate::mini_player::TickerGlide {
        from: Some(0),
        to: Some(1),
        started: std::time::Instant::now() - std::time::Duration::from_millis(600),
    };
    assert!(glide.running());
    set_tokens(Tokens::DARK);
    assert!(!glide.running());
    let _ = std::fs::remove_dir_all(&dir);
}

fn tok(c: yutu_core::theme::Rgba) -> iced::Color {
    to_color(c)
}

#[test]
fn theme_pick_applies_instantly_and_persists() {
    let (mut s, dir) = theme_test_state();
    assert_eq!(tk(), Tokens::DARK);
    let _ = s.update(Message::ThemeSelected("nord".into()));
    let nord = s.themes.iter().find(|t| t.id == "nord").unwrap().clone();
    assert_eq!(tk().window, tok(nord.palette.window));
    assert_eq!(s.theme().palette().background, tok(nord.palette.window));
    // A fresh launch on the same data folder comes back in Nord.
    set_tokens(Tokens::DARK);
    let (s2, _) =
        AppState::with_library_path(dir.join("library.db").to_string_lossy().into_owned());
    assert_eq!(s2.theme_pick, "nord");
    assert_eq!(tk().window, tok(nord.palette.window));
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_saved_theme_falls_back_to_dark() {
    let (mut s, dir) = theme_test_state();
    s.theme_pick = "deleted-theme".into();
    s.apply_theme();
    assert_eq!(s.active_theme().id, THEME_DEFAULT);
    assert_eq!(tk(), Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn follow_system_tracks_the_os_mode() {
    let (mut s, dir) = theme_test_state();
    let _ = s.update(Message::ThemeSelected(THEME_SYSTEM.into()));
    let _ = s.update(Message::SystemThemeChanged(iced::theme::Mode::Light));
    assert_eq!(s.active_theme().id, "light");
    assert!(tk().light);
    // A mode with no preference keeps the last one.
    let _ = s.update(Message::SystemThemeChanged(iced::theme::Mode::None));
    assert!(tk().light);
    let _ = s.update(Message::ThemeDarkSelected("tokyo-night".into()));
    let _ = s.update(Message::SystemThemeChanged(iced::theme::Mode::Dark));
    assert_eq!(s.active_theme().id, "tokyo-night");
    assert!(!tk().light);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn user_themes_folder_loads_reloads_and_lists_failures() {
    let (mut s, dir) = theme_test_state();
    let themes = themes_dir(&s.library_path);
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(
        themes.join("mint.toml"),
        "name = \"Mint\"\n[colors]\naccent = \"#3EB489\"",
    )
    .unwrap();
    std::fs::write(themes.join("broken.toml"), "[colors]\naccent = \"green\"").unwrap();
    let _ = s.update(Message::ReloadThemes);
    let mint = s
        .themes
        .iter()
        .find(|t| t.id == "mint")
        .expect("user theme");
    assert_eq!(mint.name, "Mint");
    assert_eq!(s.theme_failures.len(), 1);
    assert_eq!(s.theme_failures[0].file, "broken.toml");
    let _ = s.update(Message::ThemeSelected("mint".into()));
    assert_eq!(tk().accent, iced::Color::from_rgb8(0x3E, 0xB4, 0x89));
    // Editing the file shows on the next reload (window focus).
    std::fs::write(
        themes.join("mint.toml"),
        "name = \"Mint\"\n[colors]\naccent = \"#00AA77\"",
    )
    .unwrap();
    let _ = s.update(Message::ReloadThemes);
    assert_eq!(tk().accent, iced::Color::from_rgb8(0x00, 0xAA, 0x77));
    // Deleting the active theme falls back to Dark without a crash.
    std::fs::remove_file(themes.join("mint.toml")).unwrap();
    let _ = s.update(Message::ReloadThemes);
    assert_eq!(tk(), Tokens::DARK);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_import_copies_validated_files_and_selects_them() {
    let (mut s, dir) = theme_test_state();
    let src = dir.join("My Ocean Theme.json");
    std::fs::write(&src, r##"{"base":"dark","colors":{"accent":"#0077FF"}}"##).unwrap();
    let _ = s.update(Message::ThemeImportPicked(Some(src)));
    assert_eq!(s.theme_pick, "my-ocean-theme");
    assert!(themes_dir(&s.library_path)
        .join("my-ocean-theme.json")
        .exists());
    assert_eq!(tk().accent, iced::Color::from_rgb8(0x00, 0x77, 0xFF));
    // A broken file is refused (never copied) with a failure status.
    let bad = dir.join("bad.toml");
    std::fs::write(&bad, "base = \"sepia\"").unwrap();
    let _ = s.update(Message::ThemeImportPicked(Some(bad)));
    assert!(!themes_dir(&s.library_path).join("bad.toml").exists());
    assert!(s.language.is_failure_line(&s.status), "{}", s.status);
    assert_eq!(s.theme_pick, "my-ocean-theme");
    // Cancelling the picker changes nothing.
    let _ = s.update(Message::ThemeImportPicked(None));
    assert_eq!(s.theme_pick, "my-ocean-theme");
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn art_accent_applies_only_for_the_current_cover() {
    let (mut s, dir) = theme_test_state();
    s.animations_enabled = false;
    let blue = yutu_core::theme::Rgba::rgb(0x30, 0x60, 0xFF);
    let _ = s.update(Message::AccentFromArtToggled(true));
    assert!(s.accent_from_art_on());
    s.art_accent_url = Some("cover-a|#0A0A0A".into());
    // A stale result (other cover) is dropped.
    let _ = s.update(Message::ArtAccentReady {
        url: "cover-b|#0A0A0A".into(),
        accent: Some(blue),
    });
    assert_eq!(tk().accent, Tokens::DARK.accent);
    let _ = s.update(Message::ArtAccentReady {
        url: "cover-a|#0A0A0A".into(),
        accent: Some(blue),
    });
    assert_eq!(tk().accent, tok(blue));
    assert_eq!(tk().on_accent, tok(blue.readable_glyph()));
    assert!(s.accent_glide.is_none(), "no glide with animations off");
    // Turning the feature off restores the theme accent.
    let _ = s.update(Message::AccentFromArtToggled(false));
    assert_eq!(tk().accent, Tokens::DARK.accent);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn art_accent_glides_then_settles() {
    let (mut s, dir) = theme_test_state();
    s.animations_enabled = true;
    s.accent_from_art = Some(true);
    s.art_accent_url = Some("cover|#0A0A0A".into());
    let green = yutu_core::theme::Rgba::rgb(0x20, 0xD0, 0x60);
    let _ = s.update(Message::ArtAccentReady {
        url: "cover|#0A0A0A".into(),
        accent: Some(green),
    });
    assert!(s.accent_glide.is_some());
    assert!(s.animating());
    // Halfway through: neither the old red nor the new green.
    let half = std::time::Duration::from_millis((ACCENT_GLIDE_MS / 2.0) as u64);
    s.accent_glide = Some((
        yutu_core::theme::Palette::DARK.accent,
        std::time::Instant::now() - half,
    ));
    let _ = s.update(Message::Animate);
    assert_ne!(tk().accent, Tokens::DARK.accent);
    assert_ne!(tk().accent, tok(green));
    // Past the end: settled on green, glide over.
    let past = std::time::Duration::from_millis(ACCENT_GLIDE_MS as u64 + 50);
    s.accent_glide = Some((
        yutu_core::theme::Palette::DARK.accent,
        std::time::Instant::now() - past,
    ));
    let _ = s.update(Message::Animate);
    assert!(s.accent_glide.is_none());
    assert_eq!(tk().accent, tok(green));
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn logo_follows_the_theme_colors() {
    // Dark keeps the bundled look byte for byte.
    assert_eq!(
        logo_svg(Tokens::DARK.accent, Tokens::DARK.text),
        include_str!("../assets/logo.svg")
    );
    let light = Tokens::from_palette(&yutu_core::theme::Palette::LIGHT, true);
    let svg = logo_svg(light.accent, light.text);
    assert!(svg.contains("#E0002D") && svg.contains("#121214"), "{svg}");
    assert!(!svg.contains("#FFFFFF"), "no white M on light themes");
}

#[test]
fn knobs_get_an_edge_only_on_light_themes() {
    set_tokens(Tokens::DARK);
    assert_eq!(knob_edge_width(), 0.0);
    let s = themed_slider(&iced::Theme::Dark, iced::widget::slider::Status::Active);
    assert_eq!(s.handle.border_width, 0.0);
    set_tokens(Tokens::from_palette(
        &yutu_core::theme::Palette::LIGHT,
        true,
    ));
    assert_eq!(knob_edge_width(), 1.0);
    let s = themed_slider(&iced::Theme::Dark, iced::widget::slider::Status::Active);
    assert_eq!(s.handle.border_width, 1.0);
    assert_eq!(
        s.handle.background,
        iced::Background::Color(iced::Color::WHITE)
    );
    let t = red_toggle(
        &iced::Theme::Dark,
        iced::widget::toggler::Status::Active { is_toggled: true },
    );
    assert_eq!(t.foreground_border_width, 1.0);
    set_tokens(Tokens::DARK);
}

#[test]
fn backdrop_veil_thickens_over_bright_art_only() {
    use yutu_core::theme::{Palette, Rgba};
    let mocha = builtin_themes()
        .into_iter()
        .find(|t| t.id == "catppuccin-mocha")
        .unwrap()
        .palette;
    let pale = Some((Rgba::rgb(0xEE, 0xEA, 0xF2), Rgba::rgb(0xD0, 0xCC, 0xD8)));
    let floor = backdrop_veil_floor(
        pale,
        mocha.text,
        mocha.surface,
        Tokens::DARK.now_playing.backdrop,
    );
    assert!(
        floor > 0.25,
        "pale cover needs more veil than the design's top: {floor}"
    );
    let dim = Some((Rgba::rgb(0x40, 0x20, 0x30), Rgba::rgb(0x10, 0x08, 0x10)));
    assert_eq!(
        backdrop_veil_floor(
            dim,
            mocha.text,
            mocha.surface,
            Tokens::DARK.now_playing.backdrop
        ),
        0.0
    );
    // Light themes guard against the dark areas instead.
    let p = Palette::LIGHT;
    let dark_art = Some((Rgba::rgb(0x60, 0x50, 0x50), Rgba::rgb(0x10, 0x10, 0x10)));
    assert!(
        backdrop_veil_floor(
            dark_art,
            p.text,
            p.surface,
            Tokens::DARK.now_playing.backdrop
        ) > 0.25
    );
    assert_eq!(backdrop_veil_floor(None, p.text, p.surface, 0.7), 0.0);
}

#[test]
fn blur_decode_records_cover_tones() {
    let mut s = test_state();
    let url = "https://example.invalid/tone.jpg".to_string();
    let px = (ART_BLUR_PX * ART_BLUR_PX) as usize;
    let _ = s.update(Message::ArtBlurReady {
        url: url.clone(),
        rgba: Some([250u8, 250, 250, 255].repeat(px)),
    });
    assert!(s.art_blur.contains_key(&url));
    // The lava blobs drift over the glow: the light tone is the
    // brightest of the cover and its (lifted) blobs.
    let lava = &s.art_lava[&url];
    let (light, dark) = s.art_blur_tone[&url];
    assert_eq!(light, lava.brightest());
    assert!(light.luminance() >= yutu_core::theme::Rgba::rgb(250, 250, 250).luminance());
    assert_eq!(dark, yutu_core::theme::Rgba::rgb(250, 250, 250));
}

#[test]
fn cover_glows_drift_on_pages_and_now_playing() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let _ = s.update(Message::CreatePlaylist("Glow".into()));
    let i = s
        .user_playlists
        .iter()
        .position(|p| p.title == "Glow")
        .unwrap();
    let mut t = mk_track("g1", "First", "A");
    t.thumbnail_url = Some("https://example.invalid/lava.jpg".into());
    s.user_playlists[i].tracks = vec![t];
    let pid = s.user_playlists[i].id.clone();
    let _ = s.update(Message::OpenPlaylist(pid));
    assert!(s.page_lava().is_none());
    assert!(!s.lava_running());
    let url = s.page_backdrop_url().unwrap();
    let px = (ART_BLUR_PX * ART_BLUR_PX) as usize;
    let _ = s.update(Message::ArtBlurReady {
        url,
        rgba: Some([30u8, 120, 200, 255].repeat(px)),
    });
    assert!(s.page_lava().is_some());
    assert!(s.lava_running());
    // Scrolled past the band and nothing playing: rests.
    let _ = s.update(Message::Scrolled("body", PAGE_BACKDROP_H + 1.0));
    assert!(!s.lava_running());
}

/// Opener guard: `open::that` blocks until the launched opener exits
/// (a file manager can hold it until its window closes), and update
/// runs on the UI thread, so every launch must be `that_detached`.
#[test]
fn openers_never_block_the_ui_thread() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name == "app_tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for (i, line) in text.lines().enumerate() {
            assert!(
                !line.contains("open::that("),
                "{name}:{}: use open::that_detached",
                i + 1
            );
        }
    }
}

#[test]
fn artist_page_keeps_its_data_and_takes_newer_search_data() {
    let mut s = test_state();
    let queen = |photo: &str, year| SearchResults {
        tracks: vec![],
        albums: vec![Album {
            id: "MPREgh".into(),
            title: "Greatest Hits".into(),
            artist: "Queen".into(),
            year,
            thumbnail_url: None,
        }],
        artists: vec![Artist {
            id: "UCqueen".into(),
            name: "Queen".into(),
            thumbnail_url: Some(photo.into()),
        }],
        playlists: vec![],
        ..Default::default()
    };
    s.search_query = "queen".into();
    let _ = s.update(Message::SearchCompleted {
        query: "queen".into(),
        result: Ok(Box::new(bundle_of(queen("https://a=w60-h60", None)))),
    });
    let _ = s.open_artist("UCqueen".into());
    let photo = s.artist_photo("Queen");
    assert!(photo.is_some());
    // Typing another query (popup open, page stays) lands results for
    // someone else: nothing about the page is lost.
    s.search_query = "ultraspank".into();
    let _ = s.update(Message::SearchCompleted {
        query: "ultraspank".into(),
        result: Ok(Box::new(bundle_of(SearchResults::default()))),
    });
    assert_eq!(s.resolve_artist_name("UCqueen"), "Queen");
    assert_eq!(s.artist_channel_id("UCqueen").as_deref(), Some("UCqueen"));
    assert_eq!(s.artist_albums("Queen").len(), 1);
    s.search_query = "queen".into();
    let _ = s.update(Message::SearchCompleted {
        query: "queen".into(),
        result: Ok(Box::new(bundle_of(queen("https://b=w60-h60", Some(1981))))),
    });
    // Newer data about the open artist shows right away.
    assert_ne!(s.artist_photo("Queen"), photo);
    assert!(s.artist_photo("Queen").is_some_and(|p| p.contains("//b")));
    assert_eq!(s.artist_albums("Queen").len(), 1);
    assert_eq!(s.artist_albums("Queen")[0].year, Some(1981));
}

#[test]
fn skin_import_makes_a_theme_and_a_classic_mini_player() {
    let (mut s, dir) = theme_test_state();
    let src = dir.join("Retro Blue.wsz");
    std::fs::write(&src, yutu_core::winamp::fixture_wsz()).unwrap();
    let _ = s.update(Message::ThemeImportPicked(Some(src)));
    assert_eq!(s.theme_pick, "retro-blue");
    let themes = themes_dir(&s.library_path);
    assert!(themes.join("retro-blue.wsz").exists());
    let toml = std::fs::read_to_string(themes.join("retro-blue.toml")).unwrap();
    assert!(toml.contains("skin = \"retro-blue.wsz\""), "{toml}");
    assert_eq!(s.active_theme().name, "Retro Blue");
    assert!(s.active_theme().warnings.is_empty());
    // The skin's playlist colors drive the app: green text on black.
    assert_eq!(tk().text, iced::Color::from_rgb8(0, 0xFF, 0));
    assert!(s.classic_active());
    // The mini player opens as the classic window, at the skin's size.
    let _ = s.update(Message::OpenMiniPlayer);
    let mini = s.mini.expect("open");
    assert!(mini.classic);
    // The fixture skin has every window: main + EQ + playlist, 2x.
    let tall = 116.0 + 116.0 + yutu_core::winamp::layout::PL_H;
    assert_eq!(s.classic_size(), iced::Size::new(550.0, tall * 2.0));
    let _ = s.update(Message::SkinScaleSelected(1.0));
    assert_eq!(s.classic_size(), iced::Size::new(275.0, tall));
    // Hiding the EQ and playlist windows shrinks it to the main one.
    let _ = s.update(Message::ClassicButton(ClassicButton::ToggleEq));
    let _ = s.update(Message::ClassicButton(ClassicButton::PlClose));
    assert_eq!(s.classic_size(), iced::Size::new(275.0, 116.0));
    // Saved: a restart keeps the scale and the hidden windows.
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(
        (again.skin_scale, again.skin_eq, again.skin_pl),
        (1.0, false, false)
    );
    // The lyrics toggle does nothing on the classic window.
    let _ = s.update(Message::MiniToggleLyrics);
    assert!(!s.mini.unwrap().lyrics);
    // Back to a skinless theme: the pill returns.
    let _ = s.update(Message::ThemeSelected("dark".into()));
    assert!(!s.classic_active());
    assert!(!s.mini.unwrap().classic);
    // A broken skin is refused, never copied.
    let bad = dir.join("bad.wsz");
    std::fs::write(&bad, b"nope").unwrap();
    let _ = s.update(Message::ThemeImportPicked(Some(bad)));
    assert!(!themes.join("bad.wsz").exists());
    assert!(s.language.is_failure_line(&s.status), "{}", s.status);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn classic_buttons_dispatch_the_app_actions() {
    let (mut s, dir) = theme_test_state();
    let src = dir.join("skin.wsz");
    std::fs::write(&src, yutu_core::winamp::fixture_wsz()).unwrap();
    let _ = s.update(Message::ThemeImportPicked(Some(src)));
    for t in ["c1", "c2", "c3"] {
        s.queue.push(mk_track(t, "Title", "Artist"));
    }
    s.queue.jump_to(0);
    let _ = s.update(Message::OpenMiniPlayer);
    let shuffle = s.queue.shuffle;
    let _ = s.update(Message::ClassicButton(ClassicButton::Shuffle));
    assert_ne!(s.queue.shuffle, shuffle);
    let repeat = s.queue.repeat;
    let _ = s.update(Message::ClassicButton(ClassicButton::Repeat));
    assert_ne!(s.queue.repeat, repeat);
    // Close shuts the mini player only.
    let _ = s.update(Message::ClassicButton(ClassicButton::Close));
    assert!(s.mini.is_none());
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Headless look at the classic window (fixture skin): writes
/// `classic-1x.png` / `classic-2x.png` to `YUTU_SNAPSHOT_DIR`.
#[test]
#[ignore]
fn classic_window_snapshot() {
    let dir = std::env::var("YUTU_SNAPSHOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/layout-snapshots")
        });
    std::fs::create_dir_all(&dir).unwrap();
    let skin = std::env::var("YUTU_SNAPSHOT_SKIN")
        .ok()
        .map(|p| std::fs::read(p).unwrap())
        .unwrap_or_else(yutu_core::winamp::fixture_wsz);
    for double in [false, true] {
        // 1x and the default 2x.
        let (mut s, tdir) = theme_test_state();
        let src = tdir.join("skin.wsz");
        std::fs::write(&src, &skin).unwrap();
        let _ = s.update(Message::ThemeImportPicked(Some(src)));
        let _ = s.update(Message::SkinScaleSelected(if double { 2.0 } else { 1.0 }));
        // `YUTU_SNAPSHOT_SHADE=1`: every window shaded, remaining time.
        if std::env::var_os("YUTU_SNAPSHOT_SHADE").is_some() {
            s.skin_main_shade = true;
            s.skin_eq_shade = true;
            s.skin_pl_shade = true;
        }
        // A lively analyzer (bars falling from a sweep, peaks above).
        for i in 0..crate::classic::VIS_BANDS {
            let v = 0.25 + 0.7 * ((i as f32 * 0.7).sin() * 0.5 + 0.5);
            s.classic_vis.bars[i] = v;
            s.classic_vis.peaks[i] = (v + 0.15).min(1.0);
        }
        s.classic_remaining = std::env::var_os("YUTU_SNAPSHOT_REMAINING").is_some();
        let mut t = mk_track(
            "s1",
            "A Very Long Song Title For The Marquee",
            "Some Artist",
        );
        t.duration_secs = 228;
        s.queue.push(t);
        for (i, (artist, title)) in [
            ("Diablo Swing Orchestra", "Heroines"),
            ("Eclectek", "We Are Going To Eclecfunk Your Ass"),
            ("Auto-Pilot", "Seventeen"),
            ("Muhammad Ali", "Release The Kraken"),
            ("Vampire Weekend", "A-Punk"),
            ("Radiohead", "Paranoid Android"),
            ("Daft Punk", "Around The World"),
            ("Boards Of Canada", "Roygbiv"),
            ("Aphex Twin", "Windowlicker"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut t = mk_track(&format!("s{}", i + 2), title, artist);
            t.duration_secs = 150 + 37 * i as u32;
            s.queue.push(t);
        }
        s.queue.jump_to(0);
        s.eq_gains = [6.0, 4.0, 2.0, 0.0, -2.0, -3.0, -1.0, 2.0, 5.0, 8.0];
        s.eq_enabled = true;
        s.position_secs = 83.0;
        s.heard_audio = true;
        let _ = s.update(Message::OpenMiniPlayer);
        let size = s.classic_size();
        let theme = s.theme_for(s.mini.unwrap().id);
        let mut sim =
            iced_test::Simulator::with_size(iced::Settings::default(), size, s.mini_view());
        let snap = sim.snapshot(&theme).unwrap();
        let name = if double { "classic-2x" } else { "classic-1x" };
        for f in std::fs::read_dir(&dir).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with(name) {
                let _ = std::fs::remove_file(f.path());
            }
        }
        let _ = snap.matches_image(dir.join(format!("{name}.png")));
        drop(sim);
        // The whole app in the skin's colors (once).
        if !double {
            let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
            for _ in 0..80 {
                let _ = s.update(Message::Animate);
            }
            let theme = s.theme();
            let mut sim = iced_test::Simulator::with_size(
                iced::Settings::default(),
                iced::Size::new(1280.0, 800.0),
                s.view(),
            );
            let snap = sim.snapshot(&theme).unwrap();
            for f in std::fs::read_dir(&dir).unwrap().flatten() {
                if f.file_name().to_string_lossy().starts_with("classic-app") {
                    let _ = std::fs::remove_file(f.path());
                }
            }
            let _ = snap.matches_image(dir.join("classic-app.png"));
        }
        set_tokens(Tokens::DARK);
        let _ = std::fs::remove_dir_all(&tdir);
    }
}

#[cfg(feature = "file-picker")]
#[test]
fn theme_picker_accepts_skins_in_any_case() {
    for ext in ["wsz", "WSZ", "toml", "TOML", "json", "JSON"] {
        assert!(THEME_PICKER_EXTENSIONS.contains(&ext), "{ext}");
    }
    // Import itself is case-insensitive.
    let (mut s, dir) = theme_test_state();
    let src = dir.join("LOUD.WSZ");
    std::fs::write(&src, yutu_core::winamp::fixture_wsz()).unwrap();
    let _ = s.update(Message::ThemeImportPicked(Some(src)));
    assert_eq!(s.theme_pick, "loud");
    assert!(s.classic_active());
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Classic skin test state: fixture skin, a 12-song queue playing,
/// the mini player open with every window.
fn classic_state() -> (AppState, std::path::PathBuf) {
    let (mut s, dir) = theme_test_state();
    let src = dir.join("skin.wsz");
    std::fs::write(&src, yutu_core::winamp::fixture_wsz()).unwrap();
    let _ = s.update(Message::ThemeImportPicked(Some(src)));
    for i in 0..12 {
        let mut t = mk_track(&format!("k{i}"), "Title", "Artist");
        t.duration_secs = 200;
        s.queue.push(t);
    }
    s.queue.jump_to(0);
    s.heard_audio = true;
    s.position_secs = 30.0;
    let _ = s.update(Message::OpenMiniPlayer);
    // Platform set explicitly (detection would follow the test host):
    // X11 takes the client-side corner drag.
    if let Some(m) = s.mini.as_mut() {
        m.platform = crate::mini_player::MiniPlatform::X11;
    }
    (s, dir)
}

/// What a click at skin point (x, y) sends through the real widget.
fn classic_click(s: &AppState, x: f32, y: f32) -> Vec<String> {
    let k = s.skin_scale;
    let mut sim =
        iced_test::Simulator::with_size(iced::Settings::default(), s.classic_size(), s.mini_view());
    sim.point_at(iced::Point::new(x * k, y * k));
    let _ = sim.simulate(iced_test::simulator::click());
    sim.into_messages().map(|m| format!("{m:?}")).collect()
}

/// Every classic control, clicked through the real widget at 2x with
/// all windows open, sends its message (balance, Auto and Misc have
/// no app feature behind them and stay inert; balance only shows its
/// readout).
#[test]
fn classic_controls_each_send_their_message() {
    let (s, dir) = classic_state();
    let pl = 232.0;
    let by = pl + yutu_core::winamp::layout::PL_H - 38.0;
    let cases: Vec<(f32, f32, &str)> = vec![
        (10.0, 7.0, "ClassicButton(Options)"),
        (248.0, 7.0, "ClassicButton(Minimize)"),
        (258.0, 7.0, "ClassicButton(Shade)"),
        (268.0, 7.0, "ClassicButton(Close)"),
        (100.0, 7.0, "MiniDrag"),
        (14.0, 28.0, "ClassicButton(ClutterO)"),
        (14.0, 43.0, "ClassicButton(ClutterI)"),
        (14.0, 50.0, "ClassicButton(ClutterD)"),
        (70.0, 32.0, "ClassicButton(Time)"),
        (27.0, 97.0, "ClassicButton(Previous)"),
        (50.0, 97.0, "ClassicButton(Play)"),
        (73.0, 97.0, "ClassicButton(Pause)"),
        (96.0, 97.0, "ClassicButton(Stop)"),
        (118.0, 97.0, "ClassicButton(Next)"),
        (146.0, 97.0, "ClassicButton(Eject)"),
        (186.0, 96.0, "ClassicButton(Shuffle)"),
        (223.0, 96.0, "ClassicButton(Repeat)"),
        (230.0, 63.0, "ClassicButton(ToggleEq)"),
        (253.0, 63.0, "ClassicButton(TogglePl)"),
        (120.0, 77.0, "SeekPreview"),
        (140.0, 63.0, "SetVolume"),
        (26.0, 116.0 + 24.0, "ClassicButton(EqOn)"),
        (238.0, 116.0 + 24.0, "ClassicButton(EqPresets)"),
        (84.0, 116.0 + 50.0, "SetEqBand(0"),
        (27.0, 116.0 + 70.0, "SetEqPreamp"),
        (258.0, 116.0 + 7.0, "ClassicButton(EqShade)"),
        (268.0, 116.0 + 7.0, "ClassicButton(EqClose)"),
        (258.0, pl + 7.0, "ClassicButton(PlShade)"),
        (268.0, pl + 7.0, "ClassicButton(PlClose)"),
        (25.0, by + 17.0, "ClassicButton(PlAdd)"),
        (242.0, by + 17.0, "ClassicButton(PlList)"),
        (125.0 + 18.0, by + 27.0, "ClassicButton(Play)"),
    ];
    let mut failures = Vec::new();
    for (x, y, want) in cases {
        let got = classic_click(&s, x, y);
        if !got.iter().any(|m| m.starts_with(want)) {
            failures.push(format!("({x}, {y}) wanted {want}, got {got:?}"));
        }
    }
    // Inert on purpose: nothing behind them in the app.
    for (x, y) in [(195.0, 63.0), (55.0, 116.0 + 24.0), (112.0, by + 17.0)] {
        let got = classic_click(&s, x, y);
        if !got.is_empty() {
            failures.push(format!("({x}, {y}) should be inert, got {got:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn classic_shade_time_and_clutter_actions() {
    let (mut s, dir) = classic_state();
    let full = s.classic_size();
    // Shade collapses each window to its 14px strip, saved.
    let _ = s.update(Message::ClassicButton(ClassicButton::Shade));
    let _ = s.update(Message::ClassicButton(ClassicButton::EqShade));
    let _ = s.update(Message::ClassicButton(ClassicButton::PlShade));
    assert_eq!(
        s.classic_size(),
        iced::Size::new(full.width, 14.0 * 3.0 * s.skin_scale)
    );
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.skin_main_shade && again.skin_eq_shade && again.skin_pl_shade);
    // The shaded strips keep working: transport, seek, unshade, drag.
    assert!(classic_click(&s, 180.0, 6.0)
        .iter()
        .any(|m| m == "ClassicButton(Play)"));
    assert!(classic_click(&s, 233.0, 7.0)
        .iter()
        .any(|m| m.starts_with("SeekPreview")));
    assert!(classic_click(&s, 258.0, 14.0 + 7.0)
        .iter()
        .any(|m| m == "ClassicButton(EqShade)"));
    assert!(classic_click(&s, 258.0, 28.0 + 7.0)
        .iter()
        .any(|m| m == "ClassicButton(PlShade)"));
    assert!(classic_click(&s, 100.0, 28.0 + 7.0)
        .iter()
        .any(|m| m == "MiniDrag"));
    let _ = s.update(Message::ClassicButton(ClassicButton::Shade));
    let _ = s.update(Message::ClassicButton(ClassicButton::EqShade));
    let _ = s.update(Message::ClassicButton(ClassicButton::PlShade));
    assert_eq!(s.classic_size(), full);
    // The time display flips to remaining time (saved).
    assert!(!s.classic_remaining);
    let _ = s.update(Message::ClassicButton(ClassicButton::Time));
    assert!(s.classic_remaining);
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.classic_remaining);
    // Clutter D flips between 1x and 2x.
    assert_eq!(s.skin_scale, 2.0);
    let _ = s.update(Message::ClassicButton(ClassicButton::ClutterD));
    assert_eq!(s.skin_scale, 1.0);
    let _ = s.update(Message::ClassicButton(ClassicButton::ClutterD));
    assert_eq!(s.skin_scale, 2.0);
    // Presets steps through the built-in curves.
    let before = s.eq_preset.clone();
    let _ = s.update(Message::ClassicButton(ClassicButton::EqPresets));
    assert_ne!(s.eq_preset, before);
    // Options opens the app (the mini player closes).
    let _ = s.update(Message::ClassicButton(ClassicButton::Options));
    assert!(s.mini.is_none());
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn classic_corner_drag_resizes_and_saves() {
    let (mut s, dir) = classic_state();
    let k = s.skin_scale;
    let size = s.classic_size();
    let h = size.height / k;
    // Through the real widget: press the grip, drag 110px right and
    // down, release.
    let start = iced::Point::new(270.0 * k, (h - 4.0) * k);
    let end = iced::Point::new(start.x + 110.0, start.y + 110.0);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.mini_view());
    sim.point_at(start);
    let _ = sim.simulate([
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: end }),
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        )),
    ]);
    let msgs: Vec<String> = sim.into_messages().map(|m| format!("{m:?}")).collect();
    let grow = msgs
        .iter()
        .find_map(|m| {
            m.strip_prefix("ClassicResizeTo(")?
                .strip_suffix(')')?
                .parse::<f32>()
                .ok()
        })
        .unwrap_or_else(|| panic!("no resize: {msgs:?}"));
    assert!(grow > k, "{grow}");
    assert_eq!(msgs.last().map(String::as_str), Some("ClassicResizeEnd"));
    // The app follows live, then settles on a quarter step and saves.
    let _ = s.update(Message::ClassicResizeTo(2.37));
    assert_eq!(s.classic_size().width, (275.0 * 2.37f32).ceil());
    let _ = s.update(Message::ClassicResizeEnd);
    assert_eq!(s.skin_scale, 2.25);
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(again.skin_scale, 2.25);
    // Never below 1x or above 4x.
    let _ = s.update(Message::ClassicResizeTo(0.3));
    assert_eq!(s.skin_scale, 1.0);
    let _ = s.update(Message::ClassicResizeTo(12.0));
    assert_eq!(s.skin_scale, 4.0);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn classic_native_resize_follows_the_compositor_and_settles() {
    let (mut s, dir) = classic_state();
    if let Some(m) = s.mini.as_mut() {
        m.platform = crate::mini_player::MiniPlatform::Hyprland;
    }
    let h = s.classic_size().height / s.skin_scale;
    // The corner hands the drag to the compositor on Hyprland.
    let k = s.skin_scale;
    let mut sim =
        iced_test::Simulator::with_size(iced::Settings::default(), s.classic_size(), s.mini_view());
    sim.point_at(iced::Point::new(270.0 * k, (h - 4.0) * k));
    let _ = sim.simulate(iced_test::simulator::click());
    let msgs: Vec<String> = sim.into_messages().map(|m| format!("{m:?}")).collect();
    assert_eq!(msgs, ["ClassicResizeNative"]);
    // Sizes only count while a native resize runs.
    let _ = s.update(Message::MiniResized(iced::Size::new(900.0, 900.0)));
    assert_eq!(s.skin_scale, 2.0);
    let _ = s.update(Message::ClassicResizeNative);
    assert!(s.classic_native_resize.is_some());
    // The fitting scale (aspect kept: the tighter edge wins).
    let _ = s.update(Message::MiniResized(iced::Size::new(275.0 * 3.1, h * 3.6)));
    assert!((s.skin_scale - 3.1).abs() < 1e-3, "{}", s.skin_scale);
    // Quiet for a while: Tick settles and saves it.
    s.classic_native_resize =
        Some(std::time::Instant::now() - std::time::Duration::from_millis(500));
    let _ = s.classic_resize_settle();
    assert!(s.classic_native_resize.is_none());
    assert_eq!(s.skin_scale, 3.0);
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(again.skin_scale, 3.0);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn classic_status_text_names_what_a_drag_sets() {
    assert_eq!(
        status_for(ClassicHit::EqBand(1), -4.2, 0.0).as_deref(),
        Some("EQ: 62HZ -4.0 DB")
    );
    assert_eq!(
        status_for(ClassicHit::EqBand(9), 3.0, 0.0).as_deref(),
        Some("EQ: 16KHZ +3.0 DB")
    );
    assert_eq!(
        status_for(ClassicHit::Preamp, 0.0, 0.0).as_deref(),
        Some("PREAMP: +0.0 DB")
    );
    assert_eq!(
        status_for(ClassicHit::Volume, 0.476, 0.0).as_deref(),
        Some("VOLUME: 48%")
    );
    assert_eq!(
        status_for(ClassicHit::Seek, 83.0, 228.0).as_deref(),
        Some("SEEK TO: 1:23/3:48 (36%)")
    );
    assert_eq!(
        status_for(ClassicHit::Balance, 0.0, 0.0).as_deref(),
        Some("BALANCE: CENTER")
    );
    assert_eq!(status_for(ClassicHit::Drag, 0.0, 0.0), None);
}

#[test]
fn classic_preamp_slider_sets_the_preamp() {
    let (s, dir) = classic_state();
    // Through the real widget: top of the preamp slider is +12 dB.
    let got = classic_click(&s, 27.0, 116.0 + 39.0);
    assert!(got.iter().any(|m| m.starts_with("SetEqPreamp(")), "{got:?}");
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn eq_preamp_steps_saves_and_survives_bypass() {
    let mut s = test_state();
    let _ = s.update(Message::SetEqPreamp(3.3));
    assert_eq!(s.eq_preamp, 3.5);
    let _ = s.update(Message::SetEqPreamp(40.0));
    assert_eq!(s.eq_preamp, MAX_GAIN_DB);
    let _ = s.update(Message::SetEqPreamp(f32::NAN));
    assert_eq!(s.eq_preamp, MAX_GAIN_DB);
    let _ = s.update(Message::SetEqPreamp(-2.0));
    // Bypass keeps it for when the EQ comes back on.
    let _ = s.update(Message::EqToggled(false));
    let _ = s.update(Message::SetEqPreamp(-4.0));
    assert_eq!(s.eq_preamp, -4.0);
    // The Tick saver persists it; a restart restores it.
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(again.eq_preamp, -4.0);
}

#[test]
fn classic_vis_runs_only_while_the_skin_player_plays() {
    let (mut s, dir) = classic_state();
    assert!(s.classic_vis_running(), "open and playing");
    let _ = s.update(Message::ClassicButton(ClassicButton::Shade));
    assert!(s.classic_vis_running(), "the shaded strip has one too");
    // Paused: the bars and peaks fall to rest, then the ticks stop.
    s.paused = true;
    s.classic_vis.bars[3] = 0.5;
    s.classic_vis.peaks[3] = 0.7;
    assert!(s.classic_vis_running());
    for _ in 0..80 {
        let _ = s.update(Message::ClassicVisTick);
    }
    assert!(s.classic_vis.at_rest());
    assert!(!s.classic_vis_running());
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A theme state with `toml` saved as `styled.toml` (plus `files`
/// beside it) and picked, and a song playing.
fn styled_state(toml: &str, files: &[(&str, &[u8])]) -> (AppState, std::path::PathBuf) {
    let (mut s, dir) = theme_test_state();
    let themes = themes_dir(&s.library_path);
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(themes.join("styled.toml"), toml).unwrap();
    for (name, bytes) in files {
        let path = themes.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let _ = s.update(Message::ReloadThemes);
    let _ = s.update(Message::ThemeSelected("styled".into()));
    assert_eq!(s.active_theme().id, "styled");
    for i in 0..4 {
        let mut t = mk_track(&format!("st{i}"), "Title", "Artist");
        t.duration_secs = 200;
        s.queue.push(t);
    }
    s.queue.jump_to(0);
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    settle(&mut s);
    (s, dir)
}

/// Every message a click sends across one window row (every 12px:
/// narrower than any player bar button).
fn sweep_row(s: &AppState, y: f32) -> Vec<String> {
    let size = iced::Size::new(1280.0, 800.0);
    let mut out = Vec::new();
    let mut x = 4.0;
    while x < size.width {
        for m in click_view(s, size, iced::Point::new(x, y)) {
            let name = format!("{m:?}");
            let name = name.split('(').next().unwrap_or("").to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
        x += 12.0;
    }
    out
}

#[test]
fn theme_player_bar_holds_the_controls_it_lists() {
    let (s, dir) = styled_state(
        r#"
[player_bar]
left = ["art", "title"]
center = ["stop", "prev", "play", "next"]
right = ["queue", "radio", "volume"]
"#,
        &[],
    );
    let wh = 800.0;
    let mut seen = Vec::new();
    for y in [wh - 70.0, wh - 56.0, wh - 44.0] {
        for m in sweep_row(&s, y) {
            if !seen.contains(&m) {
                seen.push(m);
            }
        }
    }
    for want in [
        "Stop",
        "Prev",
        "TogglePause",
        "Next",
        "ToggleRightPin",
        "StartRadio",
    ] {
        assert!(seen.iter().any(|m| m == want), "{want} missing: {seen:?}");
    }
    // Left out of the theme: no like, shuffle, repeat. (ToggleDrawer
    // is not checked: the bar's blank space sends it on purpose.)
    for gone in ["Like", "ToggleShuffle", "CycleRepeat"] {
        assert!(
            !seen.iter().any(|m| m == gone),
            "{gone} still there: {seen:?}"
        );
    }
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_player_bar_on_top_moves_the_bar_and_its_hover_strip() {
    let (mut s, dir) = styled_state("[layout]\nplayer = \"top\"\n", &[]);
    assert!(s.player_on_top());
    // The transport answers near the top now, not at the bottom.
    let top: Vec<String> = [40.0, 52.0, 64.0]
        .into_iter()
        .flat_map(|y| sweep_row(&s, y))
        .collect();
    assert!(top.iter().any(|m| m == "TogglePause"), "{top:?}");
    let bottom = sweep_row(&s, 800.0 - 50.0);
    assert!(!bottom.iter().any(|m| m == "TogglePause"), "{bottom:?}");
    // Hovering the left edge in the bar never opens the rail; below
    // the bar it does (unpinned).
    assert!(s.in_player_zone(40.0));
    assert!(!s.in_player_zone(790.0));
    s.sidebar_pinned = false;
    s.sidebar_latched = false;
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 40.0)));
    assert!(!s.sidebar_latched);
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 400.0)));
    assert!(s.sidebar_latched);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn swapped_panels_open_from_their_own_edge() {
    let (mut s, dir) = styled_state("[layout]\nlibrary = \"right\"\n", &[]);
    assert!(s.library_right());
    s.sidebar_pinned = false;
    s.right_pinned = false;
    s.sidebar_latched = false;
    s.right_latched = false;
    // Left edge: the queue now.
    let _ = s.update(Message::CursorMoved(iced::Point::new(10.0, 300.0)));
    assert!(s.right_latched && !s.sidebar_latched);
    // Right edge: the library.
    let _ = s.update(Message::CursorMoved(iced::Point::new(1275.0, 300.0)));
    assert!(s.sidebar_latched && !s.right_latched);
    // The center row lays the library out last (right).
    settle(&mut s);
    assert!(s.left_slot_w() == s.right_slot_w());
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_shapes_and_density_reach_the_tokens() {
    let (mut s, dir) = styled_state(
        "[shape]\nradius = 0\nborder = 2\nshadows = false\n[layout]\ndensity = \"roomy\"\n",
        &[],
    );
    assert_eq!(tk().shape.card, 0.0);
    assert_eq!(button_r(), 0.0, "round buttons square off");
    assert_eq!(card_bg(&iced::Theme::Dark).border.width, 2.0);
    assert_eq!(soft_shadow(0.6, 28.0), iced::Shadow::default());
    assert!(window_pad_x() > WINDOW_PAD_X);
    // Back on Dark: the app's own look, exactly.
    let _ = s.update(Message::ThemeSelected("dark".into()));
    assert_eq!(tk(), Tokens::DARK);
    assert_eq!(button_r(), 999.0);
    assert_eq!(card_r(8.0), 8.0);
    assert_eq!(card_bg(&iced::Theme::Dark).border.width, 0.0);
    assert_eq!(window_pad_x(), WINDOW_PAD_X);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_files_load_from_the_themes_folder() {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 30, 90, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let icon = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24"/></svg>"#;
    let (mut s, dir) = styled_state(
        "[images]\nbackground = \"bg.png\"\nicons = \"mine\"\n[font]\nfamily = \"Fira Sans\"\n",
        &[
            ("bg.png", &png),
            ("mine/play.svg", icon),
            ("mine/notes.txt", b"not an icon"),
        ],
    );
    assert!(s.theme_assets.background.is_some());
    assert!(icon_override("play").is_some());
    assert!(icon_override("notes").is_none());
    assert!(icon_override("pause").is_none(), "the rest stay Lucide");
    // The font shows at once and is saved for the next launch.
    let fira = FontFamily::Custom(intern_font_name("Fira Sans"));
    assert_eq!(effective_font(), fira);
    // The Font setting waits behind it.
    let _ = s.update(Message::FontFamilyChanged(FontFamily::System));
    assert_eq!(effective_font(), fira);
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(
        store.get_pref(THEME_FONT_PREF).unwrap().as_deref(),
        Some("name:Fira Sans")
    );
    // Another theme drops them all.
    let _ = s.update(Message::ThemeSelected("dark".into()));
    assert!(s.theme_assets.background.is_none());
    assert!(icon_override("play").is_none());
    assert_eq!(
        store.get_pref(THEME_FONT_PREF).unwrap().as_deref(),
        Some("")
    );
    assert_eq!(effective_font(), FontFamily::System);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_theme_font_reads_from_its_pref() {
    assert_eq!(theme_font(""), None);
    assert_eq!(
        theme_font("name:Fira Sans").map(|(f, b)| (f, b.is_empty())),
        Some((FontFamily::Custom(intern_font_name("Fira Sans")), true))
    );
    // A font file: the family comes from inside the file.
    let bundled = include_bytes!("../assets/fonts/AdwaitaSans-Regular.ttf");
    let dir = std::env::temp_dir().join(format!("yutu-font-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Mine.ttf");
    std::fs::write(&path, bundled).unwrap();
    let (family, bytes) = theme_font(&format!("file:{}", path.display())).unwrap();
    assert_eq!(family, FontFamily::Custom(intern_font_name("Adwaita Sans")));
    assert_eq!(
        bytes.iter().map(|b| b.len()).collect::<Vec<_>>(),
        vec![bundled.len()]
    );
    // One file per weight: every readable one, one family.
    let many = format!(
        "file:{p}\n{}\n{p}",
        dir.join("gone.ttf").display(),
        p = path.display()
    );
    let (family, files) = theme_font(&many).unwrap();
    assert_eq!(family, FontFamily::Custom(intern_font_name("Adwaita Sans")));
    assert_eq!(files.len(), 2);
    // Wrong type or missing: the user's own font.
    std::fs::write(dir.join("Mine.txt"), bundled).unwrap();
    assert!(theme_font(&format!("file:{}", dir.join("Mine.txt").display())).is_none());
    assert!(theme_font(&format!("file:{}", dir.join("gone.ttf").display())).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_puts_the_song_cover_behind_the_window() {
    let (mut s, dir) = styled_state("[layout]\ncover_backdrop = 0.6\npanel_opacity = 0.4\n", &[]);
    assert!((panel_fill().a - tk().panel.a * 0.4).abs() < 0.001);
    assert!((player_bar_fill().a - tk().player_bar.a * 0.4).abs() < 0.001);
    // Nothing playing: the page glow stays.
    assert!(s.window_cover().is_none());
    assert!(s.page_backdrop_layer().is_some());
    let mut t = mk_track("c1", "First", "A");
    t.thumbnail_url = Some("https://example.invalid/window.jpg".into());
    s.queue.restore(vec![t.clone()], Some(0));
    let px = (ART_BLUR_PX * ART_BLUR_PX) as usize;
    let _ = s.update(Message::ArtBlurReady {
        url: s.hero_art_for(&t).unwrap(),
        rgba: Some([30u8, 120, 200, 255].repeat(px)),
    });
    // The cover takes the whole window: no band, nothing drifting.
    assert!(s.window_cover().is_some());
    assert!(s.page_backdrop_layer().is_none());
    assert!(!s.lava_running());
    set_tokens(Tokens::DARK);
    assert_eq!(panel_fill(), tk().panel);
    assert!(s.window_cover().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn play_button_follows_the_accent_unless_the_theme_sets_it() {
    // Unset: the accent's look, art accent included.
    let (mut s, dir) = styled_state("[colors]\naccent = \"#1ED760\"\n", &[]);
    assert_eq!(tk().play_button, tk().accent);
    assert_eq!(tk().on_play_button, tk().on_accent);
    assert_eq!(tk().player_bar, tk().panel);
    let art = yutu_core::theme::Rgba::rgb(0x30, 0x60, 0xE0);
    let t = theme_tokens(s.active_theme(), Some(art));
    assert_eq!(t.play_button, tok(art));
    // Set: its own colors, kept readable, art or not.
    let themes = themes_dir(&s.library_path);
    std::fs::write(
        themes.join("styled.toml"),
        "[colors]\nplayer_bar = \"#000000\"\nplay_button = \"#FFFFFF\"\non_play_button = \"#FFFFFF\"\n",
    )
    .unwrap();
    let _ = s.update(Message::ReloadThemes);
    let theme = s.active_theme().clone();
    assert_eq!(theme.palette.on_play_button, yutu_core::theme::Rgba::BLACK);
    assert!(theme.warnings.iter().any(|w| w.contains("on_play_button")));
    assert_eq!(tk().player_bar, iced::Color::BLACK);
    assert_eq!(
        theme_tokens(&theme, Some(art)).play_button,
        iced::Color::WHITE
    );
    let style = play_button_style(&iced::Theme::Dark, iced::widget::button::Status::Active);
    assert_eq!(
        style.background,
        Some(iced::Background::Color(iced::Color::WHITE))
    );
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn floating_player_bar_keeps_the_rest_above_it() {
    let (mut s, dir) = styled_state(
        "[player_bar]\nfloating = true\nopacity = 0.8\nseek = \"above\"\nseek_knob = false\n",
        &[],
    );
    assert!(s.player_floats());
    assert!(s.floating_bar_h() > 60.0);
    assert!((player_bar_fill().a - tk().player_bar.a * 0.8).abs() < 0.001);
    assert_eq!(tk().seek_knob, Some(false));
    // The bar answers on top of the page: seeking on its short line
    // (near the middle only), and nothing of the page through it.
    let size = iced::Size::new(1280.0, 800.0);
    let seeks = |s: &AppState, x: f32| {
        (0..40).any(|i| {
            let at = iced::Point::new(x, 690.0 + i as f32 * 2.5);
            click_view(s, size, at)
                .iter()
                .any(|m| format!("{m:?}").starts_with("Seek"))
        })
    };
    assert!(seeks(&s, 640.0));
    assert!(!seeks(&s, 400.0));
    // The stacked bar of a small window is docked.
    let _ = s.update(Message::WindowResized(iced::Size::new(420.0, 800.0)));
    assert!(!s.player_floats());
    assert_eq!(s.floating_bar_h(), 0.0);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_controls_fill_buttons_and_keep_labels_readable() {
    use iced::widget::button::Status;
    let (s, dir) = styled_state(
        "[controls]\nbutton_hover = \"#FF000033\"\ncard = \"none\"\nnav_selected = \"#FFFFFF\"\n\
         chip_selected = \"#FFFFFF\"\nplay_hover = \"#FFFFFF\"\n[colors]\nplay_button = \"#EEEEEE\"\n",
        &[],
    );
    let t = iced::Theme::Dark;
    let fill = |st: iced::widget::button::Style| match st.background {
        Some(iced::Background::Color(c)) => c,
        _ => iced::Color::TRANSPARENT,
    };
    assert_eq!(
        fill(icon_hover(&t, Status::Hovered)),
        iced::Color::from_rgba8(255, 0, 0, 0x33 as f32 / 255.0)
    );
    assert_eq!(fill(card_button(&t, Status::Active)).a, 0.0);
    // White fills under a dark theme's white text: black labels.
    assert_eq!(nav_fg(true), iced::Color::BLACK);
    assert_eq!(nav_fg(false), tk().text);
    assert_eq!(
        nav_style(true)(&t, Status::Active).text_color,
        iced::Color::BLACK
    );
    assert_eq!(
        fill(play_button_style(&t, Status::Hovered)),
        iced::Color::WHITE
    );
    assert!(s.active_theme().warnings.is_empty());
    set_tokens(Tokens::DARK);
    assert_eq!(nav_fg(true), tk().text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_backdrop_look_redraws_the_covers() {
    let (mut s, dir) = styled_state("[backdrop]\nblur = 80\nmoving = false\n", &[]);
    let mut t = mk_track("c1", "First", "A");
    t.thumbnail_url = Some("https://example.invalid/look.jpg".into());
    s.queue.restore(vec![t.clone()], Some(0));
    let url = s.hero_art_for(&t).unwrap();
    // A theme's own blur comes as a larger square.
    let px = (ART_BLUR_SHARP_PX * ART_BLUR_SHARP_PX) as usize;
    let _ = s.update(Message::ArtBlurReady {
        url: url.clone(),
        rgba: Some([30u8, 120, 200, 255].repeat(px)),
    });
    assert!(s.art_blur.contains_key(&url));
    assert!(s.np_lava().is_none(), "nothing drifts over it");
    let _ = s.update(Message::ThemeSelected("dark".into()));
    assert!(s.art_blur.is_empty() && s.art_blur_tone.is_empty());
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn seek_bar_on_top_spans_the_player_bar() {
    let seek_rows = |s: &AppState| -> Vec<f32> {
        let size = iced::Size::new(1280.0, 800.0);
        (0..40)
            .map(|i| 800.0 - 110.0 + i as f32 * 2.5)
            .filter(|y| {
                click_view(s, size, iced::Point::new(640.0, *y))
                    .iter()
                    .any(|m| format!("{m:?}").starts_with("Seek"))
            })
            .collect()
    };
    let (s, dir) = styled_state("[player_bar]\nseek = \"top\"\n", &[]);
    let top = seek_rows(&s);
    let (plain, dir2) = styled_state("[player_bar]\nseek = \"center\"\n", &[]);
    let under = seek_rows(&plain);
    assert!(!top.is_empty() && !under.is_empty(), "{top:?} {under:?}");
    // Above the transport row instead of below it.
    assert!(top[0] < under[0] - 20.0, "{top:?} {under:?}");
    // Across the bar: it answers near the left edge too.
    let size = iced::Size::new(1280.0, 800.0);
    assert!(
        click_view(&s, size, iced::Point::new(120.0, top[top.len() / 2]))
            .iter()
            .any(|m| format!("{m:?}").starts_with("Seek"))
    );
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn flush_density_drops_every_gap() {
    let (s, dir) = styled_state("[layout]\ndensity = \"flush\"\n", &[]);
    assert_eq!(window_pad_x(), 0.0);
    assert_eq!(panel_gap(), 0.0);
    // The center takes the whole window minus the panel slots.
    let slots = s.sidebar_slot_w() + s.right_slot_w();
    assert!((s.center_width() - (1280.0 - slots)).abs() < 0.5);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every way a mouse can send back/forward reaches navigation: the
/// side buttons (X11 8/9, Wayland BTN_SIDE/EXTRA, Windows XBUTTON1/2,
/// macOS buttons 3/4 all arrive as `Back`/`Forward`) and the Browser
/// Back/Forward keys that vendor drivers and remappers send instead.
#[test]
fn mouse_side_buttons_and_browser_keys_walk_history() {
    use iced::keyboard::{key::Named, Key, Modifiers};
    use iced::mouse::{Button, Event as Mouse};
    let keys = test_state();
    let back_inputs: Vec<Option<Message>> = vec![
        AppState::main_event_message(iced::Event::Mouse(Mouse::ButtonPressed(Button::Back))),
        keys.key_message(&Key::Named(Named::BrowserBack), Modifiers::empty()),
        keys.key_message(&Key::Named(Named::GoBack), Modifiers::empty()),
        #[cfg(not(target_os = "macos"))]
        keys.key_message(&Key::Named(Named::ArrowLeft), Modifiers::ALT),
        #[cfg(target_os = "macos")]
        keys.key_message(&Key::Character("[".into()), Modifiers::LOGO),
    ];
    let forward_inputs: Vec<Option<Message>> = vec![
        AppState::main_event_message(iced::Event::Mouse(Mouse::ButtonPressed(Button::Forward))),
        keys.key_message(&Key::Named(Named::BrowserForward), Modifiers::empty()),
        #[cfg(not(target_os = "macos"))]
        keys.key_message(&Key::Named(Named::ArrowRight), Modifiers::ALT),
        #[cfg(target_os = "macos")]
        keys.key_message(&Key::Character("]".into()), Modifiers::LOGO),
    ];
    for (back, forward) in back_inputs
        .into_iter()
        .zip(forward_inputs.into_iter().cycle())
    {
        let back = back.expect("back input maps to a message");
        let forward = forward.expect("forward input maps to a message");
        assert!(matches!(back, Message::NavBack), "{back:?}");
        assert!(matches!(forward, Message::NavForward), "{forward:?}");
        let mut s = test_state();
        let _ = s.update(Message::Navigate(Route::Search));
        let _ = s.update(Message::Navigate(Route::History));
        let _ = s.update(back);
        assert_eq!(s.route, Route::Search);
        let _ = s.update(forward);
        assert_eq!(s.route, Route::History);
    }
    // Side releases never touch a queue drag (left release owns it).
    assert!(
        AppState::main_event_message(iced::Event::Mouse(Mouse::ButtonReleased(Button::Back)))
            .is_none()
    );
    // Plain arrows stay free for scrolling and text carets.
    assert!(keys
        .key_message(&Key::Named(Named::ArrowLeft), Modifiers::empty())
        .is_none());
    assert!(keys
        .key_message(&Key::Named(Named::ArrowLeft), Modifiers::CTRL)
        .is_none());
}

/// The app listens for side buttons only when no widget captured the
/// press: no widget on any page may swallow them (rows, cards, lists,
/// scrollables, inputs).
#[test]
fn no_widget_swallows_mouse_side_buttons() {
    use iced::mouse::{Button, Event as Mouse};
    for route in [Route::Home, Route::Search, Route::History, Route::Discovery] {
        let mut s = test_state();
        let size = iced::Size::new(1280.0, 800.0);
        let _ = s.update(Message::WindowResized(size));
        let _ = s.update(Message::Navigate(route.clone()));
        settle(&mut s);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        for y in (10..800).step_by(80) {
            for x in (10..1280).step_by(80) {
                sim.point_at(iced::Point::new(x as f32, y as f32));
                for button in [Button::Back, Button::Forward] {
                    let status = sim.simulate([
                        iced::Event::Mouse(Mouse::ButtonPressed(button)),
                        iced::Event::Mouse(Mouse::ButtonReleased(button)),
                    ]);
                    assert!(
                        status.iter().all(|s| *s == iced::event::Status::Ignored),
                        "{route:?}: {button:?} captured at ({x}, {y})"
                    );
                }
            }
        }
    }
}

/// A state where "Sign in with Google" can run: signed out, a helper
/// path set (never spawned: tests drive the messages directly).
#[cfg(feature = "innertube")]
fn sign_in_ready() -> AppState {
    let mut s = test_state();
    s.cookie_logged_in = false;
    s.logged_in = false;
    s.sign_in_helper = Some(std::path::PathBuf::from("/nonexistent/yutu-mux-login"));
    s
}

#[cfg(feature = "innertube")]
#[test]
fn sign_in_window_needs_its_helper_and_a_signed_out_idle_app() {
    use yutu_core::sign_in_window::Outcome;
    let mut s = sign_in_ready();
    s.sign_in_helper = None;
    let _ = s.update(Message::SignInWithGoogle);
    assert!(!s.sign_in_open && !s.login_busy, "no helper, no window");

    let mut s = sign_in_ready();
    s.cookie_logged_in = true;
    let _ = s.update(Message::SignInWithGoogle);
    assert!(!s.sign_in_open, "already signed in");

    let mut s = sign_in_ready();
    s.import_active = true;
    let _ = s.update(Message::SignInWithGoogle);
    assert!(!s.sign_in_open, "an import is running");

    let mut s = sign_in_ready();
    let _ = s.update(Message::SignInWithGoogle);
    assert!(s.sign_in_open && s.login_busy);
    // A second press while the window is open opens nothing more.
    let _ = s.update(Message::SignInWithGoogle);
    assert!(s.sign_in_open);
    let _ = s.update(Message::SignInWindowClosed(Outcome::Cancelled));
    assert!(!s.sign_in_open && !s.login_busy);
    assert!(!s.import_active, "cancel imports nothing");
}

#[cfg(feature = "innertube")]
#[test]
fn sign_in_window_session_starts_the_import() {
    use yutu_core::sign_in_window::Outcome;
    let mut s = sign_in_ready();
    let _ = s.update(Message::SignInWithGoogle);
    let _ = s.update(Message::SignInWindowClosed(Outcome::Signed(
        "SID=a; SAPISID=b".into(),
    )));
    assert!(!s.sign_in_open);
    assert!(s.login_busy && s.import_active, "the import runs");
    // The base stage lands under the sign-in name.
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::SignIn,
        result: Ok(staged(
            vec![mk_track("g1", "Signed Song", "Someone")],
            vec!["g1".into()],
            vec![],
        )),
    });
    assert!(s.liked.contains("g1"));
    assert!(s.status.contains("Sign-in"), "{}", s.status);
}

#[cfg(feature = "innertube")]
#[test]
fn sign_in_window_failures_read_as_sign_in_failures() {
    use yutu_core::sign_in_window::Outcome;
    // The window failed (no web engine, a crash).
    let mut s = sign_in_ready();
    let _ = s.update(Message::SignInWithGoogle);
    let _ = s.update(Message::SignInWindowClosed(Outcome::Failed(
        "could not start the system web view".into(),
    )));
    assert!(!s.login_busy && !s.import_active);
    #[cfg(not(feature = "debug-panel"))]
    assert_eq!(s.status, "Sign-in failed");
    #[cfg(feature = "debug-panel")]
    assert!(s.status.contains("system web view"), "{}", s.status);
    assert!(s.language.is_failure_line(&s.status));

    // A header the cookie checks refuse never starts an import.
    let mut s = sign_in_ready();
    let _ = s.update(Message::SignInWithGoogle);
    let _ = s.update(Message::SignInWindowClosed(Outcome::Signed("SID=a".into())));
    assert!(!s.login_busy && !s.import_active);
    assert!(s.status.starts_with("Sign-in failed"), "{}", s.status);

    // The library pull behind a good session failed.
    let mut s = sign_in_ready();
    let _ = s.update(Message::SignInWindowClosed(Outcome::Signed(
        "SID=a; SAPISID=b".into(),
    )));
    let _ = s.update(Message::ImportStageReady {
        kind: ImportKind::SignIn,
        result: Err("boom".into()),
    });
    assert!(!s.login_busy && !s.import_active);
    assert!(s.status.starts_with("Sign-in failed"), "{}", s.status);
}

#[cfg(feature = "innertube")]
#[test]
fn sign_in_window_closing_by_itself_refocuses_the_app() {
    use yutu_core::sign_in_window::Outcome;
    let main = iced::window::Id::unique();
    // Failed: the window closed on its own, the app comes back (with
    // nothing else to run, the focus work is all the task holds).
    let mut s = sign_in_ready();
    s.main_window = Some(main);
    let t = s.update(Message::SignInWindowClosed(Outcome::Failed("x".into())));
    assert!(t.units() >= 2, "un-minimize + focus");
    // Signed in: the focus rides along with the library import.
    let mut s = sign_in_ready();
    s.main_window = Some(main);
    let t = s.update(Message::SignInWindowClosed(Outcome::Signed(
        "SID=a; SAPISID=b".into(),
    )));
    let import_only = {
        let mut s = sign_in_ready();
        s.update(Message::SignInWindowClosed(Outcome::Signed(
            "SID=a; SAPISID=b".into(),
        )))
        .units()
    };
    assert!(t.units() >= import_only + 2, "focus joins the import");
    // Cancelled: the user closed it themselves, focus stays theirs.
    let mut s = sign_in_ready();
    s.main_window = Some(main);
    let t = s.update(Message::SignInWindowClosed(Outcome::Cancelled));
    assert_eq!(t.units(), 0);
}

#[cfg(feature = "innertube")]
#[test]
fn settings_offers_google_sign_in_only_with_the_helper() {
    let size = iced::Size::new(1280.0, 4000.0);
    let mut s = sign_in_ready();
    let _ = s.update(Message::WindowResized(size));
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(Some(
        crate::settings::SettingsSection::Account,
    ))));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    sim.click("Sign in with Google")
        .expect("the button shows with the helper");
    let msgs: Vec<Message> = sim.into_messages().collect();
    assert!(
        msgs.iter().any(|m| matches!(m, Message::SignInWithGoogle)),
        "{msgs:?}"
    );
    // The Google button is the only login: no cookie file picker.
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Choose cookies.txt file…").is_err());
    }

    s.sign_in_helper = None;
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    assert!(
        sim.find("Sign in with Google").is_err(),
        "no helper, no button"
    );
    assert!(sim.find("Choose cookies.txt file…").is_err());
    assert!(
        sim.find(s.language.sign_in_unavailable().as_str()).is_ok(),
        "no helper: say the window is missing"
    );
}

#[cfg(feature = "innertube")]
#[test]
fn control_sign_in_opens_the_window_or_says_why_not() {
    let mut s = sign_in_ready();
    s.sign_in_helper = None;
    let err = control_call(&mut s, "sign-in").unwrap_err();
    assert!(err.contains("not installed"), "{err}");
    let st = control_call(&mut s, "state").unwrap();
    assert_eq!(st["account"]["sign_in_available"], false);

    let mut s = sign_in_ready();
    control_call(&mut s, "sign-in").unwrap();
    assert!(s.sign_in_open);
    let st = control_call(&mut s, "state").unwrap();
    assert_eq!(st["account"]["sign_in_window"], true);
    assert_eq!(st["account"]["signed_in"], false);
    let err = control_call(&mut s, "sign-in").unwrap_err();
    assert!(err.contains("already running"), "{err}");

    let mut s = sign_in_ready();
    s.cookie_logged_in = true;
    let err = control_call(&mut s, "sign-in").unwrap_err();
    assert!(err.contains("already signed in"), "{err}");
}

#[cfg(feature = "innertube")]
#[test]
fn cookie_refresh_waits_for_the_keychain_and_its_interval() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let interval = Duration::from_secs(yutu_core::cookie_refresh::REFRESH_INTERVAL_SECS);
    // Right away once signed in and the keychain was read this run.
    assert!(refresh_due(true, true, None, now));
    // Never the reason for a keychain prompt, never while signed out
    // or while one is in flight.
    assert!(!refresh_due(true, false, None, now));
    assert!(!refresh_due(false, true, None, now));
    // Then once per interval.
    let last = now - interval + Duration::from_secs(1);
    assert!(!refresh_due(true, true, Some(last), now));
    assert!(refresh_due(true, true, Some(now - interval), now));
}

#[cfg(feature = "innertube")]
#[test]
fn cookie_refresh_answers_belong_to_their_session() {
    use yutu_core::cookie_refresh::RefreshError;
    let mut s = test_state();
    s.cookie_logged_in = true;
    s.cookie_refresh_busy = true;
    let gen = s.session_gen;

    // A hiccup keeps the session; the next interval retries.
    let _ = s.update(Message::CookieRefreshed {
        gen,
        result: Err(RefreshError::Failed("offline".into())),
    });
    assert!(s.cookie_logged_in && !s.cookie_refresh_busy);
    assert!(!s.language.is_failure_line(&s.status), "{}", s.status);

    // Nothing replaced: nothing to do.
    s.cookie_refresh_busy = true;
    let _ = s.update(Message::CookieRefreshed {
        gen,
        result: Ok(None),
    });
    assert!(s.cookie_logged_in && !s.cookie_refresh_busy);

    // A sign-out in between: the old session's answer changes nothing,
    // not even a revocation.
    let _ = s.update(Message::CookieLogout);
    assert_ne!(s.session_gen, gen);
    s.cookie_logged_in = true; // signed in again since
    let _ = s.update(Message::CookieRefreshed {
        gen,
        result: Err(RefreshError::Revoked),
    });
    assert!(
        s.cookie_logged_in,
        "a stale answer signed the new session out"
    );

    // Google ended the current session: signed out, and it says so.
    let gen = s.session_gen;
    let _ = s.update(Message::CookieRefreshed {
        gen,
        result: Err(RefreshError::Revoked),
    });
    assert!(!s.cookie_logged_in);
    assert!(s.language.is_failure_line(&s.status), "{}", s.status);
    assert_ne!(s.session_gen, gen, "later answers of it are stale too");
}

#[cfg(feature = "innertube")]
#[test]
fn a_new_sign_in_drops_refreshes_of_the_old_session() {
    use yutu_core::sign_in_window::Outcome;
    let mut s = sign_in_ready();
    s.cookie_refresh_busy = true;
    let gen = s.session_gen;
    let _ = s.update(Message::SignInWithGoogle);
    let _ = s.update(Message::SignInWindowClosed(Outcome::Signed(
        "SID=a; SAPISID=b".into(),
    )));
    assert_ne!(s.session_gen, gen);
    assert!(!s.cookie_refresh_busy);
}

fn edge_view(offset_y: f32, content_h: f32) -> ScrollView {
    ScrollView {
        bounds: iced::Rectangle::new(
            iced::Point::new(100.0, 200.0),
            iced::Size::new(300.0, 400.0),
        ),
        offset_y,
        content_h,
    }
}

#[test]
fn drag_edge_speed_scrolls_toward_the_edge_under_the_cursor() {
    let mid = edge_view(500.0, 2000.0);
    // Middle of the list: still.
    assert_eq!(drag_edge_speed(mid, iced::Point::new(200.0, 400.0)), 0.0);
    // Top zone scrolls up, bottom zone down, deeper is faster.
    let shallow = drag_edge_speed(mid, iced::Point::new(200.0, 250.0));
    let deep = drag_edge_speed(mid, iced::Point::new(200.0, 205.0));
    assert!(shallow < 0.0 && deep < shallow);
    assert!(drag_edge_speed(mid, iced::Point::new(200.0, 590.0)) > 0.0);
    // Past the edge (over a header or the player bar): full speed.
    assert_eq!(
        drag_edge_speed(mid, iced::Point::new(200.0, 120.0)),
        -DRAG_EDGE_MAX_SPEED
    );
    assert_eq!(
        drag_edge_speed(mid, iced::Point::new(200.0, 700.0)),
        DRAG_EDGE_MAX_SPEED
    );
    // Beside the list (another panel): still.
    assert_eq!(drag_edge_speed(mid, iced::Point::new(50.0, 205.0)), 0.0);
    // Nothing left to scroll that way: still.
    let top = edge_view(0.0, 2000.0);
    assert_eq!(drag_edge_speed(top, iced::Point::new(200.0, 205.0)), 0.0);
    let bottom = edge_view(1600.0, 2000.0);
    assert_eq!(drag_edge_speed(bottom, iced::Point::new(200.0, 595.0)), 0.0);
    let short = edge_view(0.0, 300.0);
    assert_eq!(drag_edge_speed(short, iced::Point::new(200.0, 595.0)), 0.0);
}

#[test]
fn live_queue_drag_at_the_list_edge_auto_scrolls() {
    let mut s = test_state();
    for id in ["m1", "m2", "m3"] {
        let _ = s.update(Message::EnqueueTrack(id.into()));
    }
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    assert!(s.queue_list_visible());
    let _ = s.update(Message::ScrolledView("queue", edge_view(300.0, 2000.0)));
    let _ = s.update(Message::CursorMoved(iced::Point::new(200.0, 595.0)));
    // Armed but not live: a held click never scrolls.
    let _ = s.update(Message::DragStart(0));
    assert_eq!(s.drag_edge_velocity(), None);
    let _ = s.update(Message::DragSlot(2));
    let (key, v) = s.drag_edge_velocity().expect("edge scroll");
    assert_eq!(key, "queue");
    assert!(v > 0.0);
    assert!(s.animating(), "the tick must run while edge scrolling");
    assert!(s.drag_edge_scroll_task().is_some());
    // Animations off: the aid still runs.
    s.animations_enabled = false;
    assert!(s.drag_edge_scroll_task().is_some());
    let _ = s.update(Message::DragEnd);
    assert_eq!(s.drag_edge_velocity(), None);
}

#[test]
fn live_playlist_drag_at_the_page_edge_auto_scrolls() {
    let mut s = test_state();
    for t in ["t0", "t1", "t2"].iter().map(|id| mk_track(id, id, "A")) {
        s.catalog.insert(t.id.clone(), t.clone());
    }
    let _ = s.update(Message::CreatePlaylist("Gym".into()));
    let pid = "u1".to_string();
    for tid in ["t0", "t1", "t2"] {
        let _ = s.update(Message::AddToPlaylist {
            playlist_id: pid.clone(),
            track_id: tid.into(),
        });
    }
    s.route = Route::PlaylistDetail(pid.clone());
    let _ = s.update(Message::ScrolledView("body", edge_view(300.0, 2000.0)));
    let _ = s.update(Message::CursorMoved(iced::Point::new(200.0, 205.0)));
    let _ = s.update(Message::PlDragStart {
        playlist_id: pid.clone(),
        index: 0,
    });
    assert_eq!(s.drag_edge_velocity(), None);
    let _ = s.update(Message::PlDragSlot(2));
    let (key, v) = s.drag_edge_velocity().expect("edge scroll");
    assert_eq!(key, "body");
    assert!(v < 0.0);
    // Another page: the stale drag never scrolls it.
    s.route = Route::Home;
    assert_eq!(s.drag_edge_velocity(), None);
    s.route = Route::PlaylistDetail(pid);
    let _ = s.update(Message::PlDragEnd);
    assert_eq!(s.drag_edge_velocity(), None);
}

#[test]
fn held_queue_drag_keeps_the_hover_expanded_panel_open() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    for id in ["m1", "m2", "m3"] {
        let _ = s.update(Message::EnqueueTrack(id.into()));
    }
    s.right_pinned = false;
    s.right_latched = false;
    // Hover expands the unpinned queue panel.
    let _ = s.update(Message::CursorMoved(iced::Point::new(1270.0, 300.0)));
    assert!(s.right_latched);
    let _ = s.update(Message::PanelHover(0));
    let _ = s.update(Message::DragStart(0));
    let _ = s.update(Message::DragSlot(2));
    // Leaving the panel mid-drag never collapses it.
    let _ = s.update(Message::CursorMoved(iced::Point::new(400.0, 300.0)));
    assert!(s.right_latched, "the drag holds the panel open");
    // The release outside collapses it like a normal hover exit.
    let _ = s.update(Message::DragEnd);
    assert!(!s.right_latched);
    // Without a drag, leaving collapses it right away.
    let _ = s.update(Message::CursorMoved(iced::Point::new(1270.0, 300.0)));
    assert!(s.right_latched);
    let _ = s.update(Message::CursorMoved(iced::Point::new(400.0, 300.0)));
    assert!(!s.right_latched);
}

#[test]
fn play_report_counts_real_listening_once_per_load() {
    let mut s = test_state();
    s.audio = None;
    s.report_plays = true;
    s.queue.push(mk_track("dQw4w9WgXcQ", "One", "A"));
    // Loading or unheard: no time counts.
    s.loading_track = Some("dQw4w9WgXcQ".into());
    let _ = s.play_report_tick(2.0);
    s.loading_track = None;
    let _ = s.play_report_tick(2.0);
    assert_eq!(s.report_listened, 0.0, "nothing heard yet");
    s.heard_audio = true;
    // Paused time never counts.
    s.paused = true;
    let _ = s.play_report_tick(2.0);
    assert_eq!(s.report_listened, 0.0);
    s.paused = false;
    for _ in 0..14 {
        let _ = s.play_report_tick(2.0);
    }
    assert!(!s.report_sent, "28s is not a play yet");
    let _ = s.play_report_tick(2.0);
    assert!(s.report_sent, "30s of a 200s song is a play");
    // Once per load: more listening adds nothing.
    let _ = s.play_report_tick(2.0);
    assert_eq!(s.report_listened, 30.0);
    // A new load starts over.
    s.reset_play_report();
    assert!(!s.report_sent);
    assert_eq!(s.report_listened, 0.0);
}

#[test]
fn report_plays_switch_persists_and_defaults_on() {
    let mut s = test_state();
    assert!(s.report_plays, "on until the user turns it off");
    let _ = s.update(Message::SetReportPlays(false));
    assert!(!s.report_plays);
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reloaded.report_plays, "an explicit off survives restarts");
    let _ = s.update(Message::SetReportPlays(true));
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reloaded.report_plays);
}

#[test]
fn mini_ring_math_maps_angles_to_song_fractions() {
    use crate::mini_player::{ring_drag_frac, ring_frac, ring_hit, ring_secs};
    // Clockwise from 12 o'clock (screen y grows down).
    assert!(ring_frac(0.0, -24.0).abs() < 1e-4);
    assert!((ring_frac(24.0, 0.0) - 0.25).abs() < 1e-4);
    assert!((ring_frac(0.0, 24.0) - 0.5).abs() < 1e-4);
    assert!((ring_frac(-24.0, 0.0) - 0.75).abs() < 1e-4);
    // The ring band hits; the art center and far corners do not.
    assert!(ring_hit(0.0, -24.5));
    assert!(ring_hit(19.0, 0.0));
    assert!(!ring_hit(0.0, 0.0));
    assert!(!ring_hit(10.0, 5.0));
    assert!(!ring_hit(31.0, 0.0));
    // Crossing 12 o'clock pins to the end the drag came from.
    assert_eq!(ring_drag_frac(0.95, 0.02), 1.0);
    assert_eq!(ring_drag_frac(0.03, 0.97), 0.0);
    assert_eq!(ring_drag_frac(0.40, 0.45), 0.45);
    // Whole seconds, clamped to the song.
    assert_eq!(ring_secs(0.25, 200.0), 50.0);
    assert_eq!(ring_secs(1.2, 200.0), 200.0);
    assert_eq!(ring_secs(0.5, 0.0), 0.0);
}

/// Pressing the mini player's progress ring previews a seek to that
/// point and release commits; the art inside still drags the window.
#[test]
fn mini_ring_drags_to_seek() {
    let (mut s, dir) = theme_test_state();
    let mut t = mk_track("r1", "Title", "Artist");
    t.duration_secs = 200;
    s.queue.push(t);
    s.queue.jump_to(0);
    s.position_secs = 30.0;
    let _ = s.update(Message::OpenMiniPlayer);
    let platform = crate::mini_player::MiniPlatform::X11;
    if let Some(m) = s.mini.as_mut() {
        m.platform = platform;
    }
    let size = crate::mini_player::mini_window_size(false, 1.0, platform);
    // Ring center: margin + half the 60px ring canvas (the header's
    // left pad is taken by the canvas's knob room); vertically margin
    // + chip row + gap + half the 60px pill.
    let center = iced::Point::new(10.0 + 30.0, 10.0 + 26.0 + 6.0 + 30.0);
    let run = |at: iced::Point| {
        let mut sim =
            iced_test::Simulator::with_size(iced::Settings::default(), size, s.mini_view());
        sim.point_at(at);
        let _ = sim.simulate(iced_test::simulator::click());
        sim.into_messages()
            .map(|m| format!("{m:?}"))
            .collect::<Vec<_>>()
    };
    // 3 o'clock on the ring: a quarter of the 200s song.
    let got = run(iced::Point::new(center.x + 24.0, center.y));
    assert!(got.iter().any(|m| m == "SeekPreview(50.0)"), "{got:?}");
    assert!(got.iter().any(|m| m == "SeekRelease"), "{got:?}");
    assert!(!got.iter().any(|m| m == "MiniDrag"), "{got:?}");
    // The art center still drags the window and never seeks.
    let got = run(center);
    assert!(got.iter().any(|m| m == "MiniDrag"), "{got:?}");
    assert!(!got.iter().any(|m| m.starts_with("Seek")), "{got:?}");
    // The messages land as a real seek.
    let _ = s.update(Message::SeekPreview(50.0));
    let _ = s.update(Message::SeekRelease);
    assert!((s.position_secs - 50.0).abs() < 1e-6);
    assert!(s.seek_drag.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pasted_link_shows_its_song_and_enter_plays_it() {
    let mut s = test_state();
    let id = "dQw4w9WgXcQ";
    let _ = s.update(Message::HomeSearchChanged(format!(
        "https://music.youtube.com/watch?v={id}&si=x"
    )));
    // A link never searches as text: popup open on a skeleton row.
    assert!(!s.searching);
    assert!(s.suggest.is_empty());
    assert!(s.suggest_open());
    assert!(s.link_loading());
    assert!(s.link_lookup.as_ref().is_some_and(|v| v.id == id));
    let _ = s.view();
    // Stale answers (older query) are dropped.
    let gen = s.link_gen;
    let _ = s.update(Message::LinkResolved {
        gen: gen.wrapping_sub(1),
        id: id.into(),
        tracks: vec![mk_track(id, "Never Gonna Give You Up", "Rick Astley")],
    });
    assert!(s.link_hits.is_empty());
    let _ = s.update(Message::LinkResolved {
        gen,
        id: id.into(),
        tracks: vec![
            mk_track("other", "Other", "X"),
            mk_track(id, "Never Gonna Give You Up", "Rick Astley"),
        ],
    });
    assert!(matches!(s.link_hits.first(), Some(LinkHit::Song(t)) if t.id == id));
    assert_eq!(s.suggest_count(), 1);
    // The catalog knows it, so the row's right-click menu works.
    assert!(s.find_track(id).is_some());
    let _ = s.update(Message::OpenContext(id.into()));
    assert!(s.context_menu.is_some());
    let _ = s.update(Message::CloseContext);
    let _ = s.view();
    // Enter plays it and closes the popup.
    let _ = s.update(Message::SuggestPick);
    assert!(!s.show_suggest);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some(id));
}

#[test]
fn bare_video_id_searches_and_adds_its_song_on_top() {
    let mut s = test_state();
    let id = "JWW8KK8kd1I";
    let _ = s.update(Message::HomeSearchChanged(id.into()));
    // A bare id could be a word: it still searches as text.
    #[cfg(feature = "innertube")]
    assert!(s.searching);
    assert!(s
        .link_lookup
        .as_ref()
        .is_some_and(|v| v.id == id && !v.link));
    let _ = s.update(Message::SuggestCompleted {
        gen: s.suggest_gen,
        result: Ok(vec!["some text".into()]),
    });
    let _ = s.update(Message::LinkResolved {
        gen: s.link_gen,
        id: id.into(),
        tracks: vec![mk_track(id, "Song", "Artist")],
    });
    assert_eq!(s.suggest_count(), 2);
    // Arrows walk the song row first, then the text suggestion.
    let _ = s.update(Message::SuggestMoveDown);
    assert_eq!(s.suggest_idx, Some(0));
    let _ = s.update(Message::SuggestMoveDown);
    assert_eq!(s.suggest_idx, Some(1));
    let _ = s.view();
    // Enter on the text suggestion searches it (link row skipped).
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.search_query, "some text");
    assert!(s.link_hits.is_empty());
    assert!(s.queue.current().is_none());
    // Back to the id: no highlight, Enter plays its song.
    let _ = s.update(Message::HomeSearchChanged(id.into()));
    let _ = s.update(Message::LinkResolved {
        gen: s.link_gen,
        id: id.into(),
        tracks: vec![mk_track(id, "Song", "Artist")],
    });
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some(id));
}

#[test]
fn bare_id_that_is_no_video_stays_a_query() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("Beethoven-9".into()));
    let gen = s.link_gen;
    let _ = s.update(Message::LinkResolved {
        gen,
        id: "Beethoven-9".into(),
        tracks: Vec::new(),
    });
    assert!(s.link_hits.is_empty());
    assert!(!s.link_missing);
    // Enter submits the text search like any query.
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Search);
}

#[test]
fn link_that_names_nothing_says_so() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged(
        "https://youtu.be/AAAAAAAAAAA".into(),
    ));
    let _ = s.update(Message::LinkResolved {
        gen: s.link_gen,
        id: "AAAAAAAAAAA".into(),
        tracks: Vec::new(),
    });
    assert!(s.link_missing);
    assert!(s.suggest_open());
    let _ = s.view();
    let _ = s.update(Message::SuggestPick);
    assert!(s.queue.current().is_none());
    // Clearing the field drops it.
    let _ = s.update(Message::HomeSearchChanged(String::new()));
    assert!(!s.link_missing);
    assert!(!s.suggest_open());
}

// Offline builds browse nothing (the link says so at once).
#[cfg(feature = "innertube")]
#[test]
fn pasted_album_link_shows_the_album_and_enter_opens_it() {
    let mut s = test_state();
    let id = "MPREb_LQwx7Jq6u9H";
    let _ = s.update(Message::HomeSearchChanged(format!(
        "https://music.youtube.com/browse/{id}"
    )));
    assert!(!s.searching);
    assert!(s.suggest_open());
    let mut t1 = mk_track("a1", "Come Together", "The Beatles");
    t1.album = Some("Abbey Road".into());
    let mut t2 = mk_track("a2", "Something", "The Beatles");
    t2.album = Some("Abbey Road".into());
    let _ = s.update(Message::LinkCollectionResolved {
        gen: s.link_gen,
        landed: LinkLanded::Album {
            id: id.into(),
            result: Ok(vec![t1, t2]),
        },
    });
    let Some(LinkHit::Album(a)) = s.link_hits.first() else {
        panic!("no album card: {:?}", s.link_hits);
    };
    assert_eq!(
        (a.title.as_str(), a.artist.as_str()),
        ("Abbey Road", "The Beatles")
    );
    // The tracklist already sits in the album cache (no refetch on open).
    assert!(s.album_live.contains_key(id));
    let _ = s.view();
    // Right-click opens the album menu.
    let _ = s.update(Message::OpenAlbumMenu(id.into()));
    assert!(s.coll_menu.is_some());
    let _ = s.update(Message::CloseContext);
    // Enter opens the album page (no playback).
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Album(id.into()));
    assert!(!s.show_suggest);
    assert!(s.queue.current().is_none());
}

// Offline builds browse nothing (the link says so at once).
#[cfg(feature = "innertube")]
#[test]
fn pasted_artist_and_playlist_links_open_their_pages() {
    let mut s = test_state();
    let channel = "UCc4K7bAqpdBP8jh1j9XZAww";
    let _ = s.update(Message::HomeSearchChanged(format!(
        "https://music.youtube.com/channel/{channel}"
    )));
    let _ = s.update(Message::LinkCollectionResolved {
        gen: s.link_gen,
        landed: LinkLanded::Artist {
            id: channel.into(),
            result: Ok(yutu_core::ArtistPage {
                about: Default::default(),
                actions: Default::default(),
                name: "The Beatles".into(),
                thumbnail_url: None,
                shelves: Vec::new(),
            }),
        },
    });
    assert!(matches!(s.link_hits.first(), Some(LinkHit::Artist(a)) if a.name == "The Beatles"));
    let _ = s.view();
    let _ = s.update(Message::OpenArtistMenu(channel.into()));
    assert!(s.coll_menu.is_some());
    let _ = s.update(Message::CloseContext);
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Artist(channel.into()));

    let pl = "PLabcdefghijkl";
    let _ = s.update(Message::HomeSearchChanged(format!(
        "https://music.youtube.com/playlist?list={pl}"
    )));
    assert!(s.suggest_open());
    let _ = s.update(Message::LinkCollectionResolved {
        gen: s.link_gen,
        landed: LinkLanded::Playlist {
            id: pl.into(),
            title: Some("Road trip".into()),
            result: Ok(vec![mk_track("p1", "One", "A"), mk_track("p2", "Two", "B")]),
        },
    });
    assert!(matches!(s.link_hits.first(), Some(LinkHit::Playlist(p)) if p.title == "Road trip"));
    assert!(s.remote_playlist_live.contains_key(pl));
    let _ = s.view();
    let _ = s.update(Message::OpenSearchPlaylistMenu(pl.into()));
    assert!(s.coll_menu.is_some());
    let _ = s.update(Message::CloseContext);
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::RemotePlaylist(pl.into()));
    assert!(s.queue.current().is_none());
}

#[test]
fn collection_link_that_names_nothing_says_so() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged(
        "https://music.youtube.com/playlist?list=PLnothinghere1".into(),
    ));
    let gen = s.link_gen;
    // An older answer is dropped.
    let _ = s.update(Message::LinkCollectionResolved {
        gen: gen.wrapping_sub(1),
        landed: LinkLanded::Playlist {
            id: "PLnothinghere1".into(),
            title: Some("Old".into()),
            result: Ok(vec![mk_track("p1", "One", "A")]),
        },
    });
    assert!(s.link_hits.is_empty());
    let _ = s.update(Message::LinkCollectionResolved {
        gen,
        landed: LinkLanded::Playlist {
            id: "PLnothinghere1".into(),
            title: None,
            result: Err("gone".into()),
        },
    });
    assert!(s.link_hits.is_empty());
    assert!(s.link_missing);
    let _ = s.update(Message::SuggestPick);
    assert_ne!(s.route, Route::Search);
}

#[test]
fn enter_while_a_link_loads_acts_once_it_lands() {
    // Song: Enter early, then it plays when the lookup lands.
    let mut s = test_state();
    let id = "dQw4w9WgXcQ";
    let _ = s.update(Message::HomeSearchChanged(format!("https://youtu.be/{id}")));
    let _ = s.update(Message::SuggestPick);
    assert!(s.link_enter_pending);
    assert!(s.queue.current().is_none());
    assert_ne!(s.route, Route::Search);
    let _ = s.update(Message::LinkResolved {
        gen: s.link_gen,
        id: id.into(),
        tracks: vec![mk_track(id, "Song", "Artist")],
    });
    assert!(!s.link_enter_pending);
    assert!(!s.show_suggest);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some(id));

    // Typing again drops a pending Enter.
    let _ = s.update(Message::HomeSearchChanged(
        "https://youtu.be/AAAAAAAAAAA".into(),
    ));
    let _ = s.update(Message::SuggestPick);
    assert!(s.link_enter_pending);
    let _ = s.update(Message::HomeSearchChanged(
        "https://youtu.be/BBBBBBBBBBB".into(),
    ));
    assert!(!s.link_enter_pending);

    // A link that names nothing: the early Enter does nothing.
    let _ = s.update(Message::SuggestPick);
    let _ = s.update(Message::LinkResolved {
        gen: s.link_gen,
        id: "BBBBBBBBBBB".into(),
        tracks: Vec::new(),
    });
    assert!(s.link_missing);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some(id));
    assert_ne!(s.route, Route::Search);

    // A bare id that names nothing: the early Enter searches it.
    let _ = s.update(Message::HomeSearchChanged("Beethoven-9".into()));
    let _ = s.update(Message::SuggestPick);
    assert!(s.link_enter_pending);
    let _ = s.update(Message::LinkResolved {
        gen: s.link_gen,
        id: "Beethoven-9".into(),
        tracks: Vec::new(),
    });
    assert_eq!(s.route, Route::Search);
}

#[cfg(feature = "innertube")]
#[test]
fn enter_while_an_artist_link_loads_opens_the_page() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged(
        "https://music.youtube.com/@staticx".into(),
    ));
    assert!(s.link_loading());
    let _ = s.view();
    let _ = s.update(Message::SuggestPick);
    assert!(s.link_enter_pending);
    let channel = "UC78hVSliukmLMdERG-FvwCw";
    let _ = s.update(Message::LinkCollectionResolved {
        gen: s.link_gen,
        landed: LinkLanded::Artist {
            id: channel.into(),
            result: Ok(yutu_core::ArtistPage {
                about: Default::default(),
                actions: Default::default(),
                name: "Static-X".into(),
                thumbnail_url: None,
                shelves: Vec::new(),
            }),
        },
    });
    assert_eq!(s.route, Route::Artist(channel.into()));
    assert!(!s.show_suggest);
}

#[cfg(feature = "innertube")]
#[test]
fn at_name_searches_artists_with_the_handle_first() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("@staticx".into()));
    // Never a text search: artist skeletons until the debounce runs.
    assert!(!s.searching);
    assert!(s.link_loading());
    assert!(s.suggest_open());
    let _ = s.view();
    // A stale debounce (older keystroke) fetches nothing.
    let gen = s.link_gen;
    let _ = s.update(Message::LinkDebounced {
        gen: gen.wrapping_sub(1),
    });
    let artist = |id: &str, name: &str| Artist {
        id: id.into(),
        name: name.into(),
        thumbnail_url: None,
    };
    let _ = s.update(Message::LinkCollectionResolved {
        gen,
        landed: LinkLanded::Artists {
            channel: Some("UC78hVSliukmLMdERG-FvwCw".into()),
            page: None,
            artists: Ok(vec![
                artist("UCaaaaaaaaaaaaaaaaaaaaaa", "Static Major"),
                artist("UC78hVSliukmLMdERG-FvwCw", "Static-X"),
            ]),
        },
    });
    // The exact handle leads.
    let names: Vec<&str> = s
        .link_hits
        .iter()
        .map(|h| match h {
            LinkHit::Artist(a) => a.name.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(names, ["Static-X", "Static Major"]);
    assert_eq!(s.suggest_count(), 2);
    let _ = s.view();
    // Arrows reach the second row; Enter opens it.
    let _ = s.update(Message::SuggestMoveDown);
    let _ = s.update(Message::SuggestMoveDown);
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Artist("UCaaaaaaaaaaaaaaaaaaaaaa".into()));
    // The rows' artists are known, so their right-click menu works.
    let _ = s.update(Message::OpenArtistMenu("UC78hVSliukmLMdERG-FvwCw".into()));
    assert!(s.coll_menu.is_some());
}

#[cfg(feature = "innertube")]
#[test]
fn at_name_handle_missing_from_results_is_fetched_and_leads() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("@staticx".into()));
    let _ = s.update(Message::LinkCollectionResolved {
        gen: s.link_gen,
        landed: LinkLanded::Artists {
            channel: Some("UC78hVSliukmLMdERG-FvwCw".into()),
            page: Some(yutu_core::ArtistPage {
                about: Default::default(),
                actions: Default::default(),
                name: "Static-X".into(),
                thumbnail_url: None,
                shelves: Vec::new(),
            }),
            artists: Err("search failed".into()),
        },
    });
    assert!(matches!(s.link_hits.first(), Some(LinkHit::Artist(a)) if a.name == "Static-X"));
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Artist("UC78hVSliukmLMdERG-FvwCw".into()));
}

#[test]
fn popup_top_results_mix_artists_with_songs() {
    let mut s = test_state();
    let _ = s.update(Message::HomeSearchChanged("queen".into()));
    let tracks = vec![
        mk_track("q1", "Bohemian Rhapsody", "Queen"),
        mk_track("q2", "Don't Stop Me Now", "Queen"),
    ];
    let artists = vec![Artist {
        id: "UCqueen".into(),
        name: "Queen".into(),
        thumbnail_url: None,
    }];
    let mixed = |kind: u8, id: &str| yutu_core::MixedRef {
        kind,
        id: id.into(),
    };
    // The server ranks the artist first, then the songs.
    let all = SearchBundle {
        all: SearchAll {
            top: Some(yutu_core::TopHit {
                kind: TopKind::Artist,
                id: "UCqueen".into(),
                title: "Queen".into(),
                artist: String::new(),
                thumbnail_url: None,
                plays: None,
            }),
            tracks: tracks.clone(),
            artists: artists.clone(),
            albums: Vec::new(),
            playlists: Vec::new(),
            mixed: vec![mixed(1, "UCqueen"), mixed(0, "q1"), mixed(0, "q2")],
            ..Default::default()
        },
        filtered: SearchResults {
            tracks,
            albums: Vec::new(),
            artists,
            playlists: Vec::new(),
            ..Default::default()
        },
    };
    let _ = s.update(Message::SearchCompleted {
        query: "queen".into(),
        result: Ok(Box::new(all)),
    });
    assert!(s.suggest_open());
    let hits = s.popup_hits();
    assert!(matches!(hits.first(), Some(SearchHit::Artist(a)) if a.name == "Queen"));
    assert!(hits.iter().any(|h| matches!(h, SearchHit::Song(_))));
    let _ = s.view();
    // Arrow onto the artist row and Enter opens the artist page.
    let _ = s.update(Message::SuggestMoveDown);
    let _ = s.update(Message::SuggestPick);
    assert_eq!(s.route, Route::Artist("UCqueen".into()));
}

#[test]
fn copy_link_closes_menus_and_resolves_share_ids() {
    let mut s = test_state();
    s.context_menu = Some("v1".into());
    s.coll_menu = Some(CollectionMenu::Album("MPREb_x".into()));
    let _ = s.update(Message::CopyLink(
        "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
    ));
    assert!(s.context_menu.is_none() && s.coll_menu.is_none());
    // Real ids pass straight through.
    assert_eq!(
        s.album_share_link("MPREb_tox").as_deref(),
        Some("https://music.youtube.com/browse/MPREb_tox")
    );
    assert_eq!(
        s.artist_share_link("UCqueen1").as_deref(),
        Some("https://music.youtube.com/channel/UCqueen1")
    );
    // Synthetic routes stay hidden until an alias names the real id.
    let route = AppState::album_route("Toxicity", "System of a Down");
    assert_eq!(s.album_share_link(&route), None);
    s.album_alias.insert(route.clone(), "MPREb_tox".into());
    assert_eq!(
        s.album_share_link(&route).as_deref(),
        Some("https://music.youtube.com/browse/MPREb_tox")
    );
    assert_eq!(s.artist_share_link("Queen"), None);
    s.artist_alias.insert("Queen".into(), "UCqueen1".into());
    assert_eq!(
        s.artist_share_link("Queen").as_deref(),
        Some("https://music.youtube.com/channel/UCqueen1")
    );
}

/// Signed-in artist page with the header actions the server offers.
#[cfg(feature = "innertube")]
fn artist_page_with_actions() -> AppState {
    let mut s = test_state();
    s.cookie_logged_in = true;
    s.artist_alias.insert("Queen".into(), "UCq".into());
    let _ = s.update(Message::OpenArtist("Queen".into()));
    s.artist_loading = None;
    s.artist_page_loading = None;
    let mut page = snapshot_artist_page();
    page.actions = yutu_core::ArtistActions {
        subscribed: Some(false),
        subscribers: Some("19.2M".into()),
        recs: Some(yutu_core::ArtistRecs {
            hide_token: "HIDE".into(),
            unhide_token: "UNHIDE".into(),
            hidden: false,
        }),
    };
    let _ = s.update(Message::ArtistPageLoaded {
        channel_id: "UCq".into(),
        result: Ok(page),
    });
    s
}

#[test]
#[cfg(feature = "innertube")]
fn artist_subscribe_flips_at_once_and_reverts_on_failure() {
    let mut s = artist_page_with_actions();
    let _ = s.view();
    let _ = s.update(Message::ToggleArtistSubscribe("UCq".into()));
    assert_eq!(s.artist_pages["UCq"].actions.subscribed, Some(true));
    let _ = s.view();
    let _ = s.update(Message::ArtistSubscribeSynced {
        channel_id: "UCq".into(),
        subscribed: true,
        result: Err("boom".into()),
    });
    assert_eq!(s.artist_pages["UCq"].actions.subscribed, Some(false));
    assert!(s.language.is_failure_line(&s.status));
    // Signed out: the button is gone and the message does nothing.
    s.cookie_logged_in = false;
    s.logged_in = false;
    let _ = s.update(Message::ToggleArtistSubscribe("UCq".into()));
    assert_eq!(s.artist_pages["UCq"].actions.subscribed, Some(false));
}

#[test]
#[cfg(feature = "innertube")]
fn artist_menu_opens_from_its_page_and_hides_recommendations() {
    let mut s = artist_page_with_actions();
    // Header button / right-click send the channel id.
    let _ = s.update(Message::OpenArtistMenu("UCq".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Artist("UCq".into())));
    let _ = s.view();
    let _ = s.update(Message::ToggleArtistRecs("UCq".into()));
    assert!(s.coll_menu.is_none());
    assert!(s.artist_pages["UCq"].actions.recs.as_ref().unwrap().hidden);
    let _ = s.update(Message::ArtistRecsSynced {
        channel_id: "UCq".into(),
        hidden: true,
        result: Err("boom".into()),
    });
    assert!(!s.artist_pages["UCq"].actions.recs.as_ref().unwrap().hidden);
    assert!(s.language.is_failure_line(&s.status));
    // A name route with no channel still opens its own menu.
    let mut s = test_state();
    s.navigate(Route::Artist("Nobody Known".into()));
    let _ = s.update(Message::OpenArtistMenu("Nobody Known".into()));
    assert_eq!(
        s.coll_menu,
        Some(CollectionMenu::Artist("Nobody Known".into()))
    );
    let _ = s.view();
}

/// Search album whose tracklist is not fetched yet.
#[cfg(feature = "innertube")]
fn album_menu_without_tracks() -> AppState {
    let mut s = test_state();
    s.album_meta.insert(
        "MPREb_new".into(),
        Album {
            id: "MPREb_new".into(),
            title: "Fresh".into(),
            artist: "Band".into(),
            year: None,
            thumbnail_url: None,
        },
    );
    let _ = s.update(Message::OpenAlbumMenu("MPREb_new".into()));
    assert!(s.coll_menu.is_some());
    // The menu opened the tracklist fetch.
    assert_eq!(s.album_loading.as_deref(), Some("MPREb_new"));
    s
}

#[test]
#[cfg(feature = "innertube")]
fn album_menu_entries_wait_for_the_tracklist_then_run() {
    let mut s = album_menu_without_tracks();
    let _ = s.view();
    let _ = s.update(Message::AlbumMenu {
        album_id: "MPREb_new".into(),
        action: AlbumMenuAction::Queue,
    });
    assert!(s.coll_menu.is_none());
    assert!(s.pending_menu.is_some());
    let before = s.queue.len();
    let mut a = mk_track("a1", "One", "Band");
    a.album = Some("Fresh".into());
    let mut b = mk_track("a2", "Two", "Band");
    b.album = Some("Fresh".into());
    let _ = s.update(Message::AlbumLiveLoaded {
        album_id: "MPREb_new".into(),
        result: Ok(vec![a, b]),
    });
    assert!(s.pending_menu.is_none());
    assert_eq!(s.queue.len(), before + 2);
    // A failed fetch settles once, with a status (never a retry loop).
    let mut s = album_menu_without_tracks();
    let _ = s.update(Message::AlbumMenu {
        album_id: "MPREb_new".into(),
        action: AlbumMenuAction::Play,
    });
    let _ = s.update(Message::AlbumLiveLoaded {
        album_id: "MPREb_new".into(),
        result: Err("boom".into()),
    });
    assert!(s.pending_menu.is_none());
    assert!(s.album_loading.is_none());
}

#[test]
#[cfg(feature = "innertube")]
fn album_copy_link_waits_for_the_resolve() {
    let mut s = test_state();
    let mut t = mk_track("h1", "Papercut", "Linkin Park");
    t.album = Some("Hybrid Theory".into());
    s.merge_live_tracks(vec![t]);
    let route = AppState::album_route("Hybrid Theory", "Linkin Park");
    let _ = s.update(Message::OpenAlbumMenu(route.clone()));
    assert!(s.coll_menu.is_some());
    assert_eq!(s.album_resolving.as_deref(), Some(route.as_str()));
    let _ = s.update(Message::AlbumMenu {
        album_id: route.clone(),
        action: AlbumMenuAction::CopyLink,
    });
    assert!(s.pending_menu.is_some());
    let _ = s.update(Message::AlbumBrowseResolved {
        route_id: route.clone(),
        title: "Hybrid Theory".into(),
        result: Ok("MPREb_lp20".into()),
    });
    // Copied as soon as the browse id is known (tracklist still loading).
    assert!(s.pending_menu.is_none());
    assert_eq!(s.status, s.language.link_copied());
    // No album on YouTube Music: a failure line instead of a link.
    let mut s = test_state();
    let mut t = mk_track("y1", "Song", "Juna Field");
    t.album = Some("Lost".into());
    s.merge_live_tracks(vec![t]);
    let route = AppState::album_route("Lost", "Juna Field");
    let _ = s.update(Message::OpenAlbumMenu(route.clone()));
    let _ = s.update(Message::AlbumMenu {
        album_id: route.clone(),
        action: AlbumMenuAction::CopyLink,
    });
    let _ = s.update(Message::AlbumBrowseResolved {
        route_id: route,
        title: "Lost".into(),
        result: Err("no album titled Lost".into()),
    });
    assert!(s.pending_menu.is_none());
    assert!(s.language.is_failure_line(&s.status));
}

#[test]
fn album_ids_on_songs_make_album_menus_instant() {
    let mut s = test_state();
    let mut t = mk_track("h1", "Papercut", "Linkin Park");
    t.album = Some("Hybrid Theory".into());
    t.album_id = Some("MPREb_lp20".into());
    s.merge_live_tracks(vec![t.clone()]);
    let route = AppState::album_route("Hybrid Theory", "Linkin Park");
    // The id came with the song: no title lookup, the link is ready.
    assert_eq!(s.album_browse_id(&route).as_deref(), Some("MPREb_lp20"));
    assert_eq!(
        s.album_share_link(&route).as_deref(),
        Some("https://music.youtube.com/browse/MPREb_lp20")
    );
    let _ = s.update(Message::OpenAlbumMenu(route.clone()));
    assert!(s.album_resolving.is_none());
    let _ = s.update(Message::AlbumMenu {
        album_id: route.clone(),
        action: AlbumMenuAction::CopyLink,
    });
    assert!(s.pending_menu.is_none());
    assert_eq!(s.status, s.language.link_copied());
    // A later row without the id never forgets it.
    let mut bare = t;
    bare.album_id = None;
    s.merge_live_tracks(vec![bare.clone()]);
    let _ = s.resolve_for_play_mem(&bare);
    assert_eq!(s.album_browse_id(&route).as_deref(), Some("MPREb_lp20"));
    // Another artist's same-titled album never borrows it.
    let other = AppState::album_route("Hybrid Theory", "Someone Else");
    assert_ne!(s.album_browse_id(&other).as_deref(), Some("MPREb_lp20"));
}

#[test]
#[cfg(feature = "innertube")]
fn artist_menu_dont_recommend_waits_for_the_page() {
    let mut s = test_state();
    s.cookie_logged_in = true;
    s.artist_meta.insert(
        "UCnew".into(),
        Artist {
            id: "UCnew".into(),
            name: "Band".into(),
            thumbnail_url: None,
        },
    );
    let _ = s.update(Message::OpenArtistMenu("UCnew".into()));
    assert!(s.coll_menu.is_some());
    // Opening the menu warmed the songs and the page.
    assert_eq!(s.artist_loading.as_deref(), Some("UCnew"));
    assert_eq!(s.artist_page_loading.as_deref(), Some("UCnew"));
    let _ = s.view();
    let _ = s.update(Message::ArtistMenu {
        id: "UCnew".into(),
        action: ArtistMenuAction::Recs,
    });
    assert!(s.pending_menu.is_some());
    let mut page = snapshot_artist_page();
    page.actions.recs = Some(yutu_core::ArtistRecs {
        hide_token: "HIDE".into(),
        unhide_token: "UNHIDE".into(),
        hidden: false,
    });
    let _ = s.update(Message::ArtistPageLoaded {
        channel_id: "UCnew".into(),
        result: Ok(page),
    });
    assert!(s.pending_menu.is_none());
    assert!(
        s.artist_pages["UCnew"]
            .actions
            .recs
            .as_ref()
            .unwrap()
            .hidden
    );
}

#[test]
fn library_album_ids_are_saved_once_found() {
    let mut s = test_state();
    let route = AppState::album_route("yaxzerothree", "Juna Field");
    s.album_resolving = Some(route.clone());
    let _ = s.update(Message::AlbumBrowseResolved {
        route_id: route.clone(),
        title: "yaxzerothree".into(),
        result: Ok("MPREb_HL2QTRAh5qM".into()),
    });
    let store = yutu_core::LibraryStore::open(&s.library_path).unwrap();
    let raw = store.get_pref(ALBUM_LINKS_PREF).unwrap().unwrap();
    assert_eq!(
        AppState::parse_album_links(&raw),
        vec![(route.clone(), "MPREb_HL2QTRAh5qM".to_string())]
    );
    // Saving again replaces, never duplicates.
    s.remember_album_link(&route, "MPREb_other");
    let raw = store.get_pref(ALBUM_LINKS_PREF).unwrap().unwrap();
    assert_eq!(AppState::parse_album_links(&raw).len(), 1);
    // A fresh start knows it: the link is instant, no lookup.
    let (fresh, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(
        fresh.album_share_link(&route).as_deref(),
        Some("https://music.youtube.com/browse/MPREb_other")
    );
    // Only library routes with a real album id are kept.
    let parsed = AppState::parse_album_links(
        r#"[["ax-A\u001fB","MPREb_ok"],["MPREb_x","MPREb_y"],["ax-C","not an id"]]"#,
    );
    assert_eq!(
        parsed,
        vec![("ax-A\u{1f}B".to_string(), "MPREb_ok".to_string())]
    );
    assert!(AppState::parse_album_links("garbage").is_empty());
}

#[test]
fn karaoke_runs_map_levels_onto_broken_verses() {
    let joined = |runs: &[(String, f32)]| runs.iter().map(|(t, _)| t.as_str()).collect::<String>();
    // Spaces turned into breaks keep the mapping; equal shades merge.
    let lv = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let runs = karaoke_runs("Hello\nroad", "Hello road", &lv);
    assert_eq!(joined(&runs), "Hello\nroad");
    assert_eq!(
        runs,
        [("Hello\n".to_string(), 1.0), ("road".to_string(), 0.0)]
    );
    // A break inside a long word takes its neighbor's shade.
    let runs = karaoke_runs("abc\ndef", "abcdef", &[1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    assert_eq!(runs, [("abc\n".to_string(), 1.0), ("def".to_string(), 0.0)]);
    // The soft edge: a gradient of eased in-between shades, brightest
    // first, every one a valid blend.
    let runs = karaoke_runs("abcd", "abcd", &[1.0, 0.7, 0.3, 0.0]);
    assert_eq!(joined(&runs), "abcd");
    assert_eq!(runs.len(), 4);
    assert!(runs.windows(2).all(|w| w[0].1 > w[1].1));
    assert!(runs.iter().all(|(_, s)| (0.0..=1.0).contains(s)));
    // Multibyte text maps per char, never per byte.
    let runs = karaoke_runs("사랑\n해요", "사랑 해요", &[1.0, 1.0, 1.0, 0.0, 0.0]);
    assert_eq!(runs[0], ("사랑\n".to_string(), 1.0));
    // Leading whitespace in the source keeps the indices aligned.
    let runs = karaoke_runs("ab", " ab", &[0.0, 1.0, 0.0]);
    assert_eq!(runs, [("a".to_string(), 1.0), ("b".to_string(), 0.0)]);
}

/// A playing song whose shown lyrics carry word timing.
fn karaoke_state() -> AppState {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    s.lyrics_cache.insert(
        ("m1".into(), LyricsProvider::Lrclib),
        yutu_core::LyricsResult {
            plain: "Hello road".into(),
            synced: vec![yutu_core::LyricLine {
                start_ms: 1_000,
                text: "Hello road".into(),
                translations: Default::default(),
                words: vec![
                    yutu_core::LyricWord {
                        start_ms: 1_000,
                        end_ms: 2_000,
                        text: "Hello ".into(),
                    },
                    yutu_core::LyricWord {
                        start_ms: 2_000,
                        end_ms: 3_000,
                        text: "road".into(),
                    },
                ],
                romanized: None,
                romanized_words: Vec::new(),
            }],
            instrumental: false,
        },
    );
    s.paused = false;
    s
}

#[test]
fn karaoke_clock_runs_only_with_word_lyrics_on_screen() {
    let mut s = karaoke_state();
    // Nothing showing lyrics: no fast clock.
    s.drawer_open = false;
    assert!(!s.karaoke_running());
    s.drawer_open = true;
    assert!(s.karaoke_running());
    // Paused: the words stand still, so does the clock.
    s.paused = true;
    assert!(!s.karaoke_running());
    s.paused = false;
    // Line-timed lyrics never need it.
    s.lyrics_cache
        .get_mut(&("m1".to_string(), LyricsProvider::Lrclib))
        .unwrap()
        .synced[0]
        .words
        .clear();
    assert!(!s.karaoke_running());
}

#[test]
fn karaoke_tick_leaves_held_clocks_alone() {
    let mut s = karaoke_state();
    let now = std::time::Instant::now();
    // A fresh seek holds its manual clock: the word tick never
    // overwrites it with the (stale) backend position.
    s.position_secs = 42.0;
    s.seek_hold_until = Some(now + std::time::Duration::from_secs(1));
    let _ = s.update(Message::KaraokeTick(now));
    assert_eq!(s.position_secs, 42.0);
    s.seek_hold_until = None;
    s.paused = true;
    let _ = s.update(Message::KaraokeTick(now));
    assert_eq!(s.position_secs, 42.0);
    // Free-running: it reads the backend (none in tests: 0).
    s.paused = false;
    let _ = s.update(Message::KaraokeTick(now));
    assert_eq!(s.position_secs, 0.0);
}

#[test]
fn provider_romanization_shows_under_the_romaji_switch() {
    let mut s = test_state();
    s.queue.push(mk_track("m1", "T", "A"));
    let lyrics = yutu_core::LyricsResult {
        plain: "사랑\nlove".into(),
        synced: vec![
            yutu_core::LyricLine {
                start_ms: 0,
                text: "사랑".into(),
                romanized: Some("sarang".into()),
                ..Default::default()
            },
            yutu_core::LyricLine {
                start_ms: 2_000,
                text: "love".into(),
                ..Default::default()
            },
        ],
        instrumental: false,
    };
    let _ = s.update(Message::LyricsReady {
        track_id: "m1".into(),
        provider: LyricsProvider::Lrclib,
        result: Ok(lyrics),
    });
    // Not Japanese, yet romanizable: the stepper offers the toggle.
    assert!(!s.lyrics_shown_japanese("m1"));
    assert!(s.lyrics_shown_romanizable("m1"));
    assert_eq!(s.romaji_line("사랑"), None, "off by default");
    s.lyrics_romaji = true;
    assert_eq!(s.romaji_line("사랑"), Some("sarang"));
    assert_eq!(s.romaji_line("love"), None);
    // A rebuild (cap, dictionary ready) keeps provider lines.
    s.romanize_all();
    assert_eq!(s.romaji_line("사랑"), Some("sarang"));
}

#[test]
fn karaoke_row_runs_split_at_verse_breaks() {
    let runs = vec![
        ("Hello\nro".to_string(), 1.0),
        ("ad".to_string(), 0.5),
        ("\nnext".to_string(), 0.0),
    ];
    let rows = karaoke_row_runs(runs);
    let texts: Vec<String> = rows
        .iter()
        .map(|r| r.iter().map(|(t, _)| t.as_str()).collect())
        .collect();
    assert_eq!(texts, ["Hello", "road", "next"]);
    // Shades survive the cut: the row mid-sweep keeps its gradient.
    assert_eq!(rows[1], [("ro".to_string(), 1.0), ("ad".to_string(), 0.5)]);
    // One row in, one row out.
    assert_eq!(
        karaoke_row_runs(vec![("ab".to_string(), 1.0)]),
        [vec![("ab".to_string(), 1.0)]]
    );
}

#[test]
fn romaji_sweeps_with_its_own_timing_or_follows_the_verse() {
    use crate::romaji::{RomajiLine, RomajiSource};
    use yutu_core::romaji::RomajiWord;
    use yutu_core::{LyricLine, LyricWord};
    let word = |s: u64, e: u64, t: &str| LyricWord {
        start_ms: s,
        end_ms: e,
        text: t.into(),
    };
    let mut s = test_state();
    s.lyrics_romaji = true;
    s.position_secs = 0.5;

    // Better Lyrics sent timed romanization: it fills on its own clock.
    let provider = LyricLine {
        start_ms: 0,
        text: "사랑".into(),
        romanized: Some("sarang".into()),
        romanized_words: vec![word(0, 400, "sa"), word(400, 1_000, "rang")],
        ..Default::default()
    };
    s.romaji_lines.insert(
        "사랑".into(),
        Some(RomajiLine {
            text: "sarang".into(),
            source: RomajiSource::Provider,
            words: Vec::new(),
        }),
    );
    let levels = s.romaji_sung_levels(&provider, None).expect("own timing");
    assert_eq!(levels.len(), 6);
    assert!(levels[0] > levels[5]);

    // Generated romaji follows the verse's fill, word by word.
    let verse = LyricLine {
        start_ms: 0,
        text: "君の名は".into(),
        words: vec![word(0, 500, "君の"), word(500, 1_000, "名は")],
        ..Default::default()
    };
    s.romaji_lines.insert(
        "君の名は".into(),
        Some(RomajiLine {
            text: "kimi no na wa".into(),
            source: RomajiSource::Dictionary,
            words: vec![
                RomajiWord {
                    text: "kimi ".into(),
                    from: 0,
                    to: 1,
                },
                RomajiWord {
                    text: "no ".into(),
                    from: 1,
                    to: 2,
                },
                RomajiWord {
                    text: "na ".into(),
                    from: 2,
                    to: 3,
                },
                RomajiWord {
                    text: "wa".into(),
                    from: 3,
                    to: 4,
                },
            ],
        }),
    );
    let verse_levels = verse.sung_levels(800, 1.0, 0.0).unwrap();
    let levels = s
        .romaji_sung_levels(&verse, Some(&verse_levels))
        .expect("follows the verse");
    assert_eq!(levels.len(), "kimi no na wa".chars().count());
    assert_eq!(levels[0], verse_levels[0], "kimi lights with 君");
    assert_eq!(levels[12], verse_levels[3], "wa lights with は");
    // No verse timing: nothing to follow.
    assert_eq!(s.romaji_sung_levels(&verse, None), None);
    // Switch off: no romaji, no sweep.
    s.lyrics_romaji = false;
    assert_eq!(s.romaji_sung_levels(&verse, Some(&verse_levels)), None);
}

#[test]
fn mini_wheel_rows_know_their_romaji() {
    use crate::mini_player::{wheel_layout, wheel_rows};
    let lines = wheel_layout(&["君の名は"], &[Some("kimi no na wa")], Some(0));
    let rows = wheel_rows(&lines);
    assert!(rows.iter().any(|r| !r.romaji && r.text == "君の名は"));
    assert!(rows.iter().any(|r| r.romaji && r.text == "kimi no na wa"));
}

/// Explicit twin of [`mk_track`].
fn mk_explicit(id: &str, title: &str, artist: &str) -> Track {
    Track {
        explicit: true,
        ..mk_track(id, title, artist)
    }
}

#[test]
fn hide_explicit_switch_defaults_off_and_persists() {
    let mut s = test_state();
    assert!(
        !s.hide_explicit,
        "explicit songs show until the user hides them"
    );
    let _ = s.update(Message::SetHideExplicit(true));
    assert!(s.hide_explicit);
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reloaded.hide_explicit, "the switch survives restarts");
    let _ = s.update(Message::SetHideExplicit(false));
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reloaded.hide_explicit);
}

#[test]
fn explicit_flag_is_sticky_in_the_catalog() {
    let mut s = test_state();
    s.register_tracks_mem(vec![mk_explicit("e1", "Loud", "A")]);
    // A source without the badge (radio fallback, old row) keeps it.
    let back = s.register_tracks_mem(vec![mk_track("e1", "Loud", "A")]);
    assert!(back[0].explicit);
    assert!(s.is_explicit(&mk_track("e1", "Loud", "A")));
    assert!(!s.is_explicit(&mk_track("c1", "Clean", "A")));
    // Off: nothing hides.
    assert!(!s.hides_track(&back[0]));
    s.hide_explicit = true;
    assert!(s.hides_track(&back[0]));
}

#[test]
fn hidden_explicit_songs_stay_out_of_autoplay_and_bulk_plays() {
    let mut s = test_state();
    s.audio = None;
    let _ = s.update(Message::SetHideExplicit(true));
    s.autoplay_for = Some("seed".into());
    let _ = s.update(Message::AutoplayReady {
        seed: "seed".into(),
        result: Ok(vec![
            mk_explicit("e1", "Loud", "A"),
            mk_track("c1", "Clean", "A"),
        ]),
    });
    assert!(!s.autoplay.iter().any(|t| t.id == "e1"));
    assert!(s.autoplay.iter().any(|t| t.id == "c1"));
    // Play from the third row: the hidden song between is skipped and
    // playback starts on the clicked song.
    let _ = s.queue_many_at(
        vec![
            mk_track("c2", "One", "B"),
            mk_explicit("e2", "Two", "B"),
            mk_track("c3", "Three", "B"),
        ],
        "List",
        2,
    );
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["c2", "c3"]);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("c3"));
    // Add to queue drops them too; an all-explicit add queues nothing.
    let _ = s.append_tracks(vec![mk_explicit("e3", "Three", "C")], "Album");
    assert!(!s.queue.items().iter().any(|t| t.id == "e3"));
    // Switch off: explicit songs ride along again.
    let _ = s.update(Message::SetHideExplicit(false));
    let _ = s.append_tracks(vec![mk_explicit("e3", "Three", "C")], "Album");
    assert!(s.queue.items().iter().any(|t| t.id == "e3"));
}

#[test]
fn turning_the_switch_on_prunes_the_autoplay_tail() {
    let mut s = test_state();
    s.autoplay = vec![mk_explicit("e1", "Loud", "A"), mk_track("c1", "Clean", "A")];
    let _ = s.update(Message::SetHideExplicit(true));
    let ids: Vec<&str> = s.autoplay.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["c1"]);
}

#[test]
fn explicit_songs_carry_the_label_and_hide_from_lists() {
    let mut s = test_state();
    s.page_artists.push(Artist {
        id: "UCe".into(),
        name: "Band".into(),
        thumbnail_url: None,
    });
    s.artist_full_loading = Some("UCe".into());
    let _ = s.update(Message::ArtistFullLoaded {
        channel_id: "UCe".into(),
        result: Ok(yutu_core::ArtistSongList {
            tracks: vec![
                mk_explicit("e1", "Loud Song", "Band"),
                mk_track("c1", "Clean Song", "Band"),
            ],
            total: None,
        }),
    });
    let _ = s.update(Message::OpenArtistSongs("UCe".into()));
    let size = iced::Size::new(1280.0, 800.0);
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Loud Song").is_ok());
        assert!(sim.find("E").is_ok(), "explicit rows show the label");
    }
    let _ = s.update(Message::SetHideExplicit(true));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    assert!(
        sim.find("Loud Song").is_err(),
        "hidden while the switch is on"
    );
    assert!(sim.find("Clean Song").is_ok());
    assert!(sim.find("E").is_err(), "no explicit row left to label");
}

#[test]
fn hidden_explicit_songs_leave_user_playlists_but_stay_stored() {
    let mut s = test_state();
    s.user_playlists.push(Playlist {
        id: "u1".into(),
        title: "Mine".into(),
        tracks: vec![
            mk_explicit("e1", "Loud Song", "Band"),
            mk_track("c1", "Clean Song", "Band"),
        ],
    });
    let _ = s.update(Message::SetHideExplicit(true));
    let _ = s.update(Message::OpenPlaylist("u1".into()));
    let size = iced::Size::new(1280.0, 800.0);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    assert!(sim.find("Loud Song").is_err());
    assert!(sim.find("Clean Song").is_ok());
    let pl = s.user_playlists.iter().find(|p| p.id == "u1").unwrap();
    assert_eq!(pl.tracks.len(), 2, "hiding never edits the playlist");
}

#[test]
fn now_playing_fullscreen_follows_the_drawer() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let windowed = s.center_width();
    // Turning it on opens Now Playing; the window goes fullscreen right
    // away, the chrome slides off over a few frames.
    let _ = s.update(Message::ToggleNpFullscreen);
    assert!(s.np_fullscreen && s.drawer_open && s.np_window_full);
    let _ = s.update(Message::Animate);
    let mid = s.center_width();
    assert!(mid > windowed && s.np_fs_anim < 1.0);
    settle(&mut s);
    assert_eq!(s.np_fs_anim, 1.0);
    assert!(s.center_width() > mid);
    assert!(s.np_two_col());
    // Edge to edge: no window padding, square sheet corners.
    assert_eq!(s.center_width(), 1280.0);
    assert_eq!(s.np_edge_pad(), 0.0);
    assert_eq!(s.np_top_pad(16.0), 0.0);
    assert_eq!(s.np_sheet_r(), 0.0);
    // Esc leaves fullscreen first: the chrome slides back before the
    // window leaves fullscreen mode.
    let _ = s.update(Message::CloseContext);
    assert!(!s.np_fullscreen && s.drawer_open);
    let _ = s.update(Message::Animate);
    assert!(
        s.np_window_full,
        "window restored before the chrome returned"
    );
    settle(&mut s);
    assert!(!s.np_window_full && s.np_fs_anim == 0.0);
    assert_eq!(s.center_width(), windowed);
    // The next Esc closes Now Playing.
    let _ = s.update(Message::CloseContext);
    assert!(!s.drawer_open);
    // Anything that closes the drawer leaves fullscreen too.
    let _ = s.update(Message::ToggleNpFullscreen);
    let _ = s.update(Message::ToggleDrawer);
    assert!(!s.np_fullscreen && !s.drawer_open);
    let _ = s.update(Message::ToggleNpFullscreen);
    s.navigate(Route::History);
    let _ = s.update(Message::Animate);
    assert!(!s.np_fullscreen);
    settle(&mut s);
    assert!(!s.np_window_full);
}

#[test]
fn now_playing_fullscreen_reentry_keeps_the_window() {
    // Back on before the chrome finished returning: the window never
    // left fullscreen, the chrome just slides away again.
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
    let _ = s.update(Message::ToggleNpFullscreen);
    settle(&mut s);
    let _ = s.update(Message::ToggleNpFullscreen);
    let _ = s.update(Message::Animate);
    let _ = s.update(Message::ToggleNpFullscreen);
    assert!(s.np_fullscreen && s.np_window_full);
    settle(&mut s);
    assert_eq!(s.np_fs_anim, 1.0);
}

#[test]
fn now_playing_fullscreen_bar_slides_on_hover() {
    let mut s = test_state();
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    s.queue.push(mk_track("m1", "T", "A"));
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    let _ = s.update(Message::ToggleNpFullscreen);
    settle(&mut s);
    // Hidden until the cursor nears the bottom edge, then it glides.
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 300.0)));
    settle(&mut s);
    assert_eq!(s.np_fs_bar, 0.0);
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 790.0)));
    assert!(s.animating());
    let _ = s.update(Message::Animate);
    assert!(s.np_fs_bar > 0.0 && s.np_fs_bar < 1.0);
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    settle(&mut s);
    assert_eq!(s.np_fs_bar, 1.0);
    // And back down once the cursor leaves.
    let _ = s.update(Message::CursorMoved(iced::Point::new(640.0, 300.0)));
    let _ = s.update(Message::Animate);
    assert!(s.np_fs_bar > 0.0 && s.np_fs_bar < 1.0);
    settle(&mut s);
    assert_eq!(s.np_fs_bar, 0.0);
    // Mid-transition layouts render too.
    let _ = s.update(Message::CloseContext);
    let _ = s.update(Message::Animate);
    let _ = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
}

#[test]
fn fullscreen_bar_stays_up_while_its_volume_card_is_open() {
    // The volume card floats above the bar's reveal band: reaching it
    // must not slide the bar (and the card with it) away.
    let mut s = test_state();
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    s.queue.push(mk_track("m1", "T", "A"));
    let _ = s.update(Message::ToggleNpFullscreen);
    settle(&mut s);
    let _ = s.update(Message::CursorMoved(iced::Point::new(1200.0, 790.0)));
    settle(&mut s);
    assert_eq!(s.np_fs_bar, 1.0);
    let _ = s.update(Message::VolumePopupOpen(true));
    let _ = s.update(Message::CursorMoved(iced::Point::new(1200.0, 550.0)));
    settle(&mut s);
    assert_eq!(s.np_fs_bar, 1.0, "the bar left with the card open");
    let _ = s.update(Message::VolumePopupOpen(false));
    settle(&mut s);
    assert_eq!(s.np_fs_bar, 0.0);
    // A card left open across a fullscreen switch never pins the bar.
    let _ = s.update(Message::VolumePopupOpen(true));
    let _ = s.update(Message::ToggleNpFullscreen);
    let _ = s.update(Message::ToggleNpFullscreen);
    assert!(!s.volume_popup_open);
}

#[test]
fn fullscreen_keys_toggle() {
    use iced::keyboard::{key::Named, Key, Modifiers};
    let s = test_state();
    for key in [Key::Character("f".into()), Key::Named(Named::F11)] {
        assert!(matches!(
            s.key_message(&key, Modifiers::empty()),
            Some(Message::ToggleNpFullscreen)
        ));
    }
}

#[test]
fn artist_page_reads_the_same_by_song_spelling_or_channel() {
    // Song rows capitalize the artist one way, the channel another:
    // "Go to artist" (song spelling) and a search hit (channel id)
    // must show the same name, photo and library counts.
    let mut s = test_state();
    let mut a = mk_track("v1", "Chop Suey!", "System Of A Down");
    a.album = Some("Toxicity".into());
    a.thumbnail_url = Some("https://example.com/album.jpg".into());
    s.catalog.insert("v1".into(), a);
    let mut b = mk_track("v2", "B.Y.O.B.", "System Of A Down");
    b.album = Some("Mezmerize".into());
    s.catalog.insert("v2".into(), b);
    s.page_artists.push(Artist {
        id: "UCsoad".into(),
        name: "System of A Down".into(),
        thumbnail_url: Some("https://example.com/band.jpg".into()),
    });
    assert_eq!(
        s.artist_channel_id("System Of A Down").as_deref(),
        Some("UCsoad")
    );
    for route in ["System Of A Down", "UCsoad"] {
        let name = s.resolve_artist_name(route);
        assert_eq!(name, "System of A Down", "{route}");
        assert_eq!(s.artist_tracks(&name).len(), 2, "{route}");
        assert_eq!(s.artist_albums(&name).len(), 2, "{route}");
        assert!(
            s.artist_photo(&name)
                .is_some_and(|u| u.contains("band.jpg")),
            "{route}"
        );
    }
    // Synthetic album cards keep the songs' own spelling, so their
    // album pages still find the tracks.
    let album = s.artist_albums("System of A Down").remove(0);
    assert_eq!(s.album_tracks(&album.id).len(), 1);
}

#[test]
fn artist_header_never_flashes_a_library_cover_while_loading() {
    // A name route ("Go to artist") paints before its channel is
    // known: the header waits for the channel's own photo instead of
    // showing a library album cover the real photo then replaces.
    let mut s = test_state();
    let mut t = mk_track("v1", "Monster", "Skillet");
    t.thumbnail_url = Some("https://example.com/album.jpg".into());
    s.catalog.insert("v1".into(), t);
    s.route = Route::Artist("Skillet".into());
    // Channel lookup in flight.
    s.artist_resolving = Some("Skillet".into());
    assert_eq!(s.artist_header_photo("Skillet"), None);
    // Channel known, its page still loading.
    s.artist_resolving = None;
    s.artist_alias.insert("Skillet".into(), "UCsk".into());
    s.artist_page_loading = Some("UCsk".into());
    assert_eq!(s.artist_header_photo("Skillet"), None);
    // The page lands: the channel's own photo, never the cover.
    s.artist_page_loading = None;
    s.store_artist_page(
        "UCsk".into(),
        yutu_core::ArtistPage {
            name: "Skillet".into(),
            thumbnail_url: Some("https://example.com/band.jpg".into()),
            ..Default::default()
        },
    );
    assert!(s
        .artist_header_photo("Skillet")
        .is_some_and(|u| u.contains("band.jpg")));
    // Nothing loading and no channel (offline): the fallback fills in.
    s.artist_alias.clear();
    s.artist_meta.clear();
    s.page_artists.clear();
    s.artist_pages.clear();
    assert!(s
        .artist_header_photo("Skillet")
        .is_some_and(|u| u.contains("album.jpg")));
}

#[test]
fn artist_banner_prefers_the_page_header_image() {
    let mut s = test_state();
    s.artist_alias.insert("Queen".into(), "UCq".into());
    // No page yet: the banner falls back to the header photo (none here).
    assert_eq!(s.artist_banner_url("Queen"), s.artist_header_photo("Queen"));
    let mut page = yutu_core::ArtistPage {
        name: "Queen".into(),
        thumbnail_url: Some("https://lh3.example/q=w2880-h1200-p-l90-rj".into()),
        ..Default::default()
    };
    page.shelves.clear();
    s.artist_pages.insert("UCq".into(), page);
    // The wide header image, resized with its aspect kept.
    assert_eq!(
        s.artist_banner_url("Queen").as_deref(),
        Some("https://lh3.example/q=w1440-h600-p-l90-rj")
    );
}

/// A server playlist holding one song twice (sync mirrors it as is),
/// stored and loaded, with the detail page open.
fn state_with_duplicate_playlist() -> (AppState, String) {
    let mut s = test_state();
    let pid = "PLdup1".to_string();
    let tracks = vec![
        mk_track("a", "A", "X"),
        mk_track("dup", "Twice", "X"),
        mk_track("b", "B", "X"),
        mk_track("dup", "Twice", "X"),
    ];
    let store = LibraryStore::open(&s.library_path).unwrap();
    store.sync_server_playlist(&pid, "Rock", &tracks).unwrap();
    s.user_playlists.push(yutu_core::Playlist {
        id: pid.clone(),
        title: "Rock".into(),
        tracks,
    });
    s.route = Route::PlaylistDetail(pid.clone());
    (s, pid)
}

#[test]
fn duplicate_playlist_rows_hover_one_at_a_time() {
    let (mut s, _) = state_with_duplicate_playlist();
    let _ = s.update(Message::TrackHover(Some(playlist_row_hover_key("dup", 3))));
    assert_eq!(s.pl_hover, Some(3));
    // The other copy's key is a different hover, never the same row.
    assert_ne!(
        playlist_row_hover_key("dup", 1),
        playlist_row_hover_key("dup", 3)
    );
    // Entering the other copy, then leaving the first, keeps the new one.
    let _ = s.update(Message::TrackHover(Some(playlist_row_hover_key("dup", 1))));
    let _ = s.update(Message::TrackExit(playlist_row_hover_key("dup", 3)));
    assert_eq!(s.pl_hover, Some(1));
    // Leaving the hovered row clears it.
    let _ = s.update(Message::TrackExit(playlist_row_hover_key("dup", 1)));
    assert!(s.pl_hover.is_none());
    // A stale index (list changed under the cursor) names no row.
    let _ = s.update(Message::TrackHover(Some(playlist_row_hover_key("dup", 2))));
    assert!(s.pl_hover.is_none());
}

#[test]
fn removing_a_duplicate_playlist_row_keeps_the_other_copy() {
    let (mut s, pid) = state_with_duplicate_playlist();
    let _ = s.update(Message::OpenPlaylistEntryMenu {
        playlist_id: pid.clone(),
        index: 3,
        track_id: "dup".into(),
    });
    assert_eq!(s.context_menu.as_deref(), Some("dup"));
    let entry = s.context_entry.clone().expect("menu knows its row");
    assert_eq!(entry.occurrence, 1);
    let _ = s.update(Message::RemovePlaylistEntry {
        playlist_id: entry.playlist_id,
        track_id: entry.track_id,
        occurrence: entry.occurrence,
    });
    let ids = |s: &AppState| -> Vec<String> {
        s.user_playlists[0]
            .tracks
            .iter()
            .map(|t| t.id.clone())
            .collect()
    };
    assert_eq!(ids(&s), ["a", "dup", "b"]);
    assert!(s.context_menu.is_none());
    // The store dropped one row too, and the server push removes one
    // copy only while two remain (a replay never takes the second).
    let store = LibraryStore::open(&s.library_path).unwrap();
    let stored: Vec<String> = store
        .user_playlists()
        .unwrap()
        .into_iter()
        .find(|p| p.id == pid)
        .unwrap()
        .tracks
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(stored, ["a", "dup", "b"]);
    // Offline builds push nothing, so they record no pending row.
    #[cfg(feature = "innertube")]
    {
        let pending = store.pending_ops().unwrap();
        assert!(pending
            .iter()
            .any(|p| p.op == "remove" && p.title.as_deref() == Some("1/1")));
    }
    // The last copy left is a plain remove.
    let _ = s.update(Message::RemovePlaylistEntry {
        playlist_id: pid.clone(),
        track_id: "dup".into(),
        occurrence: 0,
    });
    assert_eq!(ids(&s), ["a", "b"]);
}

#[test]
fn menus_from_other_lists_carry_no_playlist_row() {
    let (mut s, pid) = state_with_duplicate_playlist();
    let _ = s.update(Message::OpenPlaylistEntryMenu {
        playlist_id: pid,
        index: 1,
        track_id: "dup".into(),
    });
    assert!(s.context_entry.is_some());
    // Any other row's menu forgets it (no remove of a stale copy).
    let _ = s.update(Message::OpenContext("dup".into()));
    assert!(s.context_entry.is_none());
}

#[cfg(feature = "innertube")]
#[test]
fn one_copy_remove_titles_parse() {
    let k = AppState::parse_remove_copy("1/2").unwrap();
    assert_eq!((k.occurrence, k.keep), (1, 2));
    assert!(AppState::parse_remove_copy("junk").is_none());
    assert!(AppState::parse_remove_copy("1/").is_none());
}

#[test]
fn autoplay_switch_persists_and_off_drops_the_tail() {
    let mut s = test_state();
    s.audio = None;
    assert!(s.autoplay_enabled, "autoplay starts on");
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("a1", "Next", "X")]),
    });
    assert_eq!(s.autoplay.len(), 1);
    let _ = s.update(Message::SetAutoplay(false));
    assert!(s.autoplay.is_empty(), "off empties the Autoplay list");
    assert_eq!(s.autoplay_for, None);
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reloaded.autoplay_enabled, "the switch survives restarts");
    // Off: a click plays without asking for a tail, and a late answer
    // for an earlier seed lands nowhere.
    let _ = s.update(Message::PlayNow("m2".into()));
    assert_eq!(s.autoplay_for, None);
    assert_eq!(s.autoplay_seed(), None);
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("a2", "Late", "X")]),
    });
    assert!(s.autoplay.is_empty());
    let _ = s.update(Message::SetAutoplay(true));
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert!(reloaded.autoplay_enabled);
}

#[test]
fn autoplay_seeds_from_the_queue_end_for_any_source() {
    let mut s = test_state();
    s.audio = None;
    // A list played as a whole (album, playlist, artist) gets a tail
    // seeded by its last song.
    let _ = s.play_fresh(
        vec![
            mk_track("p1", "One", "A"),
            mk_track("p2", "Two", "A"),
            mk_track("p3", "Three", "A"),
        ],
        "Album",
        false,
    );
    assert_eq!(s.autoplay_seed().as_deref(), Some("p3"));
    #[cfg(feature = "innertube")]
    {
        let _ = s.update(Message::Tick(std::time::Instant::now()));
        assert_eq!(s.autoplay_for.as_deref(), Some("p3"));
        // One request per seed: nothing new comes back, no retry loop.
        let _ = s.update(Message::AutoplayReady {
            seed: "p3".into(),
            result: Ok(vec![mk_track("p2", "Two", "A")]),
        });
        assert!(s.autoplay.is_empty());
        assert_eq!(s.autoplay_seed(), None);
    }
}

#[test]
#[cfg(feature = "innertube")]
fn autoplay_refills_once_the_last_song_of_the_queue_plays() {
    let mut s = test_state();
    s.audio = None;
    let _ = s.update(Message::PlayNow("m1".into()));
    let _ = s.update(Message::AutoplayReady {
        seed: "m1".into(),
        result: Ok(vec![mk_track("a1", "Next", "X")]),
    });
    assert_eq!(s.autoplay_seed(), None, "a tail is waiting");
    // The tail's last song moves in and plays: the queue is about to
    // run dry, so its mix is asked for.
    assert!(s.advance_queue());
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("a1"));
    assert!(s.autoplay.is_empty());
    let _ = s.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(s.autoplay_for.as_deref(), Some("a1"));
    let _ = s.update(Message::AutoplayReady {
        seed: "a1".into(),
        result: Ok(vec![mk_track("a2", "More", "Y")]),
    });
    assert_eq!(s.peek_next_id().as_deref(), Some("a2"));
}

/// Button and menu labels never break or overflow, in every language
/// plus a pseudo-locale about a third longer than English (so a new,
/// longer translation is caught before it ships): each label renders
/// at its full one-line width in the update, sign-out, delete and
/// rename dialogs and in the song and playlist context menus, at a
/// phone, a medium and a normal window.
#[test]
fn button_and_menu_labels_fit_in_every_language() {
    struct Pseudo;
    impl Drop for Pseudo {
        fn drop(&mut self) {
            crate::i18n::PSEUDO_LOCALE.with(|p| p.set(false));
        }
    }
    let _reset = Pseudo;
    let langs = Language::ALL
        .iter()
        .map(|l| (*l, false))
        .chain([(Language::English, true)]);
    let scenes = [
        "update",
        #[cfg(feature = "innertube")]
        "signout",
        #[cfg(feature = "innertube")]
        "queueoffer",
        "delete",
        "rename",
        "songmenu",
        "playlistmenu",
        "npmenu",
        "npvocals",
        "savedialog",
        "savenew",
    ];
    let mut failures = Vec::new();
    for (lang, pseudo) in langs {
        crate::i18n::PSEUDO_LOCALE.with(|p| p.set(pseudo));
        let tag = if pseudo {
            "pseudo".to_string()
        } else {
            format!("{lang:?}")
        };
        for size in [
            iced::Size::new(360.0, 720.0),
            iced::Size::new(900.0, 800.0),
            iced::Size::new(1280.0, 800.0),
        ] {
            for scene in scenes {
                let mut s = test_state();
                s.language = lang;
                let tracks: Vec<Track> = (0..4)
                    .map(|i| mk_track(&format!("t{i}"), &format!("Song {i}"), "Artist"))
                    .collect();
                for t in &tracks {
                    s.queue.push(t.clone());
                    s.catalog.insert(t.id.clone(), t.clone());
                }
                let _ = s.update(Message::CreatePlaylist("Road trip".into()));
                let pid = s
                    .user_playlists
                    .iter()
                    .find(|p| p.title == "Road trip")
                    .map(|p| p.id.clone())
                    .unwrap();
                let _ = s.update(Message::WindowResized(size));
                let l = s.language;
                // (label, px size) this scene must show at full width.
                let labels: Vec<(String, f32)> = match scene {
                    "update" => {
                        let _ = s.update(Message::UpdateCheckCompleted {
                            result: Ok(yutu_core::UpdateInfo {
                                latest_tag: "v9.9.9".into(),
                                html_url: "https://example.test/r".into(),
                                notes: "Notes.".into(),
                                newer: true,
                            }),
                        });
                        vec![l.update_and_restart(), l.omit_version(), l.update_later()]
                            .into_iter()
                            .map(|x| (x, ICON_PILL_TEXT))
                            .collect()
                    }
                    #[cfg(feature = "innertube")]
                    "signout" => {
                        s.pending_signout = true;
                        vec![
                            (l.sign_out(), ICON_PILL_TEXT),
                            (l.stay_signed_in(), ICON_PILL_TEXT),
                        ]
                    }
                    #[cfg(feature = "innertube")]
                    "queueoffer" => {
                        s.offer_queue_for_tests(tracks.clone());
                        vec![
                            (l.queue_offer_continue(), ICON_PILL_TEXT),
                            (l.queue_offer_dismiss(), ICON_PILL_TEXT),
                        ]
                    }
                    "delete" => {
                        s.pending_playlist_delete = Some(pid.clone());
                        vec![
                            (l.delete_playlist(), ICON_PILL_TEXT),
                            (l.keep_playlist(), ICON_PILL_TEXT),
                        ]
                    }
                    "rename" => {
                        s.pending_playlist_rename = Some(pid.clone());
                        vec![(l.rename_playlist_cancel(), ICON_PILL_TEXT)]
                    }
                    "savedialog" | "savenew" => {
                        use crate::save_to_playlist::{SaveMsg, SaveTarget};
                        let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Song(
                            tracks[0].id.clone(),
                        ))));
                        if scene == "savenew" {
                            let _ = s.update(Message::Save(SaveMsg::NewStart));
                            let _ = s.update(Message::Save(SaveMsg::NewTitle("Gym".into())));
                            vec![
                                (l.new_playlist_cancel(), ICON_PILL_TEXT),
                                (l.new_playlist_create(), ICON_PILL_TEXT),
                            ]
                        } else {
                            vec![(l.new_playlist(), ICON_PILL_TEXT)]
                        }
                    }
                    "songmenu" => {
                        s.autoplay = vec![tracks[3].clone()];
                        let _ = s.update(Message::CursorMoved(iced::Point::new(40.0, 40.0)));
                        let _ = s.update(Message::OpenContext(tracks[3].id.clone()));
                        l.context_menu_labels()
                            .into_iter()
                            .map(|x| (x, 14.0))
                            .collect()
                    }
                    "npmenu" => {
                        // Now Playing options with translation on (its
                        // language row shows).
                        let _ = s.update(Message::QueueJump(0));
                        s.drawer_open = true;
                        s.drawer_anim = 1.0;
                        s.translate.on = true;
                        s.karaoke = true;
                        let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
                        vec![
                            l.np_lyrics_provider(),
                            l.np_translate(),
                            l.np_lyrics_size(),
                            l.np_karaoke(),
                            l.np_karaoke_vocals(),
                        ]
                        .into_iter()
                        .map(|x| (x, 13.0))
                        .collect()
                    }
                    "npvocals" => {
                        // The karaoke Vocals page with its lead row.
                        let _ = s.update(Message::QueueJump(0));
                        s.drawer_open = true;
                        s.drawer_anim = 1.0;
                        s.karaoke = true;
                        let _ = s.update(Message::OpenSelectMenu(SelectMenu::NowPlaying));
                        let _ = s.update(Message::KaraokeShowVocals(true));
                        vec![(l.np_karaoke_vocals(), 13.0), (l.np_karaoke_lead(), 13.0)]
                    }
                    _ => {
                        let _ = s.update(Message::OpenPlaylist(pid.clone()));
                        let _ = s.update(Message::CursorMoved(iced::Point::new(40.0, 40.0)));
                        let _ = s.update(Message::OpenPlaylistMenu(pid.clone()));
                        l.context_menu_labels()
                            .into_iter()
                            .map(|x| (x, 14.0))
                            .collect()
                    }
                };
                s.modal_anim = 1.0;
                for _ in 0..80 {
                    let _ = s.update(Message::Animate);
                }
                let settings = iced::Settings {
                    fonts: crate::fonts::bundled_fonts(),
                    default_font: crate::fonts::body_font(),
                    ..iced::Settings::default()
                };
                let mut sim = iced_test::Simulator::with_size(settings, size, s.view());
                let mut seen = 0;
                let mut cut: Vec<String> = Vec::new();
                let _ = sim.find(|c: iced_test::selector::Candidate<'_>| -> Option<()> {
                    if let iced_test::selector::Candidate::Text {
                        content, bounds, ..
                    } = c
                    {
                        if let Some((_, px)) = labels.iter().find(|(x, _)| x == content) {
                            // Same text at another size (a page pill
                            // sharing the menu label) is not this label:
                            // match by its line height (1.3 x size), one
                            // line or a wrapped few.
                            let line = px * 1.3;
                            let lines = (bounds.height / line).round().max(1.0);
                            if (bounds.height - lines * line).abs() > 0.6 * lines {
                                return None;
                            }
                            seen += 1;
                            // Now Playing's options are body text; every
                            // other label here is a Medium button.
                            let full = if scene.starts_with("np") {
                                crate::fonts::body_text_width(content, *px)
                            } else {
                                crate::fonts::button_text_width(content, *px)
                            };
                            if lines > 1.0 || bounds.width + 1.0 < full {
                                cut.push(format!(
                                    "{content:?} {:.0}px of {full:.0}px",
                                    bounds.width
                                ));
                            }
                        }
                    }
                    None
                });
                assert!(seen > 0, "{tag} {scene} at {size:?}: no label rendered");
                for c in cut {
                    failures.push(format!("{tag} {scene} {}x{}: {c}", size.width, size.height));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "labels cut short:\n{}",
        failures.join("\n")
    );
}

#[cfg(feature = "romaji")]
#[test]
fn a_romaji_job_never_overwrites_the_providers_romanization() {
    use crate::romaji::{RomajiLine, RomajiSource};
    let mut s = test_state();
    s.lyrics_romaji = true;
    s.romaji_lines.insert(
        "君の名は".into(),
        Some(RomajiLine {
            text: "kimi no na wa".into(),
            source: RomajiSource::Provider,
            words: Vec::new(),
        }),
    );
    // A job that ran while the provider's lines landed hands back its own.
    let _ = s.update(Message::RomajiReady(Ok(vec![
        ("君の名は".into(), Some(RomajiLine::from("kiminonaha"))),
        ("夜".into(), Some(RomajiLine::from("yoru"))),
    ])));
    assert_eq!(s.romaji_line("君の名は"), Some("kimi no na wa"));
    assert_eq!(s.romaji_line("夜"), Some("yoru"));
}

/// A Queen-like All response: artist top result with its own card
/// songs, then albums first in the server's mixed order.
fn queen_all() -> yutu_core::SearchAll {
    use yutu_core::{Album, Artist, MixedRef, SearchAll, SearchChipKind, TopHit, TopKind};
    let mixed = |kind: u8, id: &str| MixedRef {
        kind,
        id: id.into(),
    };
    let mut video = art_track("vid");
    video.is_video = true;
    let artist = |id: &str, name: &str| Artist {
        id: id.into(),
        name: name.into(),
        thumbnail_url: Some(format!("https://example.invalid/{id}.jpg=w60-h60-l90-rj")),
    };
    SearchAll {
        top: Some(TopHit {
            kind: TopKind::Artist,
            id: "UCqueen".into(),
            title: "Queen".into(),
            artist: String::new(),
            thumbnail_url: None,
            plays: None,
        }),
        top_tracks: vec![art_track("bo"), art_track("ml")],
        tracks: vec![
            art_track("love"),
            art_track("crazy"),
            art_track("who"),
            video,
        ],
        artists: vec![artist("UCqueen", "Queen"), artist("UCbee", "Queen Bee")],
        albums: vec![Album {
            id: "MPREgh".into(),
            title: "Greatest Hits".into(),
            artist: "Queen".into(),
            year: Some(1981),
            thumbnail_url: Some("https://example.invalid/gh.jpg=w60-h60-l90-rj".into()),
        }],
        playlists: vec![PlaylistHit {
            id: "VLpq".into(),
            title: "Presenting Queen".into(),
            author: "YouTube Music".into(),
            detail: "38 songs".into(),
            thumbnail_url: Some("https://example.invalid/pq.jpg=w60-h60-l90-rj".into()),
        }],
        mixed: vec![
            mixed(2, "MPREgh"),
            mixed(0, "love"),
            mixed(0, "crazy"),
            mixed(0, "vid"),
            mixed(3, "VLpq"),
            mixed(0, "who"),
            mixed(1, "UCbee"),
        ],
        chips: vec![
            SearchChipKind::Artists,
            SearchChipKind::Albums,
            SearchChipKind::Songs,
            SearchChipKind::Videos,
            SearchChipKind::FeaturedPlaylists,
            SearchChipKind::CommunityPlaylists,
        ],
    }
}

#[test]
fn all_plan_lists_card_songs_beside_the_hero_and_groups_the_rest() {
    let all = queen_all();
    let plan = all_plan(&all, |_| false);
    assert!(matches!(plan.hero, Some(SearchHit::Artist(a)) if a.id == "UCqueen"));
    // The card's own songs first, topped up with the best song rows
    // (never the video) up to the cap.
    let side: Vec<&str> = plan.side.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(side, ["bo", "ml", "love", "crazy", "who"]);
    assert!(!plan.side_videos());
    // Kinds in the order the server ranked their best hit; songs
    // beside the hero never repeat below.
    let kinds: Vec<SearchFilter> = plan.sections.iter().map(AllSection::filter).collect();
    assert_eq!(
        kinds,
        [
            SearchFilter::Albums,
            SearchFilter::Videos,
            SearchFilter::Playlists,
            SearchFilter::Artists,
        ]
    );
    // Songs past the side cap never open a second Songs section:
    // the side heading's Show all holds them.
    let mut more = queen_all();
    more.tracks.push(art_track("lazing"));
    more.mixed.push(yutu_core::MixedRef {
        kind: 0,
        id: "lazing".into(),
    });
    let plan = all_plan(&more, |_| false);
    assert_eq!(plan.side.len(), SEARCH_SIDE_MAX);
    assert!(!plan
        .sections
        .iter()
        .any(|s| s.filter() == SearchFilter::Songs));
    // Hidden songs drop out everywhere.
    let plan = all_plan(&all, |t| t.id == "bo" || t.id == "love");
    let side: Vec<&str> = plan.side.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(side, ["ml", "crazy", "who"]);
    // No top result: nothing beside it, every song in its section.
    let mut bare = queen_all();
    bare.top = None;
    bare.tracks.clear();
    bare.artists.clear();
    bare.albums.clear();
    bare.playlists.clear();
    assert!(all_plan(&bare, |_| false).hero.is_none());
}

#[test]
fn video_top_result_lists_its_other_cuts_as_videos() {
    use yutu_core::{SearchAll, TopHit, TopKind};
    let mut live = art_track("live");
    live.is_video = true;
    let mut top = art_track("top");
    top.is_video = true;
    let all = SearchAll {
        top: Some(TopHit {
            kind: TopKind::Video,
            id: "top".into(),
            title: "top".into(),
            artist: "A".into(),
            thumbnail_url: None,
            plays: None,
        }),
        tracks: vec![top, art_track("song")],
        top_tracks: vec![live],
        mixed: vec![yutu_core::MixedRef {
            kind: 0,
            id: "song".into(),
        }],
        ..Default::default()
    };
    let plan = all_plan(&all, |_| false);
    let side: Vec<&str> = plan.side.iter().map(|t| t.id.as_str()).collect();
    // A video card tops up with videos only: the song keeps its section.
    assert_eq!(side, ["live"]);
    assert!(plan.side_videos());
    assert_eq!(plan.sections.len(), 1);
    assert_eq!(plan.sections[0].filter(), SearchFilter::Songs);
}

#[test]
fn search_chips_follow_youtube_order_and_labels() {
    use yutu_core::SearchChipKind;
    let all = queen_all();
    assert_eq!(
        search_chip_row(&all, SearchFilter::All),
        [
            SearchFilter::Artists,
            SearchFilter::Albums,
            SearchFilter::Songs,
            SearchFilter::Videos,
            SearchFilter::FeaturedPlaylists,
            SearchFilter::Playlists,
        ]
    );
    // Older caches (no chips): the fixed row.
    let bare = yutu_core::SearchAll::default();
    assert_eq!(
        search_chip_row(&bare, SearchFilter::All),
        [
            SearchFilter::Songs,
            SearchFilter::Albums,
            SearchFilter::Artists,
            SearchFilter::Playlists,
        ]
    );
    // A pick the query lacks keeps its chip.
    let few = yutu_core::SearchAll {
        chips: vec![SearchChipKind::Songs],
        ..Default::default()
    };
    assert_eq!(
        search_chip_row(&few, SearchFilter::Videos),
        [SearchFilter::Songs, SearchFilter::Videos]
    );
    let s = test_state();
    assert_eq!(
        s.search_filter_label(SearchFilter::Playlists, true),
        "Community playlists"
    );
    assert_eq!(
        s.search_filter_label(SearchFilter::Playlists, false),
        "Playlists"
    );
    assert_eq!(
        s.search_filter_label(SearchFilter::FeaturedPlaylists, true),
        "Featured playlists"
    );
    assert_eq!(SearchFilter::FeaturedPlaylists.ctl_name(), "featured");
    // Narrowing keeps the chips, and the card songs while the card
    // still matches.
    let narrowed = filter_all(&all, "queen");
    assert_eq!(narrowed.chips, all.chips);
    let gone = filter_all(&all, "zzz");
    assert!(gone.top_tracks.is_empty());
}

#[test]
fn search_all_tab_renders_at_every_width_and_slots_match() {
    redirect_art_cache();
    let mut s = test_state();
    s.route = Route::Search;
    s.search_query = "queen".into();
    s.all_results = queen_all();
    s.search_all_base = queen_all();
    s.results.tracks = vec![art_track("love")];
    s.results.videos = vec![art_track("vid")];
    s.results.featured_playlists = s.all_results.playlists.clone();
    for w in [400.0, 900.0, 1280.0, 1900.0] {
        let _ = s.update(Message::WindowResized(iced::Size::new(w, 800.0)));
        for f in [
            SearchFilter::All,
            SearchFilter::Videos,
            SearchFilter::FeaturedPlaylists,
            SearchFilter::Playlists,
        ] {
            s.search_filter = f;
            let _ = s.view();
            let _ = s.art_slots("body");
        }
    }
    // Wide: the tall card and the side rows start under one heading
    // row; the hero art sits inside the card padding.
    let _ = s.update(Message::WindowResized(iced::Size::new(1600.0, 900.0)));
    s.search_filter = SearchFilter::All;
    assert!(s.search_split());
    let slots = s.art_slots("body");
    let y_of = |key: &str| {
        slots
            .iter()
            .find(|(u, _)| u.contains(key))
            .map(|(_, y)| *y)
            .unwrap_or_else(|| panic!("no slot for {key}: {slots:?}"))
    };
    let y0 = BODY_PAD + 34.0 + SEARCH_CHIPS_GAP + SEARCH_HEAD_H + SEARCH_HEAD_GAP;
    assert_eq!(y_of("/bo.jpg"), y0);
    assert_eq!(y_of("/ml.jpg"), y0 + ROW_PITCH);
    assert_eq!(y_of("/UCqueen.jpg"), y0 + 20.0);
    // Sections below, albums first (server order), as cards.
    let below = y0 + SEARCH_TOP_H + SEARCH_SECTION_GAP + SEARCH_HEAD_H + SEARCH_HEAD_GAP;
    assert_eq!(y_of("/gh.jpg"), below);
    // Narrow: compact card, then rows.
    let _ = s.update(Message::WindowResized(iced::Size::new(400.0, 800.0)));
    assert!(!s.search_split());
    let _ = s.view();
    // "Show all" opens the section's chip.
    let _ = s.update(Message::SetSearchFilter(SearchFilter::Videos));
    assert_eq!(s.search_filter, SearchFilter::Videos);
}

#[test]
fn search_page_glows_with_its_top_result() {
    let mut s = test_state();
    s.route = Route::Search;
    s.search_query = "queen".into();
    s.all_results = queen_all();
    let url = s.page_backdrop_url().expect("search backdrop");
    assert!(url.contains("UCqueen"), "{url}");
    // Other tabs keep the plain page.
    s.search_filter = SearchFilter::Albums;
    assert!(s.page_backdrop_url().is_none());
}

#[test]
fn answer_for_the_typed_query_shows_whole() {
    // The server's answer for the query on screen is never narrowed:
    // rows whose words span title and artist, or miss a word (other
    // artists' covers), stay.
    let mut s = test_state();
    s.search_query = "una muchacha y una guitarra sandro".into();
    let mut sandro = mk_track("s1", "Una Muchacha y una Guitarra", "Sandro");
    sandro.is_video = false;
    let cover = mk_track("c1", "Una Muchacha y Una Guitarra", "José Luis Rodríguez");
    let all = yutu_core::SearchAll {
        tracks: vec![sandro.clone(), cover.clone()],
        mixed: ["s1", "c1"]
            .into_iter()
            .map(|id| yutu_core::MixedRef {
                kind: 0,
                id: id.into(),
            })
            .collect(),
        ..Default::default()
    };
    let bundle = SearchBundle {
        all: all.clone(),
        filtered: SearchResults {
            tracks: vec![sandro, cover],
            ..Default::default()
        },
    };
    let _ = s.apply_search_hit("una muchacha y una guitarra sandro", bundle.clone());
    assert_eq!(s.all_results.tracks.len(), 2);
    assert_eq!(s.results.tracks.len(), 2);
    // An older query's answer landing late narrows to what is typed.
    let _ = s.apply_search_hit("una muchacha", bundle.clone());
    assert_eq!(s.all_results.tracks.len(), 1);
    assert_eq!(s.all_results.tracks[0].id, "s1");
    // Typing back to an answered query shows its whole answer.
    s.search_cache_put("una muchacha y una guitarra sandro", bundle);
    let _ = s.update(Message::SearchChanged(
        "una muchacha y una guitarra sandro ".into(),
    ));
    assert_eq!(s.all_results.tracks.len(), 2);
}

#[test]
fn clearing_the_search_box_keeps_the_last_results() {
    let mut s = test_state();
    s.route = Route::Search;
    s.search_query = "queen".into();
    s.results = SearchResults {
        tracks: vec![mk_track("q1", "Bohemian Rhapsody", "Queen")],
        ..Default::default()
    };
    s.all_results = yutu_core::SearchAll {
        tracks: s.results.tracks.clone(),
        ..Default::default()
    };
    // The x button and erasing to one letter both keep them.
    let _ = s.update(Message::HomeSearchChanged(String::new()));
    assert_eq!(s.results.tracks.len(), 1);
    assert_eq!(s.all_results.tracks.len(), 1);
    let _ = s.update(Message::HomeSearchChanged("q".into()));
    assert_eq!(s.results.tracks.len(), 1);
    // The page still renders them (not the empty hint).
    {
        let mut ui = iced_test::simulator(s.view());
        assert!(ui.find("Bohemian Rhapsody").is_ok());
    }
    // A new search replaces them.
    let _ = s.update(Message::HomeSearchChanged("abba".into()));
    assert!(s.results.tracks.is_empty());
}

/// Public playlists fetch their songs (online builds only).
#[cfg(feature = "innertube")]
#[test]
fn public_playlist_menu_queues_plays_next_and_adds_to_playlist() {
    use crate::save_to_playlist::{SaveMsg, SaveTarget};
    let mut s = test_state();
    s.results.playlists.push(PlaylistHit {
        id: "PLpub".into(),
        title: "Queen for the Holidays".into(),
        author: "Queen".into(),
        detail: "29 songs".into(),
        thumbnail_url: None,
    });
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    assert!(s.queue.jump_to(0));
    // The page header carries the menu button, and it opens.
    let _ = s.update(Message::OpenSearchPlaylist("PLpub".into()));
    let _ = s.view();
    let _ = s.update(Message::OpenSearchPlaylistMenu("PLpub".into()));
    assert_eq!(s.coll_menu, Some(CollectionMenu::Playlist("PLpub".into())));
    let _ = s.view();
    // Play next pressed before the songs landed waits for them.
    let _ = s.update(Message::PlaylistMenu {
        id: "PLpub".into(),
        action: PlaylistMenuAction::Next,
    });
    assert!(s.coll_menu.is_none());
    assert!(s.pending_menu.is_some());
    assert_eq!(s.queue.len(), 2);
    let _ = s.update(Message::RemotePlaylistLoaded {
        id: "PLpub".into(),
        result: Ok(vec![
            mk_track("p1", "Thank God It's Christmas", "Queen"),
            mk_track("m2", "Two", "A"),
        ]),
    });
    assert!(s.pending_menu.is_none());
    // In list order right after the live song; the queued m2 moved up.
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["m1", "p1", "m2"]);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m1"));
    // Add to queue appends at once now that the songs are known.
    let _ = s.update(Message::PlaylistMenu {
        id: "PLpub".into(),
        action: PlaylistMenuAction::Queue,
    });
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["m1", "p1", "m2", "p1", "m2"]);
    // Add to playlist: the dialog lists own playlists, a press adds
    // every song, then the row reads Added and is inert.
    let _ = s.update(Message::CreatePlaylist("Road".into()));
    let pid = s.user_playlists[0].id.clone();
    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Playlist(
        "PLpub".into(),
    ))));
    let _ = s.view();
    let msg = s.control_save_press(&pid, true).expect("row press");
    let _ = s.update(msg);
    assert!(s.save.open.is_some(), "the dialog stays open");
    let ids: Vec<&str> = s.user_playlists[0]
        .tracks
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ids, ["p1", "m2"]);
    assert!(s.control_save_press(&pid, true).is_err());
}

#[test]
fn own_playlist_menu_plays_next_and_copies_into_another() {
    use crate::save_to_playlist::{SaveMsg, SaveTarget};
    let mut s = test_state();
    s.user_playlists.push(yutu_core::Playlist {
        id: "u1".into(),
        title: "Mine".into(),
        tracks: vec![mk_track("a1", "A1", "X"), mk_track("a2", "A2", "X")],
    });
    s.user_playlists.push(yutu_core::Playlist {
        id: "u2".into(),
        title: "Other".into(),
        tracks: vec![mk_track("a2", "A2", "X")],
    });
    s.queue.push(mk_track("m1", "One", "A"));
    s.queue.push(mk_track("m2", "Two", "A"));
    assert!(s.queue.jump_to(0));
    let _ = s.update(Message::OpenPlaylistMenu("u1".into()));
    let _ = s.view();
    let _ = s.update(Message::PlaylistMenu {
        id: "u1".into(),
        action: PlaylistMenuAction::Next,
    });
    assert!(s.pl_menu.is_none());
    let ids: Vec<&str> = s.queue.items().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["m1", "a1", "a2", "m2"]);
    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Playlist(
        "u1".into(),
    ))));
    let msg = s.control_save_press("u2", true).expect("row press");
    let _ = s.update(msg);
    let ids: Vec<&str> = s.user_playlists[1]
        .tracks
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ids, ["a2", "a1"]);
}

#[test]
fn clear_queue_keeps_the_live_song() {
    let mut s = test_state();
    for (id, t) in [("v1", "A"), ("v2", "B"), ("v3", "C")] {
        s.queue.push(mk_track(id, t, "X"));
    }
    assert!(s.queue.jump_to(1));
    s.paused = true; // a live session (no backend in tests)
    assert_eq!(s.clearable_queue_len(), 2);
    let _ = s.update(Message::QueueClear);
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("v2"));
    assert_eq!(s.clearable_queue_len(), 0);
    // Nothing live: the whole queue goes (rodio always counts as live).
    s.paused = false;
    s.audio = None;
    let _ = s.update(Message::QueueClear);
    assert!(s.queue.is_empty());
}

/// Messages from a click `dy` px below the middle (`centered`) or the
/// left edge of the text `label` (artist and album lines sit under
/// their title; rich text is not findable by its words).
fn click_below(
    el: iced::Element<'_, Message>,
    size: iced::Size,
    label: &str,
    dy: f32,
    centered: bool,
) -> Vec<Message> {
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, el);
    let b = sim
        .find(label)
        .expect("label on screen")
        .visible_bounds()
        .expect("label visible");
    let x = if centered { b.center_x() } else { b.x + 4.0 };
    sim.point_at(iced::Point::new(x, b.y + b.height + dy));
    let _ = sim.simulate(iced_test::simulator::click());
    sim.into_messages().collect()
}

fn opens_artist(msgs: &[Message], artist: &str) -> bool {
    msgs.iter()
        .any(|m| matches!(m, Message::OpenArtist(a) if a == artist))
}

#[test]
fn now_playing_artist_and_album_open_their_pages() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1230.0, 800.0)));
    let mut t = mk_track("np1", "Ahora Te Puedes Marchar", "Luis Miguel");
    t.album = Some("Soy Como Quiero Ser".into());
    s.catalog.insert(t.id.clone(), t.clone());
    s.queue.push(t);
    let _ = s.update(Message::ToggleDrawer);
    for _ in 0..80 {
        let _ = s.update(Message::Animate);
    }
    assert!(s.drawer_open);
    let size = iced::Size::new(1230.0, 800.0);
    let title = "Ahora Te Puedes Marchar";
    // Artist line right under the title, album line under that.
    let msgs = click_below(s.view(), size, title, 18.0, true);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::OpenTrackArtist(id) if id == "np1")),
        "artist line sent {msgs:?}"
    );
    let msgs = click_below(s.view(), size, title, 43.0, true);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::OpenTrackAlbum(id) if id == "np1")),
        "album line sent {msgs:?}"
    );
    // Opening a page closes Now Playing.
    let _ = s.update(Message::OpenTrackArtist("np1".into()));
    assert_eq!(s.route, Route::Artist("Luis Miguel".into()));
    assert!(!s.drawer_open);
}

#[test]
fn song_rows_link_the_artist_and_still_play_on_the_title() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(1230.0, 800.0)));
    let t = mk_track("r1", "Bohemian Rhapsody", "Queen");
    let size = iced::Size::new(900.0, 200.0);
    // The artist opens its page and never plays the row.
    let msgs = click_below(
        s.home_song_row("x", &t),
        size,
        "Bohemian Rhapsody",
        7.0,
        false,
    );
    assert!(opens_artist(&msgs, "Queen"), "artist sent {msgs:?}");
    assert!(
        !msgs.iter().any(|m| matches!(m, Message::PlayNow(_))),
        "artist click played the row: {msgs:?}"
    );
    // The title still plays.
    let msgs = click_below(
        s.home_song_row("x", &t),
        size,
        "Bohemian Rhapsody",
        -8.0,
        false,
    );
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::PlayNow(id) if id == "r1")),
        "title sent {msgs:?}"
    );
    // Search rows lead with the kind: only the name is the link.
    let msgs = click_below(
        s.search_song_row_in("search", &t),
        size,
        "Bohemian Rhapsody",
        7.0,
        false,
    );
    assert!(!opens_artist(&msgs, "Queen"), "kind label linked: {msgs:?}");
}

#[test]
fn album_cards_link_the_artist_and_open_the_album_elsewhere() {
    let s = test_state();
    let a = Album {
        id: "MPREx".into(),
        title: "A Night at the Opera".into(),
        artist: "Queen".into(),
        year: Some(1975),
        thumbnail_url: None,
    };
    let size = iced::Size::new(600.0, 400.0);
    let msgs = click_below(s.album_card(&a), size, "A Night at the Opera", 7.0, false);
    assert!(opens_artist(&msgs, "Queen"), "card artist sent {msgs:?}");
    assert!(
        !msgs.iter().any(|m| matches!(m, Message::OpenAlbum(_))),
        "artist click opened the album: {msgs:?}"
    );
    let msgs = click_below(s.album_card(&a), size, "A Night at the Opera", -8.0, false);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::OpenAlbum(id) if id == "MPREx")),
        "card title sent {msgs:?}"
    );
}

#[test]
fn split_link_keeps_the_name_inside_the_budget() {
    let split = |l: &str, n: &str, b: usize| crate::widgets::split_link(l, n, b);
    assert_eq!(
        split("Album · Queen · 1975", "Queen", 40),
        Some(("Album · ".into(), "Queen".into(), " · 1975".into()))
    );
    // Cut inside the tail, inside the name, or exactly at its end.
    assert_eq!(
        split("Album · Queen · 1975", "Queen", 15),
        Some(("Album · ".into(), "Queen".into(), " ·…".into()))
    );
    assert_eq!(
        split("Album · Queen · 1975", "Queen", 10),
        Some(("Album · ".into(), "Qu…".into(), String::new()))
    );
    assert_eq!(
        split("Album · Queen · 1975", "Queen", 13),
        Some(("Album · ".into(), "Queen".into(), "…".into()))
    );
    // Starts past the budget, absent, or empty: no link.
    assert_eq!(split("Album · Queen", "Queen", 8), None);
    assert_eq!(split("Album · Queen", "ABBA", 40), None);
    assert_eq!(split("Album · Queen", " ", 40), None);
}

/// The live song visualizer marks itself drawn only on the live song's
/// art, and its clock runs only while one shows and the song plays.
#[test]
fn live_visualizer_draws_only_on_the_live_song() {
    let mut s = test_state();
    s.queue.push(mk_track("a", "A", "X"));
    s.queue.push(mk_track("b", "B", "X"));
    s.queue.jump_to(0);
    s.paused = false;
    s.main_focused = true;
    s.animations_enabled = true;
    let b = s.queue.items()[1].clone();
    let _ = s.live_art(s.thumb(&b), "b", ROW_ART);
    assert!(!s.live_vis_drawn.get());
    assert!(!s.live_vis_running());
    let a = s.queue.current().unwrap().clone();
    let _ = s.live_art(s.thumb(&a), "a", ROW_ART);
    assert!(s.live_vis_drawn.get());
    assert!(s.live_vis_running());
    // Paused: the bars rest (no clock).
    s.paused = true;
    assert!(!s.live_vis_running());
    // A new frame without one (empty Home) stops it too.
    s.paused = false;
    let _ = s.view();
    assert!(!s.live_vis_running());
}

#[test]
fn mac_titlebar_top_pad_clears_the_traffic_lights() {
    // macOS raises a short top padding so header controls stay below
    // the traffic lights; roomier ones and other platforms are untouched.
    assert_eq!(titlebar_top_pad(16.0, true), MAC_TOP_PAD);
    assert_eq!(titlebar_top_pad(4.0, true), MAC_TOP_PAD);
    assert_eq!(titlebar_top_pad(40.0, true), 40.0);
    assert_eq!(titlebar_top_pad(16.0, false), 16.0);
    assert_eq!(MAC_TITLEBAR, cfg!(target_os = "macos"));
}

#[test]
fn mac_traffic_lights_line_up_with_the_left_panel() {
    // The close button sits the panel's content inset past the window
    // side padding, scaled with the UI.
    assert_eq!(traffic_lights_x(8.0, 1.0), 8.0 + MAC_LIGHTS_IN_PANEL);
    assert_eq!(traffic_lights_x(0.0, 1.5), MAC_LIGHTS_IN_PANEL * 1.5);
}

#[test]
fn image_sweep_runs_twice_after_activity_then_rests() {
    // GPU cover eviction (`image_sweep.rs`): any message arms two
    // swaps; the swaps themselves do not re-arm, so an idle app stops
    // waking up.
    let mut s = test_state();
    let _ = s.update(Message::ImageSweep);
    let _ = s.update(Message::ImageSweep);
    assert!(!s.image_sweep.running());
    let _ = s.update(Message::HoverLost);
    assert!(s.image_sweep.running());
    let _ = s.update(Message::ImageSweep);
    assert!(s.image_sweep.running());
    let _ = s.update(Message::ImageSweep);
    assert!(!s.image_sweep.running());
}

/// Drive the real window with cursor moves (widget state kept across
/// frames) and record the hover after each move.
fn hover_sweep(s: &mut AppState, size: iced::Size, path: &[iced::Point]) -> Vec<Option<String>> {
    use iced_test::core::renderer::Headless;
    use iced_test::runtime::user_interface::{Cache, UserInterface};
    let mut renderer = iced_test::futures::futures::executor::block_on(
        <iced_test::renderer::Renderer as Headless>::new(
            iced::Font::with_name("Fira Sans"),
            iced::Pixels(16.0),
            None,
        ),
    )
    .unwrap();
    let mut cache = Cache::default();
    let mut out = Vec::new();
    for p in path {
        let mut msgs = Vec::new();
        {
            let view = s.view();
            let mut ui = UserInterface::build(view, size, cache, &mut renderer);
            let ev = iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: *p });
            let _ = ui.update(
                &[ev],
                iced::mouse::Cursor::Available(*p),
                &mut renderer,
                &mut iced_test::core::clipboard::Null,
                &mut msgs,
            );
            cache = ui.into_cache();
        }
        for m in msgs {
            let _ = s.update(m);
        }
        out.push(s.hovered_track.clone());
    }
    out
}

#[test]
fn popup_rows_keep_their_hover_under_real_cursor_moves() {
    // The popup's scrim spans under the card and fired ClearHovers right
    // after each row's enter, so rows only flickered.
    let mut s = test_state();
    let size = iced::Size::new(1280.0, 800.0);
    let _ = s.update(Message::WindowResized(size));
    let _ = s.update(Message::HomeSearchChanged("come".into()));
    let _ = s.update(Message::SearchCompleted {
        query: "come".into(),
        result: Ok(Box::new(bundle_of(SearchResults {
            tracks: (0..5).map(|i| art_track(&format!("c{i}"))).collect(),
            ..Default::default()
        }))),
    });
    assert!(s.suggest_open());
    let (left, w) = s.search_pill_geom();
    let x = left + w / 2.0;
    let mut path: Vec<_> = (0..90)
        .map(|i| iced::Point::new(x, 40.0 + i as f32 * 4.0))
        .collect();
    // A real right-press on a song row opens its menu over the popup.
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        sim.point_at(iced::Point::new(x, 120.0));
        let _ = sim.simulate([iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Right,
        ))]);
        let msgs: Vec<Message> = sim.into_messages().collect();
        for m in msgs {
            assert!(!matches!(m, Message::CloseSuggest), "scrim took the press");
            let _ = s.update(m);
        }
        assert_eq!(s.context_menu.as_deref(), Some("c0"));
        assert!(s.suggest_open());
        let _ = s.update(Message::CloseContext);
        assert!(s.suggest_open());
    }
    let rows: Vec<String> = (0..5)
        .map(|i| track_hover_key("suggest", &format!("c{i}")))
        .collect();
    for up in [false, true] {
        if up {
            path.reverse();
        }
        let got = hover_sweep(&mut s, size, &path);
        // Every row lights for the whole time the cursor is on it.
        assert!(got.iter().flatten().count() >= 40, "{got:?}");
        let mut seen: Vec<String> = got.into_iter().flatten().collect();
        seen.dedup();
        let mut want = rows.clone();
        if up {
            want.reverse();
        }
        assert_eq!(seen, want);
    }
}

#[test]
fn playlist_rows_show_the_album_when_there_is_room() {
    let mut s = test_state();
    let mut t = mk_track("alb1", "Bleed It Out", "Linkin Park");
    t.album = Some("Minutes to Midnight".into());
    t.album_id = Some("MPREmtm".into());
    let _ = s.update(Message::CreatePlaylist("Rocksito".into()));
    let pl = s.user_playlists.last_mut().unwrap();
    pl.tracks = vec![t, mk_track("alb2", "Sail Away", "The Long Faces")];
    let pid = pl.id.clone();
    let _ = s.update(Message::OpenPlaylist(pid));
    for (w, shown) in [(1600.0, true), (700.0, false)] {
        let size = iced::Size::new(w, 900.0);
        let _ = s.update(Message::WindowResized(size));
        assert_eq!(s.content_width() >= ROW_ALBUM_MIN_CONTENT, shown);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Bleed It Out").is_ok());
        assert_eq!(sim.find("Minutes to Midnight").is_ok(), shown, "{w}");
    }
}

#[test]
fn glow_sections_reach_the_pages_they_name() {
    let (mut s, dir) = styled_state("[glow]\ncolors = [\"#FF6A00\", \"#1E88E5\"]\n", &[]);
    assert_eq!(s.route, Route::Home);
    assert!(s.page_glow().is_some());
    assert!(s.np_glow().is_none());
    s.route = Route::History;
    assert!(s.page_glow().is_none(), "Home only");
    let _ = std::fs::remove_dir_all(&dir);
    let (mut s, dir) = styled_state(
        "[glow]\ncolors = [\"#FF6A00\"]\npages = \"all\"\nposition = \"full\"\nnow_playing = true\n",
        &[],
    );
    s.route = Route::History;
    assert!(s.page_glow().is_some() && s.np_glow().is_some());
    assert_eq!(s.page_glow_h(), 800.0);
    let _ = s.update(Message::ThemeSelected("dark".into()));
    assert!(s.page_glow().is_none() && s.np_glow().is_none());
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_playing_song_always_stands_out() {
    // An accent like the text marks nothing: the app's own takes over.
    let (_s, dir) = styled_state("[colors]\naccent = \"#FFFFFF\"\n", &[]);
    assert_eq!(tk().playing, Tokens::DARK.accent);
    let _ = std::fs::remove_dir_all(&dir);
    let (_s, dir) = styled_state("[colors]\naccent = \"#8B5CF6\"\n", &[]);
    assert_eq!(tk().playing, tk().accent);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bottom_tabs_stay_at_the_bottom() {
    let (mut s, dir) = styled_state("[now_playing]\ntabs = \"bottom\"\n", &[]);
    let size = iced::Size::new(1280.0, 800.0);
    s.drawer_open = true;
    settle(&mut s);
    let related = |s: &AppState| -> iced::Rectangle {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        sim.find("Related").expect("the tabs show").bounds()
    };
    let open = related(&s);
    assert!(open.y > 500.0 && open.x > 600.0, "{open:?}");
    s.np_tabs.hidden = true;
    settle(&mut s);
    assert_eq!(related(&s), open, "cover only");
    s.np_fullscreen = true;
    s.cursor = Some(iced::Point::new(900.0, 780.0));
    settle(&mut s);
    let full = related(&s);
    assert!(full.y > 500.0 && full.x > 600.0, "{full:?}");
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_theme_font_shows_without_a_restart() {
    let bytes = crate::fonts::bundled_fonts()[0].to_vec();
    let (mut s, dir) = styled_state("[font]\nfile = \"mine.ttf\"\n", &[("mine.ttf", &bytes)]);
    assert!(matches!(effective_font(), FontFamily::Custom(_)));
    let _ = s.update(Message::ThemeSelected("dark".into()));
    assert_eq!(effective_font(), FontFamily::Adwaita);
    set_tokens(Tokens::DARK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cover_alone_leaves_room_for_the_song_text() {
    let mut s = test_state();
    // Without an album its line reads "Single".
    s.queue
        .restore(vec![mk_track("c1", "A title", "An artist")], Some(0));
    s.drawer_open = true;
    s.np_tabs.hidden = true;
    for (w, h) in [(1100.0, 720.0), (1280.0, 800.0), (1920.0, 1000.0)] {
        let size = iced::Size::new(w, h);
        let _ = s.update(Message::WindowResized(size));
        settle(&mut s);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        let album = sim.find("Single").expect("album line").bounds();
        let end = h - s.player_zone_h();
        assert!(
            album.height > 10.0 && album.y + album.height < end,
            "{w}: {album:?}"
        );
    }
}
