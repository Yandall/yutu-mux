//! yutu-ui cloud_queue: the queue follows the account, so another
//! device (YouTube Music on a phone or the web, or this app elsewhere)
//! continues where this one stopped, and the other way round.
//!
//! Rules:
//! - One switch (`sync_queue` pref, on by default): the Sync section
//!   toggle and `ctl sync-queue`. Signed-in only, and only with
//!   `report_plays` on: YouTube Music shows the queue of the last
//!   reported play, so without reports nothing can be sent.
//! - Sending: when a play counts (`play_report.rs`), the queue is
//!   written to the account and the play is reported from it. From then
//!   on every `HEARD_EVERY_SECS` of listening, and a pause, move the
//!   position, and songs added at the end follow. Any other edit goes
//!   out with the next song: writing the queue again needs a new play,
//!   and one song must not count twice.
//! - Receiving: once per launch, and only while nothing was touched. The
//!   account's queue replaces the restored one when it was played after
//!   this device last played; it waits paused at its position.
//! - Asking: while the app stays open and nothing has played for
//!   `ASK_AFTER`, a focused window looks at the account every
//!   `ASK_EVERY` and a dialog offers the newer queue. Continue plays it;
//!   Not now stops the questions until this device plays again.
//! - Best-effort: failures reach the log only.

use super::*;
use yutu_core::LibraryStore;
#[cfg(feature = "innertube")]
use yutu_core::Track;

/// Listening between two position updates.
#[cfg(feature = "innertube")]
const HEARD_EVERY_SECS: f64 = 15.0;

/// A launch pull this late would swap the queue under the user.
#[cfg(feature = "innertube")]
const PULL_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

/// Silence before another device's queue is offered.
#[cfg(feature = "innertube")]
const ASK_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// Between two looks at the account while silent.
#[cfg(feature = "innertube")]
const ASK_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Songs written per queue, and how many of them came before the
/// current one: a longer queue is sent as the part around it.
#[cfg(feature = "innertube")]
const WINDOW: usize = 200;
#[cfg(feature = "innertube")]
const WINDOW_BEFORE: usize = 20;

/// When this device last played (unix secs).
#[cfg(feature = "innertube")]
const PLAYED_AT_PREF: &str = "queue_played_at";

/// The queue on the account and what it was written from.
#[cfg(feature = "innertube")]
#[derive(Debug, Clone, PartialEq)]
pub struct Linked {
    queue: yutu_core::PushedQueue,
    /// This device's queue at that time (YouTube ids).
    source: Vec<String>,
    /// The part of `source` that was written.
    sent: std::ops::Range<usize>,
    /// `session_gen` of the account it belongs to.
    session: u64,
}

/// What the account's queue needs before a play is reported from it.
#[cfg(feature = "innertube")]
#[derive(Debug, Clone, PartialEq)]
enum Plan {
    /// Already there.
    Keep(Linked),
    /// These songs are new at its end.
    Append(Linked, Vec<String>),
    /// Write this part of the queue.
    Write(std::ops::Range<usize>),
}

/// Queue sync results.
#[cfg(feature = "innertube")]
#[derive(Debug, Clone)]
pub enum CloudQueueMsg {
    /// The account's queue at launch.
    Pulled(Result<Option<yutu_core::CloudQueue>, String>),
    /// The account's queue while this device is silent.
    Checked(Result<Option<yutu_core::CloudQueue>, String>),
    /// The dialog's answer: continue it, or not now.
    Answer(bool),
    /// A play was reported (from `linked`, when there is one).
    Played {
        load: u64,
        id: String,
        heard: f64,
        linked: Option<Linked>,
        result: Result<yutu_core::PlaySession, String>,
    },
    /// Listening up to `heard` was reported.
    Heard {
        load: u64,
        heard: f64,
        linked: Option<Linked>,
        result: Result<(), String>,
    },
}

/// Queue sync state (see the module docs).
#[derive(Debug)]
pub(crate) struct CloudSync {
    pub(crate) on: bool,
    #[cfg(feature = "innertube")]
    link: Link,
}

