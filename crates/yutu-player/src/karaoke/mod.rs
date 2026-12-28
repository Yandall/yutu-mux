//! Karaoke: the lead vocals separated from the music by a neural
//! network (SCNet), so the Vocals slider turns only the voice down.
//!
//! How a song plays with karaoke on:
//! 1. A silent second mpv decodes the whole song to 44.1 kHz PCM
//!    (`decode.rs`, about a second).
//! 2. A worker thread separates 11 second windows with the model on
//!    the GPU (WebGPU plugin) or the CPU (`model.rs`), starting where
//!    playback needs audio and running ahead of it (`job.rs`).
//! 3. mpv plays `yutukaraoke://<job>` (`stream.rs`): music and vocals
//!    as one 4-channel stream; the `af` chain's karaoke stage mixes the
//!    vocals back in at the slider's level, live.
//! 4. Finished vocals go to a disk cache (`cache.rs`); the next queued
//!    song is decoded and separated once the current one is done.
//!
//! Any failure falls back to plain playback (the backend swaps the
//! source at the same position).

pub mod cache;
pub mod decode;
pub mod dsp;
pub mod job;
pub mod model;
pub mod stream;

pub use job::{Job, JobStatus, Phase};
pub use model::{ModelFiles, ScnetModel, Separator};

use dsp::{Spectrum, BINS, FRAMES, PADDED, SAMPLE_RATE, SEG, SPEC_LEN};
use std::path::PathBuf;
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

/// Builds the model: `true` asks for the GPU.
pub type SeparatorFactory = Box<dyn Fn(bool) -> Result<Box<dyn Separator>, String> + Send + Sync>;

/// Decodes a source to interleaved stereo i16 (tests feed fixtures).
pub type Decoder = Arc<dyn Fn(&str) -> Result<Vec<i16>, String> + Send + Sync>;

struct State {
    current: Option<Arc<Job>>,
    next: Option<Arc<Job>>,
    shutdown: bool,
    model_error: Option<String>,
    device: Option<&'static str>,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    factory: SeparatorFactory,
    decoder: Decoder,
    cache_dir: Option<PathBuf>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The separation engine: one worker thread and the jobs it serves.
/// Dropping it stops the worker and frees the model.
pub struct KaraokeEngine {
    shared: Arc<Shared>,
}

static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

/// CPU threads for the model: a few, never the whole machine.
fn cpu_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 4).clamp(2, 4))
        .unwrap_or(2)
}

impl KaraokeEngine {
    /// The real engine over the downloaded files.
    #[must_use]
    pub fn new(files: ModelFiles, cache_dir: Option<PathBuf>) -> Self {
        let threads = cpu_threads();
        Self::with_parts(
            Box::new(move |gpu| {
                ScnetModel::load(&files, gpu, threads).map(|m| Box::new(m) as Box<dyn Separator>)
            }),
            Arc::new(|s: &str| decode::decode(s)),
            cache_dir,
        )
    }

