//! Karaoke: the lead vocals separated from the music by a neural
//! network (SCNet), so the Vocals slider turns only the voice down.
//!
//! How a song plays with karaoke on:
//! 1. A silent second mpv decodes the song to 44.1 kHz PCM into a file
//!    in the karaoke work folder (`decode.rs`, about a second).
//! 2. mpv plays `yutukaraoke://<job>` (`stream.rs`) at once: music and
//!    vocals as one 4-channel stream; the `af` chain's karaoke stage
//!    mixes the vocals back in at the slider's level, live. Until the
//!    vocals are separated the song plays as it is (`job.rs`).
//! 3. A worker process (`worker.rs`) runs the model on the GPU (WebGPU
//!    plugin) or the CPU (`model.rs`) over 11 second windows, from
//!    where playback is to 30 s ahead of it (paced, so the GPU stays
//!    free for the desktop most of the time); the vocals fade out once
//!    separation is a few seconds ahead.
//! 4. Finished vocals go to a disk cache (`cache.rs`); the first 30 s
//!    of the next queued song are separated ahead of time.
//!
//! Turning karaoke off keeps the stream playing (the vocals glide back
//! to full) and ends the worker process; it also ends after a minute
//! with nothing to separate. A model failure leaves the song playing
//! as it is; a decode failure falls back to plain playback.
//!
//! Lead vocal only swaps SCNet for MDX-Net Karaoke 2 (`mdx.rs`), which
//! keeps the backing vocals with the music; its vocals are cached in
//! `cache/lead/`, and switching re-separates the playing song.

pub mod cache;
pub mod decode;
pub mod dsp;
pub mod job;
pub mod mdx;
pub mod model;
pub mod stream;
pub mod vox;
pub mod worker;

pub use job::{Job, JobStatus, Phase};
pub use model::{ModelFiles, ModelKind, ScnetModel, Separator};

use dsp::{SAMPLE_RATE, SEG, STEP};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What karaoke is doing, for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KaraokeStatus {
    /// Nothing playing through karaoke.
    Idle,
    /// Loading the model, decoding, or separating ahead of playback.
    Preparing,
    Playing,
    Failed(String),
}

/// Builds the model: the GPU asked for, and the lead vocal model
/// (`true`) or SCNet.
pub type SeparatorFactory =
    Box<dyn Fn(bool, bool) -> Result<Box<dyn Separator>, String> + Send + Sync>;

/// Decodes a job's source into its mix file (tests feed fixtures).
pub type Decoder = Arc<dyn Fn(&Job) -> Result<(), String> + Send + Sync>;

struct State {
    current: Option<Arc<Job>>,
    next: Option<Arc<Job>>,
    shutdown: bool,
    /// Separating (karaoke on); off, the model is unloaded.
    active: bool,
    model_error: Option<String>,
    device: Option<&'static str>,
    /// The user chose the CPU (Settings).
    prefer_cpu: bool,
    /// The GPU kept too little ahead of playback: the CPU this session.
    gpu_slow: bool,
    /// Why the GPU cannot run the model (no usable GPU, a failed run).
    gpu_problem: Option<String>,
    /// The loaded model must go (the device choice changed).
    reload: bool,
    /// Separation runs at most this far past where playback reads
    /// (and over this much of the next song).
    ahead: usize,
    /// Only the lead vocal is separated (the KARA_2 model).
    lead_only: bool,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    factory: SeparatorFactory,
    decoder: Decoder,
    work_dir: PathBuf,
    cache_dir: Option<PathBuf>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The separation engine: one thread feeding the model and the jobs
/// it serves. Dropping it stops the thread and the model.
pub struct KaraokeEngine {
    shared: Arc<Shared>,
    /// The real engine's files (the lead vocal model arrives later).
    files: Option<Arc<Mutex<ModelFiles>>>,
}

static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

/// CPU threads for the model: a few, never the whole machine.
fn cpu_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 4).clamp(2, 4))
        .unwrap_or(2)
}

/// The model process ends after this long with nothing to separate.
const IDLE_UNLOAD: Duration = Duration::from_secs(60);

impl KaraokeEngine {
    /// The real engine over the downloaded files: the model runs in a
    /// worker process; song files go to `work_dir`.
    #[must_use]
    pub fn new(files: ModelFiles, work_dir: PathBuf, cache_dir: Option<PathBuf>) -> Self {
        let threads = cpu_threads();
        let files = Arc::new(Mutex::new(files));
        let shared_files = Arc::clone(&files);
        let mut engine = Self::with_parts(
            Box::new(move |gpu, lead| {
                let exe = worker::worker_exe().ok_or("karaoke engine failed to start")?;
                let files = shared_files
                    .lock()
                    .map_err(|_| "karaoke engine failed to start")?
                    .clone();
                let kind = if lead {
                    ModelKind::Lead
                } else {
                    ModelKind::Scnet
                };
                worker::WorkerSeparator::spawn(&exe, &files, kind, gpu, threads)
                    .map(|m| Box::new(m) as Box<dyn Separator>)
            }),
            Arc::new(decode::decode_into),
            work_dir,
            cache_dir,
        );
        engine.files = Some(files);
        engine
    }

