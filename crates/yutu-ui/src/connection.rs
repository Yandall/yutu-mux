//! Online or offline: watches the connection, keeps the app from asking
//! the network while there is none, and catches up once it is back.
//!
//! `yutu_core::net` blocks every request while offline; the checks on
//! [`Connection::offline`] around the app only keep it from trying (and
//! from marking things as failed).

use std::time::{Duration, Instant};

use yutu_core::{net, Track};

use crate::theme::{floating_panel_bg, tk};
use crate::{btn_icon, AppState, Message};

/// How often the system is asked for a route (no traffic).
const ROUTE_EVERY: Duration = Duration::from_secs(2);
/// How often a route that led nowhere is tried again.
const PROBE_EVERY: Duration = Duration::from_secs(5);
/// A song stopped by the connection starts by itself when it returns
/// within this long; later it only gets ready, so nothing plays out of
/// the blue.
const RESUME_WITHIN: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Connection {
    pub(crate) offline: bool,
    checked_at: Option<Instant>,
    probed_at: Option<Instant>,
    probing: bool,
    /// The current song waits for the connection.
    held: Option<Held>,
    /// Launched offline: the launch requests are still owed.
    pub(crate) launch_owed: bool,
}

#[derive(Clone, Copy)]
struct Held {
    at: Instant,
    /// It was playing (or asked to), not just getting ready.
    playing: bool,
}

/// Tests never look at the machine's own connection.
fn has_route() -> bool {
    cfg!(test) || net::has_route()
}

impl AppState {
    /// Launch: known before the first request.
    pub(crate) fn connection_boot(&mut self) {
        if !has_route() {
            self.connection.offline = true;
            self.connection.launch_owed = true;
            net::set_offline(true);
            yutu_core::app_log::info("yutu-net", "no network: starting offline");
        }
    }

    /// Tick: follow the system's route, and ask YouTube when something
    /// failed as if the line were dead.
    pub(crate) fn connection_tick(&mut self, now: Instant) -> iced::Task<Message> {
        let c = &mut self.connection;
        if cfg!(test)
            || c.checked_at
                .is_some_and(|at| now.saturating_duration_since(at) < ROUTE_EVERY)
        {
            return iced::Task::none();
        }
        c.checked_at = Some(now);
        if !has_route() {
            net::take_suspect();
            c.probed_at = None;
            return self.set_offline(true);
        }
        if net::behind_proxy() {
            return self.set_offline(false);
        }
        let ask = if c.offline {
            c.probed_at
                .is_none_or(|at| now.saturating_duration_since(at) >= PROBE_EVERY)
        } else {
            net::take_suspect()
        };
        if !ask || c.probing {
            return iced::Task::none();
        }
        c.probing = true;
        c.probed_at = Some(now);
        iced::Task::perform(net::probe(), Message::ConnectionProbed)
    }

    /// [`net::probe`] answered.
    pub(crate) fn on_connection_probed(&mut self, reached: bool) -> iced::Task<Message> {
        self.connection.probing = false;
        self.set_offline(!(reached && has_route()))
    }

    pub(crate) fn set_offline(&mut self, offline: bool) -> iced::Task<Message> {
        if self.connection.offline == offline {
            return iced::Task::none();
        }
        self.connection.offline = offline;
        // Process-wide: parallel tests share it.
        if !cfg!(test) {
            net::set_offline(offline);
        }
        yutu_core::app_log::info("yutu-net", if offline { "offline" } else { "back online" });
        if offline {
            // A song still loading can no longer arrive.
            if let Some(t) = self.queue.current().cloned() {
                if self.loading_track.as_deref() == Some(t.id.as_str()) {
                    self.hold_offline(&t);
                }
            }
            return iced::Task::none();
        }
        self.catch_up()
    }

    /// Something could not be loaded: true when that is because there is
    /// no connection.
    pub(crate) fn connection_lost(&mut self) -> bool {
        if !self.connection.offline && has_route() {
            // Maybe a dead line: the next tick asks.
            if !cfg!(test) {
                net::suspect();
            }
            return false;
        }
        let _ = self.set_offline(true);
        true
    }

