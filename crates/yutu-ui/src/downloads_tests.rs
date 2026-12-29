use super::*;
use crate::app_tests::{control_call, mk_track, test_state};

const M4A: &[u8] = b"\0\0\0\x18ftypM4A \0\0\0\0";

fn playlist(s: &mut AppState, title: &str, ids: &[&str]) -> String {
    let _ = s.update(Message::CreatePlaylist(title.into()));
    let p = s.user_playlists.iter_mut().find(|p| p.title == title);
    let p = p.unwrap();
    p.tracks = ids.iter().map(|id| mk_track(id, id, "A")).collect();
    let (id, tracks) = (p.id.clone(), p.tracks.clone());
    for t in tracks {
        s.catalog.insert(t.id.clone(), t);
    }
    id
}

/// What a finished download does, without the network.
fn land(s: &mut AppState, id: &str) {
    let audio = store_audio(&s.downloads.audio_dir(), id, M4A);
    let _ = s.update(Message::Downloads(DownloadMsg::Landed {
        id: id.into(),
        audio,
        lyrics: Vec::new(),
    }));
}

fn save_playlist(s: &mut AppState, id: &str) {
    let _ = s.update(Message::PlaylistMenu {
        id: id.into(),
        action: PlaylistMenuAction::Download,
    });
}

fn tick(s: &mut AppState) {
    let _ = s.downloads_tick(Instant::now());
}

#[test]
fn only_real_audio_is_stored() {
    let dir = std::env::temp_dir().join(format!("yutu-store-audio-{}", std::process::id()));
    assert!(store_audio(&dir, "a", b"<html>sorry</html>").is_err());
    let (file, bytes) = store_audio(&dir, "../a", M4A).unwrap();
    assert!(!file.contains('/'), "{file}");
    assert_eq!(bytes, M4A.len() as u64);
    assert!(store_audio(&dir, "b", &[0x1A, 0x45, 0xDF, 0xA3, 1])
        .unwrap()
        .0
        .ends_with(".webm"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no leftovers");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_saved_playlist_downloads_two_at_a_time_and_reports_progress() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1", "d2", "d3"]);
    assert_eq!(s.downloads.state(&id), SavedState::No);
    assert!(s.saved_badge(&id).is_none());
    save_playlist(&mut s, &id);
    assert_eq!(s.downloads.active.len(), PARALLEL);
    assert_eq!(
        s.downloads.state(&id),
        SavedState::Saving { done: 0, total: 3 }
    );
    for t in ["d1", "d2", "d3"] {
        land(&mut s, t);
    }
    assert_eq!(s.downloads.state(&id), SavedState::Saved);
    assert!(s.saved_badge(&id).is_some());
    assert!(s.downloads.active.is_empty());
}

#[test]
fn a_saved_playlist_follows_edits_but_never_an_empty_list() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1", "d2"]);
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    land(&mut s, "d2");
    let gone = s.saved_file("d1").unwrap();
    let _ = s.update(Message::RemoveFromPlaylist {
        playlist_id: id.clone(),
        track_id: "d1".into(),
    });
    tick(&mut s);
    assert!(!gone.exists(), "a removed song leaves the disk");
    assert!(s.downloads.is_saved("d2"));
    let _ = s.update(Message::AddToPlaylist {
        playlist_id: id.clone(),
        track_id: "d1".into(),
    });
    tick(&mut s);
    assert!(s.downloads.active.contains("d1"), "a new song downloads");
    // A sync that came back empty never wipes the files.
    s.user_playlists[0].tracks.clear();
    tick(&mut s);
    assert!(s.downloads.is_saved("d2"));
}

#[test]
fn deleting_a_playlist_keeps_songs_saved_elsewhere() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1", "d2"]);
    save_playlist(&mut s, &id);
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d1".into())));
    land(&mut s, "d1");
    land(&mut s, "d2");
    let _ = s.update(Message::DeletePlaylist(id.clone()));
    assert_eq!(s.downloads.state(&id), SavedState::No);
    assert!(s.downloads.is_saved("d1"), "downloaded by itself too");
    assert!(!s.downloads.has_song("d2"));
}

