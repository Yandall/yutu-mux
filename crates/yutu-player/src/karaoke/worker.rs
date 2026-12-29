//! The model runs in a child process: `yutu-mux --karaoke-worker ...`.
//!
//! ONNX Runtime and the model take one to two gigabytes while they run,
//! and an allocator rarely hands that back to the system. In a child
//! process all of it goes away when the child exits: the engine kills
//! it when karaoke turns off and after a minute with nothing to do. The
//! child also runs at a lower priority, so separating never stutters
//! the app, and a hung GPU driver can be killed without taking the app
//! down.
//!
//! The protocol is little-endian binary over the child's stdin and
//! stdout:
//! - hello: `1, device (1 GPU, 0 CPU)` or `0, error`
//! - request: `n: u32`, then `n` f32 left and `n` f32 right samples
//! - reply: `1, n: u32, left, right` or `0, error`
//!
//! where an error is `len: u32` and that many UTF-8 bytes. The child
//! exits when its stdin closes (the app quit or dropped it).

use super::model::{ModelFiles, ModelKind, Separator, Vocals};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The argument that turns the app binary into a worker.
pub const WORKER_FLAG: &str = "--karaoke-worker";
/// A window that takes longer than this means the child hung (a stuck
/// GPU driver): it is killed and the window reported failed.
const HANG: Duration = Duration::from_secs(60);
/// Model loads can compile GPU kernels: allow more for the hello.
const LOAD_HANG: Duration = Duration::from_secs(120);
/// Largest window accepted (a few times the real one).
const MAX_SAMPLES: usize = 1 << 21;

fn put_error(w: &mut impl Write, msg: &str) -> std::io::Result<()> {
    w.write_all(&[0])?;
    w.write_all(&(msg.len() as u32).to_le_bytes())?;
    w.write_all(msg.as_bytes())
}