    /// `t` has no file here and there is no connection to stream it.
    pub(crate) fn out_of_reach(&self, t: &Track) -> bool {
        self.connection.offline && self.saved_file(&t.id).is_none()
    }

    /// Leave the current song waiting, paused where it was: play tries
    /// again, and so does the connection coming back.
    pub(crate) fn hold_offline(&mut self, t: &Track) {
        let playing = !self.paused;
        if let Some(at) = self.pending_seek.take() {
            self.position_secs = at;
        }
        self.cancel_load();
        self.autoload = false;
        self.paused = true;
        // The stopped backend reads 0:00: keep the position shown.
        self.paused_seek = true;
        self.restored_pending = true;
        self.connection.held = Some(Held {
            at: Instant::now(),
            playing,
        });
        self.status = if playing {
            self.failure_line(self.language.fail_playback(&t.title), net::OFFLINE_ERROR)
        } else {
            self.language.paused_line(&t.title, &t.artist)
        };
        self.publish_mpris();
    }

    /// Stop: the song no longer waits for the connection.
    pub(crate) fn release_held(&mut self) {
        self.connection.held = None;
    }

    /// Offline, the next song is the next one saved here. False when
    /// there is none (the plain order applies then).
    pub(crate) fn advance_to_saved(&mut self) -> bool {
        let len = self.queue.len();
        let from = self.queue.position().map_or(0, |i| i + 1);
        let wraps = self.queue.repeat == yutu_player::RepeatMode::All;
        let last = if wraps { from + len } else { len };
        let next = (from..last).map(|i| i % len).find(|&i| {
            let t = &self.queue.items()[i];
            self.saved_file(&t.id).is_some()
        });
        if let Some(i) = next {
            return self.queue.jump_to(i);
        }
        if self.queue.repeat != yutu_player::RepeatMode::Off {
            return false;
        }
        let Some(i) = self
            .autoplay
            .iter()
            .position(|t| self.saved_file(&t.id).is_some())
        else {
            return false;
        };
        let t = self.autoplay.remove(i);
        self.queue.push(t);
        self.queue.jump_to(self.queue.len() - 1)
    }

    /// The connection is back: forget what failed without it and load
    /// what is on screen.
    fn catch_up(&mut self) -> iced::Task<Message> {
        self.artwork_failed.clear();
        self.hydrate_cooldown.clear();
        self.home_feed.failed_at = None;
        self.explore.retry_now();
        self.account.failed_at = None;
        self.downloads.retry_now();
        self.info
            .credits
            .retain(|_, f| !matches!(f, crate::info::Fetch::Failed));
        #[cfg(feature = "innertube")]
        {
            self.library_page.failed_at = None;
            self.server_history_tried = None;
        }
        if self.autoplay.is_empty() {
            self.autoplay_for = None;
        }
        let mut tasks = Vec::new();
        if std::mem::take(&mut self.connection.launch_owed) {
            tasks.push(self.launch_requests(true));
        }
        let held = self.connection.held.take();
        if let (Some(held), true) = (held, self.restored_pending) {
            if held.playing && held.at.elapsed() < RESUME_WITHIN {
                tasks.extend(self.take_restored_play());
            } else if self.audio.is_some() && self.queue.current().is_some() {
                tasks.push(self.autoload_current_task());
            }
        } else if let Some(t) = self.queue.current().cloned() {
            tasks.extend(self.track_start_tasks(&t));
        }
        #[cfg(feature = "innertube")]
        if !self.sync_active && crate::storage::session_unlocked() {
            tasks.push(self.replay_pending_tasks());
        }
        tasks.push(self.ensure_visible_tasks());
        iced::Task::batch(tasks)
    }

    /// Header mark while there is no connection.
    pub(crate) fn offline_mark(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, text, tooltip};
        tooltip(
            container(btn_icon("wifi-off", 18.0, tk().text_muted))
                .center_x(iced::Length::Fixed(Self::NAV_BTN_W))
                .center_y(iced::Length::Fixed(Self::NAV_BTN_W)),
            container(text(self.language.offline()).size(12).color(tk().text))
                .style(floating_panel_bg)
                .padding([8, 10]),
            tooltip::Position::Bottom,
        )
        .gap(6)
        .into()
    }
}

#[cfg(test)]
#[path = "connection_tests.rs"]
mod tests;