#[test]
fn a_song_of_a_saved_playlist_is_not_removed_alone() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1"]);
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    let _ = s.update(Message::Downloads(DownloadMsg::RemoveSong("d1".into())));
    assert!(s.downloads.is_saved("d1"));
    assert!(s.status.contains("Trip"), "{}", s.status);
}

#[test]
fn a_song_removed_while_downloading_leaves_no_file() {
    let mut s = test_state();
    s.catalog.insert("d1".into(), mk_track("d1", "One", "A"));
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d1".into())));
    let _ = s.update(Message::Downloads(DownloadMsg::RemoveSong("d1".into())));
    land(&mut s, "d1");
    assert!(!s.downloads.has_song("d1"));
    assert_eq!(
        std::fs::read_dir(s.downloads.audio_dir()).unwrap().count(),
        0
    );
}

#[test]
fn a_failed_song_waits_then_retries() {
    let mut s = test_state();
    s.catalog.insert("d1".into(), mk_track("d1", "One", "A"));
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d1".into())));
    let _ = s.update(Message::Downloads(DownloadMsg::Landed {
        id: "d1".into(),
        audio: Err("offline".into()),
        lyrics: Vec::new(),
    }));
    assert!(s.status.contains("One"), "{}", s.status);
    assert!(s.downloads.active.is_empty());
    tick(&mut s);
    assert!(s.downloads.active.is_empty(), "cooling down");
    let _ = s.downloads_tick(Instant::now() + Duration::from_secs(RETRY_SECS[0] + 1));
    assert!(s.downloads.active.contains("d1"));
}

#[test]
fn downloads_survive_a_restart_and_lost_files_download_again() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1", "d2"]);
    for t in s.user_playlists[0].tracks.clone() {
        s.persist_playlist_added(&id, &t);
    }
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    land(&mut s, "d2");
    std::fs::remove_file(s.saved_file("d2").unwrap()).unwrap();
    let orphan = s.downloads.audio_dir().join("old.m4a.part");
    std::fs::write(&orphan, b"x").unwrap();
    let (mut again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.downloads.is_saved("d1"));
    assert!(!orphan.exists());
    assert_eq!(
        again.downloads.state(&id),
        SavedState::Saving { done: 1, total: 2 }
    );
    tick(&mut again);
    assert!(again.downloads.active.contains("d2"));
}

#[test]
fn found_lyrics_are_saved_with_the_song() {
    let mut s = test_state();
    s.catalog.insert("d1".into(), mk_track("d1", "One", "A"));
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d1".into())));
    let lyrics = LyricsResult {
        plain: "La la".into(),
        synced: Vec::new(),
        instrumental: false,
    };
    let _ = s.update(Message::Downloads(DownloadMsg::Landed {
        id: "d1".into(),
        audio: store_audio(&s.downloads.audio_dir(), "d1", M4A),
        lyrics: vec![(LyricsProvider::Lrclib, lyrics)],
    }));
    let store = LibraryStore::open(&s.library_path).unwrap();
    let kept = store
        .cached_lyrics("d1", LyricsProvider::Lrclib.as_pref())
        .unwrap();
    assert_eq!(kept.plain, "La la");
}

#[test]
fn the_downloaded_playlist_lists_saved_songs_and_can_be_hidden() {
    let mut s = test_state();
    let listed = |s: &AppState| {
        s.playlist_heads()
            .iter()
            .any(|p| p.id == AppState::DOWNLOADED_ID)
    };
    assert!(!listed(&s), "empty: not shown");
    for id in ["d1", "d2"] {
        s.catalog.insert(id.into(), mk_track(id, id, "A"));
        let _ = s.update(Message::Downloads(DownloadMsg::Song(id.into())));
        land(&mut s, id);
    }
    assert!(listed(&s));
    let p = s.find_playlist(AppState::DOWNLOADED_ID).unwrap();
    let ids: Vec<String> = s
        .playlist_ordered_tracks(&p)
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, ["d2", "d1"], "latest first");
    // Built in: no delete, no manual adds, not in the add dialog.
    let _ = s.update(Message::RequestDeletePlaylist(p.id.clone()));
    assert!(s.pending_playlist_delete.is_none());
    let _ = s.update(Message::Save(SaveMsg::Open(SaveTarget::Song("d1".into()))));
    assert!(s.save_rows().iter().all(|r| r.id != p.id));
    // Removing a row removes the download.
    let _ = s.update(Message::RemoveFromPlaylist {
        playlist_id: p.id.clone(),
        track_id: "d1".into(),
    });
    assert!(!s.downloads.has_song("d1"));
    let _ = s.update(Message::Downloads(DownloadMsg::ShowPlaylist(false)));
    assert!(!listed(&s));
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!again.downloads.show_playlist, "the switch is remembered");
}