    /// Newer engine files (the lead vocal model just downloaded).
    pub fn set_files(&self, files: ModelFiles) {
        if let Some(slot) = &self.files {
            if let Ok(mut f) = slot.lock() {
                *f = files;
            }
        }
    }

    /// Engine over any model and decoder (tests).
    #[must_use]
    pub fn with_parts(
        factory: SeparatorFactory,
        decoder: Decoder,
        work_dir: PathBuf,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        clean_work_dir(&work_dir);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                current: None,
                next: None,
                shutdown: false,
                active: true,
                model_error: None,
                device: None,
                prefer_cpu: false,
                gpu_slow: false,
                gpu_problem: None,
                reload: false,
                ahead: LEAD_AHEAD,
                lead_only: false,
            }),
            cv: Condvar::new(),
            factory,
            decoder,
            work_dir,
            cache_dir,
        });
        let worker = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("yutu-karaoke".into())
            .spawn(move || work(&worker));
        Self {
            shared,
            files: None,
        }
    }

    fn new_job(&self, source: &str, key: Option<&str>) -> Result<Arc<Job>, String> {
        let id = NEXT_JOB.fetch_add(1, Ordering::Relaxed);
        let job = Job::new(
            id,
            source.to_string(),
            key.map(str::to_string),
            &self.shared.work_dir,
        )
        .map_err(|e| format!("karaoke: {e}"))?;
        job.set_lead(self.shared.lock().lead_only);
        let job = Arc::new(job);
        let decoding = Arc::clone(&job);
        let decoder = Arc::clone(&self.shared.decoder);
        let cache_root = self.shared.cache_dir.clone();
        let shared = Arc::downgrade(&self.shared);
        let _ = std::thread::Builder::new()
            .name("yutu-karaoke-decode".into())
            .spawn(move || {
                let root = cache_root.as_deref();
                if cached_copy(root, &decoding).is_some() {
                    decoding.expect_cache();
                }
                match decoder(&decoding) {
                    // The mode may change meanwhile: check its cache.
                    Ok(()) => loop {
                        let gen = decoding.gen();
                        let hit = load_cached(root, &decoding);
                        if decoding.cache_checked_for(gen, hit) {
                            break;
                        }
                    },
                    Err(e) => decoding.fail(e),
                }
                if let Some(s) = shared.upgrade() {
                    s.cv.notify_all();
                }
            });
        Ok(job)
    }

    /// The job to play `source` with: the prepared next song when it
    /// matches, else a new one. It becomes current (and playable).
    pub fn start(&self, source: &str, key: Option<&str>) -> Result<Arc<Job>, String> {
        let mut st = self.shared.lock();
        let reuse = st
            .next
            .take()
            .filter(|j| j.is_for(source, key) && !matches!(j.phase(), Phase::Failed(_)));
        drop(st);
        let job = match reuse {
            Some(j) => j,
            None => self.new_job(source, key)?,
        };
        job.set_cache_wait(self.is_active());
        stream::publish(&job);
        st = self.shared.lock();
        if let Some(old) = st.current.replace(Arc::clone(&job)) {
            if old.id != job.id {
                stream::unpublish(old.id);
                old.retire();
            }
        }
        drop(st);
        self.shared.cv.notify_all();
        Ok(job)
    }

    /// Get the next queued song ready ahead of time (while active).
    pub fn prepare(&self, source: &str, key: Option<&str>) {
        let st = self.shared.lock();
        let known = |j: &Option<Arc<Job>>| j.as_ref().is_some_and(|j| j.is_for(source, key));
        if !st.active || known(&st.current) || known(&st.next) {
            return;
        }
        drop(st);
        let Ok(job) = self.new_job(source, key) else {
            return;
        };
        if let Some(old) = self.shared.lock().next.replace(job) {
            old.retire();
        }
        self.shared.cv.notify_all();
    }

    /// Playback stopped: stop separating.
    pub fn stop(&self) {
        let mut st = self.shared.lock();
        if let Some(old) = st.current.take() {
            stream::unpublish(old.id);
            old.retire();
        }
    }

    /// Karaoke on (separate) or off (the playing stream stays, the
    /// model process ends, the prepared next song is dropped).
    pub fn set_active(&self, on: bool) {
        let mut st = self.shared.lock();
        st.active = on;
        if !on {
            if let Some(j) = st.next.take() {
                j.retire();
            }
        }
        drop(st);
        self.shared.cv.notify_all();
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.shared.lock().active
    }

    /// Whether `key`'s vocals (for the current mode) are in the disk
    /// cache (prepared before).
    #[must_use]
    pub fn has_cached(&self, key: &str) -> bool {
        let lead = self.shared.lock().lead_only;
        cache_dir_for(self.shared.cache_dir.as_deref(), lead)
            .is_some_and(|d| cache::exists(&d, key))
    }

    /// Lower only the lead vocal (KARA_2) or all vocals (SCNet). The
    /// loaded model reloads, and the playing and prepared songs are
    /// separated again (from the new mode's cache when it has them;
    /// meanwhile the song plays as it is).
    pub fn set_lead_only(&self, on: bool) {
        let mut st = self.shared.lock();
        if st.lead_only == on {
            return;
        }
        st.lead_only = on;
        st.reload = true;
        st.model_error = None;
        let jobs: Vec<Arc<Job>> = [st.current.clone(), st.next.clone()]
            .into_iter()
            .flatten()
            .collect();
        drop(st);
        for job in jobs {
            if let Some(gen) = job.restart(on) {
                let root = self.shared.cache_dir.clone();
                let shared = Arc::downgrade(&self.shared);
                let _ = std::thread::Builder::new()
                    .name("yutu-karaoke-cache".into())
                    .spawn(move || {
                        let hit = load_cached(root.as_deref(), &job);
                        job.cache_checked_for(gen, hit);
                        if let Some(s) = shared.upgrade() {
                            s.cv.notify_all();
                        }
                    });
            }
        }
        self.shared.cv.notify_all();
    }

    /// Whether only the lead vocal is lowered.
    #[must_use]
    pub fn lead_only(&self) -> bool {
        self.shared.lock().lead_only
    }

    /// The current job, if any.
    #[must_use]
    pub fn current(&self) -> Option<Arc<Job>> {
        self.shared.lock().current.clone()
    }

    #[must_use]
    pub fn status(&self) -> KaraokeStatus {
        let st = self.shared.lock();
        if let Some(e) = &st.model_error {
            return KaraokeStatus::Failed(e.clone());
        }
        match st.current.as_ref().map(|j| j.status()) {
            None => KaraokeStatus::Idle,
            Some(JobStatus::Preparing) => KaraokeStatus::Preparing,
            Some(JobStatus::Playing) => KaraokeStatus::Playing,
            Some(JobStatus::Failed(e)) => KaraokeStatus::Failed(e),
        }
    }

    /// Why the model cannot run, once it failed to load.
    #[must_use]
    pub fn broken(&self) -> Option<String> {
        self.shared.lock().model_error.clone()
    }

    /// "GPU" or "CPU" once the model loaded.
    #[must_use]
    pub fn device(&self) -> Option<&'static str> {
        self.shared.lock().device
    }

    /// Run the model on the CPU (`true`) or try the GPU first. A loaded
    /// model on the other device reloads before its next window;
    /// asking for the GPU again forgets why it failed and retries it.
    pub fn set_prefer_cpu(&self, cpu: bool) {
        let mut st = self.shared.lock();
        if st.prefer_cpu == cpu {
            return;
        }
        st.prefer_cpu = cpu;
        if !cpu {
            st.gpu_problem = None;
            st.gpu_slow = false;
        }
        st.reload = true;
        drop(st);
        self.shared.cv.notify_all();
    }

    /// How far ahead of playback separation runs, in seconds (default
    /// [`LEAD_AHEAD`]; `f64::INFINITY` separates whole songs at once,
    /// for benchmarks).
    pub fn set_lead_secs(&self, secs: f64) {
        let frames = secs * SAMPLE_RATE as f64;
        self.shared.lock().ahead = if frames >= usize::MAX as f64 {
            usize::MAX
        } else {
            frames.max(0.0) as usize
        };
        self.shared.cv.notify_all();
    }

    /// Why the GPU cannot run the model, once it could not (the CPU
    /// runs it instead).
    #[must_use]
    pub fn gpu_problem(&self) -> Option<String> {
        self.shared.lock().gpu_problem.clone()
    }
}

