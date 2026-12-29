//! Now Playing's Song / Video switch: a song with a music video version
//! (`yutu_core::video_version`) can show the video in place of its
//! cover, full screen, or in a picture-in-picture window.
//!
//! The song's audio never changes: the video is a muted picture
//! (`yutu_player::MpvVideo`, `mpv` feature) that follows the song clock
//! through the version's segment map, so switching is instant and the
//! sound never cuts or clicks. Searched videos (no server segment map)
//! are lined up with the song by ear first (`yutu_player::align`).
//!
//! Lifecycle: while Now Playing (or a video window) is showing, the
//! current song's video version is looked up once, then its stream is
//! resolved and buffered paused, kept on the song's frame, so the
//! switch only has to press play. A new song drops the old video.

#[allow(unused_imports)]
use super::*;
use std::collections::{HashMap, HashSet};
use yutu_core::video_version::VideoVersion;
use yutu_core::Track;

/// Video box aspect (the stream letterboxes inside it).
pub(crate) const VIDEO_ASPECT: f32 = 16.0 / 9.0;
/// Picture follow cadence while the video shows (ms).
pub(crate) const VIDEO_SYNC_MS: u64 = 40;
/// Picture-in-picture window size at open, and its floor.
pub(crate) const PIP_SIZE: iced::Size = iced::Size::new(480.0, 270.0);
pub(crate) const PIP_MIN: iced::Size = iced::Size::new(256.0, 144.0);
/// App id of the picture-in-picture window (compositor rules).
pub(crate) const PIP_APP_ID: &str = "yutu-mux-video";
/// Overlay buttons' corner inset.
const OVERLAY_PAD: f32 = 10.0;
/// Full screen controls hide after this long without pointer motion
/// (while the song plays; paused keeps them up).
const FS_IDLE: std::time::Duration = std::time::Duration::from_millis(2500);
/// A PiP resize with no new size for this long is done: the window
/// then snaps to the video's aspect.
const PIP_SETTLE_MS: u64 = 300;
/// Saved video quality (stream height).
pub(crate) const VIDEO_QUALITY_PREF: &str = "video_quality";
/// Largest PiP width a corner drag reaches.
const PIP_MAX_W: f32 = 1920.0;
/// Full screen control bar width cap.
const FS_BAR_MAX_W: f32 = 1100.0;
/// A quality pick keeps the old stream playing while the new one
/// parks this far ahead of the clock (its first try), then takes over
/// there: as soon as the new stream can show the picture in time.
#[cfg_attr(not(feature = "mpv"), allow(dead_code))]
pub(crate) const SWITCH_LEAD_SECS: f64 = 1.0;
/// Each missed spot doubles the lead, up to this.
#[cfg_attr(not(feature = "mpv"), allow(dead_code))]
pub(crate) const SWITCH_LEAD_MAX_SECS: f64 = 3.0;
/// Controls drawer slide (ms).
const DRAWER_MS: f32 = 220.0;
/// Full screen bar: inset from the window edges, inner padding, the
/// height of its button row, the icon button size and the gap of its
/// right-hand group (the quality list anchors on these).
const FS_BAR_INSET: f32 = 24.0;
const FS_BAR_PAD: f32 = 14.0;
const FS_BAR_ROW_H: f32 = 40.0;
const FS_ICON_BTN: f32 = 32.0;
const FS_RIGHT_GAP: f32 = 6.0;
/// Quality list width.
const QUALITY_LIST_W: f32 = 140.0;
/// How far the drawers travel (past the window edge when hidden).
const FS_DRAWER_TRAVEL: f32 = 200.0;
const PIP_DRAWER_TRAVEL: f32 = 110.0;
const PIP_TOP_TRAVEL: f32 = 60.0;

/// What the standby engine of a quality switch does next.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(feature = "mpv"), allow(dead_code))]
pub(crate) enum SwitchStep {
    /// Park (paused) at this video time.
    Park(f64),
    /// Parked (or still opening): keep the old stream on screen.
    Wait,
    /// The clock reached the parked spot and its frame is ready: the
    /// standby takes over.
    Swap,
}

/// Quality switch policy. `parked`: where the standby waits, `target`:
/// the video time matching the song now, `ready`: the standby shows
/// its parked frame, `lead`: how far ahead it parks. Playing, it parks
/// `lead` ahead and swaps when the clock gets there (re-parking ahead
/// if it was not ready in time, see [`next_switch_lead`]); paused, it
/// parks on the clock and swaps at once.
#[cfg_attr(not(feature = "mpv"), allow(dead_code))]
pub(crate) fn switch_step(
    parked: Option<f64>,
    target: f64,
    playing: bool,
    ready: bool,
    lead: f64,
) -> SwitchStep {
    let lead = if playing { lead } else { 0.0 };
    let Some(at) = parked else {
        return SwitchStep::Park(target + lead);
    };
    if !playing {
        if (at - target).abs() > 0.05 {
            return SwitchStep::Park(target);
        }
        return if ready {
            SwitchStep::Swap
        } else {
            SwitchStep::Wait
        };
    }
    if target > at + 0.25 || target < at - lead - 0.5 {
        // Missed it (or the song jumped back): park ahead again.
        return SwitchStep::Park(target + lead);
    }
    if target >= at - 0.02 && ready {
        SwitchStep::Swap
    } else {
        SwitchStep::Wait
    }
}

/// Lead after a missed spot: doubled, at most [`SWITCH_LEAD_MAX_SECS`].
#[cfg_attr(not(feature = "mpv"), allow(dead_code))]
pub(crate) fn next_switch_lead(lead: f64) -> f64 {
    (lead * 2.0).min(SWITCH_LEAD_MAX_SECS)
}

/// A quality switch in progress: the new stream on its own engine.
#[cfg(feature = "mpv")]
pub(crate) struct PendingSwitch {
    pub(crate) player: yutu_player::MpvVideo,
    pub(crate) height: u32,
    /// Where it waits (`None`: not parked yet).
    pub(crate) parked: Option<f64>,
    /// Frame serial when it was parked (a newer one is the parked frame).
    pub(crate) park_serial: u64,
    /// How far ahead it parks (grows when it misses its spot).
    pub(crate) lead: f64,
}

/// Which face of the song Now Playing shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NpFace {
    #[default]
    Song,
    Video,
}

/// Hand the C allocator's freed pages back to the OS, on a helper
/// thread (a trim can take a few milliseconds). mpv, ffmpeg and the
/// GPU driver allocate through the system malloc (Rust uses mimalloc),
/// which keeps freed buffers (a closed video engine's ~20 MB) cached:
/// glibc in its arenas, macOS in its malloc zones. Runs after the video
/// engine closes and when the main window loses focus.
pub(crate) fn trim_c_heap() {
    #[cfg(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos"))]
    {
        let _ = std::thread::Builder::new()
            .name("heap-trim".into())
            .spawn(|| {
                #[cfg(all(target_os = "linux", target_env = "gnu"))]
                // SAFETY: plain glibc call with no pointer arguments.
                unsafe {
                    libc::malloc_trim(0);
                }
                #[cfg(target_os = "macos")]
                // SAFETY: libSystem call; a null zone means every zone
                // and a zero goal means release as much as possible.
                unsafe {
                    malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
                }
            });
    }
}

#[cfg(target_os = "macos")]
extern "C" {
    /// `<malloc/malloc.h>`: frees cached pages of `zone` (all zones when
    /// null) until `goal` bytes are released (0: as many as it can).
    fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
}

/// Remembered Video picks (song ids) before the set starts over.
pub(crate) const VIDEO_PICKED_CAP: usize = 500;

/// Seconds with nothing able to show a video (Now Playing closed, no
/// PiP, no full screen) before the video engine is released.
pub(crate) const VIDEO_RELEASE_SECS: u64 = 20;

/// The video buffered for the current song.
pub(crate) struct LoadedVideo {
    pub(crate) song_id: String,
    /// Quality (stream height cap) it was resolved at.
    pub(crate) height: u32,
    pub(crate) version: VideoVersion,
    /// Clocks lined up (server map, or alignment done).
    pub(crate) aligned: bool,
    /// Plays from a downloaded file (any lower quality is the same one).
    #[cfg_attr(not(feature = "mpv"), allow(dead_code))]
    pub(crate) saved: bool,
}

/// Song / Video state (in-memory only: the face is a session choice).
#[derive(Default)]
pub(crate) struct VideoUi {
    pub(crate) face: NpFace,
    /// Lookups by song id (`None`: the song has no video).
    pub(crate) versions: HashMap<String, Option<VideoVersion>>,
    /// Lookups started (in flight or failed: never retried this run).
    pub(crate) looked_up: HashSet<String>,
    /// Songs whose video was shown this run: only these buffer while
    /// the Song face shows (instant switch back), see
    /// `video_after_update`.
    pub(crate) picked: HashSet<String>,
    /// Song the state follows (a change drops the buffered video).
    pub(crate) track: Option<String>,
    /// Song (and quality) whose stream is being resolved.
    pub(crate) resolving: Option<(String, u32)>,
    pub(crate) loaded: Option<LoadedVideo>,
    /// Since when the open video stands still waiting for data (a seek
    /// or an empty buffer).
    pub(crate) waiting_since: Option<std::time::Instant>,
    /// Song whose video would not open: its cover shows and the switch
    /// stays, picking Video again (or the song coming back) retries.
    pub(crate) failed: Option<String>,
    /// The video engine failed to start (no video this run).
    pub(crate) engine_failed: bool,
    #[cfg(feature = "mpv")]
    pub(crate) player: Option<yutu_player::MpvVideo>,
    /// Pointer over the Now Playing / full screen video.
    pub(crate) hovered: bool,
    pub(crate) fullscreen: bool,
    pub(crate) pip: Option<iced::window::Id>,
    pub(crate) pip_hovered: bool,
    /// Picked quality (stream height cap; 0: the default).
    pub(crate) quality: u32,
    /// Full screen quality list open.
    pub(crate) quality_open: bool,
    /// Last pointer motion over the full screen video.
    pub(crate) moved_at: Option<std::time::Instant>,
    /// PiP size the window last settled at (the snap compares with it).
    pub(crate) pip_size: Option<iced::Size>,
    /// Latest PiP resize event (older settle timers are stale).
    pub(crate) pip_resize_seq: u64,
    /// Size the last snap started from: seeing it again means the
    /// compositor refused the snap, so it is not asked twice.
    pub(crate) pip_snapped_from: Option<iced::Size>,
    /// Pointer over the PiP (window coordinates).
    pub(crate) pip_cursor: Option<iced::Point>,
    /// Corner drag in progress: where it started and the size then.
    pub(crate) pip_drag: Option<(iced::Point, iced::Size)>,
    /// The picture was on screen at the last update (leaving pauses it).
    pub(crate) was_showing: bool,
    /// Since when nothing could show a video (Now Playing closed, no
    /// PiP, no full screen): past `VIDEO_RELEASE_SECS` the engine goes.
    pub(crate) unwanted_since: Option<std::time::Instant>,
    /// Full screen / PiP controls drawers, 0 (hidden) to 1 (shown).
    pub(crate) fs_anim: f32,
    pub(crate) pip_anim: f32,
    /// Quality switch in progress (the old stream keeps playing).
    #[cfg(feature = "mpv")]
    pub(crate) pending: Option<PendingSwitch>,
}

