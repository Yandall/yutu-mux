//! Music video picture (opt-in `mpv` feature): a second libmpv
//! instance with no audio that decodes a song's video version and
//! hands frames to the UI, which draws them as images. The song's own
//! audio never changes: the picture follows the audio clock
//! ([`sync_step`]), so switching between the song and its video is a
//! visual change only (no reload, no gap, no click in the sound).
//!
//! Frames come from libmpv's software render API (`MPV_RENDER_API_TYPE_SW`,
//! no GPU context to share with the UI): a render thread wakes on
//! mpv's update callback, renders the next frame into a 64-byte
//! aligned scratch buffer and publishes it as RGBA in a [`FrameSlot`].
//! Frames are capped at [`MAX_FRAME_W`] x [`MAX_FRAME_H`].
//!
//! Same barrier as the audio backend: only allowlisted googlevideo
//! `https` URLs are opened.

use crate::backend::PlayerError;
use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Largest frame handed to the UI (1080p class, the top quality the
/// view offers): bigger sources are scaled down by mpv while rendering.
pub const MAX_FRAME_W: u32 = 1920;
pub const MAX_FRAME_H: u32 = 1080;

/// Drift (seconds) past which the picture jumps to the audio instead
/// of catching up by speed.
pub const HARD_SYNC_SECS: f64 = 0.4;
/// Drift (seconds) under which the picture runs at normal speed.
pub const SOFT_SYNC_SECS: f64 = 0.04;
/// Largest speed nudge while catching up (5% faster or slower).
pub const MAX_SPEED_NUDGE: f64 = 0.05;
/// After a seek, `time-pos` reads stale for a moment: syncing again
/// inside this window would chain seeks.
const SEEK_SETTLE: std::time::Duration = std::time::Duration::from_millis(350);

/// One decoded frame, RGBA (alpha always opaque), `width * 4` bytes
/// per row.
#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: bytes::Bytes,
}

/// Latest frame plus a serial that changes with every new frame (the
/// UI rebuilds its image only when the serial moved).
#[derive(Default)]
pub struct FrameSlot {
    frame: Mutex<Option<VideoFrame>>,
    serial: AtomicU64,
}

impl FrameSlot {
    /// Serial of the current frame (0: none yet).
    #[must_use]
    pub fn serial(&self) -> u64 {
        self.serial.load(Ordering::Acquire)
    }

    /// No frame yet (nothing drawn since the last load).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frame.lock().map_or(true, |f| f.is_none())
    }

    /// The current frame, if any.
    #[must_use]
    pub fn frame(&self) -> Option<VideoFrame> {
        self.frame.lock().ok().and_then(|f| f.clone())
    }

    /// Hand over a new frame (the render thread; tests feed their own).
    pub fn publish(&self, frame: VideoFrame) {
        if let Ok(mut slot) = self.frame.lock() {
            *slot = Some(frame);
        }
        self.serial.fetch_add(1, Ordering::AcqRel);
    }

    fn clear(&self) {
        if let Ok(mut slot) = self.frame.lock() {
            *slot = None;
        }
        self.serial.fetch_add(1, Ordering::AcqRel);
    }
}

/// What the picture should do to follow the audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncStep {
    /// Pause (audio paused, or the song time has no video time).
    Hold,
    /// Jump to this video time, then play at normal speed.
    Seek(f64),
    /// Keep playing at this speed (1.0 when in sync).
    Run(f64),
}

/// Sync policy: the picture follows `target` (the video time that
/// matches the audio now). Small drift is absorbed by a gentle speed
/// change (no visible jump), large drift by a seek.
#[must_use]
pub fn sync_step(video_pos: f64, target: Option<f64>, audio_playing: bool) -> SyncStep {
    let Some(target) = target.filter(|t| t.is_finite() && *t >= 0.0) else {
        return SyncStep::Hold;
    };
    let drift = target - video_pos;
    if drift.abs() > HARD_SYNC_SECS {
        return SyncStep::Seek(target);
    }
    if !audio_playing {
        return SyncStep::Hold;
    }
    if drift.abs() < SOFT_SYNC_SECS {
        return SyncStep::Run(1.0);
    }
    // Close the gap over about a second.
    SyncStep::Run(1.0 + drift.clamp(-MAX_SPEED_NUDGE, MAX_SPEED_NUDGE))
}

