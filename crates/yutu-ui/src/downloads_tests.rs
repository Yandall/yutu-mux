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
    let audio = store_audio(&s.downloads.incoming(), id, M4A);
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
        std::fs::read_dir(s.downloads.incoming()).unwrap().count(),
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
    let orphan = s.downloads.incoming().join("old.m4a");
    std::fs::create_dir_all(s.downloads.incoming()).unwrap();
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
        audio: store_audio(&s.downloads.incoming(), "d1", M4A),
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
fn offline_the_next_song_is_the_next_saved_one() {
    let mut s = test_state();
    for id in ["d1", "d2", "d3", "d4"] {
        let t = mk_track(id, id, "A");
        s.catalog.insert(id.into(), t.clone());
        s.queue.push(t);
    }
    s.queue.jump_to(0);
    for id in ["d1", "d3"] {
        let _ = s.update(Message::Downloads(DownloadMsg::Song(id.into())));
        land(&mut s, id);
    }
    // Online the order is the order.
    assert!(s.advance_queue());
    assert_eq!(s.queue.position(), Some(1));
    s.queue.jump_to(0);
    let _ = s.set_offline(true);
    assert!(s.advance_queue());
    assert_eq!(s.queue.position(), Some(2));
    // Nothing saved is left: the next song waits for the connection.
    assert!(s.advance_queue());
    assert_eq!(s.queue.position(), Some(3));
    // Repeat All comes around to the first saved one.
    s.queue.repeat = yutu_player::RepeatMode::All;
    assert!(s.advance_queue());
    assert_eq!(s.queue.position(), Some(0));
    // The Autoplay list gives its saved songs too.
    s.queue.repeat = yutu_player::RepeatMode::Off;
    s.clear_queue();
    s.queue.push(mk_track("d2", "d2", "A"));
    s.autoplay = vec![mk_track("d4", "d4", "A"), mk_track("d3", "d3", "A")];
    assert!(s.advance_queue());
    assert_eq!(s.queue.current().unwrap().id, "d3");
    assert_eq!(s.autoplay.len(), 1);
}

#[test]
fn downloads_wait_for_the_connection() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1", "d2"]);
    let _ = s.set_offline(true);
    save_playlist(&mut s, &id);
    tick(&mut s);
    assert!(s.downloads.active.is_empty());
    let _ = s.set_offline(false);
    tick(&mut s);
    assert!(!s.downloads.active.is_empty());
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

/// Files inside the downloads folder, sorted.
fn files(s: &AppState) -> Vec<String> {
    let root = &s.downloads.dir;
    let mut out = Vec::new();
    for folder in std::fs::read_dir(root).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(folder.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = f.path();
            let rel = path.strip_prefix(root).unwrap();
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    out.sort();
    out
}

fn temp_root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yutu-dl-state-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Change the folder, running the move the task would.
fn change_folder(s: &mut AppState, to: &Path) {
    let from = s.downloads.dir.clone();
    let _ = s.update(Message::Downloads(DownloadMsg::FolderPicked(Some(
        to.to_path_buf(),
    ))));
    assert!(s.downloads.is_moving());
    let paths: Vec<String> = s
        .downloads
        .rows
        .values()
        .filter(|r| !r.file.is_empty())
        .flat_map(|r| std::iter::once(&r.file).chain(r.video.as_ref().map(|v| &v.file)))
        .cloned()
        .collect();
    let result = download_files::move_all(&from, to, &paths);
    let _ = s.update(Message::Downloads(DownloadMsg::Moved {
        to: to.to_path_buf(),
        result,
    }));
}

fn save_song(s: &mut AppState, id: &str) {
    if !s.catalog.contains_key(id) {
        s.catalog.insert(id.into(), mk_track(id, id, "A"));
    }
    let _ = s.update(Message::Downloads(DownloadMsg::Song(id.into())));
    land(s, id);
}

fn land_video(s: &mut AppState, id: &str) {
    let file = format!("{INCOMING}/{id}.video.mp4");
    std::fs::create_dir_all(s.downloads.incoming()).unwrap();
    std::fs::write(s.downloads.dir.join(&file), M4A).unwrap();
    let _ = s.update(Message::Downloads(DownloadMsg::VideoLanded {
        id: id.into(),
        result: Ok(Some(OfflineVideo {
            file,
            bytes: 100,
            height: 720,
            video_id: "vid".into(),
            segments: vec![(0, 5000, 100_000)],
        })),
    }));
}

#[test]
fn songs_sit_in_a_folder_per_list() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1", "d2"]);
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    land(&mut s, "d2");
    save_song(&mut s, "d1");
    save_song(&mut s, "d3");
    assert_eq!(
        files(&s),
        [
            "Songs/A - d1.m4a",
            "Songs/A - d3.m4a",
            "Trip/A - d1.m4a",
            "Trip/A - d2.m4a"
        ]
    );
    assert_eq!(s.downloads.used().0, 3 * M4A.len() as u64, "counted once");
    let _ = s.update(Message::RenamePlaylist {
        playlist_id: id.clone(),
        title: "Road".into(),
    });
    tick(&mut s);
    assert!(s.saved_file("d2").unwrap().ends_with("Road/A - d2.m4a"));
    assert!(!s.downloads.dir.join("Trip").exists());
    let _ = s.update(Message::Downloads(DownloadMsg::RemoveCollection(id)));
    assert_eq!(files(&s), ["Songs/A - d1.m4a", "Songs/A - d3.m4a"]);
}