#[derive(Debug, Clone)]
pub enum VideoMsg {
    /// Song / Video buttons.
    Show(bool),
    Found(String, Option<VideoVersion>),
    /// Streams of a song's video at a quality (height cap).
    Resolved(String, u32, Result<(String, String), String>),
    /// Alignment result for a song: offset (s), `None` when unsure.
    Aligned(String, Option<f64>),
    /// Follow tick while the video shows.
    Sync,
    Hover(bool),
    /// Pointer moved over the full screen video (shows its controls).
    Motion,
    /// Quality picked (stream height cap).
    Quality(u32),
    /// Full screen quality list open / closed.
    QualityMenu(bool),
    Fullscreen(bool),
    Pip(bool),
    PipHover(bool),
    /// Pointer moved over the PiP (window coordinates).
    PipPointer(iced::Point),
    /// Press on the PiP picture: move the window.
    PipDrag,
    /// Press on the PiP corner grip: resize the window.
    PipResize,
    /// Pointer moved during a corner drag (window coordinates).
    PipResizeMove(iced::Point),
    /// The corner drag ended.
    PipResizeEnd,
    /// The PiP's close button: closes it, focus stays where it was.
    PipClose,
    /// macOS: the app gave up activation, the PiP can close now.
    PipCloseYielded(iced::window::Id),
    /// The PiP window took a new size.
    PipResized(iced::Size),
    /// A PiP resize went quiet (resize sequence, size it stopped at).
    PipSettle(u64, iced::Size),
    /// Back to the app: close the PiP window and show Now Playing.
    PipBack,
}

impl VideoUi {
    /// Video version of a song, when looked up and found.
    pub(crate) fn version_of(&self, song_id: &str) -> Option<&VideoVersion> {
        self.versions.get(song_id).and_then(Option::as_ref)
    }

    /// Picked quality (stream height cap).
    pub(crate) fn quality(&self) -> u32 {
        if yutu_core::ytdlp::VIDEO_HEIGHTS.contains(&self.quality) {
            self.quality
        } else {
            yutu_core::ytdlp::DEFAULT_VIDEO_HEIGHT
        }
    }

    /// Width over height of the video (16:9 until a frame shows).
    pub(crate) fn aspect(&self) -> f32 {
        #[cfg(feature = "mpv")]
        if let Some(f) = self.frames().and_then(|s| s.frame()) {
            if f.width > 0 && f.height > 0 {
                return f.width as f32 / f.height as f32;
            }
        }
        VIDEO_ASPECT
    }

    /// The buffered video can be shown (lined up and open).
    pub(crate) fn ready(&self) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.aligned) && self.engine_open()
    }

    #[cfg(feature = "mpv")]
    fn engine_open(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.is_loaded())
    }
    #[cfg(not(feature = "mpv"))]
    fn engine_open(&self) -> bool {
        false
    }

    /// The open video stands still long enough to say so: no frame at
    /// all yet, or a wait past [`WAIT_SPIN_AFTER`].
    fn stalled(&self) -> bool {
        #[cfg(feature = "mpv")]
        if self.player.as_ref().is_some_and(|p| p.frames().is_empty()) {
            return true;
        }
        wait_spins(self.waiting_since, std::time::Instant::now())
    }

    /// Close the video engine (its mpv instance, buffered stream and
    /// decoder), keeping the lookups: the next view opens a new one.
    fn release_engine(&mut self) {
        self.drop_loaded();
        #[cfg(feature = "mpv")]
        {
            self.player = None;
        }
        self.was_showing = false;
        trim_c_heap();
    }

    /// Drop the buffered video (new song, or no song).
    fn drop_loaded(&mut self) {
        self.waiting_since = None;
        self.loaded = None;
        self.resolving = None;
        #[cfg(feature = "mpv")]
        {
            self.pending = None;
        }
        #[cfg(feature = "mpv")]
        if let Some(p) = &self.player {
            p.stop();
        }
    }

    /// Frames of the video engine (for the video surface).
    #[cfg(feature = "mpv")]
    pub(crate) fn frames(&self) -> Option<std::sync::Arc<yutu_player::FrameSlot>> {
        self.player.as_ref().map(yutu_player::MpvVideo::frames)
    }
}

impl AppState {
    /// The video engine exists in this build (mpv) and did not fail.
    /// A video engine is open (buffering or holding a stream).
    fn video_engine_open(&self) -> bool {
        #[cfg(feature = "mpv")]
        {
            self.video.player.is_some()
        }
        #[cfg(not(feature = "mpv"))]
        {
            false
        }
    }

    pub(crate) fn video_engine(&self) -> bool {
        cfg!(feature = "mpv") && !self.video.engine_failed
    }

    /// The current song's video version, when it has one.
    pub(crate) fn current_video(&self) -> Option<&VideoVersion> {
        let t = self.queue.current()?;
        self.video_engine()
            .then(|| self.video.version_of(&t.id))
            .flatten()
    }

    /// Video face picked and the song has a video that opens.
    pub(crate) fn showing_video_face(&self) -> bool {
        self.video.face == NpFace::Video && self.current_video().is_some() && !self.video_failed()
    }

    /// The current song's video would not open.
    fn video_failed(&self) -> bool {
        self.video.failed.is_some()
            && self.video.failed.as_ref() == self.queue.current().map(|t| &t.id)
    }

    /// Somewhere a video could be seen right now.
    fn video_wanted(&self) -> bool {
        self.drawer_open || self.video.pip.is_some() || self.video.fullscreen
    }

    /// The picture is on screen and must follow the song.
    pub(crate) fn video_showing(&self) -> bool {
        self.showing_video_face() && self.video_wanted() && self.video.ready()
    }

    /// Loader glyph turning on the video box.
    pub(crate) fn video_spinning(&self) -> bool {
        self.showing_video_face()
            && self.video_wanted()
            && (!self.video.ready() || self.video.stalled())
    }

    /// After every update: follow the current song (drop a stale
    /// video), then look up / buffer its video while it could be seen.
    pub(crate) fn video_after_update(&mut self) -> iced::Task<Message> {
        if !self.video_engine() {
            return iced::Task::none();
        }
        // Nothing on screen shows the picture (Now Playing closed, no
        // PiP, no full screen, or the Song face): stop decoding it.
        let showing = self.video_showing();
        if self.video.was_showing && !showing {
            self.video_hold();
        }
        self.video.was_showing = showing;
        let current = self.queue.current().cloned();
        let id = current.as_ref().map(|t| t.id.clone());
        if self.video.track != id {
            self.video.track = id;
            self.video.failed = None;
            self.video.drop_loaded();
        }
        let Some(song) = current else {
            return iced::Task::none();
        };
        if !self.video_wanted() {
            // A video engine with a buffered stream holds tens of MB
            // (and the GPU decoder): release it once nothing could
            // show it for a while. Reopening within the grace stays
            // instant; later it buffers again like a new song.
            let since = *self
                .video
                .unwanted_since
                .get_or_insert_with(std::time::Instant::now);
            if since.elapsed() >= std::time::Duration::from_secs(VIDEO_RELEASE_SECS)
                && self.video_engine_open()
            {
                self.video.release_engine();
            }
            return iced::Task::none();
        }
        self.video.unwanted_since = None;
        if !self.video.versions.contains_key(&song.id) {
            // A downloaded video, then a video track's own picture:
            // nothing to look up.
            let saved = self
                .saved_video(&song.id)
                .map(|(_, v)| crate::download_videos::version_of(&song.id, v));
            if saved.is_some() {
                self.video.versions.insert(song.id.clone(), saved);
            } else if let Some(own) = VideoVersion::of_video_track(&song) {
                self.video.versions.insert(song.id.clone(), Some(own));
            } else {
                return self.video_lookup(song);
            }
        }
        let Some(version) = self.video.version_of(&song.id).cloned() else {
            return iced::Task::none();
        };
        if self.video_failed() {
            return iced::Task::none();
        }
        // Buffer only once the video was asked for: the first Video
        // pick of a song waits for its stream, later switches of that
        // song are instant. The Song face alone never opens an engine
        // (a buffered video is tens of MB plus the hardware decoder).
        if self.video.face == NpFace::Video {
            if self.video.picked.len() >= VIDEO_PICKED_CAP {
                self.video.picked.clear();
            }
            self.video.picked.insert(song.id.clone());
        } else if !self.video.picked.contains(&song.id) {
            return iced::Task::none();
        }
        let height = self.video.quality();
        let buffered = self
            .video
            .loaded
            .as_ref()
            .is_some_and(|l| l.song_id == song.id && l.height == height);
        let want = (song.id.clone(), height);
        #[cfg(feature = "mpv")]
        let switching = self
            .video
            .pending
            .as_ref()
            .is_some_and(|p| p.height == height);
        #[cfg(not(feature = "mpv"))]
        let switching = false;
        if buffered || switching || self.video.resolving.as_ref() == Some(&want) {
            return iced::Task::none();
        }
        let saved_height = self.saved_video(&song.id).map(|(_, v)| v.height);
        if saved_height.is_some_and(|h| height <= h) && self.open_saved_video(&song.id, height) {
            return iced::Task::none();
        }
        self.video.resolving = Some(want);
        video_resolve_task(version, height)
    }

    /// Show the downloaded video of a song. False: stream it instead.
    #[cfg(feature = "mpv")]
    fn open_saved_video(&mut self, id: &str, height: u32) -> bool {
        let Some((path, saved)) = self.saved_video(id) else {
            return false;
        };
        let version = crate::download_videos::version_of(id, saved);
        self.video.resolving = None;
        self.video.pending = None;
        if let Some(l) = self.video.loaded.as_mut() {
            if l.song_id == id && l.saved {
                l.height = height;
                return true;
            }
        }
        if self.video.player.is_none() {
            match yutu_player::MpvVideo::new() {
                Ok(p) => self.video.player = Some(p),
                Err(e) => {
                    yutu_core::app_log::warn("video", format_args!("engine: {e}"));
                    self.video.engine_failed = true;
                    return true;
                }
            }
        }
        let loaded = self
            .video
            .player
            .as_ref()
            .map(|p| p.load_saved(&path.to_string_lossy(), &self.downloads.dir));
        if let Some(Err(e)) = loaded {
            yutu_core::app_log::warn("video", format_args!("saved file: {e}"));
            return false;
        }
        self.video.loaded = Some(LoadedVideo {
            song_id: id.to_string(),
            height,
            aligned: !version.needs_alignment(),
            version,
            saved: true,
        });
        true
    }

    #[cfg(not(feature = "mpv"))]
    fn open_saved_video(&mut self, _id: &str, _height: u32) -> bool {
        false
    }

    #[cfg(feature = "innertube")]
    fn video_lookup(&mut self, song: Track) -> iced::Task<Message> {
        if !self.video.looked_up.insert(song.id.clone()) {
            return iced::Task::none();
        }
        let auth = Self::session_search_auth();
        iced::Task::perform(
            async move {
                let found = yutu_core::video_version::find_video_version(&song, &auth).await;
                if let Err(e) = &found {
                    yutu_core::app_log::warn("video", format_args!("lookup: {e}"));
                }
                (song.id, found.ok().flatten())
            },
            |(id, v)| Message::Video(VideoMsg::Found(id, v)),
        )
    }
    #[cfg(not(feature = "innertube"))]
    fn video_lookup(&mut self, song: Track) -> iced::Task<Message> {
        // Offline build: no lookups, so no song has a video.
        self.video.looked_up.insert(song.id.clone());
        self.video.versions.insert(song.id, None);
        iced::Task::none()
    }

