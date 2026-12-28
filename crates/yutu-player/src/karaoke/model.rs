//! The SCNet model on ONNX Runtime: the GPU through the WebGPU plugin
//! first, the CPU when there is no usable GPU.
//!
//! ONNX Runtime is loaded with `dlopen` from the downloaded files the
//! first time karaoke starts; the library stays loaded (ONNX Runtime
//! allows one environment per process), while the model session, the
//! part that holds real memory, is dropped whenever karaoke turns off.

use super::dsp::{BINS, FRAMES, SPEC_LEN};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Turns one window's mixture spectrogram into its vocals spectrogram
/// (both [`SPEC_LEN`] values, the same layout). Tests plug in fakes.
pub trait Separator: Send {
    fn vocals(&mut self, mix_spec: Vec<f32>) -> Result<Vec<f32>, String>;
    /// "GPU" or "CPU", for the log.
    fn device(&self) -> &'static str;
}

/// Engine files, as installed by `yutu_core::karaoke_assets`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFiles {
    pub runtime: PathBuf,
    pub gpu_plugin: Option<PathBuf>,
    pub model: PathBuf,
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
}

impl ScnetModel {
    /// Load the model, on the GPU when `prefer_gpu` and the plugin found
    /// one, else on `cpu_threads` CPU threads.
    pub fn load(files: &ModelFiles, prefer_gpu: bool, cpu_threads: usize) -> Result<Self, String> {
        let rt = runtime(files)?;
        if prefer_gpu && rt.gpu {
            match Self::build(&rt.env, &files.model, true, cpu_threads) {
                Ok(m) => return Ok(m),
                Err(e) => eprintln!("karaoke: GPU unavailable, using the CPU ({e})"),
            }
        }
        Self::build(&rt.env, &files.model, false, cpu_threads)
    }

    fn build(
        env: &ort::environment::Environment,
        model: &Path,
        gpu: bool,
        threads: usize,
    ) -> Result<Self, String> {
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
        }
        let session = b.commit_from_file(model).map_err(err)?;
        Ok(Self {
            session,
            device: if gpu { "GPU" } else { "CPU" },
        })
    }
}

impl Separator for ScnetModel {
    fn vocals(&mut self, mix_spec: Vec<f32>) -> Result<Vec<f32>, String> {
        let err = |e: ort::Error| format!("karaoke separation failed: {e}");
        let x =
            ort::value::Tensor::from_array(([1usize, 4, BINS, FRAMES], mix_spec)).map_err(err)?;
        let out = self
            .session
            .run(ort::inputs!["mix_spec" => x])
            .map_err(err)?;
        let (_, y) = out["stems_spec"].try_extract_tensor::<f32>().map_err(err)?;
        let start = VOCALS_STEM * SPEC_LEN;
        y.get(start..start + SPEC_LEN)
            .map(<[f32]>::to_vec)
            .ok_or_else(|| "karaoke separation failed: short output".into())
    }

    fn device(&self) -> &'static str {
        self.device
    }
}