impl Drop for KaraokeEngine {
    fn drop(&mut self) {
        let mut st = self.shared.lock();
        st.shutdown = true;
        if let Some(j) = st.current.take() {
            stream::unpublish(j.id);
            j.retire();
        }
        if let Some(j) = st.next.take() {
            j.retire();
        }
        drop(st);
        self.shared.cv.notify_all();
    }
}

/// A GPU slower than this per window cannot keep ahead of playback
/// reliably: the CPU takes over.
const GPU_TOO_SLOW: Duration = Duration::from_millis((SEG * 1000 / SAMPLE_RATE * 7 / 10) as u64);

enum Next {
    Work(Arc<Job>, usize),
    Unload,
    Quit,
}

/// Wait for a window to separate, or for the model to be unneeded.
fn next(shared: &Shared, loaded: bool, idle_since: Instant) -> Next {
    let mut st = shared.lock();
    loop {
        if st.shutdown {
            return Next::Quit;
        }
        if std::mem::take(&mut st.reload) && loaded {
            return Next::Unload;
        }
        if st.active && st.model_error.is_none() {
            // The current song first, then the next one.
            let ahead = st.ahead;
            let found = [st.current.clone(), st.next.clone()]
                .into_iter()
                .flatten()
                .find_map(|j| j.claim_ahead(ahead).map(|k| (j, k)));
            if let Some((j, k)) = found {
                return Next::Work(j, k);
            }
        }
        if loaded && (!st.active || idle_since.elapsed() >= IDLE_UNLOAD) {
            return Next::Unload;
        }
        st = shared
            .cv
            .wait_timeout(st, Duration::from_millis(250))
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
}

/// Separation keeps this far ahead of playback, and prepares this
/// much of the next song: plenty for seeks nearby and an instant start,
/// while the model works in step with playback instead of running the
/// whole song at full speed (which kept the GPU at 100% for minutes).
pub const LEAD_AHEAD: usize = 30 * SAMPLE_RATE;

/// One window's time budget at playback speed.
const STEP_TIME: Duration = Duration::from_millis((STEP * 1000 / SAMPLE_RATE) as u64);

/// Whether a window gets the shifted second pass: only when both
/// passes fit the device's share of playback time (one pass took
/// `last_pass`). The GPU gets half (it is shared with the desktop:
/// a busier GPU makes the whole computer stutter); the CPU, at low
/// priority on a few cores, 80%.
fn double_pass(gpu: bool, last_pass: Option<Duration>) -> bool {
    let budget = if gpu {
        STEP_TIME / 2
    } else {
        STEP_TIME * 4 / 5
    };
    last_pass.is_some_and(|t| t * 2 <= budget)
}

/// After a GPU window that was not urgent, the GPU rests as long as it
/// worked, so the desktop gets it at least half the time. Ends early
/// on shutdown, when karaoke turns off, or once playback nears `k`.
fn rest(shared: &Shared, job: &Job, k: usize, worked: Duration) {
    let until = Instant::now() + worked;
    let mut st = shared.lock();
    while !st.shutdown && st.active && job.lead(k) >= STEP {
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            return;
        };
        st = shared
            .cv
            .wait_timeout(st, left.min(Duration::from_millis(250)))
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
}

/// Window `k`'s vocals: one pass, or two (the second over the input
/// shifted by [`dsp::SHIFT`]) averaged.
fn separate(
    m: &mut dyn Separator,
    job: &Job,
    k: usize,
    double: bool,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    // The lead vocal model takes the raw mix: its vocals come back in
    // the normalized units commits expect.
    let raw = m.wants_raw();
    let std = job.lock().stats.map_or(1.0, |s| s.1);
    let mut pass = |shift: usize| -> Result<(Vec<f32>, Vec<f32>), String> {
        let (left, right) = if raw {
            job.raw_input_at(k, shift)
        } else {
            job.input_at(k, shift)
        };
        let (mut l, mut r) = m.vocals(&left, &right)?;
        if raw {
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x /= std;
            }
        }
        Ok((l, r))
    };
    let (mut l, mut r) = pass(0)?;
    let len = job.window_len(k);
    if double && len > dsp::SHIFT {
        let (l2, r2) = pass(dsp::SHIFT)?;
        dsp::average_shifted(&mut l, &l2, len);
        dsp::average_shifted(&mut r, &r2, len);
    }
    // Over the window's audio only (not its zero padding).
    let len = len.min(l.len()).min(r.len());
    dsp::protect_low_end(&mut l[..len]);
    dsp::protect_low_end(&mut r[..len]);
    Ok((l, r))
}