    pub(crate) fn update_video(&mut self, msg: VideoMsg) -> iced::Task<Message> {
        match msg {
            VideoMsg::Show(on) => {
                self.video.face = if on { NpFace::Video } else { NpFace::Song };
                self.video.failed = None;
                if !on {
                    self.video_hold();
                }
                return self.video_sync();
            }
            VideoMsg::Found(id, version) => {
                self.video.versions.insert(id, version);
            }
            VideoMsg::Resolved(id, height, result) => {
                return self.video_resolved(id, height, result)
            }
            VideoMsg::Aligned(id, offset) => {
                if let Some(off) = offset {
                    yutu_core::app_log::info("video", format_args!("aligned by {off:.2}s"));
                }
                let off = offset.unwrap_or(0.0);
                if let Some(Some(v)) = self.video.versions.get_mut(&id) {
                    v.set_offset(off);
                }
                if let Some(l) = self.video.loaded.as_mut().filter(|l| l.song_id == id) {
                    l.version.set_offset(off);
                    l.aligned = true;
                }
                return self.video_sync();
            }
            VideoMsg::Sync => return self.video_sync(),
            VideoMsg::Hover(over) => {
                self.video.hovered = over;
                if over {
                    self.video.moved_at = Some(std::time::Instant::now());
                }
            }
            VideoMsg::Motion => {
                self.video.hovered = true;
                self.video.moved_at = Some(std::time::Instant::now());
            }
            VideoMsg::Quality(height) => return self.set_video_quality(height),
            VideoMsg::QualityMenu(open) => {
                self.video.quality_open = open;
                self.video.moved_at = Some(std::time::Instant::now());
            }
            VideoMsg::PipResized(size) => return self.pip_resized(size),
            VideoMsg::PipSettle(seq, size) => return self.pip_settle(seq, size),
            VideoMsg::Fullscreen(on) => return self.set_video_fullscreen(on),
            VideoMsg::Pip(on) => return self.set_video_pip(on),
            VideoMsg::PipHover(over) => self.video.pip_hovered = over,
            VideoMsg::PipPointer(at) => {
                self.video.pip_hovered = true;
                self.video.pip_cursor = Some(at);
            }
            VideoMsg::PipDrag => {
                if let Some(id) = self.video.pip {
                    return iced::window::drag(id);
                }
            }
            VideoMsg::PipResize => return self.pip_resize_start(),
            VideoMsg::PipResizeMove(at) => return self.pip_resize_move(at),
            VideoMsg::PipResizeEnd => self.video.pip_drag = None,
            VideoMsg::PipClose => return self.close_pip_keep_focus(),
            VideoMsg::PipCloseYielded(id) => {
                if self.video.pip == Some(id) {
                    return self.set_video_pip(false);
                }
            }
            VideoMsg::PipBack => {
                self.drawer_open = true;
                let close = self.set_video_pip(false);
                return match self.main_window {
                    Some(main) => close.chain(iced::window::gain_focus(main)),
                    None => close,
                };
            }
        }
        iced::Task::none()
    }

    /// A fresh-link fetcher for the song's video at `height`: the
    /// stream asks it when googlevideo keeps refusing its ranges
    /// mid-video (an aged link, a bad network stretch), so the picture
    /// picks up again instead of freezing for the rest of the song.
    #[cfg(feature = "mpv")]
    fn video_refresher(
        &self,
        song_id: &str,
        height: u32,
    ) -> Option<yutu_player::video_stream::Refresh> {
        let video_id = self.video.version_of(song_id)?.video_id.clone();
        Some(Box::new(move || {
            crate::search::resolve_video_blocking(&video_id, height)
                .ok()
                .map(|(video, _)| video)
        }))
    }

    #[cfg(feature = "mpv")]
    fn video_resolved(
        &mut self,
        id: String,
        height: u32,
        result: Result<(String, String), String>,
    ) -> iced::Task<Message> {
        if self.video.resolving.as_ref() != Some(&(id.clone(), height)) {
            return iced::Task::none();
        }
        self.video.resolving = None;
        let (video_url, audio_url) = match result {
            Ok(urls) => urls,
            Err(e) => {
                yutu_core::app_log::warn("video", format_args!("resolve: {e}"));
                // No connection for a higher quality: the saved one.
                if self.open_saved_video(&id, height) {
                    return iced::Task::none();
                }
                self.video.drop_loaded();
                self.video.failed = Some(id);
                return iced::Task::none();
            }
        };
        // A quality switch on a showing video: the new stream opens on
        // a standby engine and takes over at a parked spot, so the
        // picture never stops (`switch_step`).
        let switch = self.video.ready()
            && self
                .video
                .loaded
                .as_ref()
                .is_some_and(|l| l.song_id == id && l.height != height);
        if switch {
            let refresh = self.video_refresher(&id, height);
            match yutu_player::MpvVideo::new()
                .and_then(|p| p.load_url_with(&video_url, refresh).map(|()| p))
            {
                Ok(player) => {
                    self.video.pending = Some(PendingSwitch {
                        player,
                        height,
                        parked: None,
                        park_serial: 0,
                        lead: SWITCH_LEAD_SECS,
                    });
                }
                Err(e) => yutu_core::app_log::warn("video", format_args!("switch: {e}")),
            }
            return iced::Task::none();
        }
        self.video.pending = None;
        if self.video.player.is_none() {
            match yutu_player::MpvVideo::new() {
                Ok(p) => self.video.player = Some(p),
                Err(e) => {
                    yutu_core::app_log::warn("video", format_args!("engine: {e}"));
                    self.video.engine_failed = true;
                    return iced::Task::none();
                }
            }
        }
        let Some(version) = self.video.version_of(&id).cloned() else {
            return iced::Task::none();
        };
        let refresh = self.video_refresher(&id, height);
        if let Some(p) = &self.video.player {
            if let Err(e) = p.load_url_with(&video_url, refresh) {
                yutu_core::app_log::warn("video", format_args!("load: {e}"));
                self.video.drop_loaded();
                self.video.failed = Some(id);
                return iced::Task::none();
            }
        }
        let aligned = !version.needs_alignment();
        self.video.loaded = Some(LoadedVideo {
            song_id: id.clone(),
            height,
            version,
            aligned,
            saved: false,
        });
        if aligned {
            return iced::Task::none();
        }
        let song_url = self
            .url_cache
            .get(&id)
            .filter(|(_, exp)| *exp as i64 > now_unix() + 60)
            .map(|(u, _)| u.clone());
        video_align_task(id, song_url, audio_url)
    }
    #[cfg(not(feature = "mpv"))]
    fn video_resolved(
        &mut self,
        _id: String,
        _height: u32,
        _result: Result<(String, String), String>,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Follow the song: on screen, the picture plays along; off screen
    /// (Song face with Now Playing open) it waits paused on the song's
    /// frame, so the switch shows the right picture at once.
    pub(crate) fn video_sync(&mut self) -> iced::Task<Message> {
        #[cfg(feature = "mpv")]
        {
            let Some(loaded) = &self.video.loaded else {
                return iced::Task::none();
            };
            if !loaded.aligned || self.queue.current().map(|t| &t.id) != Some(&loaded.song_id) {
                return iced::Task::none();
            }
            let Some(player) = &self.video.player else {
                return iced::Task::none();
            };
            let pos = self
                .seek_drag
                .map(f64::from)
                .unwrap_or_else(|| self.audio_position());
            let target = loaded.version.video_time(pos);
            let playing = self.video_showing()
                && !self.paused
                && self.loading_track.is_none()
                && self.seek_drag.is_none();
            player.follow(target, playing);
            self.video.waiting_since = player.is_waiting().then(|| {
                self.video
                    .waiting_since
                    .unwrap_or_else(std::time::Instant::now)
            });
            if let Some(target) = target {
                self.video_switch_step(target, playing);
            }
        }
        iced::Task::none()
    }

    /// Move a quality switch along: park the standby, or hand it the
    /// picture once the clock reaches it.
    #[cfg(feature = "mpv")]
    fn video_switch_step(&mut self, target: f64, playing: bool) {
        let Some(pending) = self.video.pending.as_mut() else {
            return;
        };
        if !pending.player.is_loaded() {
            return;
        }
        let frames = pending.player.frames();
        let ready = pending.parked.is_some_and(|at| {
            frames.serial() > pending.park_serial
                && frames.frame().is_some()
                && (pending.player.position_secs() - at).abs() < 0.3
        });
        match switch_step(pending.parked, target, playing, ready, pending.lead) {
            SwitchStep::Park(mut at) => {
                if playing && pending.parked.is_some() {
                    // Missed the spot: the new stream needs longer.
                    pending.lead = next_switch_lead(pending.lead);
                    at = target + pending.lead;
                }
                pending.park_serial = frames.serial();
                pending.parked = Some(at);
                pending.player.park(at);
            }
            SwitchStep::Wait => {}
            SwitchStep::Swap => {
                let Some(pending) = self.video.pending.take() else {
                    return;
                };
                pending.player.follow(Some(target), playing);
                if let Some(old) = self.video.player.replace(pending.player) {
                    old.stop();
                }
                if let Some(l) = self.video.loaded.as_mut() {
                    l.height = pending.height;
                    l.saved = false;
                }
            }
        }
    }

    fn video_hold(&self) {
        #[cfg(feature = "mpv")]
        if let Some(p) = &self.video.player {
            p.hold();
        }
    }

    pub(crate) fn set_video_fullscreen(&mut self, on: bool) -> iced::Task<Message> {
        if on == self.video.fullscreen {
            return iced::Task::none();
        }
        self.video.fullscreen = on;
        self.video.hovered = false;
        self.video.quality_open = false;
        self.video.moved_at = Some(std::time::Instant::now());
        // One picture at a time: full screen takes it from the PiP.
        let close_pip = if on {
            self.video.face = NpFace::Video;
            self.video.failed = None;
            self.close_menu();
            self.set_video_pip(false)
        } else {
            // Now Playing's full screen shares the window: leaving the
            // video's leaves it too (the window goes windowed here, so
            // its own exit has nothing left to restore).
            let _ = self.set_np_fullscreen(false);
            self.np_window_full = false;
            iced::Task::none()
        };
        let Some(main) = self.main_window else {
            return close_pip;
        };
        if on && !self.np_window_full {
            self.windowed_size = self.window;
        }
        let mode = if on {
            iced::window::Mode::Fullscreen
        } else {
            iced::window::Mode::Windowed
        };
        close_pip.chain(iced::window::set_mode(main, mode))
    }

    /// Pick a quality: saved, and the current video reloads at it (the
    /// song keeps playing; the picture comes back at the song's time).
    pub(crate) fn set_video_quality(&mut self, height: u32) -> iced::Task<Message> {
        self.video.quality_open = false;
        if !yutu_core::ytdlp::VIDEO_HEIGHTS.contains(&height) || height == self.video.quality() {
            return iced::Task::none();
        }
        self.video.quality = height;
        self.video.failed = None;
        if let Ok(store) = yutu_core::LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(VIDEO_QUALITY_PREF, &height.to_string());
        }
        // A showing video keeps playing at the old quality until the
        // new stream takes over (`video_resolved`, `switch_step`); a
        // hidden one simply reloads. Lined-up offsets live on the
        // looked-up version, so neither needs a new alignment.
        #[cfg(feature = "mpv")]
        {
            self.video.pending = None;
        }
        if !self.video.ready() {
            self.video.drop_loaded();
        }
        iced::Task::none()
    }

    pub(crate) fn set_video_pip(&mut self, on: bool) -> iced::Task<Message> {
        match (on, self.video.pip) {
            (true, Some(id)) => iced::window::gain_focus(id),
            (true, None) => {
                self.video.face = NpFace::Video;
                self.video.failed = None;
                // One floating window at a time: the PiP replaces the
                // mini player, and takes the picture from full screen.
                let close_mini = self.close_mini_player();
                let leave_fs = self.set_video_fullscreen(false);
                let size = pip_open_size(self.video.aspect());
                let hyprland = crate::mini_player::MiniPlatform::detect().hyprland();
                let (id, open) = iced::window::open(pip_window_settings(size, hyprland));
                self.video.pip = Some(id);
                self.video.pip_hovered = false;
                self.video.pip_size = Some(size);
                self.video.pip_snapped_from = None;
                self.video.pip_drag = None;
                iced::Task::batch([
                    close_mini,
                    leave_fs,
                    open.discard(),
                    pip_keep_aspect(hyprland),
                ])
            }
            (false, Some(id)) => {
                self.video.pip = None;
                self.video.pip_hovered = false;
                self.video.pip_drag = None;
                iced::window::close(id)
            }
            (false, None) => iced::Task::none(),
        }
    }

