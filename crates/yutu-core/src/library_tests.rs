//! library_tests: moved from library.rs (no behavior change).

#[allow(unused_imports)]
use super::library::*;
#[allow(unused_imports)]
use super::*;

#[test]
fn like_round_trip() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(!s.is_liked("m1").unwrap());
    s.like("m1").unwrap();
    assert!(s.is_liked("m1").unwrap());
    s.unlike("m1").unwrap();
    assert!(!s.is_liked("m1").unwrap());
}

#[test]
fn dislike_round_trip_preserves_order() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(!s.is_disliked("m1").unwrap());
    assert!(s.disliked_ids().unwrap().is_empty());
    s.dislike("vid-b").unwrap();
    s.dislike("vid-a").unwrap();
    s.dislike("vid-a").unwrap();
    assert!(s.is_disliked("vid-a").unwrap());
    assert_eq!(s.disliked_ids().unwrap(), vec!["vid-b", "vid-a"]);
    s.undislike("vid-a").unwrap();
    assert!(!s.is_disliked("vid-a").unwrap());
    assert_eq!(s.disliked_ids().unwrap(), vec!["vid-b"]);
}

#[test]
fn prefs_round_trip() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(s.get_pref("auto_sync").unwrap().is_none());
    s.set_pref("auto_sync", "0").unwrap();
    assert_eq!(s.get_pref("auto_sync").unwrap().as_deref(), Some("0"));
    s.set_pref("auto_sync", "1").unwrap();
    assert_eq!(s.get_pref("auto_sync").unwrap().as_deref(), Some("1"));
}

#[test]
fn pending_collapses_to_latest_intent() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(s.pending_ops().unwrap().is_empty());
    s.record_pending("like", None, Some("m1"), None).unwrap();
    s.record_pending("unlike", None, Some("m1"), None).unwrap();
    // Only the latest rate row for the track survives.
    assert_eq!(
        s.pending_ops().unwrap(),
        vec![PendingOp {
            op: "unlike".into(),
            playlist_id: None,
            track_id: Some("m1".into()),
            title: None,
        }]
    );
    s.record_pending("add", Some("PL1"), Some("m1"), None)
        .unwrap();
    s.record_pending("remove", Some("PL1"), Some("m1"), None)
        .unwrap();
    let ops = s.pending_ops().unwrap();
    assert_eq!(ops.len(), 2);
    assert_eq!(ops[1].op, "remove");
    // Recording a rename keeps the latest title only.
    s.record_pending("rename", Some("PL1"), None, Some("Old"))
        .unwrap();
    s.record_pending("rename", Some("PL1"), None, Some("New"))
        .unwrap();
    let renames: Vec<_> = s
        .pending_ops()
        .unwrap()
        .into_iter()
        .filter(|o| o.op == "rename")
        .collect();
    assert_eq!(renames.len(), 1);
    assert_eq!(renames[0].title.as_deref(), Some("New"));
    // Recording a delete drops add/remove/rename rows for that playlist.
    s.record_pending("delete", Some("PL1"), None, None).unwrap();
    let ops = s.pending_ops().unwrap();
    assert!(ops.iter().any(|o| o.op == "unlike"));
    assert!(ops.iter().any(|o| o.op == "delete"));
    assert!(!ops.iter().any(|o| o.op == "rename"));
    // Exact-op clear leaves newer rows alone.
    s.clear_pending("like", None, Some("m1")).unwrap();
    s.clear_pending("unlike", None, Some("m1")).unwrap();
}

#[test]
fn rename_pending_clears_only_matching_title() {
    let s = LibraryStore::in_memory().unwrap();
    s.record_pending("rename", Some("PL1"), None, Some("B"))
        .unwrap();
    // Stale in-flight title does not clear the newer intent.
    s.clear_pending_rename("PL1", "A").unwrap();
    assert_eq!(s.pending_ops().unwrap().len(), 1);
    s.clear_pending_rename("PL1", "B").unwrap();
    assert!(s.pending_ops().unwrap().is_empty());
}

#[test]
fn rename_playlist_updates_title_only() {
    use crate::models::Track;
    let s = LibraryStore::in_memory().unwrap();
    s.create_playlist("u1", "Gym").unwrap();
    let t = Track {
        id: "m1".into(),
        title: "Song".into(),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.add_to_playlist("u1", &t).unwrap();
    s.rename_playlist("u1", "Evening").unwrap();
    let lists = s.user_playlists().unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].title, "Evening");
    assert_eq!(lists[0].tracks.len(), 1);
    // Unknown ids are a no-op, never an error.
    s.rename_playlist("missing", "Whatever").unwrap();
    assert_eq!(s.user_playlists().unwrap().len(), 1);
}

#[test]
fn pending_repoint_moves_shell_rows_to_server_id() {
    let s = LibraryStore::in_memory().unwrap();
    s.record_pending("add", Some("u7"), Some("m1"), None)
        .unwrap();
    s.record_pending("create", Some("u7"), None, Some("Gym"))
        .unwrap();
    s.repoint_pending("u7", "PLsrv").unwrap();
    for o in s.pending_ops().unwrap() {
        assert_eq!(o.playlist_id.as_deref(), Some("PLsrv"));
    }
    assert!(s.has_playlist_pending("PLsrv").unwrap());
    assert!(!s.has_playlist_pending("u7").unwrap());
}

