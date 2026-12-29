//! Karaoke engine files: the ONNX Runtime library, its WebGPU plugin
//! and the SCNet vocal separation model, downloaded once on first use;
//! the lead vocal model (KARA_2) only once "Lead vocal only" is picked.
//!
//! Nothing here ships with the app: the runtime is about 35 MB and the
//! karaoke option is opt-in, so the files come from their upstream
//! homes (Microsoft's PyPI wheels, the model's Hugging Face repo) at
//! pinned versions, and every download is checked against a pinned
//! SHA-256 before anything unpacks. Files land in the app's `karaoke`
//! data folder (the `base` callers pass),
//! one folder per pinned version, each renamed into place only when
//! complete (a crash never leaves a half install that looks done).
//!
//! The paths go to `yutu-player`, which loads the runtime with
//! `dlopen` only while karaoke is on: the app never links it.

use std::path::{Path, PathBuf};

/// One file to fetch: a Python wheel (a zip) whose listed members are
/// unpacked, or a file kept as-is.
#[derive(Debug, Clone, Copy)]
pub struct KaraokeAsset {
    /// Install folder under the karaoke dir; names the pinned version.
    pub dir: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    /// Download size in bytes (progress totals before headers arrive).
    pub size: u64,
    /// `(member in the wheel, file name in `dir`)`; empty: the download
    /// itself is the file, saved as [`KaraokeAsset::file`].
    pub members: &'static [(&'static str, &'static str)],
    /// The file callers load from `dir`.
    pub file: &'static str,
}

/// The three files one platform needs. `gpu` is optional: without it
/// (or when the GPU path fails at run time) separation runs on the CPU.
#[derive(Debug, Clone, Copy)]
pub struct KaraokeBundle {
    pub runtime: KaraokeAsset,
    pub gpu: Option<KaraokeAsset>,
    pub model: KaraokeAsset,
}

/// Installed file paths, ready to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KaraokeFiles {
    pub runtime: PathBuf,
    pub gpu_plugin: Option<PathBuf>,
    pub model: PathBuf,
    /// The lead vocal model, once downloaded.
    pub lead_model: Option<PathBuf>,
}

/// UVR MDX-Net Karaoke 2 ("KARA_2"): the music with the backing
/// vocals, so the lead vocal can be lowered alone. From the UVR
/// project's public model release (the file every UVR front end uses).
pub const LEAD_MODEL: KaraokeAsset = KaraokeAsset {
    dir: "kara2-bf32e151",
    url: "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR_MDXNET_KARA_2.onnx",
    sha256: "bf32e15105a09c0f7dddd2b67346146334d6f3ecb399ed7638eba2ab07cbf5f4",
    size: 52_786_726,
    members: &[],
    file: "UVR_MDXNET_KARA_2.onnx",
};

/// SCNet (Tong et al., 2024), int8 ONNX export by audiojs, MIT weights.
/// Pinned to a Hugging Face commit so the bytes never change under us.
pub const MODEL: KaraokeAsset = KaraokeAsset {
    dir: "scnet-e71bcdb4",
    url: "https://huggingface.co/audiojs/scnet/resolve/e71bcdb42bce1d62b7fae25ba90fcbcf90f73f46/scnet.int8.onnx",
    sha256: "98228931494151762a1c4ab1ec7899a894b1f81fd4a509921a9d2f9bacc50845",
    size: 12_900_277,
    members: &[],
    file: "scnet.int8.onnx",
};

