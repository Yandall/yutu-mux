//! One song's separation: its decoded mix, the vocals built window by
//! window, and the bytes playback reads (see `stream.rs`).
//!
//! Both live in files in the karaoke work folder, not in memory: the
//! decoder writes the mix there as it goes, and each separated window
//! adds its crossfaded share (`weight / weight_sum`) to the vocals
//! file, so a sample is final once every window covering it is done.
//! Windows are separated in playback order from wherever playback
//! reads, so a seek jumps the queue.
//!
//! Playback never waits for the model: until the vocals are ready the
//! song plays as it is, and the vocals fade out over [`RAMP_FRAMES`]
//! once separation is [`ENGAGE_MARGIN`] ahead (and back in, the same
//! way, should playback ever catch up). Only the decode is waited for,
//! and it runs many times faster than playback.

use super::dsp::{Plan, PADDED, SAMPLE_RATE};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Bytes before the audio in the served WAV ([`super::stream::wav_header`]).
pub const HEADER_LEN: u64 = 68;
/// Served bytes per stereo sample: 4 float channels.
pub const FRAME_BYTES: u64 = 16;
/// Vocals fade in or out over 50 ms: no click where separation starts.
pub const RAMP_FRAMES: usize = SAMPLE_RATE / 20;
/// Separation must be this far ahead before the vocals drop, so a
/// slow start does not flip between plain and karaoke.
pub const ENGAGE_MARGIN: usize = 3 * SAMPLE_RATE;
/// How long playback waits for a disk-cached song's vocals at its start.
const CACHE_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Length not known yet.
    Decoding,
    /// Streamable (decode may still be running).
    Ready,
    /// The song cannot be served: the backend plays it plain.
    Failed(String),
}

/// What playback of this job looks like right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    /// Playing as it is while the vocals are separated.
    Preparing,
    /// Playing with the vocals lowered.
    Playing,
    Failed(String),
}

/// A reader's vocals fade level (0: plain song, 1: vocals separated).
#[derive(Debug, Default)]
pub struct Blend {
    level: f32,
}

pub(crate) struct JobInner {
    pub(crate) phase: Phase,
    pub(crate) plan: Plan,
    /// Stereo samples the decoder has written so far.
    decoded: usize,
    decode_done: bool,
    /// Whole-song mean and deviation (after the decode).
    pub(crate) stats: Option<(f32, f32)>,
    pub(crate) done: Vec<bool>,
    busy: Option<usize>,
    /// Next stereo sample playback reads.
    want: usize,
    /// The reader plays separated vocals.
    engaged: bool,
    /// The model failed on this song (it keeps playing plain).
    error: Option<String>,
    /// A disk-cached copy may exist: playback waits briefly for it.
    expect_cache: bool,
    cache_checked: bool,
    /// Finished vocals were loaded from or saved to the disk cache.
    pub(crate) cached: bool,
    pub(crate) mix_hash: u64,
    /// The vocals are (being) separated by the lead vocal model.
    lead: bool,
    /// Bumped when separation restarts (the mode changed): a window
    /// claimed before that is discarded, not committed.
    gen: u64,
    busy_gen: u64,
}

pub struct Job {
    pub id: u64,
    /// What mpv would play without karaoke (URL or temp file).
    pub source: String,
    /// Disk cache name (the track id), when known.
    pub cache_key: Option<String>,
    /// Raw s16 stereo the decoder writes.
    pub mix_path: PathBuf,
    vocals_path: PathBuf,
    mix: File,
    vocals: File,
    inner: Mutex<JobInner>,
    /// Held while the vocals file is written (a commit, a restart, a
    /// cache load), so a restart never interleaves with a stale write.
    writing: Mutex<()>,
    cv: Condvar,
    /// Replaced or stopped: readers give up even if mpv never cancels.
    retired: AtomicBool,
    /// Playback waits briefly at the start for cached vocals (karaoke
    /// on); off, a cached song starts at once.
    cache_wait: AtomicBool,
    created: Instant,
}