#[test]
fn sync_pull_replaces_sets_and_prunes() {
    let s = LibraryStore::in_memory().unwrap();
    s.like("stale").unwrap();
    s.dislike("stale-dislike").unwrap();
    // A still-pending unlike must survive the server-wins replace.
    s.like("srv").unwrap();
    s.record_pending("unlike", None, Some("srv"), None).unwrap();
    s.apply_sync_pull(&["srv".to_string()], &[], true, &[])
        .unwrap();
    // Server-dropped rows are gone; the pending unlike removed `srv`.
    assert!(s.liked_ids().unwrap().is_empty());
    assert!(s.disliked_ids().unwrap().is_empty());
    // A pending like rides over the replace instead of being lost.
    s.clear_pending("unlike", None, Some("srv")).unwrap();
    s.record_pending("like", None, Some("fresh"), None).unwrap();
    s.apply_sync_pull(&["srv".to_string()], &[], true, &[])
        .unwrap();
    assert_eq!(s.liked_ids().unwrap(), vec!["srv", "fresh"]);
    // Prune deletes listed playlists (and only those).
    s.create_playlist("PLgone", "Gone").unwrap();
    s.create_playlist("PLkept", "Kept").unwrap();
    s.create_playlist("u9", "Local").unwrap();
    s.apply_sync_pull(&[], &[], false, &["PLgone".to_string()])
        .unwrap();
    let ids: Vec<String> = s
        .user_playlists()
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert!(!ids.contains(&"PLgone".to_string()));
    assert!(ids.contains(&"PLkept".to_string()));
    assert!(ids.contains(&"u9".to_string()));
}

#[test]
fn liked_ids_lists_without_catalog_probe() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(s.liked_ids().unwrap().is_empty());
    s.like("vid-b").unwrap();
    s.like("vid-a").unwrap();
    s.like("vid-a").unwrap();
    // Add order, not alphabetical: b first, re-like is a no-op.
    assert_eq!(s.liked_ids().unwrap(), vec!["vid-b", "vid-a"]);
    s.unlike("vid-a").unwrap();
    assert_eq!(s.liked_ids().unwrap(), vec!["vid-b"]);
}

#[test]
fn liked_ids_preserves_insertion_order() {
    let s = LibraryStore::in_memory().unwrap();
    s.like("b").unwrap();
    s.like("a").unwrap();
    s.like("c").unwrap();
    assert_eq!(s.liked_ids().unwrap(), vec!["b", "a", "c"]);
    s.unlike("a").unwrap();
    s.like("a").unwrap();
    assert_eq!(s.liked_ids().unwrap(), vec!["b", "c", "a"]);
}

#[test]
fn queue_snapshot_round_trips() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(s.load_queue().unwrap().is_none());
    s.save_queue(&QueueSnapshot {
        ids: vec!["m1".into(), "m2".into(), "m3".into()],
        index: Some(1),
        position_secs: 42.5,
        shuffle: true,
        repeat: "all".into(),
        volume: 0.5,
        muted: true,
        playing_from: Some("Mix of Song - Artist".into()),
        playing_from_playlist: true,
    })
    .unwrap();
    let snap = s.load_queue().unwrap().expect("saved");
    assert_eq!(snap.ids, vec!["m1", "m2", "m3"]);
    assert_eq!(snap.index, Some(1));
    assert!((snap.position_secs - 42.5).abs() < 1e-6);
    assert!(snap.shuffle);
    assert_eq!(snap.repeat, "all");
    assert!((snap.volume - 0.5).abs() < 1e-6);
    assert!(snap.muted);
    assert_eq!(snap.playing_from.as_deref(), Some("Mix of Song - Artist"));
    assert!(snap.playing_from_playlist);
    // Overwrite replaces wholesale (no stale ids or meta).
    s.save_queue(&QueueSnapshot {
        ids: vec!["m9".into()],
        index: None,
        position_secs: 0.0,
        shuffle: false,
        repeat: "off".into(),
        volume: 0.8,
        muted: false,
        playing_from: None,
        playing_from_playlist: false,
    })
    .unwrap();
    let snap = s.load_queue().unwrap().expect("saved");
    assert_eq!(snap.ids, vec!["m9"]);
    assert_eq!(snap.index, None);
    assert_eq!(snap.playing_from, None);
    // Clearing reads back as nothing saved.
    s.clear_queue().unwrap();
    assert!(s.load_queue().unwrap().is_none());
}

#[test]
fn queue_snapshot_parsing_is_lenient() {
    let s = LibraryStore::in_memory().unwrap();
    s.save_queue(&QueueSnapshot {
        ids: vec!["m1".into()],
        index: Some(99),
        position_secs: f64::NAN,
        shuffle: false,
        repeat: "bogus".into(),
        volume: 99.0,
        muted: false,
        playing_from: None,
        playing_from_playlist: false,
    })
    .unwrap();
    // NaN parses to 0, unknown repeat falls back to off, volume clamps.
    let snap = s.load_queue().unwrap().expect("saved");
    assert_eq!(snap.position_secs, 0.0);
    assert_eq!(snap.repeat, "off");
    assert!((snap.volume - 1.0).abs() < 1e-6);
    // Index clamping is the caller's job (kept verbatim here).
    assert_eq!(snap.index, Some(99));
}

