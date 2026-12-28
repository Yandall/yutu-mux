//! One song's separation: its decoded mix, the vocals built window by
//! window, and the bytes playback reads (see `stream.rs`).
//!
//! The vocals are stored already crossfaded: each window adds its share
//! (`weight / weight_sum`), so a sample is final once every window
//! covering it is done. Windows are separated in playback order from
//! wherever playback needs audio next, so a seek jumps the queue.

use super::dsp::{Plan, PADDED, SAMPLE_RATE};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Bytes before the audio in the served WAV ([`super::stream::wav_header`]).
pub const HEADER_LEN: u64 = 68;
/// Served bytes per stereo sample: 4 float channels.
pub const FRAME_BYTES: u64 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Decoding,
    Ready,
    Failed(String),
}

/// What playback of this job looks like right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    /// Decoding, or playback waits for the first windows.
    Preparing,
    /// Playback has what it needs.
    Playing,
    Failed(String),
}

pub(crate) struct JobInner {
    pub(crate) phase: Phase,
    pub(crate) plan: Plan,
    /// Interleaved stereo mix as decoded.
    pub(crate) mix: Vec<i16>,
    /// Interleaved stereo vocals, in mix units (see module docs).
    pub(crate) vocals: Vec<i16>,
    pub(crate) done: Vec<bool>,
    busy: Option<usize>,
    /// Next stereo sample playback reads.
    want: usize,
    /// A reader is blocked waiting for audio.
    waiting: bool,
    mean: f32,
    std: f32,
    /// Finished vocals were loaded from or saved to the disk cache.
    pub(crate) cached: bool,
    pub(crate) mix_hash: u64,
}

pub struct Job {
    pub id: u64,
    /// What mpv would play without karaoke (URL or temp file).
    pub source: String,
    /// Disk cache name (the track id), when known.
    pub cache_key: Option<String>,
    inner: Mutex<JobInner>,
    cv: Condvar,
    /// Replaced or stopped: readers give up even if mpv never cancels.
    retired: AtomicBool,
}

