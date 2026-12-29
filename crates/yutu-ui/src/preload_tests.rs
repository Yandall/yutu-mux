use super::*;
use crate::app_tests::{mk_track, test_state};
use crate::preload::{fake_audio, PRELOAD_MAX_BYTES};

const M4A: &[u8] = b"\0\0\0\x18ftypdash\0\0\0\0";

/// m1 playing past the prefetch point, m2 and m3 after it, URLs known.
fn playing() -> AppState {
    let mut s = test_state();
    let far = now_unix() as u64 + 3600;
    for id in ["m1", "m2", "m3"] {
        s.queue.push(mk_track(id, id, "A"));
        s.url_cache
            .insert(id.into(), (format!("https://example.invalid/{id}"), far));
    }
    s.queue.jump_to(0);
    s.heard_audio = true;
    s.position_secs = PREFETCH_AFTER_SECS;
    s
}

fn due(s: &AppState) -> Option<String> {
    s.preload_due().map(|(id, _)| id)
}

/// The download of `id` arrives; its file.
fn land(s: &mut AppState, id: &str) -> std::path::PathBuf {
    let audio = fake_audio(s, "https://example.invalid/?itag=141", M4A).unwrap();
    let path = audio.path().to_path_buf();
    let _ = s.update(Message::AudioPreloaded {
        track_id: id.into(),
        result: Ok(audio),
    });
    path
}

#[test]
fn the_next_song_is_downloaded_once() {
    let mut s = playing();
    assert_eq!(due(&s).as_deref(), Some("m2"));
    s.paused = true;
    assert_eq!(due(&s), None);
    s.paused = false;
    s.connection.offline = true;
    assert_eq!(due(&s), None);
    s.connection.offline = false;
    s.position_secs = 1.0;
    assert_eq!(due(&s), None);
    s.position_secs = 30.0;
    let _ = s.preload_tick();
    assert_eq!(due(&s), None, "in flight");
    let _ = s.update(Message::AudioPreloaded {
        track_id: "m2".into(),
        result: Err("boom".into()),
    });
    assert_eq!(due(&s), None, "one try per song");
    // The queue changes: the new next song gets its own.
    s.queue.remove_id("m2");
    assert_eq!(due(&s).as_deref(), Some("m3"));
}

#[test]
fn long_files_are_not_preloaded() {
    let mut s = playing();
    let url = format!("https://example.invalid/?clen={PRELOAD_MAX_BYTES}");
    s.prefetched = Some(("m2".into(), url));
    assert_eq!(due(&s), None);
}

#[test]
fn only_complete_audio_is_stored() {
    let s = test_state();
    let len = M4A.len();
    let url = |n: usize| format!("https://example.invalid/?clen={n}");
    assert!(fake_audio(&s, &url(len), M4A).is_ok());
    assert!(fake_audio(&s, &url(len + 1), M4A).is_err());
    assert!(fake_audio(&s, "https://example.invalid/", b"<html>no</html>").is_err());
}

#[test]
fn files_go_when_their_song_is_no_longer_next_or_playing() {
    let mut s = playing();
    let m2 = land(&mut s, "m2");
    assert!(m2.is_file());
    assert_eq!(due(&s), None);
    let _ = s.preload_tick();
    assert!(m2.is_file());
    // Playing: kept until the song after it starts.
    s.queue.jump_to(1);
    s.preload.start_song("m2");
    let _ = s.preload_tick();
    assert!(m2.is_file());
    s.queue.jump_to(2);
    s.preload.start_song("m3");
    assert!(!m2.exists());
    // An arrival for a song that is not next leaves nothing.
    s.queue.jump_to(0);
    assert!(!land(&mut s, "m3").exists());
    // A queue edit drops the file too.
    let m2 = land(&mut s, "m2");
    s.queue.remove_id("m2");
    let _ = s.preload_tick();
    assert!(!m2.exists());
}

#[test]
fn a_preloaded_song_is_reachable_offline() {
    let mut s = playing();
    let _file = land(&mut s, "m2");
    s.connection.offline = true;
    assert!(!s.out_of_reach(&mk_track("m2", "m2", "A")));
    assert!(s.out_of_reach(&mk_track("m3", "m3", "A")));
}

#[test]
#[cfg(feature = "mpv")]
fn next_plays_the_preloaded_file_without_resolving() {
    let Ok(backend) = yutu_player::MpvBackend::new() else {
        return;
    };
    let mut s = playing();
    s.audio = Some(AudioOut::Mpv(backend));
    s.paused = false;
    let file = land(&mut s, "m2");
    // No URL left: only the file can start it.
    s.url_cache.clear();
    s.prefetched = None;
    let _ = s.update(Message::Next);
    assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("m2"));
    assert!(s.loading_track.is_none(), "nothing left to resolve");
    assert!(file.is_file());
}