#[test]
fn history_order() {
    let s = LibraryStore::in_memory().unwrap();
    s.record_play("m1", 1).unwrap();
    s.record_play("m2", 2).unwrap();
    let h = s.history(10).unwrap();
    assert_eq!(h[0].track_id, "m2");
    assert_eq!(h.len(), 2);
}

#[test]
fn playlists_crud_persists() {
    use crate::models::Track;
    let s = LibraryStore::in_memory().unwrap();
    s.create_playlist("u1", "Gym").unwrap();
    let t = Track {
        id: "m1".into(),
        title: "Come Together".into(),
        artist: "The Beatles".into(),
        album: Some("Abbey Road".into()),
        album_id: None,
        duration_secs: 259,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.add_to_playlist("u1", &t).unwrap();
    s.add_to_playlist("u1", &t).unwrap(); // deduped
    let lists = s.user_playlists().unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].tracks.len(), 1);
    assert_eq!(lists[0].tracks[0].album.as_deref(), Some("Abbey Road"));
    s.remove_from_playlist("u1", "m1").unwrap();
    assert!(s.user_playlists().unwrap()[0].tracks.is_empty());
    s.delete_playlist("u1").unwrap();
    assert!(s.user_playlists().unwrap().is_empty());
}

#[test]
fn server_playlist_sync_refreshes_title_and_tracks() {
    use crate::models::Track;
    let s = LibraryStore::in_memory().unwrap();
    let mk = |id: &str| Track {
        id: id.into(),
        title: format!("Song {id}"),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.sync_server_playlist("PL1", "Road Trip", &[mk("a"), mk("b")])
        .unwrap();
    // Re-import with a rename plus a server-side removal mirrors both.
    s.sync_server_playlist("PL1", "Road Trip Renamed", &[mk("b"), mk("c")])
        .unwrap();
    let lists = s.user_playlists().unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].title, "Road Trip Renamed");
    let ids: Vec<&str> = lists[0].tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["b", "c"]);
}