fn get_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn get_error(r: &mut impl Read) -> std::io::Result<String> {
    let len = get_u32(r)? as usize;
    if len > 64 * 1024 {
        return Err(std::io::Error::other("karaoke worker: bad message"));
    }
    let mut b = vec![0u8; len];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn put_samples(w: &mut impl Write, s: &[f32]) -> std::io::Result<()> {
    let bytes: Vec<u8> = s.iter().flat_map(|x| x.to_le_bytes()).collect();
    w.write_all(&bytes)
}

fn get_samples(r: &mut impl Read, n: usize) -> std::io::Result<Vec<f32>> {
    let mut b = vec![0u8; n * 4];
    r.read_exact(&mut b)?;
    Ok(b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}

/// The worker's loop: hello, then one reply per request until the
/// input closes.
pub fn serve(
    model: Result<Box<dyn Separator>, String>,
    input: impl Read,
    output: impl Write,
) -> std::io::Result<()> {
    let mut input = BufReader::new(input);
    let mut out = BufWriter::new(output);
    let mut model = match model {
        Ok(m) => {
            out.write_all(&[1, u8::from(m.device() == "GPU")])?;
            out.flush()?;
            m
        }
        Err(e) => {
            put_error(&mut out, &e)?;
            return out.flush();
        }
    };
    loop {
        let n = match get_u32(&mut input) {
            Ok(n) => n as usize,
            // The app closed the pipe: done.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        if n > MAX_SAMPLES {
            return Err(std::io::Error::other("karaoke worker: bad request"));
        }
        let left = get_samples(&mut input, n)?;
        let right = get_samples(&mut input, n)?;
        match model.vocals(&left, &right) {
            Ok((l, r)) => {
                out.write_all(&[1])?;
                out.write_all(&(l.len() as u32).to_le_bytes())?;
                put_samples(&mut out, &l)?;
                put_samples(&mut out, &r[..l.len().min(r.len())])?;
            }
            Err(e) => put_error(&mut out, &e)?,
        }
        out.flush()?;
    }
}

/// Entry point for `yutu-mux --karaoke-worker <runtime> <gpu plugin
/// or -> <model> <threads> <gpu|cpu> [scnet|lead]`. Runs the worker
/// and returns its exit code.
pub fn main(args: &[String]) -> i32 {
    let (runtime, plugin, model, threads, device, kind) = match args {
        [r, p, m, t, d] => (r, p, m, t, d, ModelKind::Scnet),
        [r, p, m, t, d, k] if k == "lead" => (r, p, m, t, d, ModelKind::Lead),
        [r, p, m, t, d, k] if k == "scnet" => (r, p, m, t, d, ModelKind::Scnet),
        _ => {
            eprintln!("karaoke worker: bad arguments");
            return 2;
        }
    };
    lower_priority();
    let model = PathBuf::from(model);
    let files = ModelFiles {
        runtime: PathBuf::from(runtime),
        gpu_plugin: (plugin != "-").then(|| PathBuf::from(plugin)),
        lead_model: (kind == ModelKind::Lead).then(|| model.clone()),
        model,
    };
    let threads = threads.parse().unwrap_or(2);
    let loaded = super::model::load(&files, kind, device == "gpu", threads);
    match serve(loaded, std::io::stdin().lock(), std::io::stdout().lock()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("karaoke worker: {e}");
            1
        }
    }
}

/// Separation is background work: never compete with playback or the UI.
fn lower_priority() {
    #[cfg(unix)]
    // SAFETY: plain syscall on this process with integer arguments.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
}

/// Kills the child when a request takes longer than its deadline.
struct Watchdog {
    child: Mutex<Child>,
    deadline: Mutex<Option<Instant>>,
    closed: AtomicBool,
}

impl Watchdog {
    fn arm(&self, after: Option<Duration>) {
        if let Ok(mut d) = self.deadline.lock() {
            *d = after.map(|a| Instant::now() + a);
        }
    }

    fn kill(&self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// The model in a worker process, as a [`Separator`]. Dropping it
/// ends the process.
pub struct WorkerSeparator {
    to: Box<dyn Write + Send>,
    from: Box<dyn Read + Send>,
    device: &'static str,
    watchdog: Option<Arc<Watchdog>>,
    /// The model takes the raw mix (the lead vocal model).
    raw: bool,
}

impl WorkerSeparator {
    /// Start `exe` as a worker over `files`.
    pub fn spawn(
        exe: &Path,
        files: &ModelFiles,
        kind: ModelKind,
        gpu: bool,
        threads: usize,
    ) -> Result<Self, String> {
        let path = |p: &Path| p.to_string_lossy().into_owned();
        let model = match kind {
            ModelKind::Scnet => files.model.as_path(),
            ModelKind::Lead => files
                .lead_model
                .as_deref()
                .ok_or("the lead vocal model is not downloaded")?,
        };
        let mut child = Command::new(exe)
            .arg(WORKER_FLAG)
            .arg(path(&files.runtime))
            // On the CPU the GPU plugin is not even loaded.
            .arg(
                files
                    .gpu_plugin
                    .as_deref()
                    .filter(|_| gpu)
                    .map_or("-".into(), path),
            )
            .arg(path(model))
            .arg(threads.to_string())
            .arg(if gpu { "gpu" } else { "cpu" })
            .arg(kind.arg())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("karaoke engine failed to start: {e}"))?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("karaoke engine failed to start".into());
        };
        let watchdog = Arc::new(Watchdog {
            child: Mutex::new(child),
            deadline: Mutex::new(None),
            closed: AtomicBool::new(false),
        });
        let watch = Arc::downgrade(&watchdog);
        let _ = std::thread::Builder::new()
            .name("yutu-karaoke-watchdog".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_millis(500));
                let Some(w) = watch.upgrade() else { return };
                if w.closed.load(Ordering::Relaxed) {
                    return;
                }
                let due = w
                    .deadline
                    .lock()
                    .ok()
                    .and_then(|d| *d)
                    .is_some_and(|d| Instant::now() > d);
                if due {
                    eprintln!("karaoke: the engine stopped answering, restarting it");
                    w.kill();
                    return;
                }
            });
        let mut w = Self::over(Box::new(to), Box::new(BufReader::new(from)), Some(watchdog))?;
        w.raw = kind == ModelKind::Lead;
        Ok(w)
    }

    /// A worker over any pipes (tests run [`serve`] in a thread).
    fn over(
        to: Box<dyn Write + Send>,
        mut from: Box<dyn Read + Send>,
        watchdog: Option<Arc<Watchdog>>,
    ) -> Result<Self, String> {
        if let Some(w) = &watchdog {
            w.arm(Some(LOAD_HANG));
        }
        let hello = (|| -> std::io::Result<Result<&'static str, String>> {
            let mut tag = [0u8; 1];
            from.read_exact(&mut tag)?;
            if tag[0] == 0 {
                return Ok(Err(get_error(&mut from)?));
            }
            from.read_exact(&mut tag)?;
            Ok(Ok(if tag[0] == 1 { "GPU" } else { "CPU" }))
        })();
        if let Some(w) = &watchdog {
            w.arm(None);
        }
        let fail = |msg: String| {
            if let Some(w) = &watchdog {
                w.closed.store(true, Ordering::Relaxed);
                w.kill();
            }
            Err(msg)
        };
        match hello {
            Ok(Ok(device)) => Ok(Self {
                to,
                from,
                device,
                watchdog,
                raw: false,
            }),
            Ok(Err(e)) => fail(e),
            Err(e) => fail(format!("karaoke engine failed to start: {e}")),
        }
    }

    fn exchange(&mut self, left: &[f32], right: &[f32]) -> std::io::Result<Vocals> {
        let n = left.len().min(right.len());
        let mut msg = Vec::with_capacity(4 + n * 8);
        msg.extend_from_slice(&(n as u32).to_le_bytes());
        put_samples(&mut msg, &left[..n])?;
        put_samples(&mut msg, &right[..n])?;
        self.to.write_all(&msg)?;
        self.to.flush()?;
        let mut tag = [0u8; 1];
        self.from.read_exact(&mut tag)?;
        if tag[0] == 0 {
            return Ok(Err(get_error(&mut self.from)?));
        }
        let n = get_u32(&mut self.from)? as usize;
        if n > MAX_SAMPLES {
            return Err(std::io::Error::other("bad reply"));
        }
        let l = get_samples(&mut self.from, n)?;
        let r = get_samples(&mut self.from, n)?;
        Ok(Ok((l, r)))
    }
}

