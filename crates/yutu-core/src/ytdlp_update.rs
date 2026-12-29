//! The app's own yt-dlp copy, fetched when the installed one falls
//! behind YouTube.
//!
//! Nothing happens until a yt-dlp run fails the way an outdated one does
//! ([`note_failure`]: challenge solver, extractor or format errors).
//! [`run_if_needed`] then looks up the latest official release, and
//! when it is newer than the yt-dlp in use downloads the standalone
//! build into `<data>/ytdlp/`, checks it against the release's
//! `SHA2-256SUMS`, runs it once, and only then puts it in place.
//! [`crate::find_yt_dlp`] picks the newer of this copy and the
//! installed one, which is never touched. Quiet by design: the log is
//! the only place it shows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const FILE_PREFIX: &str = "yt-dlp-";
#[cfg(feature = "update")]
const PART_PREFIX: &str = "part-";
static NEEDED: AtomicBool = AtomicBool::new(false);

/// A yt-dlp run failed with this output: remember it when a newer
/// yt-dlp could be the cure.
pub(crate) fn note_failure(stderr: &str) {
    if looks_outdated(stderr) {
        NEEDED.store(true, Ordering::Relaxed);
    }
}

/// Errors YouTube changes cause in an old yt-dlp. Bot checks, private
/// or removed videos and dead connections are not among them, nor is a
/// missing JavaScript runtime (no yt-dlp version brings one).
fn looks_outdated(stderr: &str) -> bool {
    let s = stderr.to_lowercase();
    if s.contains("no supported javascript runtime") {
        return false;
    }
    [
        "challenge solving failed",
        "signature solving failed",
        "error solving",
        "signature extraction failed",
        "nsig extraction failed",
        "unable to extract",
        "an extractor error has occurred",
        "requested format is not available",
        "page needs to be reloaded",
    ]
    .iter()
    .any(|m| s.contains(m))
}

/// yt-dlp versions are dates (`2026.12.12`, nightlies add a part).
/// Digits and dots only: the version becomes a file name and a URL.
fn valid_version(v: &str) -> bool {
    v.len() <= 24
        && v.split('.').count() >= 3
        && v.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn dir() -> Option<PathBuf> {
    crate::cache_dir().map(|d| d.join("ytdlp"))
}

/// The newest copy in `dir`, with its version.
fn newest_in(dir: &Path) -> Option<(PathBuf, String)> {
    let mut best: Option<(PathBuf, String)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(version) = name
            .strip_prefix(FILE_PREFIX)
            .map(|v| v.strip_suffix(".exe").unwrap_or(v))
            .filter(|v| valid_version(v))
        else {
            continue;
        };
        let newer = best
            .as_ref()
            .is_none_or(|(_, b)| crate::update::is_newer_version(b, version));
        if newer && crate::ytdlp::is_executable_file(&entry.path()) {
            best = Some((entry.path(), version.to_string()));
        }
    }
    best
}

/// The yt-dlp to run: the app's copy when it is newer than the
/// installed one.
pub(crate) fn pick(installed: Option<String>) -> Option<String> {
    let Some((own, version)) = dir().and_then(|d| newest_in(&d)) else {
        return installed;
    };
    match installed {
        Some(bin) if !is_older(&bin, &version) => Some(bin),
        _ => Some(own.to_string_lossy().into_owned()),
    }
}

/// `bin` is older than `version` (or does not say its version).
fn is_older(bin: &str, version: &str) -> bool {
    installed_version(bin).is_none_or(|v| crate::update::is_newer_version(&v, version))
}

/// `bin --version`, asked once per file (path and modification time): a
/// start costs up to a second.
fn installed_version(bin: &str) -> Option<String> {
    type Known = Option<(PathBuf, Option<std::time::SystemTime>, Option<String>)>;
    static KNOWN: std::sync::Mutex<Known> = std::sync::Mutex::new(None);
    let path = std::fs::canonicalize(bin).ok()?;
    let modified = path.metadata().and_then(|m| m.modified()).ok();
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, m, v)) = known.as_ref() {
        if *p == path && *m == modified {
            return v.clone();
        }
    }
    let version = crate::ytdlp::sidecar_command(bin)
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|v| valid_version(v));
    *known = Some((path, modified, version.clone()));
    version
}