    /// The PiP's close button: the window goes, and focus goes back to
    /// the window that had it before the PiP (Hyprland would otherwise
    /// hand it to the main window). Back to app is the one that brings
    /// the app forward.
    fn close_pip_keep_focus(&mut self) -> iced::Task<Message> {
        // macOS: closing a key window promotes our main window; hand
        // activation to the app behind first, like the mini player's
        // Close. The PiP keeps drawing until then (`PipCloseYielded`).
        #[cfg(target_os = "macos")]
        if let Some(id) = self.video.pip {
            if crate::mini_player::MiniPlatform::detect().yield_on_close() {
                return iced::window::run(id, |_| {
                    yutu_desktop::macos_window::yield_activation();
                })
                .then(move |()| {
                    crate::mini_player::wait_until_inactive(
                        id,
                        Message::Video(VideoMsg::PipCloseYielded(id)),
                    )
                });
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(id) = self.video.pip {
            if crate::mini_player::MiniPlatform::detect().hyprland() {
                use yutu_desktop::hyprland::{focus_after_close, focus_before, PIP_CLASS};
                let _ = self.set_video_pip(false);
                // Read the focus history first: it is gone once closed.
                return iced::Task::perform(
                    crate::mini_player::blocking(|| focus_before(PIP_CLASS).ok().flatten()),
                    Option::flatten,
                )
                .then(move |previous| {
                    let close = iced::window::close(id);
                    match previous {
                        Some(address) => close.chain(iced::Task::perform(
                            crate::mini_player::blocking(move || {
                                focus_after_close(PIP_CLASS, &address)
                            }),
                            |_| Message::NoOp,
                        )),
                        None => close,
                    }
                });
            }
        }
        self.set_video_pip(false)
    }

    /// Press on the PiP corner grip. Hyprland resizes the window
    /// itself (it keeps a resized window's center, so a client resize
    /// would grow it both ways), with the aspect held by the window's
    /// `keep_aspect_ratio`; elsewhere the window follows the pointer,
    /// on the video's shape, from its fixed top-left corner.
    fn pip_resize_start(&mut self) -> iced::Task<Message> {
        let Some(id) = self.video.pip else {
            return iced::Task::none();
        };
        if crate::mini_player::MiniPlatform::detect().hyprland() {
            return iced::window::drag_resize(id, iced::window::Direction::SouthEast);
        }
        if let Some(at) = self.video.pip_cursor {
            let size = self.video.pip_size.unwrap_or(PIP_SIZE);
            self.video.pip_drag = Some((at, size));
        }
        iced::Task::none()
    }

    /// Pointer moved during a corner drag: the window takes the size
    /// under it, on the video's shape.
    fn pip_resize_move(&mut self, at: iced::Point) -> iced::Task<Message> {
        let (Some(id), Some((start, from))) = (self.video.pip, self.video.pip_drag) else {
            return iced::Task::none();
        };
        let want = pip_drag_size(from, start, at, self.video.aspect());
        if self.video.pip_size.is_some_and(|now| same_size(now, want)) {
            return iced::Task::none();
        }
        self.video.pip_size = Some(want);
        crate::mini_player::mini_resize(crate::mini_player::MiniPlatform::detect(), id, want)
    }

    /// The PiP window took a new size: once the resize goes quiet, it
    /// snaps to the video's aspect (a fallback: corner drags already
    /// keep it).
    fn pip_resized(&mut self, size: iced::Size) -> iced::Task<Message> {
        if self.video.pip.is_none() || self.video.pip_drag.is_some() {
            return iced::Task::none();
        }
        let prev = self.video.pip_size.unwrap_or(PIP_SIZE);
        if same_size(pip_snap(prev, size, self.video.aspect()), size) {
            // Already on the aspect (our own snap landing, or luck).
            self.video.pip_size = Some(size);
            return iced::Task::none();
        }
        self.video.pip_resize_seq += 1;
        let seq = self.video.pip_resize_seq;
        iced::Task::perform(
            async { tokio::time::sleep(std::time::Duration::from_millis(PIP_SETTLE_MS)).await },
            move |()| Message::Video(VideoMsg::PipSettle(seq, size)),
        )
    }

    fn pip_settle(&mut self, seq: u64, size: iced::Size) -> iced::Task<Message> {
        let Some(id) = self.video.pip else {
            return iced::Task::none();
        };
        if seq != self.video.pip_resize_seq {
            return iced::Task::none();
        }
        if self
            .video
            .pip_snapped_from
            .is_some_and(|from| same_size(from, size))
        {
            // The compositor put the last snap back: keep its size.
            self.video.pip_size = Some(size);
            return iced::Task::none();
        }
        let prev = self.video.pip_size.unwrap_or(PIP_SIZE);
        let want = pip_snap(prev, size, self.video.aspect());
        self.video.pip_snapped_from = Some(size);
        self.video.pip_size = Some(want);
        let platform = crate::mini_player::MiniPlatform::detect();
        let resize = crate::mini_player::mini_resize(platform, id, want);
        if platform.pinned_size_hints() {
            // Wayland pins the size to apply it: free it again.
            return resize
                .chain(iced::window::set_max_size(id, None))
                .chain(iced::window::set_min_size(id, Some(PIP_MIN)));
        }
        resize
    }

    /// Full screen controls show: the pointer moved lately, the song is
    /// paused, or the quality list is open.
    pub(crate) fn fs_controls_visible(&self) -> bool {
        self.video.quality_open
            || self.paused
            || self.video.moved_at.is_some_and(|at| at.elapsed() < FS_IDLE)
    }

    /// The PiP window went away (closed from outside).
    pub(crate) fn video_window_closed(&mut self, id: iced::window::Id) {
        if self.video.pip == Some(id) {
            self.video.pip = None;
            self.video.pip_hovered = false;
        }
    }

    /// Song / Video buttons above the Now Playing art (only for songs
    /// with a video version).
    pub(crate) fn np_face_switch(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, container, row, text};
        self.current_video()?;
        let video = self.showing_video_face();
        // Fullscreen fades it until the cursor nears the cover's top.
        let alpha = self.np_fs_face;
        let seg = |label: String, active: bool, show: bool| {
            button(text(label).size(13))
                .style(move |_: &iced::Theme, status| {
                    let s = switch_segment(active, status);
                    iced::widget::button::Style {
                        background: s.background.map(|b| match b {
                            iced::Background::Color(c) => {
                                iced::Background::Color(crate::np_tabs::faded(c, alpha))
                            }
                            other => other,
                        }),
                        text_color: crate::np_tabs::faded(s.text_color, alpha),
                        ..s
                    }
                })
                .padding([5, 16])
                .on_press(Message::Video(VideoMsg::Show(show)))
        };
        Some(
            container(
                row![
                    seg(self.language.np_song(), !video, false),
                    seg(self.language.np_video(), video, true),
                ]
                .spacing(2),
            )
            .padding(3)
            // Floats over the cover / video: a dark glass chip.
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(crate::np_tabs::faded(
                    VIDEO_CHIP, alpha,
                ))),
                border: iced::Border::default().rounded(button_r()),
                ..Default::default()
            })
            .into(),
        )
    }

    /// Video box width for the Now Playing hero.
    pub(crate) fn np_video_width(&self) -> f32 {
        if self.np_two_col() {
            // Same width as the cover it replaces.
            self.np_art_size()
        } else {
            (self.content_width() - 16.0).clamp(240.0, 640.0)
        }
    }

    /// The Now Playing video box (in place of the cover): the picture,
    /// a loader until it is ready, and on hover the full screen and
    /// picture-in-picture buttons in its bottom-right corner.
    pub(crate) fn np_video_box(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, stack};
        let w = self.np_video_width();
        let h = (w / VIDEO_ASPECT).round();
        if self.video.pip.is_some() {
            // The picture lives in the PiP window: one place at a time.
            return self.np_in_pip_box(w, h);
        }
        let picture = self.video_picture(iced::Length::Fixed(w), iced::Length::Fixed(h));
        let mut layers = stack![picture];
        if self.video.hovered && self.video.ready() {
            layers = layers.push(self.video_overlay_buttons(false));
        }
        let boxed = container(layers)
            .width(iced::Length::Fixed(w))
            .height(iced::Length::Fixed(h))
            .clip(true);
        mouse_area(boxed)
            .on_enter(Message::Video(VideoMsg::Hover(true)))
            .on_exit(Message::Video(VideoMsg::Hover(false)))
            .into()
    }

    /// Play glyph over a paused video (empty while it plays, loads or
    /// shows in the PiP).
    pub(crate) fn video_paused_glyph(&self) -> iced::Element<'_, Message> {
        let shown = self.paused && self.video.pip.is_none() && !self.video_spinning();
        let icon: iced::Element<'_, Message> = if shown {
            btn_icon("play", 28.0, ART_FG)
        } else {
            iced::widget::Space::new().into()
        };
        iced::widget::container(icon)
            .center(iced::Length::Fixed(64.0))
            .style(art_glyph_disc(if shown { 1.0 } else { 0.0 }))
            .into()
    }

    /// Now Playing's video box while the PiP window shows the video:
    /// a note and a button that brings the picture back here.
    fn np_in_pip_box(&self, w: f32, h: f32) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, text};
        let back = button(text(self.language.video_play_here()).size(13))
            .style(|_: &iced::Theme, status| face_segment(true, status))
            .padding([6, 14])
            .on_press(Message::Video(VideoMsg::Pip(false)));
        container(
            column![
                btn_icon("picture-in-picture", 28.0, ART_FG),
                text(self.language.video_in_pip()).size(13).color(ART_FG),
                back,
            ]
            .spacing(10)
            .align_x(iced::alignment::Horizontal::Center),
        )
        .width(iced::Length::Fixed(w))
        .height(iced::Length::Fixed(h))
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center)
        .style(|_: &iced::Theme| iced::widget::container::Style {
            background: Some(iced::Background::Color(VIDEO_BG)),
            border: iced::Border::default().rounded(tk().shape.art),
            ..Default::default()
        })
        .into()
    }

    /// Full screen and picture-in-picture buttons, bottom-right.
    fn video_overlay_buttons(&self, fullscreen: bool) -> iced::Element<'_, Message> {
        use iced::widget::{container, row};
        let fs = if fullscreen {
            overlay_button(
                "minimize",
                self.language.video_exit_fullscreen(),
                false,
                Message::Video(VideoMsg::Fullscreen(false)),
                iced::widget::tooltip::Position::Top,
            )
        } else {
            overlay_button(
                "maximize",
                self.language.video_fullscreen(),
                false,
                Message::Video(VideoMsg::Fullscreen(true)),
                iced::widget::tooltip::Position::Top,
            )
        };
        let pip_open = self.video.pip.is_some();
        let pip = overlay_button(
            "picture-in-picture",
            self.language.video_pip(),
            pip_open,
            Message::Video(VideoMsg::Pip(!pip_open)),
            iced::widget::tooltip::Position::Top,
        );
        container(row![pip, fs].spacing(6))
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .padding(OVERLAY_PAD)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .into()
    }

    /// The picture at a size: frames once ready, black with the loader
    /// while it opens, the last frame dimmed under the loader while a
    /// seek or an empty buffer holds it.
    fn video_picture(&self, w: iced::Length, h: iced::Length) -> iced::Element<'_, Message> {
        use iced::widget::container;
        let radius = if self.video.fullscreen {
            0.0
        } else {
            tk().shape.art
        };
        let spinning = self.video_spinning();
        let backdrop = move |color: iced::Color, w, h| {
            let loader: iced::Element<'_, Message> = if spinning {
                Self::spinner_frame(self.spin_frame, 28.0, ART_FG)
            } else {
                iced::widget::Space::new().into()
            };
            container(loader)
                .width(w)
                .height(h)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center)
                .style(move |_: &iced::Theme| iced::widget::container::Style {
                    background: Some(iced::Background::Color(color)),
                    border: iced::Border::default().rounded(radius),
                    ..Default::default()
                })
        };
        #[cfg(feature = "mpv")]
        if self.video.ready() {
            if let Some(frames) = self.video.frames() {
                let picture = crate::video_surface::VideoSurface::new(frames, w, h, radius);
                let dim = iced::Color {
                    a: if spinning { WAIT_DIM } else { 0.0 },
                    ..VIDEO_BG
                };
                // The layer stays while idle, so the tree never changes.
                return iced::widget::stack![
                    picture,
                    backdrop(dim, iced::Length::Fill, iced::Length::Fill)
                ]
                .width(w)
                .height(h)
                .into();
            }
        }
        backdrop(VIDEO_BG, w, h).into()
    }

    /// The main window while the video is full screen: the picture on
    /// black, and while the pointer moves (or the song is paused) a
    /// floating player bar sliding up from the bottom edge: seek,
    /// transport, volume, quality, picture in picture and leave full
    /// screen. Idle, the bar slides away and the pointer hides.
    pub(crate) fn video_fullscreen_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, float, mouse_area, stack};
        use iced::Fill;
        let picture: iced::Element<'_, Message> =
            if self.current_video().is_some() && !self.video_failed() {
                self.video_picture(Fill, Fill)
            } else {
                // A song without a video: its cover, centered.
                let art = self.queue.current().and_then(|t| self.hero_art_for(t));
                container(self.art_thumb(art.as_deref(), 480.0))
                    .center(Fill)
                    .into()
            };
        let shown = drawer_ease(self.video.fs_anim);
        // A click on the picture toggles pause (or closes the open quality
        // list), as on Now Playing; the bar and the list keep theirs.
        let picture = mouse_area(stack![
            picture,
            container(self.video_paused_glyph()).center(Fill)
        ])
        .on_press(if self.video.quality_open {
            Message::Video(VideoMsg::QualityMenu(false))
        } else {
            Message::TogglePause
        });
        let mut layers = stack![picture];
        if shown > 0.0 {
            let bar = container(iced::widget::opaque(self.fs_control_bar()))
                .width(Fill)
                .height(Fill)
                .padding(FS_BAR_INSET)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Bottom);
            let drop = (1.0 - shown) * FS_DRAWER_TRAVEL;
            layers = layers.push(float(bar).translate(move |_, _| iced::Vector::new(0.0, drop)));
            if self.video.quality_open {
                layers = layers.push(self.quality_popover());
            }
        }
        let area = mouse_area(container(layers).width(Fill).height(Fill).style(
            |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(VIDEO_BG)),
                ..Default::default()
            },
        ))
        .on_enter(Message::Video(VideoMsg::Hover(true)))
        .on_move(|_| Message::Video(VideoMsg::Motion))
        .on_exit(Message::Video(VideoMsg::Hover(false)));
        if shown > 0.0 || self.fs_controls_visible() {
            area.into()
        } else {
            area.interaction(iced::mouse::Interaction::Hidden).into()
        }
    }

    /// The quality list, just above the bar and centered on the
    /// quality button.
    fn quality_popover(&self) -> iced::Element<'_, Message> {
        use iced::widget::container;
        use iced::Fill;
        let win = self.window.map_or(1280.0, |s| s.width);
        let pill = icon_pill_width(&quality_label(self.video.quality()));
        container(iced::widget::opaque(self.quality_list()))
            .width(Fill)
            .height(Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(iced::Padding {
                right: quality_list_right(win, pill),
                // Just above the bar, never over its seek row.
                bottom: FS_BAR_INSET
                    + 2.0 * FS_BAR_PAD
                    + seek_bar::SEEK_HEIGHT
                    + 8.0
                    + FS_BAR_ROW_H
                    + 8.0,
                ..iced::Padding::ZERO
            })
            .into()
    }

    /// Full screen player bar: the seek row on top, then the song,
    /// transport and the right-hand group (volume, quality, PiP, leave).
    fn fs_control_bar(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text, text::Wrapping};
        use iced::Fill;
        let current = self.queue.current();
        let info = column![
            text(current.map(|t| t.title.clone()).unwrap_or_default())
                .size(15)
                .color(tk().text)
                .wrapping(Wrapping::None),
            text(current.map(|t| t.artist.clone()).unwrap_or_default())
                .size(12)
                .color(tk().text_muted)
                .wrapping(Wrapping::None),
        ]
        .spacing(2);
        let side = |name: &'static str, msg: Message| {
            button(ctrl_box(btn_icon(name, 18.0, tk().text)))
                .style(icon_hover)
                .on_press(msg)
                .padding(6)
        };
        let transport = row![
            side("skip-back", Message::Prev),
            button(ctrl_box(self.play_glyph(18.0, tk().on_play_button)))
                .style(play_button_style)
                .on_press(Message::TogglePause)
                .padding(8),
            side("skip-forward", Message::Next),
        ]
        .spacing(4)
        .align_y(iced::alignment::Vertical::Center);
        let quality = icon_pill_button(
            "settings",
            quality_label(self.video.quality()),
            Message::Video(VideoMsg::QualityMenu(!self.video.quality_open)),
        );
        let pip = button(ctrl_box(btn_icon("picture-in-picture", 16.0, tk().text)))
            .style(icon_hover)
            .on_press(Message::Video(VideoMsg::Pip(true)))
            .padding(7);
        let leave = button(ctrl_box(btn_icon("minimize", 16.0, tk().text)))
            .style(icon_hover)
            .on_press(Message::Video(VideoMsg::Fullscreen(false)))
            .padding(7);
        let mut right = row![container(self.volume_group(110.0, 6.0, false)).width(150)]
            .spacing(FS_RIGHT_GAP)
            .align_y(iced::alignment::Vertical::Center);
        if self.current_video().is_some() {
            right = right.push(quality).push(pip);
        }
        right = right.push(leave);
        let bar = column![
            self.video_seek_row(),
            row![
                container(info).width(Fill).clip(true),
                transport,
                container(right)
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Right),
            ]
            .spacing(12)
            .align_y(iced::alignment::Vertical::Center),
        ]
        .spacing(8);
        container(bar)
            .style(player_bg)
            .padding(FS_BAR_PAD)
            .width(Fill)
            .max_width(FS_BAR_MAX_W)
            .into()
    }

    /// Time, seek bar, duration: the player bar's seek row.
    fn video_seek_row(&self) -> iced::Element<'_, Message> {
        use iced::widget::{row, text};
        let duration = self.audio_duration();
        let max = duration.max(1.0);
        let pos = self
            .seek_drag
            .map(f64::from)
            .unwrap_or(self.position_secs)
            .clamp(0.0, max);
        row![
            text(fmt_time(pos)).size(11).color(tk().text_muted),
            seek_bar::seek_bar(pos as f32, max as f32),
            text(fmt_time(duration)).size(11).color(tk().text_muted),
        ]
        .spacing(6)
        .align_y(iced::alignment::Vertical::Center)
        .into()
    }

    /// The full screen quality list, the picked one on the accent.
    fn quality_list(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, text};
        let picked = self.video.quality();
        let items = yutu_core::ytdlp::VIDEO_HEIGHTS.iter().map(|&h| {
            button(text(quality_label(h)).size(13))
                .style(move |_: &iced::Theme, status| face_segment(h == picked, status))
                .width(iced::Length::Fill)
                .padding([6, 14])
                .on_press(Message::Video(VideoMsg::Quality(h)))
                .into()
        });
        container(
            column![text(self.language.video_quality())
                .size(12)
                .color(tk().text_muted)]
            .extend(items)
            .spacing(2)
            .width(iced::Length::Fixed(QUALITY_LIST_W)),
        )
        .padding(8)
        .style(|_: &iced::Theme| iced::widget::container::Style {
            background: Some(iced::Background::Color(tk().player_bar)),
            border: iced::Border::default().rounded(tk().shape.card),
            ..Default::default()
        })
        .into()
    }

    /// The picture-in-picture window: the picture filling it (press to
    /// move). On hover two drawers slide in: back-to-the-app and close
    /// from the top edge, play controls and the seek row from the
    /// bottom edge; the resize grip sits in the corner (resizes snap
    /// to the video's shape).
    pub(crate) fn video_pip_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, float, mouse_area, row, stack, text, Space};
        use iced::Fill;
        let picture =
            mouse_area(self.video_picture(Fill, Fill)).on_press(Message::Video(VideoMsg::PipDrag));
        let mut layers = stack![picture];
        let shown = drawer_ease(self.video.pip_anim);
        if shown > 0.0 {
            let top = container(
                row![
                    overlay_button(
                        "maximize-2",
                        self.language.video_pip_back(),
                        false,
                        Message::Video(VideoMsg::PipBack),
                        iced::widget::tooltip::Position::Bottom,
                    ),
                    overlay_button(
                        "x",
                        self.language.mini_close(),
                        false,
                        Message::Video(VideoMsg::PipClose),
                        iced::widget::tooltip::Position::Bottom,
                    ),
                ]
                .spacing(6),
            )
            .width(Fill)
            .height(Fill)
            .padding(8)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Top);
            let chip = |name: &'static str, size: f32, pad: u16, msg: Message| {
                button(ctrl_box(btn_icon(name, size, ART_FG)))
                    .style(|_: &iced::Theme, status| chip_style(status))
                    .on_press(msg)
                    .padding(pad)
            };
            let play = button(ctrl_box(self.play_glyph(18.0, ART_FG)))
                .style(|_: &iced::Theme, status| chip_style(status))
                .on_press(Message::TogglePause)
                .padding(9);
            let transport = row![
                chip("skip-back", 16.0, 7, Message::Prev),
                play,
                chip("skip-forward", 16.0, 7, Message::Next),
            ]
            .spacing(12)
            .align_y(iced::alignment::Vertical::Center);
            let duration = self.audio_duration();
            let max = duration.max(1.0);
            let pos = self
                .seek_drag
                .map(f64::from)
                .unwrap_or(self.position_secs)
                .clamp(0.0, max);
            let seek = row![
                text(fmt_time(pos)).size(11).color(ART_FG),
                seek_bar::seek_bar(pos as f32, max as f32),
                text(fmt_time(duration)).size(11).color(ART_FG),
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center);
            let drawer = container(
                column![
                    container(transport).center_x(Fill),
                    // Room on the right for the resize grip.
                    container(seek).padding(iced::Padding {
                        right: 12.0,
                        ..iced::Padding::ZERO
                    }),
                ]
                .spacing(4),
            )
            .width(Fill)
            .padding([8, 10])
            .style(|_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(VIDEO_CHIP)),
                ..Default::default()
            });
            let bottom = container(drawer)
                .width(Fill)
                .height(Fill)
                .align_y(iced::alignment::Vertical::Bottom);
            let rise = (1.0 - shown) * PIP_DRAWER_TRAVEL;
            let fall = (1.0 - shown) * PIP_TOP_TRAVEL;
            layers = layers
                .push(float(top).translate(move |_, _| iced::Vector::new(0.0, -fall)))
                .push(float(bottom).translate(move |_, _| iced::Vector::new(0.0, rise)));
        }
        if self.video.pip_hovered || self.video.pip_drag.is_some() {
            let grip = container(
                mouse_area(Space::new().width(18).height(18))
                    .interaction(iced::mouse::Interaction::ResizingDiagonallyDown)
                    .on_press(Message::Video(VideoMsg::PipResize)),
            )
            .width(Fill)
            .height(Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom);
            layers = layers.push(grip);
        }
        mouse_area(container(layers).width(Fill).height(Fill).clip(true).style(
            |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(VIDEO_BG)),
                ..Default::default()
            },
        ))
        .on_enter(Message::Video(VideoMsg::PipHover(true)))
        .on_move(|at| Message::Video(VideoMsg::PipPointer(at)))
        .on_exit(Message::Video(VideoMsg::PipHover(false)))
        .into()
    }

    /// Drawer targets: full screen controls up while visible, PiP
    /// controls while hovered.
    fn video_drawer_targets(&self) -> (f32, f32) {
        let fs = self.video.fullscreen && self.fs_controls_visible();
        let pip = self.video.pip.is_some() && self.video.pip_hovered;
        (f32::from(u8::from(fs)), f32::from(u8::from(pip)))
    }

    /// A drawer is still sliding (keeps the `Animate` tick running).
    pub(crate) fn video_drawers_moving(&self) -> bool {
        let (fs, pip) = self.video_drawer_targets();
        self.video.fs_anim != fs || self.video.pip_anim != pip
    }

    /// One `Animate` tick of the drawers (`None`: animations off, jump).
    pub(crate) fn step_video_drawers(&mut self, animate: bool) {
        let (fs, pip) = self.video_drawer_targets();
        if animate {
            let step = ANIM_TICK_MS as f32 / DRAWER_MS;
            self.video.fs_anim = ease_toward(self.video.fs_anim, fs, step);
            self.video.pip_anim = ease_toward(self.video.pip_anim, pip, step);
        } else {
            self.video.fs_anim = fs;
            self.video.pip_anim = pip;
        }
    }
}