/// Render size for a `w` x `h` source: within [`MAX_FRAME_W`] x
/// [`MAX_FRAME_H`], aspect kept, even dimensions, at least 2x2.
#[must_use]
pub fn frame_size(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (0, 0);
    }
    let scale = (f64::from(MAX_FRAME_W) / f64::from(w))
        .min(f64::from(MAX_FRAME_H) / f64::from(h))
        .min(1.0);
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    (even(f64::from(w) * scale), even(f64::from(h) * scale))
}

/// Wake flag the mpv update callback raises (shared with the render
/// thread; the callback only gets a raw pointer to it).
struct Wake {
    pending: Mutex<bool>,
    cond: Condvar,
}

unsafe extern "C" fn on_update(ctx: *mut c_void) {
    // SAFETY: `ctx` is the `Arc<Wake>` pointer handed over at callback
    // registration; the render thread keeps that Arc alive until the
    // render context (and with it this callback) is freed.
    let wake = unsafe { &*(ctx as *const Wake) };
    if let Ok(mut p) = wake.pending.lock() {
        *p = true;
    }
    wake.cond.notify_one();
}

/// The music video player: load, follow the audio clock, read frames.
pub struct MpvVideo {
    mpv: Arc<libmpv2::Mpv>,
    /// Streams mpv may open (declared after `mpv`: the core holds a
    /// pointer to it until destroyed, so it must drop later).
    streams: Arc<crate::video_stream::Registry>,
    frames: Arc<FrameSlot>,
    wake: Arc<Wake>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Speed last set (skips redundant property writes on every sync).
    speed: Mutex<f64>,
    /// When the last sync seek went out.
    seeked_at: Mutex<Option<std::time::Instant>>,
}

impl MpvVideo {
    /// Create the video instance and its render thread. `Err` when
    /// libmpv cannot start or has no software renderer.
    pub fn new() -> Result<Self, PlayerError> {
        let mpv = libmpv2::Mpv::with_initializer(|init| {
            init.set_option("vo", "libmpv")?;
            // Picture only: the song keeps the audio.
            init.set_option("audio", "no")?;
            init.set_option("pause", "yes")?;
            // Hold the last frame at the end instead of going idle.
            init.set_option("keep-open", "yes")?;
            let _ = init.set_option("hwdec", "auto-copy-safe");
            // A 720p music video is tens of MB: buffer all of it, so
            // the switch and seeks land in memory.
            init.set_option("cache", "yes")?;
            init.set_option("demuxer-max-bytes", "128MiB")?;
            init.set_option("demuxer-max-back-bytes", "64MiB")?;
            let _ = init.set_option("ytdl", "no");
            let _ = init.set_option("sub-auto", "no");
            let _ = init.set_option("input-default-bindings", "no");
            crate::mpv::no_scripts(&init);
            Ok(())
        })
        .map_err(|e| PlayerError::NoDevice(format!("mpv video init failed: {e}")))?;
        let streams = Arc::new(crate::video_stream::Registry::default());
        crate::video_stream::register(&mpv, &streams)?;
        let mpv = Arc::new(mpv);
        let frames = Arc::new(FrameSlot::default());
        let wake = Arc::new(Wake {
            pending: Mutex::new(false),
            cond: Condvar::new(),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let thread = {
            let (mpv, frames, wake, stop) =
                (mpv.clone(), frames.clone(), wake.clone(), stop.clone());
            std::thread::Builder::new()
                .name("yutu-video".into())
                .spawn(move || render_thread(&mpv, &frames, &wake, &stop, &ready_tx))
                .map_err(|e| PlayerError::NoDevice(format!("video thread: {e}")))?
        };
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                mpv,
                streams,
                frames,
                wake,
                stop,
                thread: Some(thread),
                speed: Mutex::new(1.0),
                seeked_at: Mutex::new(None),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(PlayerError::NoDevice(e))
            }
            Err(_) => {
                let _ = thread.join();
                Err(PlayerError::NoDevice("video thread died".into()))
            }
        }
    }

    /// Shared frame slot (the UI reads frames from it).
    #[must_use]
    pub fn frames(&self) -> Arc<FrameSlot> {
        self.frames.clone()
    }

    /// Load a video stream paused (it buffers while it waits). Only
    /// allowlisted googlevideo URLs are opened.
    pub fn load_url(&self, url: &str) -> Result<(), PlayerError> {
        self.load_url_with(url, None)
    }

