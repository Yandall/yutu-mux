//! Shared playback state between a [`crate::CastSink`] (UI thread) and
//! its protocol worker thread. The worker writes what the device
//! reports; the sink reads it and writes optimistic updates for the
//! user's own actions, so the UI never waits on a network round trip.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::MediaMeta;

/// What the remote player is doing, as far as we know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayState {
    /// Nothing loaded (fresh connection, or after a stop).
    Empty,
    /// A load was handed to the worker; the device has not confirmed a
    /// media session yet.
    Loading,
    /// The device holds the media and is filling its buffer.
    Buffering,
    Playing,
    Paused,
    /// The device finished (or dropped) the media it was playing.
    Idle,
    /// The device refused or failed the media.
    Failed,
}

/// A load waiting for the worker. Kept in the shared state (not the
/// command channel) so a pause sent right after it in the same UI
/// update can still turn autoplay off before the device starts
/// playing (see [`LOAD_SETTLE`]).
#[derive(Clone, Debug)]
pub(crate) struct PendingLoad {
    pub url: String,
    pub mime: String,
    pub meta: MediaMeta,
    pub queued_at: Instant,
}

/// The worker takes a pending load only once it is this old: a UI
/// update that loads and then pauses (switching output while paused)
/// lands both before the device hears about it.
pub(crate) const LOAD_SETTLE: Duration = Duration::from_millis(30);

#[derive(Debug)]
pub(crate) struct Status {
    pub state: PlayState,
    /// Position in seconds at `at`.
    pub pos: f64,
    pub at: Instant,
    /// Media length in seconds, 0.0 when unknown.
    pub duration: f64,
    /// Device volume 0..=1 when the device reported one.
    pub volume: Option<f32>,
    /// The user wants playback paused (applied once the device holds
    /// the media, so a pause during loading is never lost).
    pub desired_paused: bool,
    pub pending_load: Option<PendingLoad>,
    /// False once the device connection is gone for good.
    pub connected: bool,
    /// Last device-side failure, human readable (taken by the UI).
    pub error: Option<String>,
}

impl Status {
    pub(crate) fn new() -> Self {
        Self {
            state: PlayState::Empty,
            pos: 0.0,
            at: Instant::now(),
            duration: 0.0,
            volume: None,
            desired_paused: false,
            pending_load: None,
            connected: true,
            error: None,
        }
    }

    /// Position extrapolated to `now`: devices report a timestamp only
    /// on state changes (and our periodic polls), so playing time runs
    /// on the local clock in between. Capped at the duration. Loading,
    /// idle and failed states read 0.0 (the UI's EOF signature, same as
    /// mpv's idle 0/0).
    pub(crate) fn position_at(&self, now: Instant) -> f64 {
        let pos = match self.state {
            PlayState::Playing => self.pos + now.saturating_duration_since(self.at).as_secs_f64(),
            PlayState::Paused | PlayState::Buffering => self.pos,
            PlayState::Empty | PlayState::Loading | PlayState::Idle | PlayState::Failed => 0.0,
        };
        if self.duration > 0.0 {
            pos.min(self.duration).max(0.0)
        } else {
            pos.max(0.0)
        }
    }

    /// Device reported a position (or we set one optimistically).
    pub(crate) fn set_pos(&mut self, pos: f64) {
        self.pos = pos.max(0.0);
        self.at = Instant::now();
    }

    /// Move to `state`, freezing the extrapolated clock first so a
    /// pause keeps the position it had reached.
    pub(crate) fn transition(&mut self, state: PlayState) {
        let now = Instant::now();
        let pos = self.position_at(now);
        if matches!(
            self.state,
            PlayState::Playing | PlayState::Paused | PlayState::Buffering
        ) {
            self.pos = pos;
        }
        self.at = now;
        self.state = state;
    }

    /// True when the device holds the media (seek and pause apply).
    pub(crate) fn has_media(&self) -> bool {
        matches!(
            self.state,
            PlayState::Buffering | PlayState::Playing | PlayState::Paused
        )
    }
}

pub(crate) type Shared = Arc<Mutex<Status>>;

pub(crate) fn lock(shared: &Shared) -> MutexGuard<'_, Status> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playing_clock_extrapolates_and_caps_at_duration() {
        let mut s = Status::new();
        s.state = PlayState::Playing;
        s.duration = 10.0;
        s.pos = 4.0;
        s.at = Instant::now() - Duration::from_secs(3);
        let p = s.position_at(Instant::now());
        assert!((6.9..7.5).contains(&p), "{p}");
        s.at = Instant::now() - Duration::from_secs(60);
        assert_eq!(s.position_at(Instant::now()), 10.0);
    }

    #[test]
    fn pause_freezes_the_reached_position() {
        let mut s = Status::new();
        s.state = PlayState::Playing;
        s.pos = 1.0;
        s.at = Instant::now() - Duration::from_secs(2);
        s.transition(PlayState::Paused);
        let p = s.position_at(Instant::now() + Duration::from_secs(30));
        assert!((2.9..3.5).contains(&p), "{p}");
    }

    #[test]
    fn loading_and_idle_read_zero() {
        let mut s = Status::new();
        s.pos = 50.0;
        for st in [PlayState::Loading, PlayState::Idle, PlayState::Failed] {
            s.state = st;
            assert_eq!(s.position_at(Instant::now()), 0.0);
        }
    }
}