fn work(shared: &Shared) {
    let mut model: Option<Box<dyn Separator>> = None;
    let mut idle_since = Instant::now();
    // One pass's time on the loaded model.
    let mut last_pass: Option<Duration> = None;
    loop {
        let (job, k) = match next(shared, model.is_some(), idle_since) {
            Next::Quit => return,
            Next::Unload => {
                model = None;
                last_pass = None;
                shared.lock().device = None;
                continue;
            }
            Next::Work(job, k) => (job, k),
        };
        if model.is_none() {
            let gpu = {
                let st = shared.lock();
                !st.prefer_cpu && !st.gpu_slow && st.gpu_problem.is_none()
            };
            let lead = shared.lock().lead_only;
            match (shared.factory)(gpu, lead) {
                Ok(m) => {
                    let mut st = shared.lock();
                    if gpu && m.device() != "GPU" {
                        st.gpu_problem = Some("no usable GPU".into());
                    }
                    st.device = Some(m.device());
                    model = Some(m);
                }
                Err(e) if gpu => {
                    eprintln!("karaoke: the GPU failed, using the CPU ({e})");
                    job.release(k);
                    shared.lock().gpu_problem = Some(e);
                    continue;
                }
                Err(e) => {
                    job.release(k);
                    shared.lock().model_error = Some(e);
                    continue;
                }
            }
        }
        let Some(m) = model.as_mut() else { continue };
        let on_gpu = m.device() == "GPU";
        let double = double_pass(on_gpu, last_pass);
        let started = Instant::now();
        match separate(m.as_mut(), &job, k, double) {
            Ok((l, r)) => {
                job.commit(k, &l, &r);
                let worked = started.elapsed();
                let pass = worked / if double { 2 } else { 1 };
                last_pass = Some(pass);
                if on_gpu && pass > GPU_TOO_SLOW {
                    eprintln!("karaoke: the GPU is too slow, using the CPU");
                    shared.lock().gpu_slow = true;
                    model = None;
                    last_pass = None;
                } else if on_gpu {
                    rest(shared, &job, k, worked);
                }
            }
            Err(e) if on_gpu => {
                eprintln!("karaoke: GPU run failed, using the CPU ({e})");
                job.release(k);
                shared.lock().gpu_problem = Some(e);
                model = None;
                last_pass = None;
            }
            Err(e) => {
                eprintln!("{e}");
                job.release(k);
                job.separation_failed(e);
                // The process may be gone: the next song starts a new one.
                model = None;
                last_pass = None;
            }
        }
        idle_since = Instant::now();
        save_when_complete(shared, &job);
    }
}