    /// [`Self::load_url`] with a way to fetch a fresh link when the
    /// stream's ranges keep getting refused mid-video.
    pub fn load_url_with(
        &self,
        url: &str,
        refresh: Option<crate::video_stream::Refresh>,
    ) -> Result<(), PlayerError> {
        if !yutu_core::security::is_allowed_stream_url(url) {
            return Err(PlayerError::Stream("blocked untrusted URL".to_string()));
        }
        self.frames.clear();
        let _ = self.mpv.set_property("pause", true);
        self.set_speed(1.0);
        let uri = self
            .streams
            .add(crate::video_stream::RangedSource::start_with(
                url.to_string(),
                refresh,
            ));
        self.mpv
            .command("loadfile", &[uri.as_str(), "replace"])
            .map_err(|e| PlayerError::Stream(format!("mpv video loadfile failed: {e}")))
    }

    /// Load a video saved on this device, paused: a regular file inside
    /// `root` (the downloads folder).
    pub fn load_saved(&self, path: &str, root: &std::path::Path) -> Result<(), PlayerError> {
        crate::backend::check_file_within(path, root)?;
        self.stop();
        let _ = self.mpv.set_property("pause", true);
        self.set_speed(1.0);
        self.mpv
            .command("loadfile", &[path, "replace"])
            .map_err(|e| PlayerError::Stream(format!("mpv video loadfile failed: {e}")))
    }

    /// Drop the current video (frames cleared).
    pub fn stop(&self) {
        let _ = self.mpv.command("stop", &[]);
        self.streams.clear();
        self.frames.clear();
    }

    /// True once a file is open and its length known.
    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.duration_secs() > 0.0
    }

    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        self.mpv
            .get_property::<f64>("duration")
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.0)
    }

    #[must_use]
    pub fn position_secs(&self) -> f64 {
        self.mpv
            .get_property::<f64>("time-pos")
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0)
    }

    /// The picture stands still waiting for data: a seek has not landed
    /// yet, or playback ran out of buffered video.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        ["seeking", "paused-for-cache"]
            .iter()
            .any(|p| self.mpv.get_property::<bool>(p).unwrap_or(false))
    }

    /// Follow the audio: `target` is the video time matching the audio
    /// right now (`None`: no matching picture, hold).
    pub fn follow(&self, target: Option<f64>, audio_playing: bool) {
        if !self.is_loaded() {
            return;
        }
        let settling = self
            .seeked_at
            .lock()
            .ok()
            .and_then(|at| *at)
            .is_some_and(|at| at.elapsed() < SEEK_SETTLE);
        if settling {
            let _ = self.mpv.set_property("pause", !audio_playing);
            return;
        }
        let target = target.map(|t| t.min((self.duration_secs() - 0.05).max(0.0)));
        match sync_step(self.position_secs(), target, audio_playing) {
            SyncStep::Hold => {
                let _ = self.mpv.set_property("pause", true);
                self.set_speed(1.0);
            }
            SyncStep::Seek(at) => {
                let arg = format!("{at:.3}");
                let _ = self.mpv.command("seek", &[arg.as_str(), "absolute+exact"]);
                if let Ok(mut at) = self.seeked_at.lock() {
                    *at = Some(std::time::Instant::now());
                }
                self.set_speed(1.0);
                let _ = self.mpv.set_property("pause", !audio_playing);
            }
            SyncStep::Run(speed) => {
                self.set_speed(speed);
                let _ = self.mpv.set_property("pause", false);
            }
        }
    }

    /// Park the picture paused at `at` (exact seek): a standby engine
    /// waiting to take over at that video time.
    pub fn park(&self, at: f64) {
        if !self.is_loaded() {
            return;
        }
        let _ = self.mpv.set_property("pause", true);
        self.set_speed(1.0);
        let at = at.clamp(0.0, (self.duration_secs() - 0.05).max(0.0));
        let arg = format!("{at:.3}");
        let _ = self.mpv.command("seek", &[arg.as_str(), "absolute+exact"]);
        if let Ok(mut t) = self.seeked_at.lock() {
            *t = Some(std::time::Instant::now());
        }
    }

    /// Pause the picture where it is (Song view: nothing to draw).
    pub fn hold(&self) {
        let _ = self.mpv.set_property("pause", true);
    }

    fn set_speed(&self, speed: f64) {
        let Ok(mut last) = self.speed.lock() else {
            return;
        };
        if (*last - speed).abs() > 1e-4 {
            let _ = self.mpv.set_property("speed", speed);
            *last = speed;
        }
    }
}