impl Default for CloudSync {
    fn default() -> Self {
        Self {
            on: true,
            #[cfg(feature = "innertube")]
            link: Link::default(),
        }
    }
}

#[cfg(feature = "innertube")]
#[derive(Debug, Default)]
struct Link {
    /// Queue restored at launch and when, until the pull settles.
    boot: Option<(std::time::Instant, Vec<String>, Option<usize>)>,
    /// The launch pull is in flight.
    pulling: bool,
    /// When this device last played (unix secs, 0 = never told).
    played_at: i64,
    /// `played_at` of the account's queue last taken or turned down.
    seen_at: i64,
    /// Nothing has played here since.
    silent_since: Option<std::time::Instant>,
    /// Last look at the account while silent.
    asked_at: Option<std::time::Instant>,
    checking: bool,
    /// Not now: no more questions until this device plays.
    declined: bool,
    /// The queue the dialog offers.
    offer: Option<yutu_core::CloudQueue>,
    linked: Option<Linked>,
    /// Counts loads: a late answer for an earlier song is dropped.
    load: u64,
    /// The current song's reported play.
    play: Option<yutu_core::PlaySession>,
    /// Seconds heard in this load, how many are reported, and how many
    /// were when the last update went out.
    heard: f64,
    reported: f64,
    tried: f64,
    /// A position update is in flight (two would overlap).
    updating: bool,
    /// `heard` when `played_at` was last saved.
    stamped: Option<f64>,
}

/// The part of a `len` long queue to write with song `at` current.
#[cfg(feature = "innertube")]
fn window(len: usize, at: usize) -> std::ops::Range<usize> {
    if len <= WINDOW {
        return 0..len;
    }
    let start = at.saturating_sub(WINDOW_BEFORE).min(len - WINDOW);
    start..start + WINDOW
}

#[cfg(feature = "innertube")]
fn plan(linked: Option<&Linked>, ids: &[String], at: usize, session: u64) -> Plan {
    let write = Plan::Write(window(ids.len(), at));
    let Some(l) = linked.filter(|l| l.session == session && l.sent.contains(&at)) else {
        return write;
    };
    let whole = l.sent.end == l.source.len();
    if l.source == ids && (whole || at + WINDOW_BEFORE < l.sent.end) {
        return Plan::Keep(l.clone());
    }
    let grown = ids.len() > l.source.len() && ids.starts_with(&l.source);
    if grown && whole && ids.len() - l.sent.start <= 2 * WINDOW {
        return Plan::Append(l.clone(), ids[l.source.len()..].to_vec());
    }
    write
}

/// Bring the account's queue up to date. A failure only costs the
/// queue: the play is still reported, without one.
#[cfg(feature = "innertube")]
async fn carry_out(
    plan: Plan,
    ids: Vec<String>,
    session: u64,
    auth: &yutu_core::SearchAuth,
) -> Option<Linked> {
    let done = match plan {
        Plan::Keep(l) => return Some(l),
        Plan::Append(mut l, new) => yutu_core::append_cloud_queue(&mut l.queue, &new, auth)
            .await
            .map(|()| {
                l.sent.end = ids.len();
                l.source = ids;
                Some(l)
            }),
        Plan::Write(sent) => yutu_core::push_cloud_queue(&ids[sent.clone()], auth)
            .await
            .map(|queue| {
                queue.map(|queue| Linked {
                    queue,
                    source: ids,
                    sent,
                    session,
                })
            }),
    };
    done.unwrap_or_else(|e| {
        yutu_core::app_log::warn("yutu-queue", format!("could not sync the queue: {e}"));
        None
    })
}