#[test]
fn early_downloads_move_to_their_folders() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    let root = s.downloads.dir.clone();
    std::fs::create_dir_all(root.join("audio")).unwrap();
    std::fs::rename(s.saved_file("d1").unwrap(), root.join("audio/d1.m4a")).unwrap();
    let mut row = s.downloads.rows["d1"].clone();
    row.file = "d1.m4a".into();
    LibraryStore::open(&s.library_path)
        .unwrap()
        .save_offline_track(&row)
        .unwrap();
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(again.saved_file("d1").is_some());
    assert!(files(&again)[0].starts_with("Songs/"));
    assert!(!root.join("audio").exists());
}

#[test]
fn the_folder_changes_with_every_file() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1"]);
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    save_song(&mut s, "d1");
    s.downloads.videos_on = true;
    land_video(&mut s, "d1");
    let (old, new) = (s.downloads.dir.clone(), temp_root("new"));
    change_folder(&mut s, &new);
    assert_eq!(s.downloads.dir, new);
    assert_eq!(
        files(&s),
        ["Songs/A - d1.m4a", "Trip/A - d1.m4a", "Videos/A - d1.mp4"]
    );
    assert!(!old.join("Songs").exists() && !old.join("Trip").exists());
    let (again, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(again.downloads.dir, new, "remembered");
    assert!(again.saved_file("d1").is_some());
    let _ = std::fs::remove_dir_all(new);
}

#[test]
fn a_move_waits_for_songs_on_their_way() {
    let mut s = test_state();
    s.catalog.insert("d1".into(), mk_track("d1", "One", "A"));
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d1".into())));
    let new = temp_root("wait");
    let _ = s.update(Message::Downloads(DownloadMsg::FolderPicked(Some(
        new.clone(),
    ))));
    assert!(s.downloads.moving.is_none() && s.downloads.is_moving());
    land(&mut s, "d1");
    assert_eq!(s.downloads.moving, Some(new));
}

#[test]
fn a_failed_move_keeps_the_old_folder() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    let old = s.downloads.dir.clone();
    let _ = s.update(Message::Downloads(DownloadMsg::Moved {
        to: temp_root("fail"),
        result: Err("disk full".into()),
    }));
    assert_eq!(s.downloads.dir, old);
    assert!(s.saved_file("d1").is_some());
    assert!(!s.downloads.is_moving());
}

#[test]
fn an_unplugged_disk_forgets_nothing() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    let new = temp_root("disk");
    change_folder(&mut s, &new);
    let away = temp_root("disk-away");
    std::fs::rename(&new, &away).unwrap();
    let (mut again, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!again.downloads.available);
    assert!(again.downloads.is_saved("d1"), "still listed");
    assert!(again.saved_file("d1").is_none(), "streams meanwhile");
    let _ = again.update(Message::Downloads(DownloadMsg::RemoveAll(
        DownloadGroup::Everything,
    )));
    tick(&mut again);
    assert!(again.downloads.active.is_empty(), "nothing downloads again");
    assert!(!new.exists(), "never made anew");
    std::fs::rename(&away, &new).unwrap();
    tick(&mut again);
    assert!(again.downloads.available);
    assert!(again.saved_file("d1").is_some());
    let _ = std::fs::remove_dir_all(new);
}

