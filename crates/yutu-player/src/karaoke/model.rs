//! The separation models on ONNX Runtime (SCNet for all vocals, KARA_2
//! for the lead vocal, `mdx.rs`): the GPU through the WebGPU plugin
//! first, the CPU when there is no usable GPU.
//!
//! ONNX Runtime is loaded with `dlopen` from the downloaded files, and
//! only in the karaoke worker process (`worker.rs`): the app itself
//! never maps the runtime, so its memory goes back to the system the
//! moment the worker exits.

use super::dsp::{Spectrum, BINS, FRAMES, PADDED, SPEC_LEN};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A window's separated vocals (left, right), or why it failed.
pub type Vocals = Result<(Vec<f32>, Vec<f32>), String>;

/// Separates one window: [`PADDED`] normalized samples per channel in,
/// the vocals (same length and scale) out. Tests plug in fakes.
pub trait Separator: Send {
    fn vocals(&mut self, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String>;
    /// "GPU" or "CPU", for the log.
    fn device(&self) -> &'static str;
    /// Takes the raw mix instead of normalized samples (and returns
    /// raw vocals): the lead vocal model.
    fn wants_raw(&self) -> bool {
        false
    }
}

/// Which model a worker runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    /// SCNet: all vocals.
    Scnet,
    /// KARA_2: the lead vocal only.
    Lead,
}

impl ModelKind {
    #[must_use]
    pub fn arg(self) -> &'static str {
        match self {
            Self::Scnet => "scnet",
            Self::Lead => "lead",
        }
    }
}

/// Load `kind`'s model from `path`, on the GPU when `prefer_gpu` and
/// the plugin found one, else on `cpu_threads` CPU threads.
pub fn load(
    files: &ModelFiles,
    kind: ModelKind,
    prefer_gpu: bool,
    cpu_threads: usize,
) -> Result<Box<dyn Separator>, String> {
    match kind {
        ModelKind::Scnet => {
            ScnetModel::load(files, prefer_gpu, cpu_threads).map(|m| Box::new(m) as _)
        }
        ModelKind::Lead => {
            let path = files
                .lead_model
                .as_deref()
                .ok_or("the lead vocal model is not downloaded")?;
            let (session, device) = open_session(files, path, prefer_gpu, cpu_threads)?;
            Ok(Box::new(MdxModel {
                session,
                device,
                spectrum: super::mdx::MdxSpectrum::new(),
            }))
        }
    }
}

/// Engine files, as installed by `yutu_core::karaoke_assets`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFiles {
    pub runtime: PathBuf,
    pub gpu_plugin: Option<PathBuf>,
    pub model: PathBuf,
    /// The lead vocal model, once downloaded.
    pub lead_model: Option<PathBuf>,
}

/// Process-wide ONNX Runtime environment (once per process), keyed by
/// whether the GPU plugin registered.
struct Runtime {
    env: ort::environment::Environment,
    gpu: bool,
}

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