impl Drop for MpvVideo {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut p) = self.wake.pending.lock() {
            *p = true;
        }
        self.wake.cond.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // The render context is gone (freed by the thread), so the core
        // can be destroyed when the last Arc drops.
    }
}

/// 64-byte aligned block: mpv's SIMD paths want the target pointer and
/// stride aligned to 64.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
struct Block([u8; 64]);

/// Owns the render context: created, used and freed on the render
/// thread only (mpv forbids concurrent render calls).
fn render_thread(
    mpv: &libmpv2::Mpv,
    frames: &FrameSlot,
    wake: &Arc<Wake>,
    stop: &AtomicBool,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) {
    let api = CString::new("sw").expect("static");
    let mut params = [
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE,
            data: api.as_ptr() as *mut c_void,
        },
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_INVALID,
            data: std::ptr::null_mut(),
        },
    ];
    let mut ctx: *mut libmpv2_sys::mpv_render_context = std::ptr::null_mut();
    // SAFETY: `mpv.ctx` is a live handle for as long as `mpv` is
    // borrowed; params are terminated by INVALID.
    let rc = unsafe {
        libmpv2_sys::mpv_render_context_create(&mut ctx, mpv.ctx.as_ptr(), params.as_mut_ptr())
    };
    if rc < 0 || ctx.is_null() {
        let _ = ready.send(Err(format!("mpv software renderer unavailable ({rc})")));
        return;
    }
    // SAFETY: the Wake outlives the context (this thread holds an Arc
    // until after `mpv_render_context_free`, which unregisters it).
    unsafe {
        libmpv2_sys::mpv_render_context_set_update_callback(
            ctx,
            Some(on_update),
            Arc::as_ptr(wake) as *mut c_void,
        );
    }
    let _ = ready.send(Ok(()));
    let format = CString::new("rgb0").expect("static");
    let mut scratch: Vec<Block> = Vec::new();
    while !stop.load(Ordering::Acquire) {
        {
            let Ok(mut pending) = wake.pending.lock() else {
                break;
            };
            while !*pending && !stop.load(Ordering::Acquire) {
                match wake
                    .cond
                    .wait_timeout(pending, std::time::Duration::from_millis(250))
                {
                    Ok((g, _)) => pending = g,
                    Err(_) => return free_ctx(ctx),
                }
            }
            *pending = false;
        }
        if stop.load(Ordering::Acquire) {
            break;
        }
        // SAFETY: valid context, this thread only.
        let flags = unsafe { libmpv2_sys::mpv_render_context_update(ctx) };
        if flags & u64::from(libmpv2_sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME) == 0 {
            continue;
        }
        let (w, h) = frame_size(
            prop_u32(mpv, "dwidth").unwrap_or(0),
            prop_u32(mpv, "dheight").unwrap_or(0),
        );
        if w == 0 || h == 0 {
            // No picture yet: still consume the frame so mpv moves on.
            render_into(ctx, &format, 2, 2, &mut scratch);
            continue;
        }
        let stride = render_into(ctx, &format, w, h, &mut scratch);
        frames.publish(VideoFrame {
            width: w,
            height: h,
            pixels: to_rgba(&scratch, w, h, stride),
        });
    }
    free_ctx(ctx);
}

fn free_ctx(ctx: *mut libmpv2_sys::mpv_render_context) {
    // SAFETY: created by this thread, freed once.
    unsafe { libmpv2_sys::mpv_render_context_free(ctx) };
}

