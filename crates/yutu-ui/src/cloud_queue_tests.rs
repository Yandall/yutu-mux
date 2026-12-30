use super::*;
use crate::app_tests::{mk_track, test_state};

fn ids(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("song{i:07}")).collect()
}

fn linked(source: &[String], sent: std::ops::Range<usize>) -> Linked {
    Linked {
        queue: yutu_core::PushedQueue::for_tests("QPone"),
        source: source.to_vec(),
        sent,
        session: 1,
    }
}

fn cloud(n: usize, index: usize, played_at: i64) -> yutu_core::CloudQueue {
    yutu_core::CloudQueue {
        tracks: ids(n).iter().map(|id| mk_track(id, id, "A")).collect(),
        index,
        position_secs: 42.0,
        played_at,
        source: Some("My Mix".into()),
    }
}

/// Signed in, launched with a one song queue, last played at 1000.
fn launched() -> AppState {
    let mut s = test_state();
    s.audio = None;
    s.cookie_logged_in = true;
    s.paused = true;
    s.queue.push(mk_track("localsong01", "Local", "A"));
    s.cloud.link.played_at = 1000;
    s.cloud_boot();
    s
}

fn pulled(s: &mut AppState, q: yutu_core::CloudQueue) {
    let _ = s.update(Message::CloudQueue(CloudQueueMsg::Pulled(Ok(Some(q)))));
}

#[test]
fn long_queues_are_written_around_the_current_song() {
    assert_eq!(window(66, 5), 0..66);
    assert_eq!(window(1000, 0), 0..200);
    assert_eq!(window(1000, 500), 480..680);
    assert_eq!(window(1000, 999), 800..1000);
}

#[test]
fn the_account_queue_is_rewritten_only_when_it_must() {
    let q = ids(10);
    let l = linked(&q, 0..10);
    assert_eq!(plan(None, &q, 0, 1), Plan::Write(0..10));
    // Next song, same queue.
    assert_eq!(plan(Some(&l), &q, 3, 1), Plan::Keep(l.clone()));
    // Songs added at the end.
    let more = ids(12);
    assert_eq!(
        plan(Some(&l), &more, 3, 1),
        Plan::Append(l.clone(), more[10..].to_vec())
    );
    // Reordered, or another account.
    let mut moved = q.clone();
    moved.swap(4, 5);
    assert_eq!(plan(Some(&l), &moved, 3, 1), Plan::Write(0..10));
    assert_eq!(plan(Some(&l), &q, 3, 2), Plan::Write(0..10));
    // Near the end of the written part of a long queue: the next part.
    let long = ids(1000);
    let l = linked(&long, 0..200);
    assert_eq!(plan(Some(&l), &long, 100, 1), Plan::Keep(l.clone()));
    assert_eq!(plan(Some(&l), &long, 185, 1), Plan::Write(165..365));
}

#[test]
fn a_newer_account_queue_waits_paused_at_its_position() {
    let mut s = launched();
    pulled(&mut s, cloud(5, 3, 2000));
    assert_eq!(s.queue.len(), 5);
    assert_eq!(s.queue.position(), Some(3));
    assert_eq!(s.position_secs, 42.0);
    assert!(s.paused && s.restored_pending);
    assert_eq!(s.playing_from.as_deref(), Some("My Mix"));
    // Once per launch.
    pulled(&mut s, cloud(2, 0, 3000));
    assert_eq!(s.queue.len(), 5);
}

#[test]
fn this_devices_queue_stays_when_newer_touched_or_switched_off() {
    let mut s = launched();
    pulled(&mut s, cloud(5, 3, 900));
    assert_eq!(s.queue.len(), 1, "this device played later");

    let mut s = launched();
    s.queue.push(mk_track("localsong02", "Two", "A"));
    pulled(&mut s, cloud(5, 3, 2000));
    assert_eq!(s.queue.len(), 2, "edited since launch");

    let mut s = launched();
    s.paused = false;
    pulled(&mut s, cloud(5, 3, 2000));
    assert_eq!(s.queue.len(), 1, "playing");

    let mut s = launched();
    let _ = s.update(Message::SetSyncQueue(false));
    pulled(&mut s, cloud(5, 3, 2000));
    assert_eq!(s.queue.len(), 1, "switched off");

    // Never told when it last played: only an empty queue is filled.
    let mut s = launched();
    s.cloud.link.played_at = 0;
    pulled(&mut s, cloud(5, 3, 2000));
    assert_eq!(s.queue.len(), 1);
    let mut s = launched();
    s.queue.clear();
    s.cloud.link.played_at = 0;
    s.cloud_boot();
    pulled(&mut s, cloud(5, 3, 2000));
    assert_eq!(s.queue.len(), 5);
}

#[test]
fn a_song_left_at_its_end_starts_over() {
    let mut s = launched();
    let mut q = cloud(2, 1, 2000);
    q.position_secs = f64::from(q.tracks[1].duration_secs) - 1.0;
    pulled(&mut s, q);
    assert_eq!(s.position_secs, 0.0);
}

#[test]
fn listening_is_counted_and_remembered() {
    let mut s = launched();
    s.heard_audio = true;
    s.paused = false;
    let _ = s.cloud_tick(2.0);
    assert_eq!(s.cloud.link.heard, 2.0);
    assert!(s.cloud.link.boot.is_none(), "playing settles the pull");
    let at = s.cloud.link.played_at;
    assert!(at > 1000);
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert_eq!(reloaded.cloud.link.played_at, at);
    // Paused time never counts; a new load starts over.
    s.paused = true;
    let _ = s.cloud_tick(2.0);
    assert_eq!(s.cloud.link.heard, 2.0);
    let load = s.cloud.link.load;
    s.reset_play_report();
    assert_eq!(s.cloud.link.heard, 0.0);
    // A late answer for the song before changes nothing.
    let _ = s.update(Message::CloudQueue(CloudQueueMsg::Heard {
        load,
        heard: 40.0,
        linked: None,
        result: Ok(()),
    }));
    assert_eq!(s.cloud.link.reported, 0.0);
}

#[test]
fn local_files_never_reach_the_account() {
    let mut s = launched();
    s.queue.clear();
    s.queue.push(mk_track("/music/a.mp3", "File", "A"));
    s.queue.push(mk_track("dQw4w9WgXcQ", "One", "A"));
    s.queue.push(mk_track("JWW8KK8kd1I", "Two", "A"));
    s.queue.jump_to(2);
    assert_eq!(
        s.cloud_ids(),
        (vec!["dQw4w9WgXcQ".into(), "JWW8KK8kd1I".into()], 1)
    );
}

#[test]
fn the_switch_persists_and_needs_reported_plays() {
    let mut s = launched();
    assert!(s.queue_syncs(), "on until the user turns it off");
    let _ = s.update(Message::SetReportPlays(false));
    assert!(!s.queue_syncs());
    let _ = s.update(Message::SetReportPlays(true));
    let _ = s.update(Message::SetSyncQueue(false));
    let (reloaded, _) = AppState::with_library_path(s.library_path.clone());
    assert!(!reloaded.cloud.on);
}