/// Read `buf.len()` bytes at `offset`, zero-filling past the end.
pub(crate) fn read_at(f: &File, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
    let mut got = 0;
    while got < buf.len() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(f, &mut buf[got..], offset + got as u64)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(f, &mut buf[got..], offset + got as u64)?;
        if n == 0 {
            buf[got..].fill(0);
            break;
        }
        got += n;
    }
    Ok(())
}

pub(crate) fn write_at(f: &File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    let mut put = 0;
    while put < buf.len() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(f, &buf[put..], offset + put as u64)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(f, &buf[put..], offset + put as u64)?;
        put += n;
    }
    Ok(())
}

/// Stereo i16 samples `[from, to)` of a raw file.
pub(crate) fn read_frames(f: &File, from: usize, to: usize) -> Vec<i16> {
    let mut bytes = vec![0u8; to.saturating_sub(from) * 4];
    let _ = read_at(f, &mut bytes, from as u64 * 4);
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect()
}

/// A private file (owner-only on Unix).
fn private_file(path: &Path) -> std::io::Result<File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    opts.open(path)
}

/// FNV-1a over raw mix bytes: cached vocals only match the exact
/// decode they were separated from.
#[must_use]
pub fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
pub const FNV_SEED: u64 = 0xcbf2_9ce4_8422_2325;