/// Render the next frame at `w` x `h` (`rgb0`) into `scratch`, grown
/// as needed. Returns the stride used.
fn render_into(
    ctx: *mut libmpv2_sys::mpv_render_context,
    format: &CStr,
    w: u32,
    h: u32,
    scratch: &mut Vec<Block>,
) -> usize {
    let stride = (w as usize * 4).div_ceil(64) * 64;
    let blocks = stride * h as usize / 64;
    if scratch.len() < blocks {
        scratch.resize(blocks, Block([0; 64]));
    }
    let mut size = [w as i32, h as i32];
    let mut stride_c: usize = stride;
    // Never wait in render for the frame's display time: the UI shows
    // the latest frame whenever it draws.
    let mut block: i32 = 0;
    let mut params = [
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
            data: &mut block as *mut i32 as *mut c_void,
        },
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_SIZE,
            data: size.as_mut_ptr() as *mut c_void,
        },
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_FORMAT,
            data: format.as_ptr() as *mut c_void,
        },
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_STRIDE,
            data: &mut stride_c as *mut usize as *mut c_void,
        },
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_POINTER,
            data: scratch.as_mut_ptr() as *mut c_void,
        },
        libmpv2_sys::mpv_render_param {
            type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_INVALID,
            data: std::ptr::null_mut(),
        },
    ];
    // SAFETY: the buffer holds `stride * h` bytes, aligned to 64; the
    // params live across the call.
    unsafe {
        libmpv2_sys::mpv_render_context_render(ctx, params.as_mut_ptr());
        libmpv2_sys::mpv_render_context_report_swap(ctx);
    }
    stride
}

/// Tight RGBA copy of an `rgb0` surface (the padding byte becomes an
/// opaque alpha).
fn to_rgba(scratch: &[Block], w: u32, h: u32, stride: usize) -> bytes::Bytes {
    // SAFETY: `Block` is plain bytes; the slice covers the scratch.
    let raw: &[u8] =
        unsafe { std::slice::from_raw_parts(scratch.as_ptr() as *const u8, scratch.len() * 64) };
    let row = w as usize * 4;
    let mut out = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        let line = &raw[y * stride..y * stride + row];
        out.extend_from_slice(line);
    }
    for px in out.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    bytes::Bytes::from(out)
}