/// Drawer progress eased out (fast start, soft landing).
fn drawer_ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Right inset that centers the quality list over the quality button:
/// the button sits left of picture in picture and leave full screen
/// (two 32px icon buttons) at the bar's right edge, inside the
/// centered bar.
pub(crate) fn quality_list_right(window_w: f32, pill_w: f32) -> f32 {
    let room = (window_w - 2.0 * FS_BAR_INSET).max(0.0);
    let bar_w = room.min(FS_BAR_MAX_W);
    let side = (room - bar_w) / 2.0;
    let after = 2.0 * (FS_ICON_BTN + FS_RIGHT_GAP);
    (FS_BAR_INSET + side + FS_BAR_PAD + after + (pill_w - QUALITY_LIST_W) / 2.0).max(0.0)
}

/// Quality label: the stream height cap ("720p").
pub(crate) fn quality_label(height: u32) -> String {
    format!("{height}p")
}

/// Dark chip over the picture: light glyph, a lighter disc on hover.
fn chip_style(status: iced::widget::button::Status) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: Some(iced::Background::Color(if hovered {
            VIDEO_CHIP_HOVER
        } else {
            VIDEO_CHIP
        })),
        text_color: ART_FG,
        border: iced::Border::default().rounded(999),
        ..Default::default()
    }
}