#[test]
fn remove_from_middle_keeps_order() {
    use crate::models::Track;
    let s = LibraryStore::in_memory().unwrap();
    let mk = |id: &str| Track {
        id: id.into(),
        title: format!("Song {id}"),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.create_playlist("u1", "Gym").unwrap();
    for id in ["a", "b", "c", "d"] {
        s.add_to_playlist("u1", &mk(id)).unwrap();
    }
    s.remove_from_playlist("u1", "b").unwrap();
    let ids: Vec<String> = s.user_playlists().unwrap()[0]
        .tracks
        .iter()
        .map(|t| t.id.clone())
        .collect();
    assert_eq!(ids, vec!["a", "c", "d"]);
    // Removing a missing track is a no-op, never an error.
    s.remove_from_playlist("u1", "ghost").unwrap();
    let ids: Vec<String> = s.user_playlists().unwrap()[0]
        .tracks
        .iter()
        .map(|t| t.id.clone())
        .collect();
    assert_eq!(ids, vec!["a", "c", "d"]);
    // Head and tail removals keep the rest in order too.
    s.remove_from_playlist("u1", "a").unwrap();
    s.remove_from_playlist("u1", "d").unwrap();
    let ids: Vec<String> = s.user_playlists().unwrap()[0]
        .tracks
        .iter()
        .map(|t| t.id.clone())
        .collect();
    assert_eq!(ids, vec!["c"]);
}

#[test]
fn big_playlist_sync_and_remove_round_trips() {
    use crate::models::Track;
    let s = LibraryStore::in_memory().unwrap();
    let tracks: Vec<Track> = (0..500)
        .map(|i| Track {
            id: format!("t{i:04}"),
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
    s.sync_server_playlist("PLbig", "Big", &tracks).unwrap();
    assert_eq!(s.user_playlists().unwrap()[0].tracks.len(), 500);
    s.remove_from_playlist("PLbig", "t0000").unwrap();
    let lists = s.user_playlists().unwrap();
    assert_eq!(lists[0].tracks.len(), 499);
    assert_eq!(lists[0].tracks[0].id, "t0001");
    assert_eq!(lists[0].tracks[498].id, "t0499");
}

#[test]
fn playlist_art_round_trips() {
    use crate::models::Track;
    let s = LibraryStore::in_memory().unwrap();
    s.create_playlist("u1", "Gym").unwrap();
    let t = Track {
        id: "m1".into(),
        title: "Come Together".into(),
        artist: "The Beatles".into(),
        album: Some("Abbey Road".into()),
        album_id: None,
        duration_secs: 259,
        thumbnail_url: Some("https://example.invalid/s".into()),
        thumbnail_large_url: Some("https://example.invalid/l".into()),
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.add_to_playlist("u1", &t).unwrap();
    let lists = s.user_playlists().unwrap();
    assert_eq!(
        lists[0].tracks[0].thumbnail_url.as_deref(),
        Some("https://example.invalid/s")
    );
    assert_eq!(
        lists[0].tracks[0].thumbnail_large_url.as_deref(),
        Some("https://example.invalid/l")
    );
}

#[test]
fn migration_adds_art_columns_to_old_db() {
    let s = LibraryStore::in_memory().unwrap();
    s.create_playlist("u1", "Gym").unwrap();
    s.conn
        .execute(
            "INSERT INTO playlist_tracks
             (playlist_id, position, track_id, title, artist, album, duration_secs)
             VALUES ('u1', 0, 'm1', 'Come Together', 'The Beatles', 'Abbey Road', 259)",
            [],
        )
        .unwrap();
    // Simulate a pre-art database: drop the new columns, remigrate.
    s.conn
        .execute_batch(
            "CREATE TEMP TABLE backup AS SELECT playlist_id, position, track_id, title, artist, album, duration_secs FROM playlist_tracks;
             DROP TABLE playlist_tracks;
             CREATE TABLE playlist_tracks(
                 playlist_id TEXT NOT NULL,
                 position INTEGER NOT NULL,
                 track_id TEXT NOT NULL,
                 title TEXT NOT NULL,
                 artist TEXT NOT NULL,
                 album TEXT,
                 duration_secs INTEGER NOT NULL,
                 PRIMARY KEY (playlist_id, position));
             INSERT INTO playlist_tracks SELECT * FROM backup;
             DROP TABLE backup;",
        )
        .unwrap();
    s.migrate().unwrap();
    // Old rows survive with empty art; new writes carry art.
    let lists = s.user_playlists().unwrap();
    assert_eq!(lists[0].tracks.len(), 1);
    assert_eq!(lists[0].tracks[0].id, "m1");
    assert!(lists[0].tracks[0].thumbnail_url.is_none());
}

fn cached_fixture(id: &str) -> Track {
    Track {
        id: id.into(),
        title: format!("title-{id}"),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: Some("https://example.invalid/s".into()),
        thumbnail_large_url: Some("https://example.invalid/l".into()),
        plays: None,
        is_video: false,
        explicit: false,
    }
}

#[test]
fn track_cache_round_trips_and_preserves_art() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(s.cached_track("m1").unwrap().is_none());
    s.upsert_track(&cached_fixture("m1")).unwrap();
    let got = s.cached_track("m1").unwrap().unwrap();
    assert_eq!(got.title, "title-m1");
    assert_eq!(
        got.thumbnail_url.as_deref(),
        Some("https://example.invalid/s")
    );
    // Incoming row with no art must not clobber cached art.
    let bare = Track {
        thumbnail_url: None,
        thumbnail_large_url: None,
        ..cached_fixture("m1")
    };
    s.upsert_track(&bare).unwrap();
    let kept = s.cached_track("m1").unwrap().unwrap();
    assert_eq!(
        kept.thumbnail_url.as_deref(),
        Some("https://example.invalid/s")
    );
    // Fresh art heals a bare cached row.
    let s2 = LibraryStore::in_memory().unwrap();
    s2.upsert_track(&bare).unwrap();
    // Bare-but-titled rows are cached (title survives); art stays None.
    assert!(s2.cached_track("m1").unwrap().is_some());
    s2.upsert_track(&cached_fixture("m1")).unwrap();
    let healed = s2.cached_track("m1").unwrap().unwrap();
    assert_eq!(
        healed.thumbnail_url.as_deref(),
        Some("https://example.invalid/s")
    );
}

#[test]
fn bare_id_rows_never_poison_cache() {
    let s = LibraryStore::in_memory().unwrap();
    let bare = Track {
        id: "ghost".into(),
        title: String::new(),
        artist: String::new(),
        album: None,
        album_id: None,
        duration_secs: 0,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.upsert_track(&bare).unwrap();
    assert!(s.cached_track("ghost").unwrap().is_none());
}

#[test]
fn like_track_caches_metadata_for_restart() {
    let s = LibraryStore::in_memory().unwrap();
    s.like_track(&cached_fixture("m1")).unwrap();
    assert_eq!(s.liked_ids().unwrap(), vec!["m1"]);
    let cached = s.cached_track("m1").unwrap().unwrap();
    assert_eq!(cached.title, "title-m1");
    s.unlike("m1").unwrap();
    // Unlike drops the like but keeps the cache for history.
    assert!(s.liked_ids().unwrap().is_empty());
    assert!(s.cached_track("m1").unwrap().is_some());
}

#[test]
fn upsert_heals_pre_art_playlist_rows() {
    let s = LibraryStore::in_memory().unwrap();
    s.create_playlist("u1", "Gym").unwrap();
    let bare = Track {
        id: "m1".into(),
        title: "Come Together".into(),
        artist: "The Beatles".into(),
        album: Some("Abbey Road".into()),
        album_id: None,
        duration_secs: 259,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.add_to_playlist("u1", &bare).unwrap();
    assert!(s.user_playlists().unwrap()[0].tracks[0]
        .thumbnail_url
        .is_none());
    s.upsert_tracks(&[cached_fixture("m1")]).unwrap();
    let healed = s.user_playlists().unwrap()[0].tracks[0].clone();
    assert_eq!(
        healed.thumbnail_url.as_deref(),
        Some("https://example.invalid/s")
    );
}

#[test]
fn playlist_links_parse_to_canonical_ids() {
    let id = "PLabcdefghijklmnop_-12";
    for link in [
        format!("https://music.youtube.com/playlist?list={id}"),
        format!("https://music.youtube.com/playlist?list={id}&si=xyz"),
        format!("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list={id}&index=3"),
        format!("https://music.youtube.com/browse/VL{id}"),
        format!("  {id}  "),
        format!("VL{id}"),
    ] {
        assert_eq!(parse_playlist_link(&link).as_deref(), Some(id), "{link}");
    }
    assert_eq!(
        parse_playlist_link("https://music.youtube.com/playlist?list=OLAK5uy_kXyz123").as_deref(),
        Some("OLAK5uy_kXyz123")
    );
}

#[test]
fn non_playlist_links_are_rejected() {
    for bad in [
        "",
        "   ",
        "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://music.youtube.com/browse/MPREb_album123",
        "https://music.youtube.com/playlist?list=",
        "https://music.youtube.com/playlist?list=bad id",
        "dQw4w9WgXcQ",
        "PLshort",
        "hello world",
    ] {
        assert_eq!(parse_playlist_link(bad), None, "{bad:?}");
    }
}

#[test]
fn parse_video_link_reads_links_and_bare_ids() {
    let id = "dQw4w9WgXcQ";
    for link in [
        format!("https://www.youtube.com/watch?v={id}"),
        format!("https://music.youtube.com/watch?v={id}&si=abc"),
        format!("https://www.youtube.com/watch?feature=share&v={id}"),
        format!("https://www.youtube.com/watch?v={id}&list=PLabcdefghijkl&index=3"),
        format!("https://m.youtube.com/watch?v={id}#t=30"),
        format!("https://youtu.be/{id}?si=xyz"),
        format!("youtu.be/{id}"),
        format!("https://www.youtube.com/shorts/{id}"),
        format!("https://www.youtube.com/embed/{id}?start=4"),
        format!("https://www.youtube.com/live/{id}"),
        format!("  https://YOUTU.BE/{id}  "),
    ] {
        let got = parse_video_link(&link).unwrap_or_else(|| panic!("{link}"));
        assert_eq!(got.id, id, "{link}");
        assert!(got.link, "{link}");
    }
    let bare = parse_video_link(id).expect("bare id");
    assert_eq!(bare.id, id);
    assert!(!bare.link);
    assert_eq!(
        parse_video_link("JWW8KK8kd1I").map(|v| v.id).as_deref(),
        Some("JWW8KK8kd1I")
    );
}

#[test]
fn parse_video_link_ignores_queries_and_other_links() {
    for bad in [
        "",
        "radiohead",
        "abcdefghijk",
        "dQw4w9WgXcQ extra",
        "dQw4w9WgXc",
        "dQw4w9WgXcQQ",
        "https://music.youtube.com/playlist?list=PLabcdefghijkl",
        "https://www.youtube.com/watch?v=short",
        "https://example.com/watch?v=dQw4w9WgXcQ",
        "https://www.youtube.com/channel/UCabcdefghijk",
    ] {
        assert_eq!(parse_video_link(bad), None, "{bad:?}");
    }
}

#[test]
fn parse_music_link_reads_albums_artists_and_playlists() {
    let check = |input: &str, kind: LinkKind, id: &str, link: bool| {
        let got = parse_music_link(input).unwrap_or_else(|| panic!("{input}"));
        assert_eq!(
            (got.kind, got.id.as_str(), got.link),
            (kind, id, link),
            "{input}"
        );
    };
    let album = "MPREb_LQwx7Jq6u9H";
    let artist = "UCc4K7bAqpdBP8jh1j9XZAww";
    let olak = "OLAK5uy_l4Z8njnOK_Q-MOVqKoq9tU98JqO20Mvnw";
    check(
        &format!("https://music.youtube.com/browse/{album}"),
        LinkKind::Album,
        album,
        true,
    );
    check(album, LinkKind::Album, album, false);
    check(
        &format!("https://music.youtube.com/channel/{artist}?si=x"),
        LinkKind::Artist,
        artist,
        true,
    );
    check(
        &format!("https://www.youtube.com/channel/{artist}/videos"),
        LinkKind::Artist,
        artist,
        true,
    );
    check(
        &format!("https://music.youtube.com/browse/{artist}"),
        LinkKind::Artist,
        artist,
        true,
    );
    check(artist, LinkKind::Artist, artist, false);
    check(
        &format!("https://music.youtube.com/playlist?list={olak}"),
        LinkKind::AlbumPlaylist,
        olak,
        true,
    );
    check(
        "https://music.youtube.com/playlist?list=PLabcdefghijkl&si=x",
        LinkKind::Playlist,
        "PLabcdefghijkl",
        true,
    );
    check(
        "https://music.youtube.com/browse/VLPLabcdefghijkl",
        LinkKind::Playlist,
        "PLabcdefghijkl",
        true,
    );
    check(
        "PLabcdefghijkl",
        LinkKind::Playlist,
        "PLabcdefghijkl",
        false,
    );
    // A watch link that carries a playlist names the song.
    check(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLabcdefghijkl",
        LinkKind::Video,
        "dQw4w9WgXcQ",
        true,
    );
    check(
        "https://music.youtube.com/@staticx",
        LinkKind::Handle,
        "@staticx",
        true,
    );
    check(
        "https://www.youtube.com/@staticx/videos",
        LinkKind::Handle,
        "@staticx",
        true,
    );
    check("@staticx", LinkKind::ArtistSearch, "staticx", true);
    check("@ static x ", LinkKind::ArtistSearch, "static x", true);
    for bad in [
        "@",
        "@  ",
        "https://www.youtube.com/@x",
        "beatles",
        "https://example.com/playlist?list=PLabcdefghijkl",
        "https://music.youtube.com/browse/FEmusic_home",
        "https://music.youtube.com/channel/UCshort",
        "UCshort",
        "MPREb_",
    ] {
        assert_eq!(parse_music_link(bad), None, "{bad:?}");
    }
}

#[test]
fn album_ids_persist_and_survive_sources_without_one() {
    let s = LibraryStore::in_memory().unwrap();
    let mut t = cached_fixture("a1");
    t.album = Some("Hybrid Theory".into());
    t.album_id = Some("MPREb_hybrid".into());
    s.upsert_track(&t).unwrap();
    assert_eq!(
        s.cached_track("a1").unwrap().unwrap().album_id.as_deref(),
        Some("MPREb_hybrid")
    );
    // A source that names the album but not its id keeps the id.
    let mut bare = t.clone();
    bare.album_id = None;
    s.upsert_track(&bare).unwrap();
    assert_eq!(
        s.all_cached_tracks().unwrap()[0].album_id.as_deref(),
        Some("MPREb_hybrid")
    );
    // A different album drops the stale id instead of mislinking it.
    bare.album = Some("Meteora".into());
    s.upsert_track(&bare).unwrap();
    assert_eq!(s.cached_track("a1").unwrap().unwrap().album_id, None);
}

#[test]
fn playlist_rows_store_and_heal_album_ids() {
    let s = LibraryStore::in_memory().unwrap();
    s.create_playlist("u1", "Gym").unwrap();
    let mut with_id = cached_fixture("p1");
    with_id.album = Some("A".into());
    with_id.album_id = Some("MPREb_aaaa".into());
    let mut without = cached_fixture("p2");
    without.album = Some("B".into());
    s.add_to_playlist("u1", &with_id).unwrap();
    s.add_to_playlist("u1", &without).unwrap();
    let rows = &s.user_playlists().unwrap()[0].tracks;
    assert_eq!(rows[0].album_id.as_deref(), Some("MPREb_aaaa"));
    assert_eq!(rows[1].album_id, None);
    // Seeing the song again with its id heals the stored row.
    without.album_id = Some("MPREb_bbbb".into());
    s.upsert_track(&without).unwrap();
    let rows = &s.user_playlists().unwrap()[0].tracks;
    assert_eq!(rows[1].album_id.as_deref(), Some("MPREb_bbbb"));
}

#[test]
fn explicit_flag_persists_and_stays_sticky() {
    let s = LibraryStore::in_memory().unwrap();
    let explicit = Track {
        explicit: true,
        ..cached_fixture("e1")
    };
    s.upsert_track(&explicit).unwrap();
    assert!(s.cached_track("e1").unwrap().unwrap().explicit);
    // A source without the badge never clears a known flag.
    s.upsert_track(&cached_fixture("e1")).unwrap();
    assert!(s.cached_track("e1").unwrap().unwrap().explicit);
    assert!(s.all_cached_tracks().unwrap().iter().any(|t| t.explicit));
    // Playlist rows keep it, and stored rows learn it later.
    s.create_playlist("u1", "Mix").unwrap();
    s.add_to_playlist("u1", &explicit).unwrap();
    s.add_to_playlist("u1", &cached_fixture("e2")).unwrap();
    let rows = &s.user_playlists().unwrap()[0].tracks;
    assert!(rows[0].explicit);
    assert!(!rows[1].explicit);
    s.upsert_track(&Track {
        explicit: true,
        ..cached_fixture("e2")
    })
    .unwrap();
    assert!(s.user_playlists().unwrap()[0].tracks[1].explicit);
}

#[test]
fn migration_adds_the_explicit_column_to_old_dbs() {
    let s = LibraryStore::in_memory().unwrap();
    s.upsert_track(&cached_fixture("m1")).unwrap();
    s.conn
        .execute_batch("ALTER TABLE tracks DROP COLUMN explicit")
        .unwrap();
    s.migrate().unwrap();
    assert!(!s.cached_track("m1").unwrap().unwrap().explicit);
}

#[test]
fn reset_library_clears_account_state_and_optionally_playlists() {
    for keep in [true, false] {
        let s = LibraryStore::in_memory().unwrap();
        s.like("m1").unwrap();
        s.dislike("m2").unwrap();
        s.record_pending("remove", Some("PLx"), Some("m3"), None)
            .unwrap();
        s.set_pref("favorites_manual_order", "m1").unwrap();
        s.set_pref("auto_sync", "1").unwrap();
        s.create_playlist("u1", "Gym").unwrap();
        s.add_to_playlist("u1", &cached_fixture("m4")).unwrap();
        s.record_play("m5", 10).unwrap();
        s.mark_playlist_unsynced("PLstopped", "u9").unwrap();
        s.reset_library(keep).unwrap();
        assert!(s.liked_ids().unwrap().is_empty());
        assert!(s.disliked_ids().unwrap().is_empty());
        assert!(s.pending_ops().unwrap().is_empty());
        assert_eq!(s.get_pref("favorites_manual_order").unwrap(), None);
        // Unrelated settings and history survive.
        assert_eq!(s.get_pref("auto_sync").unwrap().as_deref(), Some("1"));
        assert_eq!(s.history(10).unwrap().len(), 1);
        let lists = s.user_playlists().unwrap();
        if keep {
            assert_eq!(lists.len(), 1);
            assert_eq!(lists[0].tracks.len(), 1);
            // Kept copies still need the skip list (no twins).
            assert_eq!(s.unsynced_playlists().unwrap(), vec!["PLstopped"]);
        } else {
            assert!(lists.is_empty());
            // No copy left: the account's list must import again.
            assert!(s.unsynced_playlists().unwrap().is_empty());
        }
    }
}

#[test]
fn detach_playlist_moves_rows_and_drops_its_pending_pushes() {
    let s = LibraryStore::in_memory().unwrap();
    s.sync_server_playlist(
        "PLsrv",
        "Road",
        &[cached_fixture("m1"), cached_fixture("m2")],
    )
    .unwrap();
    s.record_pending("remove", Some("PLsrv"), Some("m9"), None)
        .unwrap();
    s.record_pending("like", None, Some("m1"), None).unwrap();
    s.detach_playlist("PLsrv", "u7").unwrap();
    let lists = s.user_playlists().unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].id, "u7");
    assert_eq!(lists[0].title, "Road");
    assert_eq!(lists[0].tracks.len(), 2);
    // Only the list's own pushes go; the unrelated like stays queued.
    let ops = s.pending_ops().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].op, "like");
}

#[test]
fn unsynced_playlists_round_trip_without_duplicates() {
    let s = LibraryStore::in_memory().unwrap();
    assert!(s.unsynced_playlists().unwrap().is_empty());
    s.mark_playlist_unsynced("PLa", "u1").unwrap();
    s.mark_playlist_unsynced("PLb", "u2").unwrap();
    s.mark_playlist_unsynced("PLa", "u3").unwrap();
    let mut ids = s.unsynced_playlists().unwrap();
    ids.sort();
    assert_eq!(ids, vec!["PLa", "PLb"]);
}

#[test]
fn forgetting_a_playlist_drops_its_pushes_and_stopped_sync_link() {
    let s = LibraryStore::in_memory().unwrap();
    // Older builds stored bare server ids: they still read back.
    s.set_pref("unsynced_playlists", "PLold").unwrap();
    s.mark_playlist_unsynced("PLa", "u1").unwrap();
    s.mark_playlist_unsynced("PLb", "u2").unwrap();
    s.record_pending("create", Some("u1"), None, Some("Gym"))
        .unwrap();
    s.record_pending("add", Some("u2"), Some("m1"), None)
        .unwrap();
    assert_eq!(s.forget_playlist("u1").unwrap(), vec!["PLa"]);
    assert_eq!(s.unsynced_playlists().unwrap(), vec!["PLold", "PLb"]);
    let left = s.pending_ops().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].playlist_id.as_deref(), Some("u2"));
    // An uploaded copy keeps the link under its new id.
    s.relink_unsynced("u2", "PLnew").unwrap();
    assert!(s.forget_playlist("u2").unwrap().is_empty());
    assert_eq!(s.forget_playlist("PLnew").unwrap(), vec!["PLb"]);
    assert_eq!(s.unsynced_playlists().unwrap(), vec!["PLold"]);
}

