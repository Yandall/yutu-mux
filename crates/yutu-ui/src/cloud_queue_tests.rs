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

impl AppState {
    /// The dialog with `tracks` from another device.
    pub(crate) fn offer_queue_for_tests(&mut self, tracks: Vec<Track>) {
        self.cloud.link.offer = Some(yutu_core::CloudQueue {
            tracks,
            index: 0,
            position_secs: 0.0,
            played_at: 2000,
            source: None,
        });
    }
}

/// Launched, then silent for `secs` in a focused window.
fn silent_for(secs: u64) -> AppState {
    let mut s = launched();
    s.cloud.link.boot = None;
    s.main_focused = true;
    s.main_window = Some(iced::window::Id::unique());
    s.cloud.link.silent_since =
        std::time::Instant::now().checked_sub(std::time::Duration::from_secs(secs));
    assert!(s.cloud.link.silent_since.is_some());
    s
}

fn checked(s: &mut AppState, q: yutu_core::CloudQueue) {
    let _ = s.update(Message::CloudQueue(CloudQueueMsg::Checked(Ok(Some(q)))));
}

#[test]
fn a_newer_queue_is_offered_after_a_silent_minute_in_focus() {
    let mut s = silent_for(61);
    checked(&mut s, cloud(5, 3, 2000));
    assert!(s.queue_offer_open() && s.modal_open());
    assert!(s.queue_offer_dialog().is_some());
    let _ = s.view();
    assert_eq!(s.queue.len(), 1, "nothing changes before the answer");

    let mut s = silent_for(30);
    checked(&mut s, cloud(5, 3, 2000));
    assert!(!s.queue_offer_open(), "stopped only just now");
    let mut s = silent_for(61);
    s.main_focused = false;
    checked(&mut s, cloud(5, 3, 2000));
    assert!(!s.queue_offer_open(), "the user is elsewhere");
    let mut s = silent_for(61);
    checked(&mut s, cloud(5, 3, 900));
    assert!(!s.queue_offer_open(), "this device played later");
    let mut s = silent_for(61);
    s.pending_signout = true;
    checked(&mut s, cloud(5, 3, 2000));
    assert!(!s.queue_offer_open(), "never over another dialog");
    let mut s = silent_for(61);
    let mut own = cloud(1, 0, 2000);
    own.tracks[0].id = "localsong01".into();
    checked(&mut s, own);
    assert!(!s.queue_offer_open(), "already loaded here");
}

#[test]
fn continue_plays_the_offered_queue_from_its_position() {
    let mut s = silent_for(61);
    checked(&mut s, cloud(5, 3, 2000));
    let _ = s.update(Message::CloudQueue(CloudQueueMsg::Answer(true)));
    assert!(!s.queue_offer_open());
    assert_eq!((s.queue.len(), s.queue.position()), (5, Some(3)));
    assert!(!s.paused);
    assert_eq!(s.position_secs, 42.0);
}

#[test]
fn not_now_stays_quiet_until_music_plays_here() {
    let mut s = silent_for(61);
    checked(&mut s, cloud(5, 3, 2000));
    // Esc is Not now.
    let _ = s.update(Message::CloseContext);
    assert!(!s.queue_offer_open());
    assert_eq!(s.queue.len(), 1);
    checked(&mut s, cloud(5, 4, 3000));
    assert!(!s.queue_offer_open(), "asked once");
    // Playing here ends the silence and the refusal.
    s.paused = false;
    s.heard_audio = true;
    let _ = s.cloud_tick(1.0);
    assert!(!s.cloud.link.declined && s.cloud.link.silent_since.is_none());
}

#[test]
fn starting_music_here_closes_the_dialog() {
    let mut s = silent_for(61);
    checked(&mut s, cloud(5, 3, 2000));
    s.paused = false;
    s.heard_audio = true;
    let _ = s.cloud_tick(1.0);
    assert!(!s.queue_offer_open());
}

#[test]
fn a_finished_queue_is_silent_and_counts_no_listening() {
    let mut s = launched();
    s.paused = false;
    s.heard_audio = true;
    s.end_advanced = true;
    let _ = s.cloud_tick(2.0);
    assert_eq!(s.cloud.link.heard, 0.0);
    assert!(s.cloud.link.silent_since.is_some());
}