impl AppState {
    /// `Message::SetSyncQueue`: flip the switch and persist it.
    pub(crate) fn set_sync_queue(&mut self, on: bool) {
        self.cloud.on = on;
        #[cfg(feature = "innertube")]
        if !on {
            self.cloud.link.linked = None;
            self.cloud.link.play = None;
            self.cloud.link.boot = None;
            self.cloud.link.offer = None;
        }
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("sync_queue", if on { "1" } else { "0" });
        }
    }

    pub(crate) fn load_cloud_sync(&mut self, store: &LibraryStore) {
        self.cloud.on = store.get_pref("sync_queue").unwrap_or(None).as_deref() != Some("0");
        #[cfg(feature = "innertube")]
        {
            self.cloud.link.played_at = store
                .get_pref(PLAYED_AT_PREF)
                .unwrap_or(None)
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }

    /// Sync section row: the switch, off-limits while plays stay here.
    #[cfg(feature = "innertube")]
    pub(crate) fn sync_queue_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text, toggler};
        let ready = self.report_plays;
        let switch = toggler(self.cloud.on && ready)
            .label(self.language.sync_queue_label())
            .on_toggle_maybe(ready.then_some(Message::SetSyncQueue))
            .text_size(13)
            .style(red_toggle);
        column![switch]
            .push((!ready).then(|| {
                text(self.language.sync_queue_hint())
                    .size(12)
                    .color(tk().text_muted)
            }))
            .spacing(4)
            .into()
    }
}

#[cfg(feature = "innertube")]
impl AppState {
    pub(crate) fn queue_syncs(&self) -> bool {
        self.cloud.on && self.report_plays && self.signed_in()
    }

    /// YouTube ids of the queue and the current song's place in them
    /// (local files never leave this machine).
    fn cloud_ids(&self) -> (Vec<String>, usize) {
        let at = self.queue.position().unwrap_or(0);
        let items = self.queue.items();
        let of = |tracks: &[Track]| -> Vec<String> {
            tracks
                .iter()
                .filter(|t| yutu_core::is_video_id(&t.id))
                .map(|t| t.id.clone())
                .collect()
        };
        let before = of(&items[..at.min(items.len())]).len();
        (of(items), before)
    }

    /// The restored queue is up: the account's may replace it until the
    /// user does something.
    pub(crate) fn cloud_boot(&mut self) {
        let ids = self.queue.items().iter().map(|t| t.id.clone()).collect();
        self.cloud.link.boot = Some((std::time::Instant::now(), ids, self.queue.position()));
    }

    /// Nothing was played, picked or changed since launch.
    fn cloud_untouched(&self) -> bool {
        let link = &self.cloud.link;
        link.boot.as_ref().is_some_and(|(at, ids, index)| {
            at.elapsed() < PULL_WITHIN
                && (self.paused || self.queue.is_empty())
                && link.heard == 0.0
                && !self.casting()
                && self.queue.position() == *index
                && self.queue.items().iter().map(|t| &t.id).eq(ids)
        })
    }

    /// New load: its listening and its play start over.
    pub(crate) fn cloud_new_load(&mut self) {
        let link = &mut self.cloud.link;
        link.load += 1;
        link.play = None;
        link.heard = 0.0;
        link.reported = 0.0;
        link.tried = 0.0;
        link.updating = false;
        link.stamped = None;
    }