#[test]
fn a_saved_album_opens_without_a_connection() {
    let mut s = test_state();
    let tracks: Vec<Track> = ["d1", "d2"]
        .iter()
        .map(|id| {
            let mut t = mk_track(id, id, "Queen");
            t.album = Some("Jazz".into());
            t.album_id = Some("MPREb_jazz".into());
            t
        })
        .collect();
    let ids = s.merge_live_tracks(tracks);
    s.album_live.insert("MPREb_jazz".into(), ids.clone());
    let _ = s.update(Message::AlbumMenu {
        album_id: AppState::album_route("Jazz", "Queen"),
        action: AlbumMenuAction::Download,
    });
    assert!(s.downloads.collection("MPREb_jazz").is_some());
    let (mut again, _) = AppState::with_library_path(s.library_path.clone());
    let _ = again.update(Message::OpenAlbum("MPREb_jazz".into()));
    let shown: Vec<String> = again
        .album_live_tracks("MPREb_jazz")
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(shown, ids);
    assert_eq!(again.resolve_album_title("MPREb_jazz"), "Jazz");
}

#[test]
#[cfg(feature = "innertube")]
fn a_playlist_that_changes_id_stays_saved() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1"]);
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    s.repoint_download(&id, "PLserver123");
    s.user_playlists[0].id = "PLserver123".into();
    tick(&mut s);
    assert_eq!(s.downloads.state("PLserver123"), SavedState::Saved);
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(store.offline_collections().unwrap()[0].id, "PLserver123");
}

#[test]
fn a_saved_next_song_is_never_prefetched() {
    let mut s = test_state();
    for id in ["d1", "d2"] {
        let t = mk_track(id, id, "A");
        s.catalog.insert(id.into(), t.clone());
        s.queue.push(t);
    }
    s.queue.jump_to(0);
    assert_eq!(s.prefetch_due(60.0).as_deref(), Some("d2"));
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d2".into())));
    land(&mut s, "d2");
    assert!(s.prefetch_due(60.0).is_none());
}

#[test]
#[cfg(feature = "mpv")]
fn a_saved_song_plays_from_its_file() {
    let Ok(backend) = yutu_player::MpvBackend::new() else {
        eprintln!("SKIP: mpv unavailable in this environment");
        return;
    };
    let mut s = test_state();
    s.audio = Some(AudioOut::Mpv(backend));
    let t = mk_track("d1", "One", "A");
    s.catalog.insert("d1".into(), t.clone());
    s.queue.push(t);
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d1".into())));
    land(&mut s, "d1");
    let _ = s.play_current_task();
    assert!(s.loading_track.is_none(), "nothing to resolve");
    assert!(s.status.contains("Playing"), "{}", s.status);
    // The file is gone: back to streaming.
    std::fs::remove_file(s.saved_file("d1").unwrap()).unwrap();
    let _ = s.play_current_task();
    assert_eq!(s.loading_track.as_deref(), Some("d1"));
}

#[test]
fn control_commands_download_and_remove() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1"]);
    control_call(&mut s, &format!("download playlist:{id}")).unwrap();
    land(&mut s, "d1");
    let list = control_call(&mut s, "playlists").unwrap();
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id.as_str());
    assert_eq!(row.unwrap()["saved"], true);
    assert_eq!(
        control_call(&mut s, "state").unwrap()["downloads"]["songs"],
        1
    );
    control_call(&mut s, &format!("download remove playlist:{id}")).unwrap();
    assert!(!s.downloads.has_song("d1"));
    control_call(&mut s, "download playlist off").unwrap();
    assert!(!s.downloads.show_playlist);
}