/// Update yt-dlp if a run asked for it since the last call. True when a
/// newer one is in place: worth one retry. Waits for an update already
/// under way.
#[cfg(feature = "update")]
pub async fn run_if_needed() -> bool {
    fetch::run_if_needed().await
}

/// Builds without the update feature never download.
#[cfg(not(feature = "update"))]
pub async fn run_if_needed() -> bool {
    NEEDED.store(false, Ordering::Relaxed);
    false
}

#[cfg(feature = "update")]
mod fetch {
    use super::*;
    use sha2::Digest as _;
    use std::time::{Duration, Instant};

    const LATEST_URL: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
    const DOWNLOAD_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/download";
    /// Rest after an answered check: a failure the latest version has
    /// too must not ask again for every song.
    const REST: Duration = Duration::from_secs(6 * 60 * 60);
    /// Rest after a check or download that failed.
    const RETRY: Duration = Duration::from_secs(10 * 60);
    /// Standalone builds are about 40 MB.
    const MAX_BYTES: u64 = 150 * 1024 * 1024;
    /// First start of a fresh build: it unpacks, and the system may
    /// scan it.
    const FIRST_RUN: Duration = Duration::from_secs(60);

    /// The next check may run from here on. Held while one runs.
    static REST_UNTIL: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
    /// Updates put in place this run.
    static LANDED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    pub(super) async fn run_if_needed() -> bool {
        let Some(dir) = dir() else { return false };
        let landed = LANDED.load(Ordering::Acquire);
        let mut rest = REST_UNTIL.lock().await;
        if LANDED.load(Ordering::Acquire) != landed {
            // Another caller's update finished while this one waited.
            return true;
        }
        if !NEEDED.swap(false, Ordering::Relaxed)
            // A yt-dlp picked by hand is always the one that runs.
            || crate::ytdlp::env_yt_dlp().is_some()
            || crate::net::is_offline()
            || rest.is_some_and(|until| Instant::now() < until)
        {
            return false;
        }
        let current = tokio::task::spawn_blocking(current_version)
            .await
            .unwrap_or_default();
        let (updated, pause) = match update(&dir, current).await {
            Ok(Some(version)) => {
                crate::app_log::info("yt-dlp", format_args!("updated to {version}"));
                LANDED.fetch_add(1, Ordering::AcqRel);
                (true, REST)
            }
            Ok(None) => {
                crate::app_log::info("yt-dlp", format_args!("already the latest version"));
                (false, REST)
            }
            Err(e) => {
                crate::app_log::warn("yt-dlp", format_args!("update: {e}"));
                (false, RETRY)
            }
        };
        *rest = Some(Instant::now() + pause);
        updated
    }