fn runtime(files: &ModelFiles) -> Result<&'static Runtime, String> {
    RUNTIME
        .get_or_init(|| {
            let env = ort::init_from(&files.runtime)
                .map_err(|e| format!("karaoke engine failed to load: {e}"))?
                .with_name("yutu-karaoke")
                .build()
                .map_err(|e| format!("karaoke engine failed to start: {e}"))?;
            let gpu = files
                .gpu_plugin
                .as_deref()
                .is_some_and(|p| env.register_ep_library("webgpu", p).is_ok());
            Ok(Runtime { env, gpu })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// SCNet's stems (drums, bass, other, vocals): vocals are the last.
const VOCALS_STEM: usize = 3;

/// The model session.
pub struct ScnetModel {
    session: ort::session::Session,
    device: &'static str,
    spectrum: Spectrum,
}

impl ScnetModel {
    /// Load the model, on the GPU when `prefer_gpu` and the plugin found
    /// one, else on `cpu_threads` CPU threads.
    pub fn load(files: &ModelFiles, prefer_gpu: bool, cpu_threads: usize) -> Result<Self, String> {
        let (session, device) = open_session(files, &files.model, prefer_gpu, cpu_threads)?;
        Ok(Self {
            session,
            device,
            spectrum: Spectrum::new(),
        })
    }
}

/// A session over `model`: the GPU first when asked and found.
fn open_session(
    files: &ModelFiles,
    model: &Path,
    prefer_gpu: bool,
    cpu_threads: usize,
) -> Result<(ort::session::Session, &'static str), String> {
    let rt = runtime(files)?;
    if prefer_gpu && rt.gpu {
        match build(&rt.env, model, true, cpu_threads) {
            Ok(s) => return Ok((s, "GPU")),
            Err(e) => eprintln!("karaoke: GPU unavailable, using the CPU ({e})"),
        }
    }
    build(&rt.env, model, false, cpu_threads).map(|s| (s, "CPU"))
}

fn build(
    env: &ort::environment::Environment,
    model: &Path,
    gpu: bool,
    threads: usize,
) -> Result<ort::session::Session, String> {
    use ort::memory::DeviceType;
    use ort::session::builder::GraphOptimizationLevel;
    let err = |e: ort::Error| format!("karaoke model failed to load: {e}");
    // No graph optimization: folding SCNet's constants takes
    // gigabytes of RAM for no measurable speedup.
    let mut b = ort::session::Session::builder(env)
        .map_err(err)?
        .with_optimization_level(GraphOptimizationLevel::Disable)
        .map_err(|e| err(e.into()))?
        .with_intra_threads(threads.max(1))
        .map_err(|e| err(e.into()))?;
    if gpu {
        let devices: Vec<_> = env
            .devices()
            .filter(|d| {
                d.ep().is_ok_and(|e| e.contains("WebGpu"))
                    && d.hardware_device().ty() == DeviceType::GPU
            })
            .collect();
        if devices.is_empty() {
            return Err("no GPU found".into());
        }
        b = b.with_devices(devices, None).map_err(|e| err(e.into()))?;
    } else {
        // No arena, no memory pattern: buffers go back as each run
        // ends instead of the peak staying reserved (2.2 GB peak
        // down to 1.3 GB on 4 threads, 7% slower).
        b = b
            .with_memory_pattern(false)
            .map_err(|e| err(e.into()))?
            .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
            .map_err(|e| err(e.into()))?;
    }
    b.commit_from_file(model).map_err(err)
}

/// The lead vocal model session (`mdx.rs`).
pub struct MdxModel {
    session: ort::session::Session,
    device: &'static str,
    spectrum: super::mdx::MdxSpectrum,
}

impl Separator for MdxModel {
    fn vocals(&mut self, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
        use super::mdx::{DIM_F, DIM_T};
        let session = &mut self.session;
        super::mdx::lead_vocals(&mut self.spectrum, left, right, &mut |spec| {
            let err = |e: ort::Error| format!("karaoke separation failed: {e}");
            let x =
                ort::value::Tensor::from_array(([1usize, 4, DIM_F, DIM_T], spec)).map_err(err)?;
            let out = session.run(ort::inputs!["input" => x]).map_err(err)?;
            let (_, y) = out["output"].try_extract_tensor::<f32>().map_err(err)?;
            Ok(y.to_vec())
        })
    }

    fn device(&self) -> &'static str {
        self.device
    }

    fn wants_raw(&self) -> bool {
        true
    }
}

impl Separator for ScnetModel {
    fn vocals(&mut self, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
        if left.len() != PADDED || right.len() != PADDED {
            return Err("karaoke separation failed: wrong window size".into());
        }
        let err = |e: ort::Error| format!("karaoke separation failed: {e}");
        let mut spec = vec![0.0f32; SPEC_LEN];
        self.spectrum.forward(left, right, &mut spec);
        let x = ort::value::Tensor::from_array(([1usize, 4, BINS, FRAMES], spec)).map_err(err)?;
        let out = self
            .session
            .run(ort::inputs!["mix_spec" => x])
            .map_err(err)?;
        let (_, y) = out["stems_spec"].try_extract_tensor::<f32>().map_err(err)?;
        let start = VOCALS_STEM * SPEC_LEN;
        let v = y
            .get(start..start + SPEC_LEN)
            .ok_or("karaoke separation failed: short output")?;
        let plane = BINS * FRAMES;
        let mut l = vec![0.0f32; PADDED];
        let mut r = vec![0.0f32; PADDED];
        self.spectrum
            .inverse(&v[..plane], &v[plane..2 * plane], &mut l);
        self.spectrum
            .inverse(&v[2 * plane..3 * plane], &v[3 * plane..], &mut r);
        Ok((l, r))
    }

    fn device(&self) -> &'static str {
        self.device
    }
}