impl Separator for WorkerSeparator {
    fn vocals(&mut self, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
        if let Some(w) = &self.watchdog {
            w.arm(Some(HANG));
        }
        let result = self.exchange(left, right);
        if let Some(w) = &self.watchdog {
            w.arm(None);
        }
        result.unwrap_or_else(|e| Err(format!("karaoke engine stopped: {e}")))
    }

    fn device(&self) -> &'static str {
        self.device
    }

    fn wants_raw(&self) -> bool {
        self.raw
    }
}

impl Drop for WorkerSeparator {
    fn drop(&mut self) {
        if let Some(w) = &self.watchdog {
            w.closed.store(true, Ordering::Relaxed);
            w.kill();
        }
    }
}

/// The program to start as the worker: the app itself, or
/// `YUTU_KARAOKE_WORKER_EXE`.
#[must_use]
pub fn worker_exe() -> Option<PathBuf> {
    std::env::var_os("YUTU_KARAOKE_WORKER_EXE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Half;
    impl Separator for Half {
        fn vocals(&mut self, l: &[f32], r: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
            if l.first() == Some(&-1.0) {
                return Err("bad window".into());
            }
            Ok((
                l.iter().map(|x| x * 0.5).collect(),
                r.iter().map(|x| x * 0.25).collect(),
            ))
        }
        fn device(&self) -> &'static str {
            "GPU"
        }
    }

    fn connect(model: Result<Box<dyn Separator>, String>) -> Result<WorkerSeparator, String> {
        let (req_r, req_w) = std::io::pipe().unwrap();
        let (resp_r, resp_w) = std::io::pipe().unwrap();
        std::thread::spawn(move || serve(model, req_r, resp_w));
        WorkerSeparator::over(Box::new(req_w), Box::new(resp_r), None)
    }

    #[test]
    fn windows_go_through_the_worker_and_back() {
        let mut w = connect(Ok(Box::new(Half))).unwrap();
        assert_eq!(w.device(), "GPU");
        let l: Vec<f32> = (0..5000).map(|i| i as f32).collect();
        let r = vec![2.0; 5000];
        let (vl, vr) = w.vocals(&l, &r).unwrap();
        assert_eq!(vl[4000], 2000.0);
        assert_eq!(vr[10], 0.5);
        // A model error is reported and the worker keeps serving.
        assert_eq!(w.vocals(&[-1.0], &[0.0]), Err("bad window".into()));
        assert_eq!(w.vocals(&[4.0], &[4.0]).unwrap(), (vec![2.0], vec![1.0]));
    }

    #[test]
    fn a_model_that_cannot_load_says_why() {
        assert_eq!(
            connect(Err("no runtime".into())).err(),
            Some("no runtime".into())
        );
    }

    #[test]
    fn a_missing_worker_program_fails_cleanly() {
        let files = ModelFiles {
            runtime: "x".into(),
            gpu_plugin: None,
            model: "y".into(),
            lead_model: None,
        };
        assert!(WorkerSeparator::spawn(
            Path::new("/nonexistent/yutu"),
            &files,
            ModelKind::Scnet,
            false,
            2
        )
        .is_err());
    }
}