    /// The official standalone build for this machine.
    pub(super) fn asset(os: &str, arch: &str, musl: bool) -> Option<&'static str> {
        Some(match (os, arch) {
            ("linux", "x86_64") if musl => "yt-dlp_musllinux",
            ("linux", "aarch64") if musl => "yt-dlp_musllinux_aarch64",
            ("linux", "x86_64") => "yt-dlp_linux",
            ("linux", "aarch64") => "yt-dlp_linux_aarch64",
            ("macos", _) => "yt-dlp_macos",
            ("windows", "x86_64") => "yt-dlp.exe",
            ("windows", "aarch64") => "yt-dlp_arm64.exe",
            _ => return None,
        })
    }

    /// The checksum of `name` in a `SHA2-256SUMS` file.
    pub(super) fn checksum_of(sums: &str, name: &str) -> Option<String> {
        sums.lines().find_map(|line| {
            let (hash, file) = line.split_once(char::is_whitespace)?;
            (file.trim().trim_start_matches('*') == name
                && hash.len() == 64
                && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
        })
    }

    /// Install the latest release in `dir` when it is newer than
    /// `current`; `None` when it is not.
    pub(super) async fn update(
        dir: &Path,
        current: Option<String>,
    ) -> Result<Option<String>, String> {
        let asset = asset(
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg!(target_env = "musl"),
        )
        .ok_or("no build for this system")?;
        let client = crate::net::client_builder()
            .user_agent(concat!("yutu-mux/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|e| e.to_string())?;
        let get = |url: String| {
            let request = client.get(url);
            async move {
                request
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|e| e.to_string())
            }
        };
        let latest: serde_json::Value = get(LATEST_URL.to_string())
            .await?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let version = latest["tag_name"]
            .as_str()
            .filter(|v| valid_version(v))
            .ok_or("no version in the release")?
            .to_string();
        if current.is_some_and(|c| !crate::update::is_newer_version(&c, &version)) {
            return Ok(None);
        }
        let sums = get(format!("{DOWNLOAD_URL}/{version}/SHA2-256SUMS"))
            .await?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        let want = checksum_of(&sums, asset).ok_or("no checksum in the release")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        drop_stale_parts(dir);
        // `.exe` stays last: Windows runs nothing else.
        let part = dir.join(format!(
            "{PART_PREFIX}{}{}",
            std::process::id(),
            exe_suffix()
        ));
        let response = get(format!("{DOWNLOAD_URL}/{version}/{asset}")).await?;
        let result = match save(response, &part, &want).await {
            Ok(()) => install(&part, dir, &version).await,
            Err(e) => Err(e),
        };
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result.map(|()| Some(version))
    }

    /// The version [`crate::find_yt_dlp`] runs today.
    fn current_version() -> Option<String> {
        let bin = crate::find_yt_dlp()?;
        match dir().and_then(|d| newest_in(&d)) {
            Some((path, version)) if path == Path::new(&bin) => Some(version),
            _ => installed_version(&bin),
        }
    }

    /// Partial downloads a crash left behind. A fresh one may belong to
    /// another running app.
    fn drop_stale_parts(dir: &Path) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > Duration::from_secs(3600)));
            if stale && entry.file_name().to_string_lossy().starts_with(PART_PREFIX) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    fn exe_suffix() -> &'static str {
        std::env::consts::EXE_SUFFIX
    }

    /// Download to `part`; a body that does not match `want` is an error.
    async fn save(mut response: reqwest::Response, part: &Path, want: &str) -> Result<(), String> {
        use std::io::Write as _;
        let mut file = std::fs::File::create(part).map_err(|e| e.to_string())?;
        let mut hasher = sha2::Sha256::new();
        let mut total = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            total += chunk.len() as u64;
            if total > MAX_BYTES {
                return Err("download over the size cap".into());
            }
            hasher.update(&chunk);
            file.write_all(&chunk).map_err(|e| e.to_string())?;
        }
        file.sync_all().map_err(|e| e.to_string())?;
        if crate::update::hex_of(&hasher.finalize()) != want {
            return Err("checksum mismatch, download refused".into());
        }
        Ok(())
    }

    /// Put a verified download in place once it starts and says it is
    /// `version`; older copies go.
    pub(super) async fn install(part: &Path, dir: &Path, version: &str) -> Result<(), String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(part, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        let mut cmd =
            tokio::process::Command::from(crate::ytdlp::sidecar_command(&part.to_string_lossy()));
        let run = cmd.arg("--version").kill_on_drop(true).output();
        let out = tokio::time::timeout(FIRST_RUN, run)
            .await
            .map_err(|_| "the new version did not start in time")?
            .map_err(|e| format!("the new version does not start: {e}"))?;
        let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if said != version {
            return Err(format!(
                "the new version does not work here ({})",
                crate::security::truncate_for_log(String::from_utf8_lossy(&out.stderr).trim(), 200)
            ));
        }
        let name = format!("{FILE_PREFIX}{version}{}", exe_suffix());
        std::fs::rename(part, dir.join(&name)).map_err(|e| e.to_string())?;
        // Best effort: Windows keeps a copy that is still running, and
        // the newest one wins anyway.
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.starts_with(FILE_PREFIX) && file != name {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_outdated_looking_failures_ask_for_an_update() {
        for s in [
            "WARNING: [youtube] x: n challenge solving failed: Some formats may be missing.",
            "WARNING: [youtube] [jsc] Error solving 2 challenge requests using \"deno\" provider",
            "ERROR: [youtube] x: Requested format is not available. Use --list-formats",
            "ERROR: [youtube] x: Unable to extract initial player response",
        ] {
            assert!(looks_outdated(s), "{s}");
        }
        for s in [
            "",
            "ERROR: [youtube] x: Sign in to confirm you’re not a bot.",
            "ERROR: [youtube] x: Private video",
            "ERROR: [youtube] x: Video unavailable",
            "ERROR: unable to download webpage: name resolution",
            "WARNING: No supported JavaScript runtime could be found. \
             ERROR: Requested format is not available",
        ] {
            assert!(!looks_outdated(s), "{s}");
        }
    }

    #[test]
    fn versions_are_dates_and_never_paths() {
        assert!(valid_version("2026.12.12"));
        assert!(valid_version("2026.12.12.232959"));
        for v in ["", "2026", "../../x", "2026.12.12/..", "2026..12", "v1.2.3"] {
            assert!(!valid_version(v), "{v}");
        }
    }

    #[cfg(unix)]
    struct Dir(PathBuf);
    #[cfg(unix)]
    impl Dir {
        fn new(tag: &str) -> Self {
            let d =
                std::env::temp_dir().join(format!("yutu-ytdlp-up-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn tool(&self, name: &str, version: &str) -> PathBuf {
            let p = self.0.join(name);
            crate::test_exec::write_executable(&p, &format!("#!/bin/sh\necho {version}\n"));
            p
        }
    }
    #[cfg(unix)]
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    #[cfg(unix)]
    fn the_newer_yt_dlp_wins() {
        let d = Dir::new("pick");
        d.tool("yt-dlp-2026.9.30", "x");
        d.tool("yt-dlp-2026.12.06", "x");
        std::fs::write(d.0.join("yt-dlp-2027.01.01"), "not executable").unwrap();
        std::fs::write(d.0.join("part-1"), "x").unwrap();
        let (path, version) = newest_in(&d.0).unwrap();
        assert_eq!(version, "2026.12.06");
        assert!(path.ends_with("yt-dlp-2026.12.06"));
        let old = d.tool("old", "2026.10.26");
        let new = d.tool("new", "2026.12.12");
        let mute = d.tool("mute", "");
        assert!(is_older(&old.to_string_lossy(), &version));
        assert!(!is_older(&new.to_string_lossy(), &version));
        assert!(is_older(&mute.to_string_lossy(), &version));
    }

    #[cfg(feature = "update")]
    #[test]
    fn checksums_and_builds_match_the_release_files() {
        let hash = "a".repeat(64);
        let sums = format!(
            "{}  yt-dlp\n{hash}  yt-dlp_macos\nbad  yt-dlp.exe\n",
            "b".repeat(64)
        );
        assert_eq!(fetch::checksum_of(&sums, "yt-dlp_macos"), Some(hash));
        assert_eq!(fetch::checksum_of(&sums, "yt-dlp.exe"), None);
        assert_eq!(fetch::checksum_of(&sums, "yt-dlp_linux"), None);
        assert_eq!(
            fetch::asset("macos", "aarch64", false),
            Some("yt-dlp_macos")
        );
        assert_eq!(fetch::asset("linux", "x86_64", false), Some("yt-dlp_linux"));
        assert_eq!(fetch::asset("linux", "riscv64", false), None);
    }

    #[cfg(all(unix, feature = "update"))]
    #[tokio::test]
    async fn only_a_working_download_replaces_the_old_copy() {
        let d = Dir::new("install");
        d.tool("yt-dlp-2026.10.26", "2026.10.26");
        // Starts but is not what was asked for: refused.
        let part = d.tool("part-1", "broken");
        assert!(fetch::install(&part, &d.0, "2026.12.12").await.is_err());
        assert_eq!(newest_in(&d.0).unwrap().1, "2026.10.26");
        let part = d.tool("part-2", "2026.12.12");
        fetch::install(&part, &d.0, "2026.12.12").await.unwrap();
        assert_eq!(newest_in(&d.0).unwrap().1, "2026.12.12");
        assert!(!d.0.join("yt-dlp-2026.10.26").exists());
    }

    /// Network: the real release downloads, verifies and runs here.
    #[cfg(all(unix, feature = "update"))]
    #[tokio::test]
    #[ignore]
    async fn latest_release_installs_live() {
        let d = Dir::new("live");
        let version = fetch::update(&d.0, Some("2020.01.01".into()))
            .await
            .unwrap()
            .expect("newer than 2020");
        println!("installed {version}");
        assert_eq!(newest_in(&d.0).unwrap().1, version);
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1);
        assert_eq!(fetch::update(&d.0, Some(version)).await, Ok(None));
    }
}