const ORT_DIR: &str = "onnxruntime-1.32.0";
const WEBGPU_DIR: &str = "onnxruntime-webgpu-0.6.0";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const BUNDLE: Option<KaraokeBundle> = Some(KaraokeBundle {
    runtime: KaraokeAsset {
        dir: ORT_DIR,
        url: "https://files.pythonhosted.org/packages/a3/81/55845186c20cba59f614991f4065dea148e48eeb9749893768c85ce64327/onnxruntime-1.32.0-cp312-cp312-manylinux_2_28_x86_64.whl",
        sha256: "99e1074c4b2197accd5073052a465361be17b89c093b8ffb6e6bd8f986c52df8",
        size: 27_780_211,
        members: &[("onnxruntime/capi/libonnxruntime.so.1.32.0", "libonnxruntime.so")],
        file: "libonnxruntime.so",
    },
    gpu: Some(KaraokeAsset {
        dir: WEBGPU_DIR,
        url: "https://files.pythonhosted.org/packages/98/57/656e7b4071d754674fc9f749bcd9dc0229efc685b084ca71932a34d7cad4/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_x86_64.whl",
        sha256: "791d991f2779ae23cdd273d4689413e798080cfa4b736012ec53da8cd14a7c79",
        size: 7_244_584,
        members: &[(
            "onnxruntime_ep_webgpu/libonnxruntime_providers_webgpu.so",
            "libonnxruntime_providers_webgpu.so",
        )],
        file: "libonnxruntime_providers_webgpu.so",
    }),
    model: MODEL,
});

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const BUNDLE: Option<KaraokeBundle> = Some(KaraokeBundle {
    runtime: KaraokeAsset {
        dir: ORT_DIR,
        url: "https://files.pythonhosted.org/packages/4a/8f/1e43fb994513c7c7a9c6965272ef89d963c1bd4080993a6267bf913701d1/onnxruntime-1.32.0-cp312-cp312-manylinux_2_28_aarch64.whl",
        sha256: "e36c187006e7a7c8b8d6d57f1a209dd63f52430dca6c282b177718ad6b841054",
        size: 23_196_724,
        members: &[("onnxruntime/capi/libonnxruntime.so.1.32.0", "libonnxruntime.so")],
        file: "libonnxruntime.so",
    },
    gpu: Some(KaraokeAsset {
        dir: WEBGPU_DIR,
        url: "https://files.pythonhosted.org/packages/0b/03/9386f307447c5805774f8a870bd1eb0e853db0848a3213d419e17f6f113c/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_aarch64.whl",
        sha256: "974d8d2cdc280bdb962ef19a306e5bd98ed17bfdfd40c8f540010fb48283740a",
        size: 6_404_194,
        members: &[(
            "onnxruntime_ep_webgpu/libonnxruntime_providers_webgpu.so",
            "libonnxruntime_providers_webgpu.so",
        )],
        file: "libonnxruntime_providers_webgpu.so",
    }),
    model: MODEL,
});

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const BUNDLE: Option<KaraokeBundle> = Some(KaraokeBundle {
    runtime: KaraokeAsset {
        dir: ORT_DIR,
        url: "https://files.pythonhosted.org/packages/6f/a4/480cd367bc135dd9951c89d461cc6af6be9302cd2ce91e231f6cb0e7ee1b/onnxruntime-1.32.0-cp312-cp312-macosx_14_0_arm64.whl",
        sha256: "d52510bbbcc880c13b826f7d75cdf33ac5cf0bb864d960000fc29ce73f0cb83e",
        size: 22_519_308,
        members: &[(
            "onnxruntime/capi/libonnxruntime.1.32.0.dylib",
            "libonnxruntime.dylib",
        )],
        file: "libonnxruntime.dylib",
    },
    gpu: Some(KaraokeAsset {
        dir: WEBGPU_DIR,
        url: "https://files.pythonhosted.org/packages/b7/36/87398c782af00f7f49efbff0b2e17f650b22788939e9b440a3e576ff73db/onnxruntime_ep_webgpu-0.6.0-py3-none-macosx_14_0_universal2.whl",
        sha256: "a4cb7f57f74dcebf6b420413dbc6c7624fa8153ff546dbff2a21109935274cc5",
        size: 5_069_045,
        members: &[(
            "onnxruntime_ep_webgpu/libonnxruntime_providers_webgpu.dylib",
            "libonnxruntime_providers_webgpu.dylib",
        )],
        file: "libonnxruntime_providers_webgpu.dylib",
    }),
    model: MODEL,
});

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const BUNDLE: Option<KaraokeBundle> = Some(KaraokeBundle {
    runtime: KaraokeAsset {
        dir: ORT_DIR,
        url: "https://files.pythonhosted.org/packages/a9/3e/27039badc39a1b01628b6b40b1ff1bf4a886e6dfb2f311c483606b7c86f7/onnxruntime-1.32.0-cp312-cp312-win_amd64.whl",
        sha256: "efe7456952c243a05a53d5b8732953625144642c2f3989094277f6217f0c0c40",
        size: 16_698_767,
        members: &[("onnxruntime/capi/onnxruntime.dll", "onnxruntime.dll")],
        file: "onnxruntime.dll",
    },
    // The Windows plugin loads its DirectX shader compiler and D3D12
    // runtime from beside itself.
    gpu: Some(KaraokeAsset {
        dir: WEBGPU_DIR,
        url: "https://files.pythonhosted.org/packages/0e/12/25312b2220bdf969a6cdc937e0faad9d6456cadbd602e88bced36f1011af/onnxruntime_ep_webgpu-0.6.0-py3-none-win_amd64.whl",
        sha256: "00853e242f74f4b9072e1620bce9222547c2f988265eb674b5749680c8d62fb9",
        size: 18_122_790,
        members: &[
            (
                "onnxruntime_ep_webgpu/onnxruntime_providers_webgpu.dll",
                "onnxruntime_providers_webgpu.dll",
            ),
            ("onnxruntime_ep_webgpu/dxcompiler.dll", "dxcompiler.dll"),
            (
                "onnxruntime_ep_webgpu/D3D12/D3D12Core.dll",
                "D3D12/D3D12Core.dll",
            ),
            (
                "onnxruntime_ep_webgpu/D3D12/d3d12SDKLayers.dll",
                "D3D12/d3d12SDKLayers.dll",
            ),
        ],
        file: "onnxruntime_providers_webgpu.dll",
    }),
    model: MODEL,
});