#[test]
fn videos_are_kept_apart_and_removed_together() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    assert!(s.next_saved_video(Instant::now()).is_none(), "off");
    s.downloads.videos_on = true;
    let mut clip = mk_track("d2", "Clip", "A");
    clip.is_video = true;
    s.catalog.insert("d2".into(), clip);
    save_song(&mut s, "d2");
    // Signed out, only a video track has a known video.
    s.downloads.video_active = None;
    let next = s.next_saved_video(Instant::now()).map(|t| t.id);
    assert_eq!(next.as_deref(), Some("d2"));
    land_video(&mut s, "d2");
    let (path, _) = s.saved_video("d2").unwrap();
    assert!(path.ends_with("Videos/A - Clip.mp4"));
    assert_eq!(s.downloads.used().1, 100);
    assert_eq!(
        s.video.version_of("d2").unwrap().video_time(1.0),
        Some(6.0),
        "the clocks were saved"
    );
    let _ = s.update(Message::Downloads(DownloadMsg::RemoveAll(
        DownloadGroup::Videos,
    )));
    assert!(!path.exists());
    assert!(!s.downloads.videos_on, "or they would come right back");
    assert!(s.downloads.is_saved("d2"), "the song stays");
}

#[test]
fn a_song_without_a_video_is_asked_once() {
    let mut s = test_state();
    s.downloads.videos_on = true;
    let mut clip = mk_track("d1", "Clip", "A");
    clip.is_video = true;
    s.catalog.insert("d1".into(), clip);
    save_song(&mut s, "d1");
    let _ = s.update(Message::Downloads(DownloadMsg::VideoLanded {
        id: "d1".into(),
        result: Ok(None),
    }));
    assert!(s.next_saved_video(Instant::now()).is_none());
    assert!(s.downloads.settled);
}

#[test]
fn settings_list_downloads_only_after_show_all() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
    s.settings.query = s.language.storage_used();
    let sees = |s: &AppState, label: &str| {
        let size = iced::Size::new(1280.0, 800.0);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        sim.find(label).is_ok()
    };
    let size = download_files::size_text(M4A.len() as u64);
    let (songs, row) = (format!("1 song · {size}"), format!("A · {size}"));
    assert!(sees(&s, "Show all") && !sees(&s, &songs));
    let _ = s.update(Message::Downloads(DownloadMsg::List(true)));
    assert!(sees(&s, "Show less") && sees(&s, &songs) && !sees(&s, &row));
    // Songs saved by themselves sit together under one row.
    let _ = s.update(Message::Downloads(DownloadMsg::ListSongs(true)));
    assert!(sees(&s, &row));
    // Closed again the next time Settings opens.
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
    assert!(!s.downloads.listed && !s.downloads.songs_open);
}

#[test]
fn removing_the_songs_keeps_what_playlists_need() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1"]);
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    let _ = s.update(Message::Downloads(DownloadMsg::Song("d1".into())));
    save_song(&mut s, "d2");
    assert_eq!(s.downloads.singles().len(), 2);
    let _ = s.update(Message::Downloads(DownloadMsg::RemoveSongs));
    assert!(s.downloads.singles().is_empty());
    assert!(s.downloads.is_saved("d1") && !s.downloads.has_song("d2"));
    assert_eq!(files(&s).len(), 1);
}