    /// Remember that this device played just now.
    fn cloud_stamp(&mut self) {
        self.cloud.link.stamped = Some(self.cloud.link.heard);
        self.cloud.link.played_at = now_unix();
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(PLAYED_AT_PREF, &self.cloud.link.played_at.to_string());
        }
    }

    /// Tick: the launch pull, then `dt` of real playback (same gate as
    /// `play_report_tick`) and the position updates it is due.
    pub(crate) fn cloud_tick(&mut self, dt: f64) -> iced::Task<Message> {
        if self.cloud.link.boot.is_some() && !self.cloud.link.pulling {
            if !self.cloud_untouched() {
                self.cloud.link.boot = None;
            } else if self.queue_syncs()
                && !self.connection.offline
                // Never the reason for a keychain prompt.
                && crate::storage::session_unlocked()
            {
                self.cloud.link.pulling = true;
                return iced::Task::perform(
                    async {
                        let auth = Self::session_search_auth();
                        yutu_core::fetch_cloud_queue(0, &auth).await
                    },
                    |r| Message::CloudQueue(CloudQueueMsg::Pulled(r)),
                );
            }
        }
        if let Some(task) = self.cloud_ask() {
            return task;
        }
        if self.loading_track.is_some() || !self.heard_audio || self.seek_drag.is_some() {
            return iced::Task::none();
        }
        // The queue ran out: not paused, but nothing plays either.
        if !self.paused && !self.ran_out() {
            self.cloud.link.heard += dt;
            let heard = self.cloud.link.heard;
            if heard > 0.0
                && self
                    .cloud
                    .link
                    .stamped
                    .is_none_or(|at| heard - at >= HEARD_EVERY_SECS)
            {
                self.cloud_stamp();
            }
        }
        let link = &self.cloud.link;
        let fresh = link.heard - link.tried;
        let due = fresh >= HEARD_EVERY_SECS || ((self.paused || self.ran_out()) && fresh >= 1.0);
        if !due || link.updating || !self.queue_syncs() || self.connection.offline {
            return iced::Task::none();
        }
        let Some(play) = link.play.clone() else {
            return iced::Task::none();
        };
        let (heard, load, session) = (link.heard, link.load, self.session_gen);
        let to = self.position_secs;
        let from = (to - (heard - link.reported)).max(0.0);
        let length = self.audio_duration();
        let (ids, at) = self.cloud_ids();
        // Mid-song only what an append can do (see the module docs).
        let grow = match plan(link.linked.as_ref(), &ids, at, session) {
            grow @ Plan::Append(..) => Some(grow),
            _ => None,
        };
        let kept = link.linked.clone();
        self.cloud.link.tried = heard;
        self.cloud.link.updating = true;
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                let linked = match grow {
                    Some(grow) => carry_out(grow, ids, session, &auth).await,
                    None => kept,
                };
                let result = play.heard(from, to, length, &auth).await;
                (linked, result)
            },
            move |(linked, result)| {
                Message::CloudQueue(CloudQueueMsg::Heard {
                    load,
                    heard,
                    linked,
                    result,
                })
            },
        )
    }

    /// The backend finished with nothing left to play.
    fn ran_out(&self) -> bool {
        self.end_advanced || self.audio.as_ref().is_some_and(|a| a.is_idle())
    }

    /// No music here: paused, stopped, run out or nothing queued.
    fn silent(&self) -> bool {
        self.paused
            || self.queue.is_empty()
            || (self.loading_track.is_none() && (!self.heard_audio || self.ran_out()))
    }

    /// The user is here, silent for a while, and nothing else is open.
    fn may_ask(&self) -> bool {
        let link = &self.cloud.link;
        self.main_focused
            && self.main_window.is_some()
            && self.queue_syncs()
            && !self.connection.offline
            && !self.casting()
            && !link.declined
            && link
                .silent_since
                .is_some_and(|since| since.elapsed() >= ASK_AFTER)
            && !self.modal_freeze()
    }

    /// Tick: follow the silence, and look at the account when due.
    fn cloud_ask(&mut self) -> Option<iced::Task<Message>> {
        if !self.silent() {
            let link = &mut self.cloud.link;
            link.silent_since = None;
            link.asked_at = None;
            link.declined = false;
            link.offer = None;
            return None;
        }
        self.cloud
            .link
            .silent_since
            .get_or_insert_with(std::time::Instant::now);
        if self.cloud.link.offer.is_some() && !self.queue_syncs() {
            self.cloud.link.offer = None;
        }
        let link = &self.cloud.link;
        let due = link.asked_at.is_none_or(|at| at.elapsed() >= ASK_EVERY);
        if !due
            || link.checking
            || link.pulling
            || !self.may_ask()
            || !crate::storage::session_unlocked()
        {
            return None;
        }
        let since = link.played_at.max(link.seen_at);
        self.cloud.link.checking = true;
        self.cloud.link.asked_at = Some(std::time::Instant::now());
        Some(iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                yutu_core::fetch_cloud_queue(since, &auth).await
            },
            |r| Message::CloudQueue(CloudQueueMsg::Checked(r)),
        ))
    }

    /// Worth asking about: played later, and not what is loaded here.
    fn cloud_differs(&self, queue: &yutu_core::CloudQueue) -> bool {
        let link = &self.cloud.link;
        let same = self.queue.position() == Some(queue.index)
            && self
                .queue
                .items()
                .iter()
                .map(|t| &t.id)
                .eq(queue.tracks.iter().map(|t| &t.id));
        queue.played_at > link.played_at.max(link.seen_at) && !same
    }

    pub(crate) fn queue_offer_open(&self) -> bool {
        self.cloud.link.offer.is_some()
    }

    /// "Continue from your other device?": scrim/Esc is Not now.
    pub(crate) fn queue_offer_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, column, container, text};
        let queue = self.cloud.link.offer.as_ref()?;
        let song = queue.tracks.get(queue.index)?;
        let answer = |go| Message::CloudQueue(CloudQueueMsg::Answer(go));
        let card: iced::Element<'_, Message> = container(
            column![
                text(self.language.queue_offer_title()).size(SECTION_TITLE),
                text(format!("{} · {}", song.title, song.artist))
                    .size(12)
                    .color(tk().text_muted),
                iced::widget::row![
                    button(pill_label(self.language.queue_offer_continue()))
                        .style(accent_button)
                        .on_press(answer(true))
                        .padding([12, 16])
                        .height(iced::Length::Fixed(PILL_H)),
                    button(pill_label(self.language.queue_offer_dismiss()))
                        .style(ghost_button)
                        .on_press(answer(false))
                        .padding([12, 16])
                        .height(iced::Length::Fixed(PILL_H)),
                ]
                .spacing(8)
                .wrap()
                .vertical_spacing(8),
            ]
            .spacing(8),
        )
        .style(card_bg)
        .padding(16)
        .width(400)
        .into();
        Some(self.modal_frame(card, answer(false)))
    }

    /// Report a play of the current song from the account's queue.
    pub(crate) fn cloud_play_task(&mut self, id: String, length: f64) -> iced::Task<Message> {
        let (ids, at) = self.cloud_ids();
        let link = &mut self.cloud.link;
        let (heard, load, session) = (link.heard, link.load, self.session_gen);
        let plan = plan(link.linked.as_ref(), &ids, at, session);
        link.tried = heard;
        let to = self.position_secs;
        let from = (to - heard).max(0.0);
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                let linked = carry_out(plan, ids, session, &auth).await;
                let list = linked.as_ref().map(|l| l.queue.list.as_str());
                let result = yutu_core::start_play(&id, list, &auth).await;
                if let Ok(play) = &result {
                    if let Err(e) = play.heard(from, to, length, &auth).await {
                        yutu_core::app_log::warn("yutu-queue", format!("position: {e}"));
                    }
                }
                (id, linked, result)
            },
            move |(id, linked, result)| {
                Message::CloudQueue(CloudQueueMsg::Played {
                    load,
                    id,
                    heard,
                    linked,
                    result,
                })
            },
        )
    }

    /// `Message::CloudQueue`.
    pub(crate) fn on_cloud_queue(&mut self, msg: CloudQueueMsg) -> iced::Task<Message> {
        match msg {
            CloudQueueMsg::Pulled(result) => {
                self.cloud.link.pulling = false;
                let wanted = self.cloud_untouched() && self.queue_syncs();
                self.cloud.link.boot = None;
                match result {
                    Ok(Some(queue)) if wanted && self.cloud_newer(&queue) => {
                        self.adopt_cloud_queue(queue);
                        // Buffered paused, like the restored queue.
                        let task = if self.audio.is_some() {
                            self.autoload_current_task()
                        } else {
                            iced::Task::none()
                        };
                        self.publish_mpris();
                        return task;
                    }
                    Ok(_) => {}
                    Err(e) => yutu_core::app_log::warn(
                        "yutu-queue",
                        format!("could not read the account's queue: {e}"),
                    ),
                }
            }
            CloudQueueMsg::Checked(result) => {
                self.cloud.link.checking = false;
                match result {
                    // Something may have started, or the user left.
                    Ok(Some(queue)) if self.may_ask() && self.cloud_differs(&queue) => {
                        self.cloud.link.offer = Some(queue);
                    }
                    Ok(_) => {}
                    Err(e) => yutu_core::app_log::warn(
                        "yutu-queue",
                        format!("could not read the account's queue: {e}"),
                    ),
                }
            }
            CloudQueueMsg::Answer(go) => {
                let Some(queue) = self.cloud.link.offer.take() else {
                    return iced::Task::none();
                };
                if !go {
                    self.cloud.link.seen_at = queue.played_at;
                    self.cloud.link.declined = true;
                    return iced::Task::none();
                }
                self.adopt_cloud_queue(queue);
                let task = self.take_restored_play().unwrap_or_else(iced::Task::none);
                self.publish_mpris();
                return task;
            }
            CloudQueueMsg::Played {
                load,
                id,
                heard,
                linked,
                result,
            } => {
                self.keep_linked(linked);
                if let (Ok(play), true) = (&result, load == self.cloud.link.load) {
                    self.cloud.link.play = Some(play.clone());
                    self.cloud.link.reported = heard;
                    // Later than the play the account just saw: the next
                    // launch does not take this device's own queue back.
                    self.cloud_stamp();
                }
                self.on_play_reported(&id, result.map(|_| ()));
            }
            CloudQueueMsg::Heard {
                load,
                heard,
                linked,
                result,
            } => {
                self.keep_linked(linked);
                let live = load == self.cloud.link.load;
                if live {
                    self.cloud.link.updating = false;
                }
                match result {
                    // A failed stretch goes out again with the next one.
                    Ok(()) if live => self.cloud.link.reported = heard,
                    Ok(()) => {}
                    Err(e) => {
                        yutu_core::app_log::warn("yutu-queue", format!("position: {e}"));
                    }
                }
            }
        }
        iced::Task::none()
    }

    /// Keep what the account holds, unless the switch or the account
    /// changed meanwhile.
    fn keep_linked(&mut self, linked: Option<Linked>) {
        self.cloud.link.linked = linked.filter(|l| self.cloud.on && l.session == self.session_gen);
    }

    /// Played after this device last did. A device that never kept that
    /// time only fills an empty queue.
    fn cloud_newer(&self, queue: &yutu_core::CloudQueue) -> bool {
        let here = self.cloud.link.played_at;
        if here == 0 {
            return self.queue.is_empty();
        }
        queue.played_at > here
    }

    /// Take the account's queue over: paused at its song and position.
    fn adopt_cloud_queue(&mut self, queue: yutu_core::CloudQueue) {
        self.cloud.link.seen_at = queue.played_at;
        yutu_core::app_log::info(
            "yutu-queue",
            format_args!(
                "continuing the account's queue ({} songs)",
                queue.tracks.len()
            ),
        );
        let tracks = self.register_tracks(queue.tracks);
        self.queue.restore(tracks, Some(queue.index));
        self.queue.shuffle = false;
        self.pre_shuffle = None;
        self.autoplay.clear();
        self.autoplay_for = None;
        self.playing_from = queue.source;
        self.playing_from_playlist = false;
        let length = self.queue.current().map_or(0, |t| self.track_secs(t));
        // A song left at its very end starts over.
        let over = length > 0 && queue.position_secs > f64::from(length) - 5.0;
        self.position_secs = if over { 0.0 } else { queue.position_secs };
        self.paused = true;
        self.restored_pending = true;
    }
}

#[cfg(all(test, feature = "innertube"))]
#[path = "cloud_queue_tests.rs"]
mod tests;