/// FNV-1a over the decoded mix: cached vocals only match the exact
/// decode they were separated from.
#[must_use]
pub fn mix_hash(mix: &[i16]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for s in mix {
        for b in s.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

impl Job {
    #[must_use]
    pub fn new(id: u64, source: String, cache_key: Option<String>) -> Self {
        Self {
            id,
            source,
            cache_key,
            inner: Mutex::new(JobInner {
                phase: Phase::Decoding,
                plan: Plan { frames: 0 },
                mix: Vec::new(),
                vocals: Vec::new(),
                done: Vec::new(),
                busy: None,
                want: 0,
                waiting: false,
                mean: 0.0,
                std: 1.0,
                cached: false,
                mix_hash: 0,
            }),
            cv: Condvar::new(),
            retired: AtomicBool::new(false),
        }
    }

    /// Release every reader (the job is no longer played).
    pub fn retire(&self) {
        self.retired.store(true, Ordering::Relaxed);
        self.notify();
    }

    fn stopped(&self, cancel: &AtomicBool) -> bool {
        cancel.load(Ordering::Relaxed) || self.retired.load(Ordering::Relaxed)
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, JobInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn notify(&self) {
        self.cv.notify_all();
    }

    /// The decode finished: plan the windows and normalize like the
    /// model's training (whole-song mean and deviation).
    pub fn set_mix(&self, mix: Vec<i16>) {
        let frames = mix.len() / 2;
        let n = mix.len().max(1) as f64;
        let mean = mix.iter().map(|&s| f64::from(s)).sum::<f64>() / n / 32768.0;
        let var = mix
            .iter()
            .map(|&s| (f64::from(s) / 32768.0 - mean).powi(2))
            .sum::<f64>()
            / n;
        let hash = mix_hash(&mix);
        let mut g = self.lock();
        g.plan = Plan { frames };
        g.done = vec![false; g.plan.segments()];
        g.vocals = vec![0; mix.len()];
        g.mix = mix;
        g.mean = mean as f32;
        // Silence would divide by zero; any scale separates it.
        g.std = (var.sqrt() as f32).max(1e-4);
        g.mix_hash = hash;
        g.phase = if frames == 0 {
            Phase::Failed("karaoke decode failed: no audio".into())
        } else {
            Phase::Ready
        };
        drop(g);
        self.notify();
    }

    /// Use finished vocals (from the disk cache) when they fit.
    pub fn set_vocals(&self, vocals: Vec<i16>) -> bool {
        let mut g = self.lock();
        if g.phase != Phase::Ready || vocals.len() != g.mix.len() {
            return false;
        }
        g.vocals = vocals;
        g.done.fill(true);
        g.cached = true;
        drop(g);
        self.notify();
        true
    }

    pub fn fail(&self, msg: String) {
        let mut g = self.lock();
        if !matches!(g.phase, Phase::Failed(_)) {
            g.phase = Phase::Failed(msg);
        }
        drop(g);
        self.notify();
    }

    #[must_use]
    pub fn phase(&self) -> Phase {
        self.lock().phase.clone()
    }

    #[must_use]
    pub fn status(&self) -> JobStatus {
        let g = self.lock();
        match &g.phase {
            Phase::Decoding => JobStatus::Preparing,
            Phase::Failed(e) => JobStatus::Failed(e.clone()),
            Phase::Ready if g.waiting => JobStatus::Preparing,
            Phase::Ready => JobStatus::Playing,
        }
    }

    /// Every window separated.
    #[must_use]
    pub fn complete(&self) -> bool {
        let g = self.lock();
        g.phase == Phase::Ready && g.done.iter().all(|d| *d)
    }

    /// Take the next window to separate: the first undone one from
    /// where playback reads, then any earlier one (for rewinds).
    pub fn claim(&self) -> Option<usize> {
        let mut g = self.lock();
        if g.phase != Phase::Ready || g.busy.is_some() {
            return None;
        }
        let from = g
            .plan
            .covering(g.want.min(g.plan.frames.saturating_sub(1)))
            .0;
        let n = g.done.len();
        let k = (from..n).chain(0..from).find(|&k| !g.done[k])?;
        g.busy = Some(k);
        Some(k)
    }

    /// Hand back a claimed window unprocessed (the model is reloading).
    pub fn release(&self, k: usize) {
        let mut g = self.lock();
        if g.busy == Some(k) {
            g.busy = None;
        }
    }

    /// Window `k`'s normalized input, zero-padded to [`PADDED`].
    #[must_use]
    pub fn input(&self, k: usize) -> (Vec<f32>, Vec<f32>) {
        let g = self.lock();
        let (start, end) = g.plan.range(k);
        let mut left = vec![0.0; PADDED];
        let mut right = vec![0.0; PADDED];
        for (i, j) in (start..end).enumerate() {
            left[i] = (f32::from(g.mix[j * 2]) / 32768.0 - g.mean) / g.std;
            right[i] = (f32::from(g.mix[j * 2 + 1]) / 32768.0 - g.mean) / g.std;
        }
        (left, right)
    }

    /// Add window `k`'s separated vocals (normalized, [`PADDED`] long),
    /// crossfaded and scaled back to mix units.
    pub fn commit(&self, k: usize, left: &[f32], right: &[f32]) {
        let mut g = self.lock();
        if g.busy == Some(k) {
            g.busy = None;
        }
        if g.phase != Phase::Ready || g.done.get(k).copied() != Some(false) {
            return;
        }
        let plan = g.plan;
        let (start, end) = plan.range(k);
        let scale = g.std * 32767.0;
        for i in start..end {
            let share = plan.weight(k, i) / plan.weight_sum(i).max(1e-8) * scale;
            for (c, x) in [left, right].into_iter().enumerate() {
                let slot = &mut g.vocals[i * 2 + c];
                let v = f32::from(*slot) + x[i - start] * share;
                *slot = v.round().clamp(-32768.0, 32767.0) as i16;
            }
        }
        g.done[k] = true;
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

    /// Note where playback reads (a seek moves the separation there).
    pub fn seek_to(&self, pos: u64) {
        let mut g = self.lock();
        g.want = pos.saturating_sub(HEADER_LEN) as usize / FRAME_BYTES as usize;
        drop(g);
    }

    /// Wait for the decode; `None` when cancelled. Failed jobs wait
    /// too: the backend swaps in plain playback instead of an error.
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

    /// Size of the served WAV, waiting for the decode.
    pub fn total_bytes(&self, cancel: &AtomicBool) -> Option<u64> {
        let g = self.wait_ready(self.lock(), cancel)?;
        Some(HEADER_LEN + g.plan.frames as u64 * FRAME_BYTES)
    }

    /// Read served bytes at `pos` into `buf`, blocking until they are
    /// separated. `Some(0)` at the end, `None` when cancelled.
    pub fn read(&self, pos: u64, buf: &mut [u8], cancel: &AtomicBool) -> Option<usize> {
        let mut g = self.wait_ready(self.lock(), cancel)?;
        let total = HEADER_LEN + g.plan.frames as u64 * FRAME_BYTES;
        if pos >= total || buf.is_empty() {
            return Some(0);
        }
        if pos < HEADER_LEN {
            let header = super::stream::wav_header(g.plan.frames as u64);
            let n = ((HEADER_LEN - pos) as usize).min(buf.len());
            buf[..n].copy_from_slice(&header[pos as usize..pos as usize + n]);
            return Some(n);
        }
        let frame = ((pos - HEADER_LEN) / FRAME_BYTES) as usize;
        g.want = frame;
        let mut ready = Self::ready_until(&g, frame);
        while ready <= frame {
            if self.stopped(cancel) {
                g.waiting = false;
                return None;
            }
            if g.phase != Phase::Ready {
                // Failed while waiting: wait for the backend's swap.
                drop(g);
                return self.wait_ready(self.lock(), cancel).map(|_| 0);
            }
            g.waiting = true;
            g = self
                .cv
                .wait_timeout(g, Duration::from_millis(100))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
            g.want = frame;
            ready = Self::ready_until(&g, frame);
        }
        g.waiting = false;
        let skip = ((pos - HEADER_LEN) % FRAME_BYTES) as usize;
        let mut written = 0;
        let mut f = frame;
        let mut bytes = [0u8; FRAME_BYTES as usize];
        while written < buf.len() && f < ready {
            let m = |c: usize| f32::from(g.mix[f * 2 + c]) / 32768.0;
            let v = |c: usize| f32::from(g.vocals[f * 2 + c]) / 32767.0;
            let out = [m(0) - v(0), m(1) - v(1), v(0), v(1)];
            for (c, x) in out.iter().enumerate() {
                bytes[c * 4..c * 4 + 4].copy_from_slice(&x.to_le_bytes());
            }
            let from = if f == frame { skip } else { 0 };
            let n = (FRAME_BYTES as usize - from).min(buf.len() - written);
            buf[written..written + n].copy_from_slice(&bytes[from..from + n]);
            written += n;
            f += 1;
        }
        Some(written)
    }

    /// Song length in seconds (0 until decoded).
    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        self.lock().plan.frames as f64 / SAMPLE_RATE as f64
    }
}

#[cfg(test)]
mod tests {
    use super::super::dsp::{SEG, STEP};
    use super::*;

    fn tone(frames: usize) -> Vec<i16> {
        (0..frames * 2)
            .map(|i| (((i / 2) as f32 * 0.01).sin() * 8000.0) as i16)
            .collect()
    }

    #[test]
    fn audio_waits_for_every_covering_window() {
        let job = Job::new(1, "x".into(), None);
        job.set_mix(tone(SEG + STEP));
        let cancel = AtomicBool::new(false);
        let mut buf = [0u8; 64];
        // Header is there at once.
        assert_eq!(job.read(0, &mut buf, &cancel), Some(64));
        assert_eq!(&buf[..4], b"RIFF");
        let k = job.claim().unwrap();
        assert_eq!(k, 0);
        let zeros = vec![0.0; PADDED];
        job.commit(0, &zeros, &zeros);
        // Window 0 alone finishes everything before window 1 starts.
        let g = job.lock();
        assert_eq!(Job::ready_until(&g, 0), STEP);
        drop(g);
        let pos = HEADER_LEN + (STEP as u64 - 1) * FRAME_BYTES;
        assert_eq!(job.read(pos, &mut buf, &cancel), Some(16));
        // Past it, a read blocks until cancelled.
        let past = HEADER_LEN + STEP as u64 * FRAME_BYTES;
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(job.read(past, &mut buf, &cancel), None);
        assert_eq!(job.status(), JobStatus::Playing);
    }

    #[test]
    fn silent_vocals_serve_the_mix_untouched() {
        let job = Job::new(1, "x".into(), None);
        let mix = tone(1000);
        job.set_mix(mix.clone());
        let k = job.claim().unwrap();
        let zeros = vec![0.0; PADDED];
        job.commit(k, &zeros, &zeros);
        assert!(job.complete());
        let cancel = AtomicBool::new(false);
        let mut buf = vec![0u8; 16 * 10];
        // Start mid-frame: bytes keep their place.
        let pos = HEADER_LEN + 5 * 16 + 4;
        let n = job.read(pos, &mut buf, &cancel).unwrap();
        assert_eq!(n, buf.len());
        let right = f32::from_le_bytes(buf[0..4].try_into().unwrap());
        assert_eq!(right, f32::from(mix[11]) / 32768.0);
        let next_left = f32::from_le_bytes(buf[12..16].try_into().unwrap());
        assert_eq!(next_left, f32::from(mix[12]) / 32768.0);
    }

    #[test]
    fn separated_vocals_scale_back_and_split_off() {
        let job = Job::new(1, "x".into(), None);
        let mix = tone(2000);
        job.set_mix(mix.clone());
        // A fake model that calls the whole input vocals.
        let k = job.claim().unwrap();
        let (l, r) = job.input(k);
        job.commit(k, &l, &r);
        let cancel = AtomicBool::new(false);
        let mut buf = vec![0u8; 16];
        job.read(HEADER_LEN + 100 * 16, &mut buf, &cancel).unwrap();
        let f = |c: usize| f32::from_le_bytes(buf[c * 4..c * 4 + 4].try_into().unwrap());
        let m = f32::from(mix[200]) / 32768.0;
        // Vocals = mix minus its mean (the mean goes to no stem).
        let g = job.lock();
        let mean = g.mean;
        drop(g);
        assert!((f(2) - (m - mean)).abs() < 1e-3, "{} vs {}", f(2), m - mean);
        assert!((f(0) - mean).abs() < 1e-3);
    }

    #[test]
    fn seeks_move_separation_first() {
        let job = Job::new(1, "x".into(), None);
        job.set_mix(tone(SEG * 4));
        let target = 3 * STEP + 10;
        job.seek_to(HEADER_LEN + target as u64 * FRAME_BYTES);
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
        let job = std::sync::Arc::new(Job::new(1, "x".into(), None));
        let reader = std::sync::Arc::clone(&job);
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 16];
            reader.read(0, &mut buf, &AtomicBool::new(false))
        });
        std::thread::sleep(Duration::from_millis(50));
        job.retire();
        assert_eq!(t.join().unwrap(), None);
    }

    #[test]
    fn cached_vocals_only_fit_their_mix() {
        let job = Job::new(1, "x".into(), None);
        job.set_mix(tone(100));
        assert!(!job.set_vocals(vec![0; 10]));
        assert!(job.set_vocals(vec![0; 200]));
        assert!(job.complete());
    }
}