#[test]
fn removals_need_the_button_held_down() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
    let hold =
        |on: bool| Message::Downloads(DownloadMsg::Hold(on.then_some(DownloadGroup::Everything)));
    let ticks = (HOLD_MS / ANIM_TICK_MS as f32).ceil() as usize + 1;
    // A click, and a hold let go early.
    for held in [0, ticks / 2] {
        let _ = s.update(hold(true));
        assert!(s.animating());
        for _ in 0..held {
            let _ = s.update(Message::Animate);
        }
        let _ = s.update(hold(false));
        assert!(s.downloads.hold_hint, "says how");
        for _ in 0..ticks {
            let _ = s.update(Message::Animate);
        }
        assert!(s.downloads.is_saved("d1"));
    }
    // Scrolling away or searching ends the hold too.
    let _ = s.update(hold(true));
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Scrolled(
        9.0,
    )));
    assert!(s.downloads.holding.is_none());
    let _ = s.update(hold(true));
    for _ in 0..ticks {
        let _ = s.update(Message::Animate);
    }
    assert!(!s.downloads.has_song("d1") && s.downloads.holding.is_none());
    assert!(!s.downloads.hold_hint);
}

#[test]
fn a_press_on_clear_all_starts_the_hold() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
    s.settings.query = s.language.storage_used();
    let size = iced::Size::new(1280.0, 800.0);
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
    sim.click("Clear all").unwrap();
    let held: Vec<bool> = sim
        .into_messages()
        .filter_map(|m| match m {
            Message::Downloads(DownloadMsg::Hold(g)) => Some(g.is_some()),
            _ => None,
        })
        .collect();
    assert_eq!(held, [true, false]);
}

#[test]
fn video_quality_shows_with_the_switch_and_is_kept() {
    let mut s = test_state();
    let _ = s.update(Message::Settings(crate::settings::SettingsMsg::Open(None)));
    s.settings.query = s.language.download_videos();
    let sees = |s: &AppState, label: &str| {
        let size = iced::Size::new(1280.0, 800.0);
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        sim.find(label).is_ok()
    };
    assert_eq!(s.download_quality(), s.video.quality(), "the player's");
    assert!(!sees(&s, "Quality"));
    s.downloads.videos_on = true;
    let _ = s.update(Message::Downloads(DownloadMsg::VideoQuality(480)));
    let _ = s.update(Message::Downloads(DownloadMsg::VideoQuality(999)));
    assert_eq!(s.download_quality(), 480);
    if download_videos::AVAILABLE {
        assert!(sees(&s, "Quality") && sees(&s, "480p"));
    }
    s.downloads.video_quality = None;
    s.load_downloads();
    assert_eq!(s.download_quality(), 480);
}

#[test]
fn removing_everything_empties_the_folder() {
    let mut s = test_state();
    let id = playlist(&mut s, "Trip", &["d1"]);
    save_playlist(&mut s, &id);
    land(&mut s, "d1");
    save_song(&mut s, "d2");
    let _ = s.update(Message::Downloads(DownloadMsg::RemoveAll(
        DownloadGroup::Everything,
    )));
    assert!(files(&s).is_empty());
    assert!(s.downloads.collections.is_empty());
    assert_eq!(s.downloads.used(), (0, 0));
    assert_eq!(s.user_playlists.len(), 1, "the playlist itself stays");
}

#[test]
fn control_changes_the_folder_and_clears() {
    let mut s = test_state();
    save_song(&mut s, "d1");
    assert!(control_call(&mut s, "download folder music").is_err());
    let st = control_call(&mut s, "state").unwrap();
    assert_eq!(st["downloads"]["bytes"]["songs"], M4A.len());
    control_call(&mut s, "download quality 720p").unwrap();
    assert_eq!(s.download_quality(), 720);
    control_call(&mut s, "download clear all").unwrap();
    assert!(!s.downloads.has_song("d1"));
}

#[test]
fn the_cover_for_the_system_is_a_file_or_nothing() {
    let _ = crate::app_tests::redirect_art_cache();
    let mut s = test_state();
    let mut t = mk_track("coverfile", "Song", "A");
    // Unique, on a host covers may come from.
    let url = format!(
        "https://i.ytimg.com/vi/coverfile{}/hqdefault.jpg",
        std::process::id()
    );
    t.thumbnail_url = Some(url.clone());
    s.merge_live_tracks(vec![t.clone()]);
    assert_eq!(s.cover_file_url(&t), None, "never the web address");
    let hero = s.hero_art_for(&t).unwrap();
    save_artwork_in(&offline_art_dir(), &hero, &[0xFF, 0xD8, 0xFF, 0xE0]);
    let file = s.cover_file_url(&t).unwrap();
    assert!(file.starts_with("file://") && file.ends_with(".jpg"));
}