#[cfg(not(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
)))]
const BUNDLE: Option<KaraokeBundle> = None;

/// This machine's files, `None` where ONNX Runtime ships no build
/// (Intel Macs, 32-bit systems): karaoke is unavailable there.
#[must_use]
pub fn bundle() -> Option<KaraokeBundle> {
    BUNDLE
}

/// Marker written last into a finished install folder.
const DONE: &str = ".done";

fn installed(base: &Path, asset: &KaraokeAsset) -> Option<PathBuf> {
    let dir = base.join(asset.dir);
    let file = dir.join(asset.file);
    (dir.join(DONE).is_file() && file.is_file()).then_some(file)
}

/// The installed files when every one is in place (no network); the
/// lead vocal model is included when it was downloaded.
#[must_use]
pub fn ready_files(base: &Path) -> Option<KaraokeFiles> {
    ready_files_for(base, &bundle()?)
}

/// [`ready_files`], and with the lead vocal model when `lead` asks for
/// it (`None` until it is downloaded too).
#[must_use]
pub fn ready_files_with(base: &Path, lead: bool) -> Option<KaraokeFiles> {
    ready_files(base).filter(|f| !lead || f.lead_model.is_some())
}

fn ready_files_for(base: &Path, b: &KaraokeBundle) -> Option<KaraokeFiles> {
    let runtime = installed(base, &b.runtime)?;
    let model = installed(base, &b.model)?;
    let gpu_plugin = match &b.gpu {
        Some(g) => Some(installed(base, g)?),
        None => None,
    };
    Some(KaraokeFiles {
        runtime,
        gpu_plugin,
        model,
        lead_model: installed(base, &LEAD_MODEL),
    })
}

/// Total download size of what is still missing (0 when ready), with
/// the lead vocal model when `lead`.
#[must_use]
pub fn missing_bytes(base: &Path, lead: bool) -> u64 {
    let Some(b) = bundle() else { return 0 };
    wanted(&b, lead)
        .filter(|a| installed(base, a).is_none())
        .map(|a| a.size)
        .sum()
}

/// What to download: the bundle, and the lead vocal model when `lead`.
fn wanted(b: &KaraokeBundle, lead: bool) -> impl Iterator<Item = &KaraokeAsset> {
    assets(b).chain(lead.then_some(&LEAD_MODEL))
}

fn assets(b: &KaraokeBundle) -> impl Iterator<Item = &KaraokeAsset> {
    [Some(&b.runtime), b.gpu.as_ref(), Some(&b.model)]
        .into_iter()
        .flatten()
}