impl Job {
    /// A job whose files go in `work_dir`.
    pub fn new(
        id: u64,
        source: String,
        cache_key: Option<String>,
        work_dir: &Path,
    ) -> std::io::Result<Self> {
        // Unique per process (ids may repeat across engines).
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::fs::create_dir_all(work_dir)?;
        let tag = format!(
            "{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let mix_path = work_dir.join(format!("{tag}.mix"));
        let vocals_path = work_dir.join(format!("{tag}.voc"));
        let mix = private_file(&mix_path)?;
        let vocals = private_file(&vocals_path)?;
        Ok(Self {
            id,
            source,
            cache_key,
            mix_path,
            vocals_path,
            mix,
            vocals,
            inner: Mutex::new(JobInner {
                phase: Phase::Decoding,
                plan: Plan { frames: 0 },
                decoded: 0,
                decode_done: false,
                stats: None,
                done: Vec::new(),
                busy: None,
                want: 0,
                engaged: false,
                error: None,
                expect_cache: false,
                cache_checked: false,
                cached: false,
                mix_hash: 0,
                lead: false,
                gen: 0,
                busy_gen: 0,
            }),
            writing: Mutex::new(()),
            cv: Condvar::new(),
            retired: AtomicBool::new(false),
            cache_wait: AtomicBool::new(true),
            created: Instant::now(),
        })
    }

    /// Exclusive right to write the vocals file.
    pub(crate) fn write_guard(&self) -> MutexGuard<'_, ()> {
        self.writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, JobInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn notify(&self) {
        self.cv.notify_all();
    }

    /// The vocals file (cache load/save).
    pub(crate) fn vocals_file(&self) -> &File {
        &self.vocals
    }

    /// Release every reader (the job is no longer played).
    pub fn retire(&self) {
        self.retired.store(true, Ordering::Relaxed);
        self.notify();
    }

    /// No longer played (its decode may stop early).
    #[must_use]
    pub fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Relaxed)
    }

    fn stopped(&self, cancel: &AtomicBool) -> bool {
        cancel.load(Ordering::Relaxed) || self.is_retired()
    }

    /// Whether playback waits briefly for cached vocals at the start.
    pub fn set_cache_wait(&self, wait: bool) {
        self.cache_wait.store(wait, Ordering::Relaxed);
        self.notify();
    }

    /// A disk-cached copy exists: playback waits briefly for it.
    pub fn expect_cache(&self) {
        self.lock().expect_cache = true;
    }

    /// The song's length is known: plan the windows, start serving.
    pub fn set_frames(&self, frames: usize) {
        let mut g = self.lock();
        if g.phase != Phase::Decoding {
            return;
        }
        if frames == 0 {
            g.phase = Phase::Failed("karaoke decode failed: no audio".into());
        } else if let Err(e) = self.vocals.set_len(frames as u64 * 4) {
            g.phase = Phase::Failed(format!("karaoke: {e}"));
        } else {
            g.plan = Plan { frames };
            g.done = vec![false; g.plan.segments()];
            g.phase = Phase::Ready;
        }
        drop(g);
        self.notify();
    }

    /// Decode progress (stereo samples written).
    pub fn set_decoded(&self, frames: usize) {
        let mut g = self.lock();
        if frames > g.decoded {
            g.decoded = frames;
            drop(g);
            self.notify();
        }
    }

    /// The decode finished: whole-song normalization (like the model's
    /// training) and the cache fingerprint.
    pub fn finish_decode(&self, frames: usize, mean: f32, std: f32, hash: u64) {
        let mut g = self.lock();
        g.decoded = frames;
        g.decode_done = true;
        // Silence would divide by zero; any scale separates it.
        g.stats = Some((mean, std.max(1e-4)));
        g.mix_hash = hash;
        drop(g);
        self.notify();
    }

    /// The song's length, once known.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.lock().plan.frames
    }

    /// The disk cache was consulted (`hit`: every window is done).
    pub fn cache_checked(&self, hit: bool) {
        let gen = self.lock().gen;
        self.cache_checked_for(gen, hit);
    }

    /// [`Self::cache_checked`] for separation run `gen`: `false` (and
    /// nothing changes) when separation restarted since, so the caller
    /// checks again for the new mode. The first answer for a run wins.
    pub fn cache_checked_for(&self, gen: u64, hit: bool) -> bool {
        let _w = self.write_guard();
        let mut g = self.lock();
        if g.gen != gen {
            return false;
        }
        if g.cache_checked {
            return true;
        }
        g.cache_checked = true;
        if hit {
            g.done.fill(true);
            g.cached = true;
        } else if g.expect_cache {
            // A failed load may have left partial data: start clean.
            let len = g.plan.frames as u64 * 4;
            if let Err(e) = self
                .vocals
                .set_len(0)
                .and_then(|()| self.vocals.set_len(len))
            {
                g.error.get_or_insert(format!("karaoke: {e}"));
            }
        }
        drop(g);
        self.notify();
        true
    }

    /// Whether this job is the song at `source`, or the same track
    /// (`key`) at a newer stream URL (the decoded audio is the same).
    #[must_use]
    pub fn is_for(&self, source: &str, key: Option<&str>) -> bool {
        self.source == source || (key.is_some() && self.cache_key.as_deref() == key)
    }

    /// Which model these vocals are for (`true`: the lead vocal).
    #[must_use]
    pub fn lead_only(&self) -> bool {
        self.lock().lead
    }

    /// The current separation run (see [`Self::cache_checked_for`]).
    #[must_use]
    pub fn gen(&self) -> u64 {
        self.lock().gen
    }

    /// Set the mode before anything is separated (a new job).
    pub fn set_lead(&self, lead: bool) {
        self.lock().lead = lead;
    }

    /// The mode changed: drop the vocals separated so far (the song
    /// plays as it is until the new ones are ready) and separate again.
    /// `Some(run)` when the decode is done, so the caller looks for the
    /// new mode's cached copy (then [`Self::cache_checked_for`]); `None`
    /// while it decodes (the decoder's own check uses the new mode).
    pub fn restart(&self, lead: bool) -> Option<u64> {
        let _w = self.write_guard();
        let mut g = self.lock();
        g.lead = lead;
        g.gen += 1;
        g.cached = false;
        g.error = None;
        g.cache_checked = false;
        if g.phase != Phase::Ready {
            return None;
        }
        g.done.fill(false);
        let len = g.plan.frames as u64 * 4;
        if let Err(e) = self
            .vocals
            .set_len(0)
            .and_then(|()| self.vocals.set_len(len))
        {
            g.error = Some(format!("karaoke: {e}"));
        }
        let ready = g.decode_done.then_some(g.gen);
        // No model run before the cached copy was looked for.
        g.expect_cache = true;
        if ready.is_none() {
            g.expect_cache = false;
        }
        drop(g);
        self.notify();
        ready
    }

    pub fn fail(&self, msg: String) {
        let mut g = self.lock();
        if !matches!(g.phase, Phase::Failed(_)) {
            g.phase = Phase::Failed(msg);
        }
        drop(g);
        self.notify();
    }

    /// The model failed: the song keeps playing as it is.
    pub fn separation_failed(&self, msg: String) {
        let mut g = self.lock();
        g.error.get_or_insert(msg);
        g.busy = None;
    }

    #[must_use]
    pub fn phase(&self) -> Phase {
        self.lock().phase.clone()
    }

    #[must_use]
    pub fn status(&self) -> JobStatus {
        let g = self.lock();
        match (&g.phase, &g.error) {
            (Phase::Failed(e), _) | (_, Some(e)) => JobStatus::Failed(e.clone()),
            (Phase::Ready, None) if g.engaged => JobStatus::Playing,
            _ => JobStatus::Preparing,
        }
    }

    /// Every window separated.
    #[must_use]
    pub fn complete(&self) -> bool {
        let g = self.lock();
        g.phase == Phase::Ready && !g.done.is_empty() && g.done.iter().all(|d| *d)
    }

    /// Take the next window to separate: the first undone one from
    /// where playback reads, then any earlier one (for rewinds).
    pub fn claim(&self) -> Option<usize> {
        self.claim_ahead(usize::MAX)
    }

    /// [`Self::claim`] limited to windows starting less than `ahead`
    /// samples past where playback reads (pacing: the model does not
    /// run the whole song at full speed).
    pub fn claim_ahead(&self, ahead: usize) -> Option<usize> {
        let mut g = self.lock();
        if g.phase != Phase::Ready
            || g.busy.is_some()
            || g.error.is_some()
            || g.stats.is_none()
            || (g.expect_cache && !g.cache_checked)
        {
            return None;
        }
        let from = g
            .plan
            .covering(g.want.min(g.plan.frames.saturating_sub(1)))
            .0;
        let n = g.done.len();
        let limit = g.want.saturating_add(ahead);
        let k = (from..n)
            .chain(0..from)
            .find(|&k| !g.done[k] && g.plan.range(k).0 < limit)?;
        g.busy = Some(k);
        g.busy_gen = g.gen;
        Some(k)
    }

    /// Hand back a claimed window unprocessed (the model is reloading).
    pub fn release(&self, k: usize) {
        let mut g = self.lock();
        if g.busy == Some(k) {
            g.busy = None;
        }
    }

    /// Samples of song audio in window `k` (the rest is padding).
    #[must_use]
    pub fn window_len(&self, k: usize) -> usize {
        let (start, end) = self.lock().plan.range(k);
        end - start
    }

    /// How far window `k` starts ahead of where playback reads.
    #[must_use]
    pub fn lead(&self, k: usize) -> usize {
        let g = self.lock();
        g.plan.range(k).0.saturating_sub(g.want)
    }

    /// Window `k`'s normalized input, zero-padded to [`PADDED`].
    #[must_use]
    pub fn input(&self, k: usize) -> (Vec<f32>, Vec<f32>) {
        self.input_at(k, 0)
    }

    /// Window `k`'s input read `shift` samples later (same length,
    /// zero-padded past the song's end): the shifted second pass.
    #[must_use]
    pub fn input_at(&self, k: usize, shift: usize) -> (Vec<f32>, Vec<f32>) {
        self.input_scaled(k, shift, true)
    }

    /// [`Self::input_at`] as the raw mix (for the lead vocal model).
    #[must_use]
    pub fn raw_input_at(&self, k: usize, shift: usize) -> (Vec<f32>, Vec<f32>) {
        self.input_scaled(k, shift, false)
    }

    fn input_scaled(&self, k: usize, shift: usize, normalize: bool) -> (Vec<f32>, Vec<f32>) {
        let (plan, (mean, std)) = {
            let g = self.lock();
            let stats = g.stats.unwrap_or((0.0, 1.0));
            (g.plan, if normalize { stats } else { (0.0, 1.0) })
        };
        let (start, end) = plan.range(k);
        let (start, end) = (
            (start + shift).min(plan.frames),
            (end + shift).min(plan.frames),
        );
        let mix = read_frames(&self.mix, start, end);
        let mut left = vec![0.0; PADDED];
        let mut right = vec![0.0; PADDED];
        for i in 0..end - start {
            left[i] = (f32::from(mix[i * 2]) / 32768.0 - mean) / std;
            right[i] = (f32::from(mix[i * 2 + 1]) / 32768.0 - mean) / std;
        }
        (left, right)
    }

    /// Add window `k`'s separated vocals (normalized, [`PADDED`] long),
    /// crossfaded and scaled back to mix units.
    pub fn commit(&self, k: usize, left: &[f32], right: &[f32]) {
        let _w = self.write_guard();
        let (plan, std) = {
            let g = self.lock();
            if g.phase != Phase::Ready
                || g.done.get(k).copied() != Some(false)
                || g.busy_gen != g.gen
            {
                drop(g);
                self.release(k);
                return;
            }
            (g.plan, g.stats.map_or(1.0, |s| s.1))
        };
        let (start, end) = plan.range(k);
        let mut cur = read_frames(&self.vocals, start, end);
        let scale = std * 32767.0;
        for i in start..end {
            let share = plan.weight(k, i) / plan.weight_sum(i).max(1e-8) * scale;
            for (c, x) in [left, right].into_iter().enumerate() {
                let slot = &mut cur[(i - start) * 2 + c];
                let v = f32::from(*slot) + x[i - start] * share;
                *slot = v.round().clamp(-32768.0, 32767.0) as i16;
            }
        }
        let bytes: Vec<u8> = cur.iter().flat_map(|s| s.to_le_bytes()).collect();
        let ok = write_at(&self.vocals, &bytes, start as u64 * 4);
        let mut g = self.lock();
        if g.busy == Some(k) {
            g.busy = None;
        }
        match ok {
            Ok(()) => g.done[k] = true,
            Err(e) => {
                g.error.get_or_insert(format!("karaoke: {e}"));
            }
        }
        drop(g);
        self.notify();
    }

    /// Where the run of finished samples starting at `frame` ends.
    fn ready_until(g: &JobInner, frame: usize) -> usize {
        if frame >= g.plan.frames {
            return g.plan.frames;
        }
        let first = g.plan.covering(frame).0;
        match (first..g.done.len()).find(|&k| !g.done[k]) {
            Some(k) => g.plan.range(k).0,
            None => g.plan.frames,
        }
    }

    /// Whether separated audio is safely ahead of `frame`.
    fn may_engage(g: &JobInner, frame: usize) -> bool {
        let until = Self::ready_until(g, frame);
        until > frame && (until >= g.plan.frames || until - frame >= ENGAGE_MARGIN)
    }

    /// Note where playback reads after a seek (separation moves there)
    /// and start the reader's fade where it lands.
    pub fn seek_to(&self, pos: u64, blend: &mut Blend) {
        let mut g = self.lock();
        let frame = pos.saturating_sub(HEADER_LEN) as usize / FRAME_BYTES as usize;
        g.want = frame;
        g.engaged = g.phase == Phase::Ready && g.error.is_none() && Self::may_engage(&g, frame);
        blend.level = if g.engaged { 1.0 } else { 0.0 };
    }

    /// Wait for the song's length; `None` when stopped. Failed jobs
    /// wait too: the backend swaps in plain playback instead.
    fn wait_ready<'a>(
        &'a self,
        mut g: MutexGuard<'a, JobInner>,
        cancel: &AtomicBool,
    ) -> Option<MutexGuard<'a, JobInner>> {
        while g.phase != Phase::Ready {
            if self.stopped(cancel) {
                return None;
            }
            g = self
                .cv
                .wait_timeout(g, Duration::from_millis(100))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        Some(g)
    }

    /// Size of the served WAV, waiting for the length.
    pub fn total_bytes(&self, cancel: &AtomicBool) -> Option<u64> {
        let g = self.wait_ready(self.lock(), cancel)?;
        Some(HEADER_LEN + g.plan.frames as u64 * FRAME_BYTES)
    }

    /// Read served bytes at `pos` into `buf`, waiting only for the
    /// decode. `Some(0)` at the end, `None` when stopped.
    pub fn read(
        &self,
        pos: u64,
        buf: &mut [u8],
        cancel: &AtomicBool,
        blend: &mut Blend,
    ) -> Option<usize> {
        let mut g = self.wait_ready(self.lock(), cancel)?;
        let frames = g.plan.frames;
        let total = HEADER_LEN + frames as u64 * FRAME_BYTES;
        if pos >= total || buf.is_empty() {
            return Some(0);
        }
        if pos < HEADER_LEN {
            let header = super::stream::wav_header(frames as u64);
            let n = ((HEADER_LEN - pos) as usize).min(buf.len());
            buf[..n].copy_from_slice(&header[pos as usize..pos as usize + n]);
            return Some(n);
        }
        let frame = ((pos - HEADER_LEN) / FRAME_BYTES) as usize;
        g.want = frame;
        // Wait for the decoder (and, briefly, for a cached copy).
        loop {
            if self.stopped(cancel) {
                return None;
            }
            if g.phase != Phase::Ready {
                drop(g);
                return self.wait_ready(self.lock(), cancel).map(|_| 0);
            }
            let cache_pending = g.expect_cache
                && !g.cache_checked
                && self.cache_wait.load(Ordering::Relaxed)
                && self.created.elapsed() < CACHE_WAIT;
            if (g.decode_done || frame < g.decoded) && !cache_pending {
                break;
            }
            g = self
                .cv
                .wait_timeout(g, Duration::from_millis(50))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        let available = if g.decode_done {
            frames
        } else {
            g.decoded.min(frames)
        };
        let skip = ((pos - HEADER_LEN) % FRAME_BYTES) as usize;
        let count = (buf.len() + skip)
            .div_ceil(FRAME_BYTES as usize)
            .min(available - frame);
        let until = Self::ready_until(&g, frame);
        if g.error.is_some() {
            g.engaged = false;
        } else if !g.engaged && Self::may_engage(&g, frame) {
            g.engaged = true;
        } else if g.engaged && frame >= until {
            g.engaged = false;
        }
        let engaged = g.engaged;
        drop(g);
        let mix = read_frames(&self.mix, frame, frame + count);
        let vocals = if until > frame {
            read_frames(&self.vocals, frame, frame + count.min(until - frame))
        } else {
            Vec::new()
        };
        let step = 1.0 / RAMP_FRAMES as f32;
        let mut written = 0;
        let mut bytes = [0u8; FRAME_BYTES as usize];
        for j in 0..count {
            let f = frame + j;
            // Fade out before the separated run ends, in after it starts.
            let target = if engaged && (until >= frames || until.saturating_sub(f) > RAMP_FRAMES) {
                1.0
            } else {
                0.0
            };
            blend.level = if blend.level < target {
                (blend.level + step).min(target)
            } else {
                (blend.level - step).max(target)
            };
            let b = if f < until { blend.level } else { 0.0 };
            let m = |c: usize| f32::from(mix[j * 2 + c]) / 32768.0;
            let v = |c: usize| {
                vocals
                    .get(j * 2 + c)
                    .map_or(0.0, |s| f32::from(*s) / 32767.0 * b)
            };
            let out = [m(0) - v(0), m(1) - v(1), v(0), v(1)];
            for (c, x) in out.iter().enumerate() {
                bytes[c * 4..c * 4 + 4].copy_from_slice(&x.to_le_bytes());
            }
            let from = if j == 0 { skip } else { 0 };
            let n = (FRAME_BYTES as usize - from).min(buf.len() - written);
            buf[written..written + n].copy_from_slice(&bytes[from..from + n]);
            written += n;
            if written == buf.len() {
                break;
            }
        }
        Some(written)
    }

    /// Song length in seconds (0 until known).
    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        self.lock().plan.frames as f64 / SAMPLE_RATE as f64
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.mix_path);
        let _ = std::fs::remove_file(&self.vocals_path);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::dsp::{SEG, STEP};
    use super::*;

    pub(crate) fn work_dir() -> PathBuf {
        std::env::temp_dir().join(format!("yutu-karaoke-work-{}", std::process::id()))
    }

    pub(crate) fn tone(frames: usize) -> Vec<i16> {
        (0..frames * 2)
            .map(|i| (((i / 2) as f32 * 0.01).sin() * 8000.0) as i16)
            .collect()
    }

    /// A job with `mix` fully "decoded".
    pub(crate) fn decoded_job(id: u64, mix: &[i16]) -> Job {
        let job = Job::new(id, "x".into(), None, &work_dir()).unwrap();
        fill(&job, mix);
        job
    }

    /// Stand-in for the decoder: `mix` written and measured.
    pub(crate) fn fill(job: &Job, mix: &[i16]) {
        let bytes: Vec<u8> = mix.iter().flat_map(|s| s.to_le_bytes()).collect();
        std::fs::write(&job.mix_path, &bytes).unwrap();
        let frames = mix.len() / 2;
        job.set_frames(frames);
        let n = mix.len().max(1) as f32;
        let mean = mix.iter().map(|s| f32::from(*s) / 32768.0).sum::<f32>() / n;
        let var = mix
            .iter()
            .map(|s| (f32::from(*s) / 32768.0 - mean).powi(2))
            .sum::<f32>()
            / n;
        job.finish_decode(frames, mean, var.sqrt(), fnv(FNV_SEED, &bytes));
    }

    pub(crate) fn frame_at(job: &Job, frame: u64, blend: &mut Blend) -> [f32; 4] {
        let mut buf = [0u8; 16];
        let pos = HEADER_LEN + frame * 16;
        job.seek_to(pos, blend);
        assert_eq!(
            job.read(pos, &mut buf, &AtomicBool::new(false), blend),
            Some(16)
        );
        std::array::from_fn(|c| f32::from_le_bytes(buf[c * 4..c * 4 + 4].try_into().unwrap()))
    }

    #[test]
    fn the_song_plays_as_is_until_its_vocals_are_ready() {
        let mix = tone(SEG + STEP);
        let job = decoded_job(1, &mix);
        let mut blend = Blend::default();
        let mut buf = [0u8; 64];
        let cancel = AtomicBool::new(false);
        assert_eq!(job.read(0, &mut buf, &cancel, &mut blend), Some(64));
        assert_eq!(&buf[..4], b"RIFF");
        // Nothing separated: the mix, no vocals, no waiting.
        let s = frame_at(&job, 100, &mut blend);
        assert_eq!(s[0], f32::from(mix[200]) / 32768.0);
        assert_eq!(s[2], 0.0);
        assert_eq!(job.status(), JobStatus::Preparing);
        // Window 0 alone finishes everything before window 1 starts:
        // far enough ahead of sample 100 to engage.
        let k = job.claim().unwrap();
        let (l, r) = job.input(k);
        job.commit(k, &l, &r);
        let s = frame_at(&job, 100, &mut blend);
        assert!(s[2] != 0.0);
        assert_eq!(job.status(), JobStatus::Playing);
        // Past the separated run: plain again.
        let s = frame_at(&job, STEP as u64 + 10, &mut blend);
        assert_eq!(s[2], 0.0);
    }

    #[test]
    fn vocals_fade_in_without_a_jump() {
        let mix = tone(1000);
        let job = decoded_job(2, &mix);
        let k = job.claim().unwrap();
        let (l, r) = job.input(k);
        job.commit(k, &l, &r);
        // A reader that was playing plain (blend 0) fades in.
        let mut blend = Blend::default();
        let mut buf = vec![0u8; 16 * 200];
        job.read(HEADER_LEN, &mut buf, &AtomicBool::new(false), &mut blend)
            .unwrap();
        let v = |f: usize| f32::from_le_bytes(buf[f * 16 + 8..f * 16 + 12].try_into().unwrap());
        let m = |f: usize| f32::from(mix[f * 2]) / 32768.0;
        let mean = job.lock().stats.unwrap().0;
        let ratio = v(100) / (m(100) - mean);
        assert!((ratio - 101.0 / RAMP_FRAMES as f32).abs() < 0.02, "{ratio}");
    }

    #[test]
    fn separated_vocals_scale_back_and_split_off() {
        let mix = tone(2000);
        let job = decoded_job(3, &mix);
        // A fake model that calls the whole input vocals.
        let k = job.claim().unwrap();
        let (l, r) = job.input(k);
        job.commit(k, &l, &r);
        let s = frame_at(&job, 100, &mut Blend::default());
        let m = f32::from(mix[200]) / 32768.0;
        let mean = job.lock().stats.unwrap().0;
        // Vocals = mix minus its mean (the mean goes to no stem).
        assert!((s[2] - (m - mean)).abs() < 1e-3, "{} vs {}", s[2], m - mean);
        assert!((s[0] + s[2] - m).abs() < 1e-6);
    }

    #[test]
    fn reads_wait_only_for_the_decoder() {
        let job = std::sync::Arc::new(Job::new(4, "x".into(), None, &work_dir()).unwrap());
        job.set_frames(1000);
        let reader = std::sync::Arc::clone(&job);
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 16];
            reader.read(
                HEADER_LEN + 500 * 16,
                &mut buf,
                &AtomicBool::new(false),
                &mut Blend::default(),
            )
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!t.is_finished(), "sample 500 is not decoded yet");
        std::fs::write(&job.mix_path, vec![0u8; 4000]).unwrap();
        job.set_decoded(1000);
        assert_eq!(t.join().unwrap(), Some(16));
    }

    #[test]
    fn seeks_move_separation_first() {
        let job = decoded_job(5, &tone(SEG * 4));
        let target = 3 * STEP + 10;
        job.seek_to(
            HEADER_LEN + target as u64 * FRAME_BYTES,
            &mut Blend::default(),
        );
        let k = job.claim().unwrap();
        let (a, b) = job.lock().plan.covering(target);
        assert_eq!(k, a);
        assert!(k <= b);
        // One window at a time.
        assert_eq!(job.claim(), None);
        job.release(k);
        assert_eq!(job.claim(), Some(k));
    }

    #[test]
    fn retired_jobs_release_blocked_readers() {
        let job = std::sync::Arc::new(Job::new(6, "x".into(), None, &work_dir()).unwrap());
        let reader = std::sync::Arc::clone(&job);
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 16];
            reader.read(0, &mut buf, &AtomicBool::new(false), &mut Blend::default())
        });
        std::thread::sleep(Duration::from_millis(50));
        job.retire();
        assert_eq!(t.join().unwrap(), None);
    }

    #[test]
    fn a_model_failure_keeps_the_song_playing() {
        let mix = tone(1000);
        let job = decoded_job(7, &mix);
        assert!(job.claim().is_some());
        job.separation_failed("boom".into());
        assert_eq!(job.claim(), None);
        assert_eq!(job.status(), JobStatus::Failed("boom".into()));
        let s = frame_at(&job, 10, &mut Blend::default());
        assert_eq!(s[0], f32::from(mix[20]) / 32768.0);
    }

    #[test]
    fn files_go_when_the_job_does() {
        let job = Job::new(8, "x".into(), None, &work_dir()).unwrap();
        let (m, v) = (job.mix_path.clone(), job.vocals_path.clone());
        assert!(m.exists() && v.exists());
        drop(job);
        assert!(!m.exists() && !v.exists());
    }
}