/// One Song / Video segment over the art: the accent pill when
/// active, light text on the dark chip otherwise.
fn switch_segment(
    active: bool,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: if active {
            Some(iced::Background::Color(tk().accent))
        } else if hovered {
            Some(iced::Background::Color(VIDEO_CHIP_HOVER))
        } else {
            None
        },
        text_color: if active {
            tk().on_accent
        } else if hovered {
            ART_FG
        } else {
            iced::Color { a: 0.8, ..ART_FG }
        },
        border: iced::Border::default().rounded(button_r()),
        ..Default::default()
    }
}

/// A pill button on the app's surfaces (quality list rows, the "Play
/// here" chip): the accent pill when active.
fn face_segment(active: bool, status: iced::widget::button::Status) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: if active {
            Some(iced::Background::Color(tk().accent))
        } else if hovered {
            Some(iced::Background::Color(tk().surface_hover))
        } else {
            None
        },
        text_color: if active {
            tk().on_accent
        } else if hovered {
            tk().text
        } else {
            tk().text_muted
        },
        border: iced::Border::default().rounded(button_r()),
        ..Default::default()
    }
}

/// Round icon button over the picture: light glyph on a dark disc
/// (accent disc while its window is open), tooltip at `tip` (below
/// for buttons along a window's top edge: no room above them).
fn overlay_button(
    name: &'static str,
    label: String,
    active: bool,
    msg: Message,
    tip: iced::widget::tooltip::Position,
) -> iced::Element<'static, Message> {
    use iced::widget::{button, text, tooltip};
    let fg = if active { tk().on_accent } else { ART_FG };
    let btn = button(ctrl_box(btn_icon(name, 16.0, fg)))
        .style(move |_: &iced::Theme, status| {
            let hovered = matches!(
                status,
                iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
            );
            let bg = if active {
                tk().accent
            } else if hovered {
                VIDEO_CHIP_HOVER
            } else {
                VIDEO_CHIP
            };
            iced::widget::button::Style {
                background: Some(iced::Background::Color(bg)),
                text_color: fg,
                border: iced::Border::default().rounded(999),
                ..Default::default()
            }
        })
        .on_press(msg)
        .padding(8);
    tooltip(btn, text(label).size(12), tip)
        .gap(6)
        .style(|_: &iced::Theme| iced::widget::container::Style {
            background: Some(iced::Background::Color(tk().surface)),
            text_color: Some(tk().text),
            border: iced::Border::default().rounded(card_r(6.0)),
            ..Default::default()
        })
        .padding(6)
        .into()
}

/// PiP size for a video aspect: [`PIP_SIZE`]'s area, the video's shape.
fn pip_open_size(aspect: f32) -> iced::Size {
    let area = PIP_SIZE.width * PIP_SIZE.height;
    let h = (area / aspect).sqrt();
    fit_min(iced::Size::new((h * aspect).round(), h.round()), aspect)
}

/// The size a PiP resize snaps to: the side the user moved most
/// leads, the other follows the video's aspect, never under [`PIP_MIN`].
pub(crate) fn pip_snap(prev: iced::Size, now: iced::Size, aspect: f32) -> iced::Size {
    if aspect <= 0.0 || !aspect.is_finite() {
        return now;
    }
    let dw = (now.width - prev.width).abs();
    let dh = (now.height - prev.height).abs() * aspect;
    let snapped = if dw >= dh {
        iced::Size::new(now.width, now.width / aspect)
    } else {
        iced::Size::new(now.height * aspect, now.height)
    };
    fit_min(snapped, aspect)
}

/// PiP size under a corner drag: started at `start` with the window
/// at `from`, the pointer now at `at` (window coordinates, the top-left
/// fixed). Whichever edge leads, on the video's shape, between
/// [`PIP_MIN`] and [`PIP_MAX_W`] wide.
pub(crate) fn pip_drag_size(
    from: iced::Size,
    start: iced::Point,
    at: iced::Point,
    aspect: f32,
) -> iced::Size {
    if aspect <= 0.0 || !aspect.is_finite() || from.width <= 0.0 || from.height <= 0.0 {
        return from;
    }
    let k = ((from.width + at.x - start.x) / from.width)
        .max((from.height + at.y - start.y) / from.height);
    let w = (from.width * k).min(PIP_MAX_W);
    fit_min(iced::Size::new(w, w / aspect), aspect)
}

/// Grow a size (aspect kept) until it fits [`PIP_MIN`], then round.
fn fit_min(size: iced::Size, aspect: f32) -> iced::Size {
    let k = (PIP_MIN.width / size.width)
        .max(PIP_MIN.height / size.height)
        .max(1.0);
    let w = (size.width * k).round();
    iced::Size::new(w, (w / aspect).round())
}

/// Window sizes equal to the pixel (rounding wiggle aside).
fn same_size(a: iced::Size, b: iced::Size) -> bool {
    (a.width - b.width).abs() <= 1.5 && (a.height - b.height).abs() <= 1.5
}

/// The picture-in-picture window: frameless, on top, video shaped.
/// Only Hyprland resizes it itself (`resizable`): elsewhere the corner
/// grip is the one way to resize, so edges never bend its shape.
fn pip_window_settings(size: iced::Size, resizable: bool) -> iced::window::Settings {
    iced::window::Settings {
        size,
        min_size: Some(PIP_MIN),
        decorations: false,
        resizable,
        level: iced::window::Level::AlwaysOnTop,
        #[cfg(target_os = "linux")]
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: PIP_APP_ID.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Hyprland: hold the PiP to its shape while the compositor resizes it.
fn pip_keep_aspect(hyprland: bool) -> iced::Task<Message> {
    #[cfg(target_os = "linux")]
    if hyprland {
        return iced::Task::perform(
            crate::mini_player::blocking(|| {
                yutu_desktop::hyprland::keep_aspect(yutu_desktop::hyprland::PIP_CLASS)
            }),
            |r| {
                if let Some(Err(e)) = r {
                    yutu_core::app_log::warn("video", format_args!("pip aspect: {e}"));
                }
                Message::NoOp
            },
        );
    }
    let _ = hyprland;
    iced::Task::none()
}

/// Resolve the video's streams off the UI thread.
fn video_resolve_task(version: VideoVersion, height: u32) -> iced::Task<Message> {
    let song = version.song_id.clone();
    iced::Task::perform(
        async move {
            let id = version.video_id.clone();
            tokio::task::spawn_blocking(move || crate::search::resolve_video_blocking(&id, height))
                .await
                .map_err(|e| e.to_string())?
        },
        move |r| Message::Video(VideoMsg::Resolved(song.clone(), height, r)),
    )
}

/// Line a searched video up with its song by ear: the openings of
/// both soundtracks, compared off the UI thread. Any failure lines
/// them up at 0 (the clocks run together).
#[cfg(feature = "mpv")]
fn video_align_task(
    song_id: String,
    song_url: Option<String>,
    video_audio_url: String,
) -> iced::Task<Message> {
    use yutu_player::align;
    let id = song_id.clone();
    iced::Task::perform(
        async move {
            let song_url = match song_url {
                Some(u) => u,
                None => {
                    let bin = yutu_core::find_yt_dlp()?;
                    let sid = song_id.clone();
                    tokio::task::spawn_blocking(move || {
                        yutu_core::ytdlp::resolve_audio_url(&bin, &sid).ok()
                    })
                    .await
                    .ok()??
                }
            };
            let song = fetch_prefix_retry(&song_url, align::song_prefix_bytes()).await?;
            let video = fetch_prefix_retry(&video_audio_url, align::video_prefix_bytes()).await?;
            tokio::task::spawn_blocking(move || {
                let a = align::onset_envelope(song, align::SONG_SPAN_SECS)?;
                let b = align::onset_envelope(video, align::VIDEO_SPAN_SECS)?;
                align::best_offset(&a, &b)
            })
            .await
            .ok()?
        },
        move |off| Message::Video(VideoMsg::Aligned(id.clone(), off)),
    )
}

/// The offset between a saved song and its video's soundtrack, by ear
/// (`None`: unsure).
#[cfg(all(feature = "mpv", feature = "innertube"))]
pub(crate) async fn align_saved(song_file: &std::path::Path, video_audio_url: &str) -> Option<f64> {
    use yutu_player::align;
    let video = fetch_prefix_retry(video_audio_url, align::video_prefix_bytes()).await?;
    let song_file = song_file.to_path_buf();
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut song = Vec::new();
        std::fs::File::open(song_file)
            .ok()?
            .take(align::song_prefix_bytes())
            .read_to_end(&mut song)
            .ok()?;
        let a = align::onset_envelope(song, align::SONG_SPAN_SECS)?;
        let b = align::onset_envelope(video, align::VIDEO_SPAN_SECS)?;
        align::best_offset(&a, &b)
    })
    .await
    .ok()?
}

/// A fresh googlevideo URL can refuse for a few seconds: warm it, then
/// fetch, retrying twice.
#[cfg(feature = "mpv")]
async fn fetch_prefix_retry(url: &str, bytes: u64) -> Option<Vec<u8>> {
    let _ = yutu_player::warm_stream_url(url, std::time::Duration::from_secs(4)).await;
    for attempt in 0..3u64 {
        match yutu_player::fetch_prefix(url, bytes).await {
            Ok(b) => return Some(b),
            Err(e) => {
                yutu_core::app_log::warn("video", format_args!("align fetch: {e}"));
                tokio::time::sleep(std::time::Duration::from_millis(800 * (attempt + 1))).await;
            }
        }
    }
    None
}

/// A wait this long shows the loader over the picture; shorter ones
/// (seeks inside the buffer) would only flash it.
const WAIT_SPIN_AFTER: std::time::Duration = std::time::Duration::from_millis(250);
/// How much the held frame darkens under the loader.
#[cfg(feature = "mpv")]
const WAIT_DIM: f32 = 0.45;