/// Server add times replace the sync's stand-in stamps (Newest first
/// then matches YouTube Music), survive the next sync, and leave rows
/// without a server time and the stored positions alone.
#[test]
fn server_added_times_replace_sync_stamps() {
    let s = LibraryStore::in_memory().unwrap();
    let mk = |id: &str| Track {
        id: id.into(),
        title: format!("Song {id}"),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    s.sync_server_playlist("PL1", "Mix", &[mk("a"), mk("b"), mk("c")])
        .unwrap();
    let before = s.playlist_added_map("PL1").unwrap();
    let server: std::collections::HashMap<String, Vec<Option<i64>>> = [
        ("a".to_string(), vec![Some(1_700_000_300)]),
        ("b".to_string(), vec![Some(1_700_000_100)]),
        ("zz".to_string(), vec![Some(1_700_000_200)]),
    ]
    .into_iter()
    .collect();
    s.apply_server_added_times("PL1", &server).unwrap();
    let after = s.playlist_added_map("PL1").unwrap();
    assert_eq!(after["a"], vec![1_700_000_300]);
    assert_eq!(after["b"], vec![1_700_000_100]);
    assert_eq!(after["c"], before["c"], "no server time: kept");
    assert!(!after.contains_key("zz"), "not on the playlist");
    // Positions untouched, and the next sync keeps the server times.
    s.sync_server_playlist("PL1", "Mix", &[mk("a"), mk("b"), mk("c")])
        .unwrap();
    assert_eq!(s.playlist_added_map("PL1").unwrap(), after);
    let ids: Vec<String> = s.user_playlists().unwrap()[0]
        .tracks
        .iter()
        .map(|t| t.id.clone())
        .collect();
    assert_eq!(ids, vec!["a", "b", "c"]);
}

/// A song listed twice: each copy keeps its own server add time (the
/// n-th row takes the n-th time), across the next sync too, and a
/// manual reorder moves the copies row by row instead of rolling back
/// (moving by id once gave both copies one position).
#[test]
fn repeated_song_rows_keep_their_own_time_and_reorder() {
    let s = LibraryStore::in_memory().unwrap();
    let mk = |id: &str| Track {
        id: id.into(),
        title: format!("Song {id}"),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    let rows = [mk("a"), mk("dup"), mk("b"), mk("dup")];
    s.sync_server_playlist("PL1", "Mix", &rows).unwrap();
    let server: std::collections::HashMap<String, Vec<Option<i64>>> = [
        ("a".to_string(), vec![Some(1_700_000_400)]),
        (
            "dup".to_string(),
            vec![Some(1_700_000_300), Some(1_700_000_100)],
        ),
        ("b".to_string(), vec![None]),
    ]
    .into_iter()
    .collect();
    s.apply_server_added_times("PL1", &server).unwrap();
    let after = s.playlist_added_map("PL1").unwrap();
    assert_eq!(after["dup"], vec![1_700_000_300, 1_700_000_100]);
    s.sync_server_playlist("PL1", "Mix", &rows).unwrap();
    assert_eq!(s.playlist_added_map("PL1").unwrap(), after);
    let ids = |s: &LibraryStore| -> Vec<String> {
        s.user_playlists().unwrap()[0]
            .tracks
            .iter()
            .map(|t| t.id.clone())
            .collect()
    };
    // Drag "a" to the end: both copies move, each with its own time.
    let order: Vec<String> = ["dup", "b", "dup", "a"].map(String::from).to_vec();
    s.reorder_playlist("PL1", &order).unwrap();
    assert_eq!(ids(&s), order);
    let moved = s.playlist_added_map("PL1").unwrap();
    assert_eq!(moved["dup"], vec![1_700_000_300, 1_700_000_100]);
    assert_eq!(moved["a"], vec![1_700_000_400]);
    // Rows the order leaves out follow after instead of colliding.
    s.reorder_playlist("PL1", &["b".to_string()]).unwrap();
    assert_eq!(ids(&s), vec!["b", "dup", "dup", "a"]);
}

/// One pending `order` push per playlist (a newer reorder replaces the
/// older), it holds the list back from sync like add/remove, only a
/// push of the queued order clears it, and a delete drops it.
#[test]
fn pending_order_push_is_one_per_playlist() {
    let s = LibraryStore::in_memory().unwrap();
    s.record_pending("order", Some("PL1"), None, Some("a\nb"))
        .unwrap();
    s.record_pending("order", Some("PL1"), None, Some("b\na"))
        .unwrap();
    s.record_pending("order", Some("PL2"), None, Some("x\ny"))
        .unwrap();
    let orders = |s: &LibraryStore| {
        s.pending_ops()
            .unwrap()
            .into_iter()
            .filter(|o| o.op == "order")
            .count()
    };
    assert_eq!(orders(&s), 2);
    assert!(s.has_playlist_pending("PL1").unwrap());
    s.record_pending("delete", Some("PL1"), None, None).unwrap();
    assert_eq!(orders(&s), 1);
    s.clear_pending_titled("order", "PL2", "y\nx").unwrap();
    assert!(s.has_playlist_pending("PL2").unwrap(), "stale push");
    s.clear_pending_titled("order", "PL2", "x\ny").unwrap();
    assert!(!s.has_playlist_pending("PL2").unwrap());
}

#[test]
fn removing_one_playlist_entry_keeps_the_other_copy() {
    use crate::models::Track;
    let s = LibraryStore::in_memory().unwrap();
    let mk = |id: &str| Track {
        id: id.into(),
        title: format!("Song {id}"),
        artist: "Someone".into(),
        album: None,
        album_id: None,
        duration_secs: 200,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: None,
        is_video: false,
        explicit: false,
    };
    // Server lists may hold one song twice (sync mirrors them as is).
    let tracks = [mk("a"), mk("dup"), mk("b"), mk("dup"), mk("c")];
    s.sync_server_playlist("PLx", "Rock", &tracks).unwrap();
    s.remove_playlist_entry("PLx", "dup", 1).unwrap();
    let ids = |s: &LibraryStore| -> Vec<String> {
        s.user_playlists().unwrap()[0]
            .tracks
            .iter()
            .map(|t| t.id.clone())
            .collect()
    };
    assert_eq!(ids(&s), ["a", "dup", "b", "c"]);
    // Positions stay contiguous, so later adds and reorders still work.
    s.add_to_playlist("PLx", &mk("d")).unwrap();
    assert_eq!(ids(&s), ["a", "dup", "b", "c", "d"]);
    // Past the last copy clamps to it; a missing song is a no-op.
    s.remove_playlist_entry("PLx", "dup", 5).unwrap();
    s.remove_playlist_entry("PLx", "ghost", 0).unwrap();
    assert_eq!(ids(&s), ["a", "b", "c", "d"]);
}

#[test]
fn one_copy_removes_stay_queued_and_clear_exactly() {
    let s = LibraryStore::in_memory().unwrap();
    s.record_pending("remove", Some("PLx"), Some("dup"), Some("0/2"))
        .unwrap();
    s.record_pending("remove", Some("PLx"), Some("dup"), Some("0/1"))
        .unwrap();
    assert_eq!(s.pending_ops().unwrap().len(), 2);
    // A confirmed push clears only its own row.
    s.clear_pending_exact("remove", Some("PLx"), Some("dup"), Some("0/2"))
        .unwrap();
    let left = s.pending_ops().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].title.as_deref(), Some("0/1"));
}