/// Remove song files left by an earlier run that did not exit cleanly
/// (files of a still running instance are kept).
fn clean_work_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let pid = name
            .to_str()
            .and_then(|n| n.split('-').next())
            .and_then(|p| p.parse::<u32>().ok());
        if pid.is_some_and(|p| !process_alive(p)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn process_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 only checks that the process exists.
        let rc = unsafe { libc::kill(pid, 0) };
        rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// The cache folder for a mode: the lead vocal's in `lead/`.
fn cache_dir_for(root: Option<&Path>, lead: bool) -> Option<PathBuf> {
    let root = root?;
    Some(if lead {
        root.join(cache::LEAD_DIR)
    } else {
        root.to_path_buf()
    })
}

/// The job's cached copy (its mode's folder), if there is one.
fn cached_copy(root: Option<&Path>, job: &Job) -> Option<PathBuf> {
    let dir = cache_dir_for(root, job.lead_only())?;
    let key = job.cache_key.as_deref()?;
    cache::exists(&dir, key).then_some(dir)
}

/// Load the job's cached vocals for its mode; `true` on a hit.
fn load_cached(root: Option<&Path>, job: &Job) -> bool {
    let (Some(dir), Some(key)) = (cached_copy(root, job), job.cache_key.as_deref()) else {
        return false;
    };
    let _w = job.write_guard();
    let (samples, hash) = {
        let g = job.lock();
        (g.plan.frames * 2, g.mix_hash)
    };
    cache::load(&dir, key, samples, hash, job.vocals_file())
}

fn save_when_complete(shared: &Shared, job: &Job) {
    let (Some(root), Some(key)) = (&shared.cache_dir, job.cache_key.as_deref()) else {
        return;
    };
    let Some(dir) = cache_dir_for(Some(root), job.lead_only()) else {
        return;
    };
    if !job.complete() {
        return;
    }
    let (samples, hash) = {
        let mut g = job.lock();
        if g.cached {
            return;
        }
        g.cached = true;
        (g.plan.frames * 2, g.mix_hash)
    };
    let _w = job.write_guard();
    if let Err(e) = cache::save(&dir, key, job.vocals_file(), samples, hash) {
        eprintln!("{e}");
    }
    cache::trim(root, cache::CACHE_CAP_BYTES);
}

#[cfg(test)]
mod tests {
    use super::*;
    use job::tests::{fill, frame_at, work_dir};
    use job::Blend;
    use std::sync::atomic::AtomicBool;

    /// Calls half of the signal vocals.
    struct Half;
    impl Separator for Half {
        fn vocals(&mut self, l: &[f32], r: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
            Ok((
                l.iter().map(|x| x * 0.5).collect(),
                r.iter().map(|x| x * 0.5).collect(),
            ))
        }
        fn device(&self) -> &'static str {
            "CPU"
        }
    }

    fn tone(frames: usize) -> Vec<i16> {
        (0..frames * 2)
            .map(|i| (((i / 2) as f32 * 0.2).sin() * 9000.0) as i16)
            .collect()
    }

    fn decoder(frames: usize) -> Decoder {
        Arc::new(move |job: &Job| {
            fill(job, &tone(frames));
            Ok(())
        })
    }

    fn engine(frames: usize, cache: Option<PathBuf>) -> KaraokeEngine {
        KaraokeEngine::with_parts(
            Box::new(|_, _| Ok(Box::new(Half) as Box<dyn Separator>)),
            decoder(frames),
            work_dir(),
            cache,
        )
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn separation_splits_the_mix_across_window_seams() {
        let frames = SEG * 2;
        let e = engine(frames, None);
        let job = e.start("song", None).unwrap();
        wait_for("never separated", || job.complete());
        let mix = tone(frames);
        let mean = job.lock().stats.unwrap().0;
        // Around the first seam (where windows crossfade) and the ends
        // (past the low-end filter's few-millisecond settling where the
        // tone starts abruptly; real songs start from silence).
        for f in [
            dsp::SAMPLE_RATE / 20,
            dsp::STEP + 5,
            dsp::STEP + dsp::FADE / 2,
            SEG - 3,
            frames - dsp::SAMPLE_RATE / 20,
        ] {
            let s = frame_at(&job, f as u64, &mut Blend::default());
            let m = f32::from(mix[f * 2]) / 32768.0;
            // Music + vocals = the mix; vocals half of it (minus the
            // mean, which goes to the music).
            assert!((s[0] + s[2] - m).abs() < 2e-4, "frame {f}");
            let want = (m - mean) * 0.5;
            assert!((s[2] - want).abs() < 1e-3, "frame {f}: {} vs {want}", s[2]);
        }
        assert_eq!(e.status(), KaraokeStatus::Playing);
        assert_eq!(e.device(), Some("CPU"));
    }

    #[test]
    fn the_prepared_song_is_reused_and_cached() {
        let dir = std::env::temp_dir().join(format!("yutu-karaoke-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // One second: long enough for the low-end filter to settle.
        const SONG: usize = dsp::SAMPLE_RATE;
        let e = engine(SONG, Some(dir.clone()));
        let first = e.start("a", Some("trackA")).unwrap();
        e.prepare("b", Some("trackB"));
        wait_for("current song never separated", || first.complete());
        // The next song gets separated once the current one is done
        // (both are short: within the lead).
        wait_for("next song never cached", || dir.join("trackB.vox").exists());
        let second = e.start("b", Some("trackB")).unwrap();
        assert!(second.complete());
        // Saved right after its last window (which may come after B's).
        wait_for("current song never cached", || {
            dir.join("trackA.vox").exists()
        });
        // A fresh engine finds the cache.
        drop(e);
        let e2 = KaraokeEngine::with_parts(
            Box::new(|_, _| Err("model never needed".into())),
            decoder(SONG),
            work_dir(),
            Some(dir.clone()),
        );
        let again = e2.start("a2", Some("trackA")).unwrap();
        wait_for("cache not used", || again.complete());
        let s = frame_at(&again, SONG as u64 / 2, &mut Blend::default());
        let m = f32::from(tone(SONG)[SONG]) / 32768.0;
        let mean = again.lock().stats.unwrap().0;
        assert!((s[2] - (m - mean) * 0.5).abs() < 1e-3, "{s:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_prepared_song_is_kept_when_its_url_changes() {
        let e = engine(dsp::SAMPLE_RATE, None);
        let _first = e.start("a", Some("trackA")).unwrap();
        e.prepare("b-old-url", Some("trackB"));
        // Asking again for the same track at a newer URL keeps it.
        e.prepare("b-new-url", Some("trackB"));
        let prepared = e.shared.lock().next.clone().unwrap();
        assert_eq!(prepared.source, "b-old-url");
        wait_for("next song never separated", || prepared.complete());
        let second = e.start("b-new-url", Some("trackB")).unwrap();
        assert_eq!(second.id, prepared.id, "re-separated instead");
        assert!(second.complete());
    }

    #[test]
    fn a_failing_model_reports_once_and_stops() {
        let e = KaraokeEngine::with_parts(
            Box::new(|_, _| Err("no runtime".into())),
            decoder(100),
            work_dir(),
            None,
        );
        e.start("a", None).unwrap();
        wait_for("no failure", || {
            e.status() == KaraokeStatus::Failed("no runtime".into())
        });
    }

    #[test]
    fn a_failing_gpu_falls_back_to_the_cpu() {
        struct BadGpu;
        impl Separator for BadGpu {
            fn vocals(&mut self, _: &[f32], _: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
                Err("device lost".into())
            }
            fn device(&self) -> &'static str {
                "GPU"
            }
        }
        let e = KaraokeEngine::with_parts(
            Box::new(|gpu, _| {
                Ok(if gpu {
                    Box::new(BadGpu) as Box<dyn Separator>
                } else {
                    Box::new(Half)
                })
            }),
            decoder(500),
            work_dir(),
            None,
        );
        let job = e.start("a", None).unwrap();
        wait_for("never separated", || job.complete());
        assert_eq!(e.device(), Some("CPU"));
        assert_eq!(e.gpu_problem().as_deref(), Some("device lost"));
    }

    #[test]
    fn the_shifted_second_pass_runs_when_there_is_time() {
        let step = STEP_TIME;
        // Not before one pass was timed.
        assert!(!double_pass(false, None));
        // The GPU at most half of playback time: this RX 7900 XT's
        // 3.75 s a pass runs once.
        assert!(!double_pass(true, Some(Duration::from_millis(3750))));
        assert!(double_pass(true, Some(step / 5)));
        // The CPU (low priority) up to 80%: its 3 s a pass runs twice.
        assert!(double_pass(false, Some(Duration::from_secs(3))));
        assert!(!double_pass(false, Some(step / 2)));
        // A fast model runs every window twice (the shifted pass is
        // skipped only for a song shorter than the shift).
        static CALLS: AtomicU64 = AtomicU64::new(0);
        struct CountedHalf;
        impl Separator for CountedHalf {
            fn vocals(&mut self, l: &[f32], r: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
                CALLS.fetch_add(1, Ordering::SeqCst);
                Half.vocals(l, r)
            }
            fn device(&self) -> &'static str {
                "CPU"
            }
        }
        let e = KaraokeEngine::with_parts(
            Box::new(|_, _| Ok(Box::new(CountedHalf) as Box<dyn Separator>)),
            decoder(SEG + STEP),
            work_dir(),
            None,
        );
        let job = e.start("a", None).unwrap();
        wait_for("never separated", || job.complete());
        // The first window of the first run has no timing yet: one pass.
        assert_eq!(CALLS.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn separation_keeps_a_lead_instead_of_running_the_whole_song() {
        // 66 s: windows start every 8.25 s.
        let e = engine(SEG * 6, None);
        let job = e.start("a", None).unwrap();
        let done = |job: &Job| job.lock().done.iter().filter(|d| **d).count();
        // Nothing read yet: the windows starting under 30 s (4 of 8).
        wait_for("lead never separated", || done(&job) == 4);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(done(&job), 4, "ran past the lead");
        assert!(!job.complete());
        // Playback moves on: so does separation, to the end.
        job.seek_to(
            job::HEADER_LEN + (SEG * 4) as u64 * job::FRAME_BYTES,
            &mut Blend::default(),
        );
        wait_for("never caught up", || job.complete());
    }

    #[test]
    fn the_cpu_choice_reloads_the_model_and_a_missing_gpu_is_reported() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        // A machine with no GPU: the model loads on the CPU either way.
        let e = KaraokeEngine::with_parts(
            Box::new(move |gpu, _| {
                log.lock().unwrap().push(gpu);
                Ok(Box::new(Half) as Box<dyn Separator>)
            }),
            decoder(SEG * 3),
            work_dir(),
            None,
        );
        let job = e.start("a", None).unwrap();
        wait_for("never separated", || job.complete());
        assert_eq!(e.gpu_problem().as_deref(), Some("no usable GPU"));
        // The CPU choice reloads the model on the CPU, and turning it
        // off again retries the GPU.
        e.set_prefer_cpu(true);
        let again = e.start("b", None).unwrap();
        wait_for("never separated", || again.complete());
        e.set_prefer_cpu(false);
        assert_eq!(e.gpu_problem(), None);
        let third = e.start("c", None).unwrap();
        wait_for("never separated", || third.complete());
        assert_eq!(*asked.lock().unwrap(), vec![true, false, true]);
    }

    #[test]
    fn the_lead_only_choice_reseparates_the_song_into_its_own_cache() {
        /// The lead-only model: a quarter of the signal.
        struct Quarter;
        impl Separator for Quarter {
            fn vocals(&mut self, l: &[f32], r: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
                Ok((
                    l.iter().map(|x| x * 0.25).collect(),
                    r.iter().map(|x| x * 0.25).collect(),
                ))
            }
            fn device(&self) -> &'static str {
                "CPU"
            }
        }
        let dir = std::env::temp_dir().join(format!("yutu-karaoke-lead-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        const SONG: usize = dsp::SAMPLE_RATE;
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        let e = KaraokeEngine::with_parts(
            Box::new(move |_, lead| {
                log.lock().unwrap().push(lead);
                Ok(if lead {
                    Box::new(Quarter) as Box<dyn Separator>
                } else {
                    Box::new(Half)
                })
            }),
            decoder(SONG),
            work_dir(),
            Some(dir.clone()),
        );
        let job = e.start("a", Some("trackA")).unwrap();
        wait_for("never cached", || dir.join("trackA.vox").exists());
        let vocals = |job: &Job| {
            let s = frame_at(job, SONG as u64 / 2, &mut Blend::default());
            let m = f32::from(tone(SONG)[SONG]) / 32768.0;
            let mean = job.lock().stats.unwrap().0;
            s[2] / (m - mean)
        };
        assert!((vocals(&job) - 0.5).abs() < 1e-2);
        // Lead only: the same song separates again, cached apart.
        e.set_lead_only(true);
        assert!(e.lead_only());
        wait_for("lead never cached", || {
            dir.join(cache::LEAD_DIR).join("trackA.vox").exists()
        });
        wait_for("never re-separated", || job.complete());
        assert!((vocals(&job) - 0.25).abs() < 1e-2, "{}", vocals(&job));
        // Back to all vocals: the first cache answers, no model.
        let loads = asked.lock().unwrap().len();
        e.set_lead_only(false);
        wait_for("cache never reloaded", || {
            job.complete() && (vocals(&job) - 0.5).abs() < 1e-2
        });
        assert_eq!(asked.lock().unwrap()[..loads], [false, true]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn turning_off_ends_the_model_and_keeps_the_song() {
        static LIVE: AtomicU64 = AtomicU64::new(0);
        struct Counted;
        impl Drop for Counted {
            fn drop(&mut self) {
                LIVE.fetch_sub(1, Ordering::SeqCst);
            }
        }
        impl Separator for Counted {
            fn vocals(&mut self, l: &[f32], r: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
                Half.vocals(l, r)
            }
            fn device(&self) -> &'static str {
                "CPU"
            }
        }
        let e = KaraokeEngine::with_parts(
            Box::new(|_, _| {
                LIVE.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(Counted) as Box<dyn Separator>)
            }),
            decoder(SEG * 3),
            work_dir(),
            None,
        );
        let job = e.start("a", None).unwrap();
        wait_for("model never loaded", || LIVE.load(Ordering::SeqCst) == 1);
        e.set_active(false);
        wait_for("model kept", || LIVE.load(Ordering::SeqCst) == 0);
        assert_eq!(e.device(), None);
        // The stream still plays.
        let mut buf = [0u8; 16];
        assert_eq!(
            job.read(
                job::HEADER_LEN,
                &mut buf,
                &AtomicBool::new(false),
                &mut Blend::default()
            ),
            Some(16)
        );
        // Back on: separation resumes where it stopped.
        e.set_active(true);
        wait_for("never finished", || job.complete());
    }

    #[test]
    fn stale_work_files_are_cleaned() {
        let dir = work_dir().join("stale");
        std::fs::create_dir_all(&dir).unwrap();
        // Above the largest pid Linux hands out: never running.
        let stale = dir.join("4194305-1.mix");
        std::fs::write(&stale, b"x").unwrap();
        let mine = dir.join(format!("{}-1.mix", std::process::id()));
        std::fs::write(&mine, b"x").unwrap();
        clean_work_dir(&dir);
        assert!(!stale.exists());
        assert!(mine.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Live: the real model (in this process) over a local song.
    /// `YUTU_KARAOKE_DIR` is an installed engine folder
    /// (`yutu_core::karaoke_assets`), `YUTU_KARAOKE_SONG` an audio
    /// file; `YUTU_KARAOKE_OUT` (optional) gets the vocals as raw f32
    /// stereo; `YUTU_KARAOKE_CPU=1` skips the GPU; `YUTU_KARAOKE_LEAD`
    /// (a model file) separates the lead vocal only;
    /// `YUTU_KARAOKE_WORKER_EXE` runs the model in that worker program.
    #[test]
    #[ignore = "needs the downloaded engine files and a song"]
    fn live_model_separates_a_song() {
        let base = PathBuf::from(std::env::var("YUTU_KARAOKE_DIR").unwrap());
        let song = std::env::var("YUTU_KARAOKE_SONG").unwrap();
        let find = |dir: &str, file: &str| base.join(dir).join(file);
        let ext = if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        };
        let files = ModelFiles {
            runtime: find("onnxruntime-1.32.0", &format!("libonnxruntime.{ext}")),
            gpu_plugin: (std::env::var("YUTU_KARAOKE_CPU").is_err()).then(|| {
                find(
                    "onnxruntime-webgpu-0.6.0",
                    &format!("libonnxruntime_providers_webgpu.{ext}"),
                )
            }),
            model: find("scnet-e71bcdb4", "scnet.int8.onnx"),
            // YUTU_KARAOKE_LEAD: the lead vocal model file (lead only).
            lead_model: std::env::var_os("YUTU_KARAOKE_LEAD").map(PathBuf::from),
        };
        let lead_only = files.lead_model.is_some();
        let started = Instant::now();
        let threads = cpu_threads();
        // With YUTU_KARAOKE_WORKER_EXE (a built yutu-mux) the model runs
        // in the worker process, as in the app.
        let e = if std::env::var_os("YUTU_KARAOKE_WORKER_EXE").is_some() {
            KaraokeEngine::new(files, work_dir(), None)
        } else {
            KaraokeEngine::with_parts(
                Box::new(move |gpu, lead| {
                    let kind = if lead {
                        ModelKind::Lead
                    } else {
                        ModelKind::Scnet
                    };
                    model::load(&files, kind, gpu, threads)
                }),
                Arc::new(decode::decode_into),
                work_dir(),
                None,
            )
        };
        e.set_lead_only(lead_only);
        // The whole song at once (a benchmark), not paced by playback;
        // `YUTU_KARAOKE_REALTIME=<secs>` instead plays it at real time
        // for that long (the paced load, e.g. to watch the GPU).
        let realtime = std::env::var("YUTU_KARAOKE_REALTIME")
            .ok()
            .and_then(|s| s.parse::<u64>().ok());
        if realtime.is_none() {
            e.set_lead_secs(f64::INFINITY);
        }
        let job = e.start(&song, None).unwrap();
        if let Some(secs) = realtime {
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(secs) {
                let frame = (t0.elapsed().as_secs_f64() * SAMPLE_RATE as f64) as u64;
                job.seek_to(
                    job::HEADER_LEN + frame * job::FRAME_BYTES,
                    &mut job::Blend::default(),
                );
                std::thread::sleep(Duration::from_millis(100));
            }
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(600);
        while !job.complete() {
            assert!(Instant::now() < deadline, "{:?}", e.status());
            if let KaraokeStatus::Failed(err) = e.status() {
                panic!("{err}");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let secs = job.duration_secs();
        let took = started.elapsed().as_secs_f64();
        eprintln!(
            "{:.0}s song separated in {took:.1}s on the {} (RTF {:.2})",
            secs,
            e.device().unwrap_or("?"),
            took / secs
        );
        if let Ok(out) = std::env::var("YUTU_KARAOKE_OUT") {
            let frames = job.frames();
            let bytes: Vec<u8> = job::read_frames(job.vocals_file(), 0, frames)
                .iter()
                .flat_map(|v| (f32::from(*v) / 32767.0).to_le_bytes())
                .collect();
            std::fs::write(out, bytes).unwrap();
        }
    }
}
