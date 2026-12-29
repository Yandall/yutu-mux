//! Offline behavior: nothing is fetched, saved songs keep playing, and
//! everything is picked up again once the connection is back.

use super::*;
use crate::app_tests::{mk_track, test_state};

fn queue(s: &mut AppState, ids: &[&str]) {
    for id in ids {
        let t = mk_track(id, id, "A");
        s.catalog.insert(t.id.clone(), t.clone());
        s.queue.push(t);
    }
    s.queue.jump_to(0);
}

#[test]
fn a_song_without_a_file_waits_instead_of_retrying() {
    let mut s = test_state();
    queue(&mut s, &["n1", "n2"]);
    let _ = s.set_offline(true);
    let _ = s.play_current_task();
    assert!(s.loading_track.is_none(), "nothing is resolved");
    assert!(s.paused && s.restored_pending);
    assert_eq!(s.queue.position(), Some(0), "the queue does not run away");
    assert!(s.history.is_empty(), "a song never heard is not history");
    assert!(
        s.status.contains(&s.language.offline()) && s.language.is_failure_line(&s.status),
        "{}",
        s.status
    );
    // Play tries again, and waits again.
    let _ = s.update(Message::TogglePause);
    assert!(s.loading_track.is_none() && s.paused);
    // Back online: it starts by itself.
    let _ = s.set_offline(false);
    assert_eq!(s.loading_track.as_deref(), Some("n1"));
    assert!(!s.paused);
}

#[test]
fn losing_the_connection_mid_load_holds_the_song_where_it_was() {
    let mut s = test_state();
    queue(&mut s, &["n1", "n2"]);
    let _ = s.play_current_task();
    // Queued directly: rodio has no seek.
    s.pending_seek = Some(42.0);
    assert_eq!(s.loading_track.as_deref(), Some("n1"));
    let _ = s.on_connection_probed(false);
    assert!(s.connection.offline && s.loading_track.is_none());
    assert_eq!(s.position_secs, 42.0);
    // A late failure of that load changes nothing.
    let _ = s.update(Message::UrlResolved {
        track_id: "n1".into(),
        result: Err("dns".into()),
    });
    assert_eq!(s.queue.position(), Some(0));
    assert_eq!(s.resolve_attempts, 0);
    let _ = s.on_connection_probed(true);
    assert_eq!(s.loading_track.as_deref(), Some("n1"));
    assert_eq!(s.pending_resume, Some(42.0));
}

#[test]
fn a_song_held_for_long_only_gets_ready() {
    let mut s = test_state();
    queue(&mut s, &["n1"]);
    let _ = s.set_offline(true);
    let _ = s.play_current_task();
    let Some(long_ago) = Instant::now().checked_sub(RESUME_WITHIN * 2) else {
        return;
    };
    s.connection.held.as_mut().unwrap().at = long_ago;
    let _ = s.set_offline(false);
    assert!(s.paused, "no music out of the blue");
}

#[test]
fn a_stopped_song_does_not_come_back_with_the_connection() {
    let mut s = test_state();
    queue(&mut s, &["n1"]);
    let _ = s.set_offline(true);
    let _ = s.play_current_task();
    let _ = s.update(Message::Stop);
    let _ = s.set_offline(false);
    assert!(s.loading_track.is_none());
}

#[test]
fn nothing_is_fetched_while_offline() {
    let mut s = test_state();
    queue(&mut s, &["n1", "n2"]);
    s.url_cache.clear();
    let url = "https://lh3.googleusercontent.com/offline-test=w60".to_string();
    let _ = s.set_offline(true);
    assert!(s
        .artwork_tasks_for_urls(std::slice::from_ref(&url))
        .is_empty());
    assert!(s.prefetch_due(60.0).is_none());
    assert!(s.autoplay_seed().is_none());
    s.route = crate::Route::Home;
    let _ = s.home_feed_tick(Instant::now());
    assert!(!s.home_feed.loading);
    let _ = s.ensure_visible_tasks();
    assert!(s.hydrating.is_empty() && s.artwork_loading.is_empty());
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    {
        let t = mk_track("n1", "n1", "A");
        assert!(s.start_lyrics_fetch(t).is_empty());
        assert!(s.lyrics_loading.is_empty());
    }
    // Failures from before never delay the first try after.
    AppState::note_failed(&mut s.artwork_failed, url.clone());
    let _ = s.set_offline(false);
    assert_eq!(s.artwork_tasks_for_urls(&[url]).len(), 1);
}

#[test]
fn the_header_makes_room_for_the_mark() {
    let mut s = test_state();
    for w in [420.0, 700.0, 1000.0, 1400.0] {
        s.window = Some(iced::Size::new(w, 800.0));
        s.connection.offline = false;
        let online = s.header_trail_w();
        s.connection.offline = true;
        assert_eq!(s.header_trail_w(), online + AppState::NAV_BTN_W + 4.0);
        let (left, pill) = s.search_pill_geom();
        assert!(left + pill + s.header_trail_w() <= w, "{w}");
    }
}