fn wait_spins(since: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    since.is_some_and(|at| now.saturating_duration_since(at) >= WAIT_SPIN_AFTER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use yutu_core::video_version::VersionSource;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn song(id: &str) -> Track {
        Track {
            id: id.into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: Some("Album".into()),
            duration_secs: 200,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            album_id: None,
            explicit: false,
        }
    }

    fn state() -> AppState {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("yutu-video-test-{}-{n}.db", std::process::id()));
        let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
        s.language = Language::English;
        s.update_checking = false;
        s.audio = None;
        s.queue.push(song("song1"));
        s
    }

    fn version(song_id: &str) -> VideoVersion {
        VideoVersion {
            song_id: song_id.into(),
            video_id: "dQw4w9WgXcQ".into(),
            segments: Vec::new(),
            source: VersionSource::Server,
        }
    }

    fn found(s: &mut AppState, id: &str) {
        let _ = s.update(Message::Video(VideoMsg::Found(
            id.into(),
            Some(version(id)),
        )));
    }

    #[test]
    fn offline_builds_never_look_up() {
        let mut s = state();
        s.drawer_open = true;
        let _ = s.update(Message::NoOp);
        assert_eq!(!s.video.looked_up.is_empty(), cfg!(feature = "mpv"));
    }

    #[test]
    fn songs_without_a_video_show_no_switch() {
        let mut s = state();
        s.drawer_open = true;
        let _ = s.update(Message::Video(VideoMsg::Found("song1".into(), None)));
        assert!(s.current_video().is_none());
        assert!(s.np_face_switch().is_none());
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn lookups_wait_for_now_playing_and_run_once() {
        let mut s = state();
        let _ = s.update(Message::NoOp);
        assert!(!s.video.looked_up.contains("song1"));
        assert!(!s.video.versions.contains_key("song1"));
        s.drawer_open = true;
        let _ = s.update(Message::NoOp);
        assert!(s.video.looked_up.contains("song1"));
        // Answered: never asked again.
        found(&mut s, "song1");
        let _ = s.update(Message::NoOp);
        assert_eq!(
            s.video.looked_up.len(),
            usize::from(cfg!(feature = "innertube"))
        );
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn a_playing_video_offers_its_own_picture() {
        let mut s = state();
        s.queue.clear();
        let mut v = song("fJ9rUzIMcZQ");
        v.is_video = true;
        s.queue.push(v);
        s.drawer_open = true;
        let _ = s.update(Message::NoOp);
        let own = s.current_video().expect("video track has a video face");
        assert_eq!(own.video_id, "fJ9rUzIMcZQ");
        assert!(!own.needs_alignment());
        assert!(s.np_face_switch().is_some());
        // Its own picture: no lookup sent.
        assert!(!s.video.looked_up.contains("fJ9rUzIMcZQ"));
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn switching_faces_is_visual_only() {
        let mut s = state();
        s.drawer_open = true;
        found(&mut s, "song1");
        assert!(s.np_face_switch().is_some());
        s.position_secs = 42.0;
        let _ = s.update(Message::Video(VideoMsg::Show(true)));
        assert!(s.showing_video_face());
        // Same song, same clock: nothing reloads.
        assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("song1"));
        assert!(s.loading_track.is_none());
        assert_eq!(s.position_secs, 42.0);
        let _ = s.update(Message::Video(VideoMsg::Show(false)));
        assert!(!s.showing_video_face());
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn a_click_on_the_video_toggles_play() {
        let toggles = |s: &AppState, size, at: iced::Point| {
            let view = if s.video.fullscreen {
                s.video_fullscreen_view()
            } else {
                s.view()
            };
            let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, view);
            sim.point_at(at);
            let _ = sim.simulate(iced_test::simulator::click());
            sim.into_messages()
                .filter(|m| matches!(m, Message::TogglePause))
                .count()
        };
        let mut s = state();
        s.drawer_open = true;
        s.drawer_anim = 1.0;
        found(&mut s, "song1");
        let size = iced::Size::new(1280.0, 800.0);
        let _ = s.update(Message::WindowResized(size));
        let _ = s.update(Message::Video(VideoMsg::Show(true)));
        assert!(s.showing_video_face());
        // Below the switch, inside the picture.
        let at = {
            let mut sim =
                iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
            let b = sim.find("Video").expect("switch").bounds();
            iced::Point::new(b.center_x(), b.center_y() + 40.0)
        };
        assert_eq!(toggles(&s, size, at), 1);
        // Full screen: the picture toggles, the bar's blank parts don't.
        s.video.fullscreen = true;
        s.video.fs_anim = 1.0;
        s.paused = true;
        assert_eq!(toggles(&s, size, iced::Point::new(640.0, 300.0)), 1);
        let bar = iced::Point::new(
            (size.width - FS_BAR_MAX_W) / 2.0 + 4.0,
            size.height - FS_BAR_INSET - 4.0,
        );
        assert_eq!(toggles(&s, size, bar), 0);
        // With the quality list open, the click only closes it.
        s.video.quality_open = true;
        assert_eq!(toggles(&s, size, iced::Point::new(640.0, 300.0)), 0);
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn video_button_switches_to_the_video() {
        let mut s = state();
        s.drawer_open = true;
        s.drawer_anim = 1.0;
        found(&mut s, "song1");
        let size = iced::Size::new(1280.0, 800.0);
        let _ = s.update(Message::WindowResized(size));
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Song").is_ok(), "switch missing");
        let _ = sim.click("Video");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::Video(VideoMsg::Show(true)))),
            "{msgs:?}"
        );
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn a_new_song_drops_the_buffered_video() {
        let mut s = state();
        s.drawer_open = true;
        found(&mut s, "song1");
        s.video.loaded = Some(LoadedVideo {
            song_id: "song1".into(),
            height: 720,
            version: version("song1"),
            aligned: true,
            saved: false,
        });
        let _ = s.update(Message::NoOp);
        assert!(s.video.loaded.is_some());
        s.queue.push(song("song2"));
        s.queue.jump_to(1);
        let _ = s.update(Message::NoOp);
        assert!(s.video.loaded.is_none());
        assert_eq!(s.video.track.as_deref(), Some("song2"));
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn stale_resolves_are_dropped() {
        let mut s = state();
        s.drawer_open = true;
        // Videos buffer once picked (the Song face alone never does).
        s.video.face = NpFace::Video;
        found(&mut s, "song1");
        let _ = s.update(Message::NoOp);
        assert_eq!(s.video.resolving, Some(("song1".to_string(), 720)));
        let _ = s.update(Message::Video(VideoMsg::Resolved(
            "other".into(),
            720,
            Ok((
                "https://r1.googlevideo.com/v".into(),
                "https://r1.googlevideo.com/a".into(),
            )),
        )));
        assert!(s.video.loaded.is_none());
        // A failed resolve shows the cover and keeps the switch.
        let _ = s.update(Message::Video(VideoMsg::Resolved(
            "song1".into(),
            720,
            Err("gone".into()),
        )));
        assert!(s.current_video().is_some());
        assert!(!s.showing_video_face() && !s.video_spinning());
        // Not asked again by itself, only by picking Video.
        let _ = s.update(Message::NoOp);
        assert_eq!(s.video.resolving, None);
        let _ = s.update(Message::Video(VideoMsg::Show(true)));
        assert_eq!(s.video.resolving, Some(("song1".to_string(), 720)));
    }

    #[test]
    fn only_a_real_wait_shows_the_loader() {
        let t = std::time::Instant::now();
        assert!(!wait_spins(None, t));
        assert!(!wait_spins(Some(t), t));
        let short = WAIT_SPIN_AFTER - std::time::Duration::from_millis(1);
        assert!(!wait_spins(Some(t), t + short));
        assert!(wait_spins(Some(t), t + WAIT_SPIN_AFTER));
        // A new song never inherits the old one's wait.
        let mut s = state();
        s.video.waiting_since = Some(t);
        s.video.track = Some("old".into());
        let _ = s.update(Message::NoOp);
        assert_eq!(s.video.waiting_since.is_none(), cfg!(feature = "mpv"));
    }

    #[test]
    fn alignment_lines_the_clocks_up() {
        let mut s = state();
        found(&mut s, "song1");
        s.video.loaded = Some(LoadedVideo {
            song_id: "song1".into(),
            height: 720,
            version: version("song1"),
            aligned: false,
            saved: false,
        });
        let _ = s.update(Message::Video(VideoMsg::Aligned("song1".into(), Some(9.0))));
        let l = s.video.loaded.as_ref().unwrap();
        assert!(l.aligned);
        assert_eq!(l.version.video_time(10.0), Some(19.0));
        // Unsure: the clocks run together.
        let _ = s.update(Message::Video(VideoMsg::Aligned("song1".into(), None)));
        assert_eq!(
            s.video.loaded.as_ref().unwrap().version.video_time(10.0),
            Some(10.0)
        );
    }

    #[test]
    fn escape_leaves_full_screen_first() {
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(true)));
        assert!(s.video.fullscreen);
        assert_eq!(s.video.face, NpFace::Video);
        let _ = s.update(Message::CloseContext);
        assert!(!s.video.fullscreen);
    }

    #[test]
    fn closing_the_pip_window_forgets_it() {
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let id = s.video.pip.expect("pip open");
        assert_eq!(s.video.face, NpFace::Video);
        let _ = s.update(Message::WindowClosed(id));
        assert!(s.video.pip.is_none());
        // Back to the app opens Now Playing.
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let _ = s.update(Message::Video(VideoMsg::PipBack));
        assert!(s.video.pip.is_none());
        assert!(s.drawer_open);
    }

    #[test]
    fn leaving_video_full_screen_leaves_now_playing_full_screen_too() {
        let mut s = state();
        found(&mut s, "song1");
        let _ = s.update(Message::ToggleNpFullscreen);
        assert!(s.np_fullscreen && s.np_window_full);
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(true)));
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(false)));
        assert!(!s.video.fullscreen);
        assert!(!s.np_fullscreen, "Now Playing full screen stayed on");
        assert!(!s.np_window_full);
    }

    #[test]
    fn the_pip_close_button_only_closes_it() {
        let mut s = state();
        s.drawer_open = false;
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let _ = s.update(Message::Video(VideoMsg::PipClose));
        assert!(s.video.pip.is_none());
        // Unlike Back to app, Now Playing stays as it was.
        assert!(!s.drawer_open);
    }

    #[test]
    fn pip_corner_drag_keeps_the_video_shape() {
        let wide = 16.0 / 9.0;
        let from = iced::Size::new(480.0, 270.0);
        let start = iced::Point::new(470.0, 260.0);
        // Pulled right: the height follows.
        assert_eq!(
            pip_drag_size(from, start, iced::Point::new(630.0, 270.0), wide),
            iced::Size::new(640.0, 360.0)
        );
        // Pulled down: the width follows (whichever edge leads).
        assert_eq!(
            pip_drag_size(from, start, iced::Point::new(480.0, 340.0), wide),
            iced::Size::new(622.0, 350.0)
        );
        // Pushed in: never under the minimum, never over the maximum.
        assert_eq!(
            pip_drag_size(from, start, iced::Point::new(0.0, 0.0), wide),
            PIP_MIN
        );
        assert_eq!(
            pip_drag_size(from, start, iced::Point::new(9000.0, 0.0), wide).width,
            PIP_MAX_W
        );
        // The drag follows the pointer and ends on release.
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        s.video.pip_drag = Some((start, from));
        let _ = s.update(Message::Video(VideoMsg::PipResizeMove(iced::Point::new(
            630.0, 270.0,
        ))));
        let size = s.video.pip_size.expect("size");
        assert!((size.width / size.height - s.video.aspect()).abs() < 0.01);
        let _ = s.update(Message::Video(VideoMsg::PipResizeEnd));
        assert!(s.video.pip_drag.is_none());
    }

    #[test]
    fn pip_resizes_snap_to_the_video_shape() {
        let wide = 16.0 / 9.0;
        let prev = iced::Size::new(480.0, 270.0);
        // Dragged wider: the height follows.
        assert_eq!(
            pip_snap(prev, iced::Size::new(640.0, 290.0), wide),
            iced::Size::new(640.0, 360.0)
        );
        // Dragged taller: the width follows.
        assert_eq!(
            pip_snap(prev, iced::Size::new(490.0, 450.0), wide),
            iced::Size::new(800.0, 450.0)
        );
        // Never under the floor.
        assert_eq!(
            pip_snap(prev, iced::Size::new(100.0, 270.0), wide),
            iced::Size::new(256.0, 144.0)
        );
        // A 4:3 video opens 4:3, about the default's area.
        let open = pip_open_size(4.0 / 3.0);
        assert!((open.width / open.height - 4.0 / 3.0).abs() < 0.01);
        assert!((open.width * open.height - 480.0 * 270.0).abs() < 2000.0);
        assert_eq!(pip_open_size(wide), PIP_SIZE);
    }

    #[test]
    fn pip_resize_settles_then_snaps_once() {
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        // Already on the aspect: nothing to snap.
        let _ = s.update(Message::Video(VideoMsg::PipResized(PIP_SIZE)));
        assert_eq!(s.video.pip_resize_seq, 0);
        let odd = iced::Size::new(640.0, 300.0);
        let _ = s.update(Message::Video(VideoMsg::PipResized(odd)));
        let _ = s.update(Message::Video(VideoMsg::PipResized(odd)));
        assert_eq!(s.video.pip_resize_seq, 2);
        // A stale timer does nothing.
        let _ = s.update(Message::Video(VideoMsg::PipSettle(1, odd)));
        assert_eq!(s.video.pip_size, Some(PIP_SIZE));
        let _ = s.update(Message::Video(VideoMsg::PipSettle(2, odd)));
        assert_eq!(s.video.pip_size, Some(iced::Size::new(640.0, 360.0)));
        // The compositor puts it back: not asked again.
        let _ = s.update(Message::Video(VideoMsg::PipResized(odd)));
        let seq = s.video.pip_resize_seq;
        let _ = s.update(Message::Video(VideoMsg::PipSettle(seq, odd)));
        assert_eq!(s.video.pip_size, Some(odd));
    }

    #[test]
    fn pip_and_mini_player_never_show_together() {
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        assert!(s.video.pip.is_some());
        let _ = s.update(Message::OpenMiniPlayer);
        assert!(s.mini.is_some());
        assert!(s.video.pip.is_none(), "the mini player closes the PiP");
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        assert!(s.video.pip.is_some());
        assert!(s.mini.is_none(), "the PiP closes the mini player");
        let _ = s.update(Message::ToggleMiniPlayer);
        assert!(s.mini.is_some() && s.video.pip.is_none());
    }

    #[test]
    fn full_screen_takes_the_picture_from_the_pip() {
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(true)));
        assert!(s.video.fullscreen);
        assert!(s.video.pip.is_none());
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        assert!(!s.video.fullscreen);
        assert!(s.video.pip.is_some());
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn now_playing_shows_no_picture_while_the_pip_does() {
        let mut s = state();
        s.drawer_open = true;
        s.drawer_anim = 1.0;
        found(&mut s, "song1");
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let size = iced::Size::new(1280.0, 800.0);
        let _ = s.update(Message::WindowResized(size));
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Playing in picture in picture").is_ok());
        let _ = sim.click("Play here");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::Video(VideoMsg::Pip(false)))),
            "{msgs:?}"
        );
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn quality_change_reloads_the_video_at_the_new_height() {
        let mut s = state();
        s.drawer_open = true;
        // Videos buffer once picked (the Song face alone never does).
        s.video.face = NpFace::Video;
        found(&mut s, "song1");
        s.video.loaded = Some(LoadedVideo {
            song_id: "song1".into(),
            height: 720,
            version: version("song1"),
            aligned: true,
            saved: false,
        });
        let _ = s.update(Message::Video(VideoMsg::QualityMenu(true)));
        let _ = s.update(Message::Video(VideoMsg::Quality(1080)));
        assert!(!s.video.quality_open);
        assert_eq!(s.video.quality(), 1080);
        assert!(s.video.loaded.is_none());
        assert_eq!(s.video.resolving, Some(("song1".to_string(), 1080)));
        // A late answer for the old quality is dropped.
        let _ = s.update(Message::Video(VideoMsg::Resolved(
            "song1".into(),
            720,
            Err("late".into()),
        )));
        assert!(s.current_video().is_some());
        // Saved for the next run.
        let store = yutu_core::LibraryStore::open(&s.library_path).unwrap();
        assert_eq!(
            store.get_pref(VIDEO_QUALITY_PREF).unwrap().as_deref(),
            Some("1080")
        );
        // Unknown heights are refused.
        let _ = s.update(Message::Video(VideoMsg::Quality(999)));
        assert_eq!(s.video.quality(), 1080);
    }

    #[test]
    fn full_screen_controls_show_on_motion_and_hide_when_idle() {
        let mut s = state();
        s.paused = false;
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(true)));
        let _ = s.update(Message::Video(VideoMsg::Motion));
        assert!(s.fs_controls_visible());
        s.video.moved_at = Some(std::time::Instant::now() - FS_IDLE * 2);
        assert!(!s.fs_controls_visible());
        // Paused, or the quality list open, keeps them up.
        s.paused = true;
        assert!(s.fs_controls_visible());
        s.paused = false;
        let _ = s.update(Message::Video(VideoMsg::QualityMenu(true)));
        assert!(s.fs_controls_visible());
        // Esc closes the list before leaving full screen.
        let _ = s.update(Message::CloseContext);
        assert!(!s.video.quality_open);
        assert!(s.video.fullscreen);
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn full_screen_bar_has_the_player_controls() {
        let mut s = state();
        found(&mut s, "song1");
        let size = iced::Size::new(1280.0, 800.0);
        let _ = s.update(Message::WindowResized(size));
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(true)));
        let _ = s.update(Message::Video(VideoMsg::Motion));
        let _ = s.update(Message::Video(VideoMsg::QualityMenu(true)));
        s.step_video_drawers(false);
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            size,
            s.video_fullscreen_view(),
        );
        assert!(sim.find("Song").is_ok(), "title missing");
        assert!(sim.find("Quality").is_ok(), "quality list missing");
        let _ = sim.click("480p");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::Video(VideoMsg::Quality(480)))),
            "{msgs:?}"
        );
    }

    #[test]
    fn quality_switch_parks_ahead_then_swaps_on_the_clock() {
        use SwitchStep::*;
        let lead = SWITCH_LEAD_SECS;
        // Playing: park just ahead, wait while the old stream plays on.
        assert_eq!(switch_step(None, 10.0, true, false, lead), Park(11.0));
        assert_eq!(switch_step(Some(11.0), 10.5, true, true, lead), Wait);
        // The clock reaches the spot: swap only once its frame is there.
        assert_eq!(switch_step(Some(11.0), 11.0, true, true, lead), Swap);
        assert_eq!(switch_step(Some(11.0), 11.1, true, false, lead), Wait);
        // Not ready in time: park ahead again (the old one keeps going),
        // further each miss, never past the cap.
        assert_eq!(switch_step(Some(11.0), 11.4, true, false, lead), Park(12.4));
        assert_eq!(next_switch_lead(1.0), 2.0);
        assert_eq!(next_switch_lead(2.0), SWITCH_LEAD_MAX_SECS);
        assert_eq!(next_switch_lead(SWITCH_LEAD_MAX_SECS), SWITCH_LEAD_MAX_SECS);
        // A seek back far before the spot parks ahead of the new time.
        assert_eq!(switch_step(Some(11.0), 2.0, true, false, lead), Park(3.0));
        // Paused: park on the clock and swap as soon as it shows.
        assert_eq!(switch_step(Some(13.0), 10.0, false, true, lead), Park(10.0));
        assert_eq!(switch_step(Some(10.0), 10.0, false, false, lead), Wait);
        assert_eq!(switch_step(Some(10.0), 10.0, false, true, lead), Swap);
    }

    #[test]
    fn quality_list_sits_over_its_button() {
        let pill = icon_pill_width("720p");
        // The button's center, measured from the window's right edge:
        // inset, bar padding, two icon buttons with gaps, half the pill.
        let button_center = |win: f32| {
            let room = win - 2.0 * FS_BAR_INSET;
            let side = (room - room.min(FS_BAR_MAX_W)) / 2.0;
            FS_BAR_INSET + side + FS_BAR_PAD + 2.0 * (FS_ICON_BTN + FS_RIGHT_GAP) + pill / 2.0
        };
        for win in [900.0, 1280.0, 1920.0, 2560.0] {
            let list_center = quality_list_right(win, pill) + QUALITY_LIST_W / 2.0;
            assert!(
                (list_center - button_center(win)).abs() < 0.5,
                "{win}: {list_center} vs {}",
                button_center(win)
            );
        }
    }

    #[test]
    fn controls_slide_in_and_out_as_drawers() {
        let mut s = state();
        s.paused = false;
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(true)));
        let _ = s.update(Message::Video(VideoMsg::Motion));
        assert!(s.video_drawers_moving());
        assert!(s.animating(), "the Animate tick must run");
        s.step_video_drawers(true);
        assert!(s.video.fs_anim > 0.0 && s.video.fs_anim < 1.0, "it slides");
        for _ in 0..40 {
            s.step_video_drawers(true);
        }
        assert_eq!(s.video.fs_anim, 1.0);
        assert!(!s.video_drawers_moving());
        // Idle: slides back out.
        s.video.moved_at = Some(std::time::Instant::now() - FS_IDLE * 2);
        assert!(s.video_drawers_moving());
        s.step_video_drawers(false);
        assert_eq!(s.video.fs_anim, 0.0);
        // PiP: hover brings both drawers in.
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let _ = s.update(Message::Video(VideoMsg::PipHover(true)));
        s.step_video_drawers(false);
        assert_eq!(s.video.pip_anim, 1.0);
        let _ = s.update(Message::Video(VideoMsg::PipHover(false)));
        s.step_video_drawers(false);
        assert_eq!(s.video.pip_anim, 0.0);
        assert!(drawer_ease(0.5) > 0.5, "eased out");
        assert_eq!((drawer_ease(0.0), drawer_ease(1.0)), (0.0, 1.0));
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn closing_now_playing_stops_showing_the_video() {
        let mut s = state();
        s.drawer_open = true;
        found(&mut s, "song1");
        let _ = s.update(Message::Video(VideoMsg::Show(true)));
        // Pretend the picture is on screen.
        s.video.was_showing = true;
        s.drawer_open = false;
        let _ = s.update(Message::NoOp);
        assert!(!s.video_showing());
        assert!(!s.video.was_showing, "left the screen: paused");
    }

    /// The video surface draws a frame through the GPU texture (needs
    /// a wgpu adapter, like the layout snapshots).
    #[cfg(feature = "mpv")]
    #[test]
    #[ignore = "needs a wgpu adapter"]
    fn video_surface_draws_the_frame_on_the_gpu() {
        let slot = std::sync::Arc::new(yutu_player::FrameSlot::default());
        let (w, h) = (64u32, 36u32);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            px.extend_from_slice(&[255, 0, 0, 255]);
        }
        slot.publish(yutu_player::VideoFrame {
            width: w,
            height: h,
            pixels: px.into(),
        });
        // A square box: the 16:9 frame letterboxes on black.
        let size = iced::Size::new(200.0, 200.0);
        let surface: iced::Element<'_, Message> = crate::video_surface::VideoSurface::new(
            slot,
            iced::Length::Fill,
            iced::Length::Fill,
            0.0,
        )
        .into();
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, surface);
        let snap = sim.snapshot(&iced::Theme::Dark).expect("snapshot");
        let dir = std::env::temp_dir().join(format!("yutu-video-surface-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(snap.matches_image(dir.join("frame")).unwrap());
        let png = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .find(|e| e.path().extension().is_some_and(|x| x == "png"))
            .expect("png written")
            .path();
        let img = image::open(png).unwrap().to_rgba8();
        let at = |x: u32, y: u32| img.get_pixel(x, y).0;
        let (cx, cy) = (img.width() / 2, img.height() / 2);
        assert_eq!(&at(cx, cy)[..3], &[255, 0, 0], "frame in the middle");
        assert_eq!(&at(cx, 4)[..3], &[0, 0, 0], "black bar above");
        assert_eq!(
            &at(cx, img.height() - 4)[..3],
            &[0, 0, 0],
            "black bar below"
        );
    }
}