fn prop_u32(mpv: &libmpv2::Mpv, name: &str) -> Option<u32> {
    mpv.get_property::<i64>(name)
        .ok()
        .and_then(|v| u32::try_from(v).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_sync_runs_at_normal_speed() {
        assert_eq!(sync_step(10.0, Some(10.01), true), SyncStep::Run(1.0));
    }

    #[test]
    fn small_drift_nudges_speed_toward_the_audio() {
        let SyncStep::Run(ahead) = sync_step(10.0, Some(10.2), true) else {
            panic!("expected run");
        };
        assert!(ahead > 1.0 && ahead <= 1.0 + MAX_SPEED_NUDGE);
        let SyncStep::Run(behind) = sync_step(10.2, Some(10.0), true) else {
            panic!("expected run");
        };
        assert!((1.0 - MAX_SPEED_NUDGE..1.0).contains(&behind));
    }

    #[test]
    fn large_drift_seeks_even_while_paused() {
        assert_eq!(sync_step(10.0, Some(42.0), true), SyncStep::Seek(42.0));
        assert_eq!(sync_step(10.0, Some(42.0), false), SyncStep::Seek(42.0));
    }

    #[test]
    fn paused_audio_or_unmapped_time_holds() {
        assert_eq!(sync_step(10.0, Some(10.1), false), SyncStep::Hold);
        assert_eq!(sync_step(10.0, None, true), SyncStep::Hold);
        assert_eq!(sync_step(10.0, Some(f64::NAN), true), SyncStep::Hold);
    }

    #[test]
    fn frames_fit_720p_keeping_aspect_with_even_sides() {
        assert_eq!(frame_size(3840, 2160), (1920, 1080));
        assert_eq!(frame_size(1280, 720), (1280, 720));
        assert_eq!(frame_size(640, 360), (640, 360));
        assert_eq!(frame_size(1920, 1440), (1440, 1080));
        assert_eq!(frame_size(641, 361), (640, 360));
        assert_eq!(frame_size(0, 720), (0, 0));
    }

    #[test]
    fn rgb0_rows_become_tight_opaque_rgba() {
        let (w, h) = (2u32, 2u32);
        let stride = 64;
        let mut blocks = vec![Block([0; 64]); 2];
        blocks[0].0[..8].copy_from_slice(&[1, 2, 3, 0, 4, 5, 6, 0]);
        blocks[1].0[..8].copy_from_slice(&[7, 8, 9, 0, 10, 11, 12, 0]);
        let out = to_rgba(&blocks, w, h, stride);
        assert_eq!(
            out.as_ref(),
            &[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
    }

    /// Live: a real music video decodes into frames and follows a
    /// moving target (needs network, yt-dlp and libmpv).
    #[test]
    #[ignore]
    fn renders_frames_of_a_real_video() {
        let bin = std::env::var("YUTU_YTDLP_BIN").unwrap_or_else(|_| "yt-dlp".into());
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "dQw4w9WgXcQ".into());
        let (url, _) = yutu_core::ytdlp::resolve_video_urls(&bin, &id, 720).expect("resolve");
        let video = MpvVideo::new().expect("mpv video");
        video.load_url(&url).expect("load");
        let start = std::time::Instant::now();
        while !video.is_loaded() && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(video.is_loaded(), "video never opened");
        // Let it buffer (paused), then play along a moving clock.
        std::thread::sleep(std::time::Duration::from_secs(2));
        let t0 = std::time::Instant::now();
        let first = video.frames().serial();
        while t0.elapsed().as_secs_f64() < 3.0 {
            video.follow(Some(30.0 + t0.elapsed().as_secs_f64()), true);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let frames = video.frames().serial() - first;
        let frame = video.frames().frame().expect("a frame");
        eprintln!(
            "{frames} frames in 3s, {}x{}, pos {:.2}",
            frame.width,
            frame.height,
            video.position_secs()
        );
        assert!(frames > 20, "only {frames} frames");
        assert_eq!(
            frame.pixels.len(),
            (frame.width * frame.height * 4) as usize
        );
        // Followed the moving clock (within the soft-sync band).
        assert!((video.position_secs() - (30.0 + t0.elapsed().as_secs_f64())).abs() < 0.3);
    }

    /// Mean brightness of every frame mpv hands over while playing
    /// along a clock: a one-frame dip (a dim flash) fails it. Height
    /// from `YUTU_TEST_VIDEO_HEIGHT` (default 1080).
    #[test]
    #[ignore = "network + yt-dlp + libmpv"]
    fn frames_hold_steady_brightness() {
        let bin = std::env::var("YUTU_YTDLP_BIN").unwrap_or_else(|_| "yt-dlp".into());
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "dQw4w9WgXcQ".into());
        let height = std::env::var("YUTU_TEST_VIDEO_HEIGHT")
            .ok()
            .and_then(|h| h.parse().ok())
            .unwrap_or(1080);
        let (url, _) = yutu_core::ytdlp::resolve_video_urls(&bin, &id, height).expect("resolve");
        let video = MpvVideo::new().expect("mpv video");
        video.load_url(&url).expect("load");
        let start = std::time::Instant::now();
        while !video.is_loaded() && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(video.is_loaded(), "video never opened");
        std::thread::sleep(std::time::Duration::from_secs(2));
        let mean = |f: &VideoFrame| {
            let sum: u64 = f
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .step_by(7)
                .map(|p| u64::from(p[0]) * 2 + u64::from(p[1]) * 5 + u64::from(p[2]))
                .sum();
            sum as f64 / (f.pixels.len() / 28) as f64 / 8.0
        };
        let (mut means, mut seen, mut seeks) = (Vec::new(), 0, 0);
        let t0 = std::time::Instant::now();
        let mut last_follow = t0;
        let mut size = (0, 0);
        while t0.elapsed().as_secs_f64() < 6.0 {
            if last_follow.elapsed().as_millis() >= 40 {
                let target = 40.0 + t0.elapsed().as_secs_f64();
                if (video.position_secs() - target).abs() > HARD_SYNC_SECS {
                    seeks += 1;
                }
                video.follow(Some(target), true);
                last_follow = std::time::Instant::now();
            }
            let serial = video.frames().serial();
            if serial != seen {
                seen = serial;
                if let Some(f) = video.frames().frame() {
                    size = (f.width, f.height);
                    means.push(mean(&f));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        // A dip: a frame much darker than both neighbors.
        let dips: Vec<(usize, f64)> = means
            .windows(3)
            .enumerate()
            .filter(|(_, w)| w[1] < w[0] * 0.8 && w[1] < w[2] * 0.8)
            .map(|(i, w)| (i + 1, w[1]))
            .collect();
        eprintln!(
            "{}x{}: {} frames in 6s, {seeks} late follows, dips {dips:?}",
            size.0,
            size.1,
            means.len()
        );
        assert!(dips.is_empty(), "dim flashes at {dips:?}");
    }
}