/// Download, verify and unpack whatever is missing, reporting
/// `(downloaded, total)` bytes across all files. Returns the paths.
#[cfg(feature = "karaoke")]
pub async fn ensure_files(
    base: PathBuf,
    lead: bool,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<KaraokeFiles, String> {
    let b = bundle().ok_or("karaoke is not available on this system")?;
    if let Some(files) = ready_files_with(&base, lead) {
        return Ok(files);
    }
    std::fs::create_dir_all(&base).map_err(|e| format!("karaoke setup failed: {e}"))?;
    let missing: Vec<KaraokeAsset> = wanted(&b, lead)
        .filter(|a| installed(&base, a).is_none())
        .copied()
        .collect();
    let total: u64 = missing.iter().map(|a| a.size).sum();
    let client = crate::net::client_builder()
        .user_agent(concat!("yutu-mux/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(900))
        .build()
        .map_err(|e| format!("karaoke download failed: {e}"))?;
    let mut done: u64 = 0;
    for asset in missing {
        let part = base.join(format!("{}.part", asset.dir));
        let result = download(&client, &asset, &part, &|n| on_progress(done + n, total)).await;
        let result = match result {
            Ok(()) => {
                let base = base.clone();
                let part2 = part.clone();
                tokio::task::spawn_blocking(move || install(&part2, &base, &asset))
                    .await
                    .map_err(|e| format!("karaoke setup failed: {e}"))
                    .and_then(|r| r)
            }
            Err(e) => Err(e),
        };
        let _ = std::fs::remove_file(&part);
        result?;
        done += asset.size;
        on_progress(done, total);
    }
    remove_stale(&base, &b);
    ready_files_with(&base, lead).ok_or_else(|| "karaoke setup failed: files missing".into())
}

/// Stream one download to `part`, hashing as it goes; a wrong hash
/// fails before anything unpacks.
#[cfg(feature = "karaoke")]
async fn download(
    client: &reqwest::Client,
    asset: &KaraokeAsset,
    part: &Path,
    on_progress: &(dyn Fn(u64) + Send + Sync),
) -> Result<(), String> {
    use sha2::Digest as _;
    use std::io::Write as _;
    let err = |e: &dyn std::fmt::Display| format!("karaoke download failed: {e}");
    let mut response = client
        .get(asset.url)
        .send()
        .await
        .map_err(|e| err(&e))?
        .error_for_status()
        .map_err(|e| err(&e))?;
    let mut file = std::fs::File::create(part).map_err(|e| err(&e))?;
    let mut hasher = sha2::Sha256::new();
    let mut got: u64 = 0;
    while let Some(chunk) = response.chunk().await.map_err(|e| err(&e))? {
        got += chunk.len() as u64;
        // A host serving more than the pinned size is not our file.
        if got > asset.size {
            return Err("karaoke download failed: unexpected size".into());
        }
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| err(&e))?;
        on_progress(got);
    }
    file.sync_all().map_err(|e| err(&e))?;
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hex != asset.sha256 {
        return Err("karaoke download checksum mismatch: refusing to install".into());
    }
    Ok(())
}

/// Unpack a verified download into its version folder (temp folder,
/// renamed into place last).
pub fn install(part: &Path, base: &Path, asset: &KaraokeAsset) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("karaoke setup failed: {e}");
    let tmp = base.join(format!("{}.tmp", asset.dir));
    let _ = std::fs::remove_dir_all(&tmp);
    let result = (|| {
        std::fs::create_dir_all(&tmp).map_err(|e| err(&e))?;
        if asset.members.is_empty() {
            std::fs::copy(part, tmp.join(asset.file)).map_err(|e| err(&e))?;
        } else {
            let file = std::fs::File::open(part).map_err(|e| err(&e))?;
            let mut archive = zip::ZipArchive::new(file).map_err(|e| err(&e))?;
            for (member, dest) in asset.members {
                let mut entry = archive.by_name(member).map_err(|e| err(&e))?;
                let out_path = tmp.join(dest);
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| err(&e))?;
                }
                let mut out = std::fs::File::create(&out_path).map_err(|e| err(&e))?;
                std::io::copy(&mut entry, &mut out).map_err(|e| err(&e))?;
            }
        }
        std::fs::write(tmp.join(DONE), b"").map_err(|e| err(&e))?;
        let done = base.join(asset.dir);
        let _ = std::fs::remove_dir_all(&done);
        std::fs::rename(&tmp, &done).map_err(|e| err(&e))
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result
}

#[cfg_attr(not(feature = "karaoke"), allow(dead_code))]
/// Earlier versions' folders are dead weight once the pinned ones are
/// in place (the separation cache folder stays).
fn remove_stale(base: &Path, b: &KaraokeBundle) {
    let keep: Vec<&str> = wanted(b, true).map(|a| a.dir).collect();
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.path().is_dir()
            && name != CACHE_DIR
            && name != WORK_DIR
            && !keep.contains(&name.as_str())
        {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Separated vocals cache folder under the karaoke dir.
pub const CACHE_DIR: &str = "cache";
/// Folder for the playing songs' decoded audio and vocals (removed as
/// each song is done).
pub const WORK_DIR: &str = "work";

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("yutu-karaoke-assets-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wheel_with(members: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            for (name, data) in members {
                w.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn wheel_members_unpack_into_a_finished_folder() {
        let base = temp_base("wheel");
        let asset = KaraokeAsset {
            dir: "rt-1",
            url: "",
            sha256: "",
            size: 0,
            members: &[
                ("pkg/capi/lib.so.1", "lib.so"),
                ("pkg/sub/x.dll", "sub/x.dll"),
            ],
            file: "lib.so",
        };
        let part = base.join("rt.part");
        std::fs::write(
            &part,
            wheel_with(&[
                ("pkg/capi/lib.so.1", b"runtime"),
                ("pkg/sub/x.dll", b"x"),
                ("pkg/other.py", b"skip"),
            ]),
        )
        .unwrap();
        install(&part, &base, &asset).unwrap();
        assert_eq!(installed(&base, &asset), Some(base.join("rt-1/lib.so")));
        assert_eq!(std::fs::read(base.join("rt-1/lib.so")).unwrap(), b"runtime");
        assert!(base.join("rt-1/sub/x.dll").is_file());
        assert!(!base.join("rt-1/other.py").exists());
        assert!(!base.join("rt-1.tmp").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_wheel_missing_a_member_never_looks_installed() {
        let base = temp_base("missing");
        let asset = KaraokeAsset {
            dir: "rt-1",
            url: "",
            sha256: "",
            size: 0,
            members: &[("pkg/capi/lib.so.1", "lib.so")],
            file: "lib.so",
        };
        let part = base.join("rt.part");
        std::fs::write(&part, wheel_with(&[("pkg/other.py", b"x")])).unwrap();
        assert!(install(&part, &base, &asset).is_err());
        assert_eq!(installed(&base, &asset), None);
        assert!(!base.join("rt-1.tmp").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn plain_files_install_as_named() {
        let base = temp_base("plain");
        let part = base.join("m.part");
        std::fs::write(&part, b"model").unwrap();
        install(&part, &base, &MODEL).unwrap();
        assert_eq!(
            installed(&base, &MODEL),
            Some(base.join(MODEL.dir).join(MODEL.file))
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn stale_versions_go_but_the_cache_stays() {
        let base = temp_base("stale");
        for d in ["onnxruntime-1.0.0", CACHE_DIR, WORK_DIR, ORT_DIR] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let b = KaraokeBundle {
            runtime: KaraokeAsset {
                dir: ORT_DIR,
                url: "",
                sha256: "",
                size: 0,
                members: &[],
                file: "x",
            },
            gpu: None,
            model: MODEL,
        };
        remove_stale(&base, &b);
        assert!(!base.join("onnxruntime-1.0.0").exists());
        assert!(base.join(CACHE_DIR).is_dir());
        assert!(base.join(WORK_DIR).is_dir());
        assert!(base.join(ORT_DIR).is_dir());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn pinned_hashes_are_sha256_hex() {
        let b = bundle();
        for a in b.iter().flat_map(assets).chain([&MODEL, &LEAD_MODEL]) {
            assert_eq!(a.sha256.len(), 64, "{}", a.url);
            assert!(a.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(a.url.starts_with("https://"));
            assert!(a.size > 1_000_000);
        }
    }

    /// Live: downloads about 50 MB into a temp folder and checks every
    /// pinned hash still matches upstream.
    #[cfg(feature = "karaoke")]
    #[tokio::test]
    #[ignore = "network: downloads the karaoke engine files"]
    async fn live_karaoke_files_download_and_verify() {
        let base = temp_base("live");
        let files = ensure_files(base.clone(), true, &|_, _| {}).await.unwrap();
        assert!(files.runtime.is_file());
        assert!(files.model.is_file());
        assert!(files.lead_model.is_some_and(|p| p.is_file()));
        let _ = std::fs::remove_dir_all(&base);
    }
}