    /// Engine over any model and decoder (tests).
    #[must_use]
    pub fn with_parts(
        factory: SeparatorFactory,
        decoder: Decoder,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                current: None,
                next: None,
                shutdown: false,
                model_error: None,
                device: None,
            }),
            cv: Condvar::new(),
            factory,
            decoder,
            cache_dir,
        });
        let worker = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("yutu-karaoke".into())
            .spawn(move || work(&worker));
        Self { shared }
    }

    fn new_job(&self, source: &str, key: Option<&str>) -> Arc<Job> {
        let id = NEXT_JOB.fetch_add(1, Ordering::Relaxed);
        let job = Arc::new(Job::new(id, source.to_string(), key.map(str::to_string)));
        let decoding = Arc::clone(&job);
        let decoder = Arc::clone(&self.shared.decoder);
        let cache_dir = self.shared.cache_dir.clone();
        let shared = Arc::downgrade(&self.shared);
        let _ = std::thread::Builder::new()
            .name("yutu-karaoke-decode".into())
            .spawn(move || {
                match decoder(&decoding.source) {
                    Ok(mix) => {
                        decoding.set_mix(mix);
                        if let (Some(dir), Some(key)) = (cache_dir, decoding.cache_key.as_deref()) {
                            let (len, hash) = {
                                let g = decoding.lock();
                                (g.mix.len(), g.mix_hash)
                            };
                            if let Some(v) = cache::load(&dir, key, len, hash) {
                                decoding.set_vocals(v);
                            }
                        }
                    }
                    Err(e) => decoding.fail(e),
                }
                if let Some(s) = shared.upgrade() {
                    s.cv.notify_all();
                }
            });
        job
    }

    /// The job to play `source` with: the prepared next song when it
    /// matches, else a new one. It becomes current (and playable).
    pub fn start(&self, source: &str, key: Option<&str>) -> Arc<Job> {
        let mut st = self.shared.lock();
        let reuse = st
            .next
            .take()
            .filter(|j| j.source == source && !matches!(j.phase(), Phase::Failed(_)));
        drop(st);
        let job = reuse.unwrap_or_else(|| self.new_job(source, key));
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
        job
    }

    /// Get the next queued song ready ahead of time.
    pub fn prepare(&self, source: &str, key: Option<&str>) {
        let st = self.shared.lock();
        let known = |j: &Option<Arc<Job>>| j.as_ref().is_some_and(|j| j.source == source);
        if known(&st.current) || known(&st.next) {
            return;
        }
        drop(st);
        let job = self.new_job(source, key);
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

fn work(shared: &Shared) {
    let mut model: Option<Box<dyn Separator>> = None;
    let mut use_gpu = true;
    let mut spectrum = Spectrum::new();
    let mut spec = vec![0.0f32; SPEC_LEN];
    let mut out_l = vec![0.0f32; PADDED];
    let mut out_r = vec![0.0f32; PADDED];
    loop {
        // Next window: the current song first, then the next one.
        let (job, k) = {
            let mut st = shared.lock();
            loop {
                if st.shutdown {
                    return;
                }
                let found = if st.model_error.is_some() {
                    None
                } else {
                    [st.current.clone(), st.next.clone()]
                        .into_iter()
                        .flatten()
                        .find_map(|j| j.claim().map(|k| (j, k)))
                };
                if let Some(x) = found {
                    break x;
                }
                st = shared
                    .cv
                    .wait_timeout(st, Duration::from_millis(250))
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            }
        };
        if model.is_none() {
            match (shared.factory)(use_gpu) {
                Ok(m) => {
                    shared.lock().device = Some(m.device());
                    model = Some(m);
                }
                Err(e) => {
                    job.release(k);
                    shared.lock().model_error = Some(e);
                    continue;
                }
            }
        }
        let Some(m) = model.as_mut() else { continue };
        let (left, right) = job.input(k);
        spectrum.forward(&left, &right, &mut spec);
        drop((left, right));
        let started = Instant::now();
        let on_gpu = m.device() == "GPU";
        match m.vocals(std::mem::take(&mut spec)) {
            Ok(v) => {
                let plane = BINS * FRAMES;
                spectrum.inverse(&v[..plane], &v[plane..2 * plane], &mut out_l);
                spectrum.inverse(&v[2 * plane..3 * plane], &v[3 * plane..], &mut out_r);
                job.commit(k, &out_l, &out_r);
                if on_gpu && started.elapsed() > GPU_TOO_SLOW {
                    use_gpu = false;
                    model = None;
                }
            }
            Err(e) if on_gpu => {
                eprintln!("karaoke: GPU run failed, using the CPU ({e})");
                job.release(k);
                use_gpu = false;
                model = None;
            }
            Err(e) => {
                job.release(k);
                job.fail(e);
            }
        }
        spec = vec![0.0f32; SPEC_LEN];
        save_when_complete(shared, &job);
    }
}

fn save_when_complete(shared: &Shared, job: &Job) {
    let (Some(dir), Some(key)) = (&shared.cache_dir, job.cache_key.as_deref()) else {
        return;
    };
    if !job.complete() {
        return;
    }
    let (vocals, hash) = {
        let mut g = job.lock();
        if g.cached {
            return;
        }
        g.cached = true;
        (g.vocals.clone(), g.mix_hash)
    };
    if let Err(e) = cache::save(dir, key, &vocals, hash) {
        eprintln!("{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// Calls half of every bin vocals.
    struct Half;
    impl Separator for Half {
        fn vocals(&mut self, mix: Vec<f32>) -> Result<Vec<f32>, String> {
            Ok(mix.into_iter().map(|x| x * 0.5).collect())
        }
        fn device(&self) -> &'static str {
            "CPU"
        }
    }

    fn tone(frames: usize) -> Vec<i16> {
        (0..frames * 2)
            .map(|i| (((i / 2) as f32 * 0.02).sin() * 9000.0) as i16)
            .collect()
    }

    fn engine(frames: usize, cache: Option<PathBuf>) -> KaraokeEngine {
        KaraokeEngine::with_parts(
            Box::new(|_| Ok(Box::new(Half) as Box<dyn Separator>)),
            Arc::new(move |_: &str| Ok(tone(frames))),
            cache,
        )
    }

    fn sample(job: &Job, frame: u64) -> [f32; 4] {
        let cancel = AtomicBool::new(false);
        let mut buf = [0u8; 16];
        let pos = job::HEADER_LEN + frame * 16;
        assert_eq!(job.read(pos, &mut buf, &cancel), Some(16));
        std::array::from_fn(|c| f32::from_le_bytes(buf[c * 4..c * 4 + 4].try_into().unwrap()))
    }

    #[test]
    fn separation_splits_the_mix_across_window_seams() {
        let frames = SEG * 2;
        let e = engine(frames, None);
        let job = e.start("song", None);
        let mix = tone(frames);
        // Around the first seam (where windows crossfade) and the ends.
        for f in [
            0,
            dsp::STEP + 5,
            dsp::STEP + dsp::FADE / 2,
            SEG - 3,
            frames - 1,
        ] {
            let s = sample(&job, f as u64);
            let m = f32::from(mix[f * 2]) / 32768.0;
            // Music + vocals = the mix; vocals about half of it (minus
            // the mean, which goes to the music).
            assert!((s[0] + s[2] - m).abs() < 2e-4, "frame {f}");
            assert!(
                (s[2] - m * 0.5).abs() < 0.02,
                "frame {f}: {} vs {}",
                s[2],
                m * 0.5
            );
        }
        assert_eq!(e.status(), KaraokeStatus::Playing);
        assert_eq!(e.device(), Some("CPU"));
    }

    #[test]
    fn the_prepared_song_is_reused_and_cached() {
        let dir = std::env::temp_dir().join(format!("yutu-karaoke-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let e = engine(1000, Some(dir.clone()));
        let first = e.start("a", Some("trackA"));
        e.prepare("b", Some("trackB"));
        sample(&first, 999);
        // The next song gets separated once the current one is done.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !dir.join("trackB.vox").exists() {
            assert!(Instant::now() < deadline, "next song never cached");
            std::thread::sleep(Duration::from_millis(20));
        }
        let second = e.start("b", Some("trackB"));
        assert!(second.complete());
        assert!(dir.join("trackA.vox").exists());
        // A fresh engine finds the cache.
        drop(e);
        let e2 = KaraokeEngine::with_parts(
            Box::new(|_| Err("model never needed".into())),
            Arc::new(|_: &str| Ok(tone(1000))),
            Some(dir.clone()),
        );
        let again = e2.start("a2", Some("trackA"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !again.complete() {
            assert!(Instant::now() < deadline, "cache not used");
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failing_model_reports_once_and_stops() {
        let e = KaraokeEngine::with_parts(
            Box::new(|_| Err("no runtime".into())),
            Arc::new(|_: &str| Ok(tone(100))),
            None,
        );
        e.start("a", None);
        let deadline = Instant::now() + Duration::from_secs(5);
        while e.status() != KaraokeStatus::Failed("no runtime".into()) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_failing_gpu_falls_back_to_the_cpu() {
        struct BadGpu;
        impl Separator for BadGpu {
            fn vocals(&mut self, _: Vec<f32>) -> Result<Vec<f32>, String> {
                Err("device lost".into())
            }
            fn device(&self) -> &'static str {
                "GPU"
            }
        }
        let e = KaraokeEngine::with_parts(
            Box::new(|gpu| {
                Ok(if gpu {
                    Box::new(BadGpu) as Box<dyn Separator>
                } else {
                    Box::new(Half)
                })
            }),
            Arc::new(|_: &str| Ok(tone(500))),
            None,
        );
        let job = e.start("a", None);
        sample(&job, 10);
        assert_eq!(e.device(), Some("CPU"));
    }

    /// Live: the real model over a local song. `YUTU_KARAOKE_DIR` is an
    /// installed engine folder (`yutu_core::karaoke_assets`),
    /// `YUTU_KARAOKE_SONG` an audio file; `YUTU_KARAOKE_OUT` (optional)
    /// gets the vocals as raw f32 stereo; `YUTU_KARAOKE_CPU=1` skips
    /// the GPU.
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
        };
        let started = Instant::now();
        let e = KaraokeEngine::new(files, None);
        let job = e.start(&song, None);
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
            let g = job.lock();
            let bytes: Vec<u8> = g
                .vocals
                .iter()
                .flat_map(|v| (f32::from(*v) / 32767.0).to_le_bytes())
                .collect();
            std::fs::write(out, bytes).unwrap();
        }
    }
}
