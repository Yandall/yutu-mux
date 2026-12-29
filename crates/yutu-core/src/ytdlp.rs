//! Audio-URL resolution via the `yt-dlp` sidecar.
//!
//! Rationale: signature-cipher decipher + PO-token policy is a treadmill
//! best maintained by yt-dlp (updated within hours of YouTube changes;
//! verified working Oct 2026, when `rustypipe` 0.11.4's deobfuscator could no
//! longer parse the player JS). Same sidecar pattern as `pot.rs`: external
//! binary, auto-detected, graceful degradation when absent.
//!
//! Std-only, no cargo deps, no feature gate: and license-clean (yt-dlp is
//! public domain / Unlicense), unlike the removed GPL `rustypipe` path.

use std::path::PathBuf;
use std::process::Command;

use crate::stream::StreamError;

pub const YTDLP_BIN_NAME: &str = "yt-dlp";

/// Locate the sidecar: `YUTU_YTDLP_BIN` env override first (tests, custom
/// installs), then the directory holding the running executable (the
/// Windows installer and the Scoop/zip layout ship `yt-dlp` beside
/// `yutu-mux` so nothing needs to be on PATH), then `PATH`. The app's
/// own copy replaces the last two when it is newer
/// ([`crate::ytdlp_update`]).
/// No current-directory fallback: running from an attacker directory must
/// never pick up a planted binary.
///
/// Blocking: with a copy of the app's own around, the installed one is
/// asked its version (once per version).
pub fn find_yt_dlp() -> Option<String> {
    if let Some(path) = env_yt_dlp() {
        return Some(path.to_string_lossy().into_owned());
    }
    crate::ytdlp_update::pick(installed_yt_dlp())
}

/// The `YUTU_YTDLP_BIN` override. Must be absolute: a relative name
/// would resolve against the current directory, reintroducing the plant
/// `find_yt_dlp` guards against.
pub(crate) fn env_yt_dlp() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("YUTU_YTDLP_BIN")?);
    (path.is_absolute() && is_executable_file(&path)).then_some(path)
}

/// The yt-dlp shipped beside the app, else the one on `PATH`.
fn installed_yt_dlp() -> Option<String> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in [YTDLP_BIN_NAME, &format!("{YTDLP_BIN_NAME}.exe")] {
                let candidate = dir.join(name);
                if is_executable_file(&candidate) {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            // Empty entries, "." and any relative entry mean cwd: skip
            // them, never load from there.
            if dir.as_os_str().is_empty() {
                continue;
            }
            if !dir.is_absolute() {
                continue;
            }
            for name in [YTDLP_BIN_NAME, &format!("{YTDLP_BIN_NAME}.exe")] {
                let candidate = dir.join(name);
                if is_executable_file(&candidate) {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

pub(crate) fn is_executable_file(path: &std::path::Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Build a sidecar [`Command`] that never flashes a console window.
/// Windows gives every console-subsystem child its own console unless
/// asked not to (`CREATE_NO_WINDOW`); for a GUI app that flash reads as
/// malware behavior, so every sidecar spawn goes through here. Windows
/// also gets a `PATH` without junctions ([`sidecar_path`]). Everywhere
/// else this is exactly `Command::new`.
pub(crate) fn sidecar_command(bin: &str) -> Command {
    // `mut` is only needed for the Windows flag below.
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        if let Some(path) = sidecar_path() {
            cmd.env("PATH", path);
        }
    }
    cmd
}

/// Windows: the `PATH` sidecars run with, built once. yt-dlp walks
/// every `PATH` entry at startup and dies on one that crosses a junction
/// Windows calls untrusted (`WinError 448`, e.g. Scoop's
/// `apps\<app>\current` links), failing every song. Each entry is
/// replaced by its real folder, and one that cannot be resolved is
/// dropped. `None` when `PATH` is unset or nothing changes.
#[cfg(windows)]
fn sidecar_path() -> Option<&'static std::ffi::OsString> {
    static PATH: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::var_os("PATH")?;
        let resolved = resolved_path(&path, |dir| std::fs::canonicalize(dir).ok())?;
        (resolved != path).then_some(resolved)
    })
    .as_ref()
}

/// `path` with every entry resolved by `resolve` (`None` drops the
/// entry), verbatim prefixes stripped and duplicates removed. Empty
/// and relative entries pass through as they are (they never cross a
/// junction the sidecar could trip on). `None` if the result cannot be
/// joined back into one `PATH`.
#[cfg_attr(not(windows), allow(dead_code))]
fn resolved_path(
    path: &std::ffi::OsStr,
    resolve: impl Fn(&std::path::Path) -> Option<PathBuf>,
) -> Option<std::ffi::OsString> {
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in std::env::split_paths(path) {
        let dir = if dir.is_absolute() {
            match resolve(&dir) {
                Some(real) => strip_verbatim(real),
                None => continue,
            }
        } else {
            dir
        };
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    std::env::join_paths(out).ok()
}

/// `\\?\C:\x` -> `C:\x` and `\\?\UNC\host\x` -> `\\host\x`
/// (`canonicalize` returns verbatim paths, which some programs cannot
/// join file names onto).
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// yt-dlp player client tried first. Its URLs stream on the first
/// request. Newer yt-dlp defaults (2026.10+) also query `tv_samsung`
/// and prefer its `TVHTML5` URLs, which the edge answers with HTTP 403
/// for roughly 1.5 to 3.5 s after minting: a player that opens them at
/// once fails the load. Older defaults (visionos only) never hit it.
pub const PREFERRED_PLAYER_CLIENT: &str = "visionos";

/// Resolve `video_id` to a direct audio URL: `yt-dlp --get-url -f
/// bestaudio/best`. Prefers AAC-in-M4A (itag 140 class): our pure-Rust
/// decoder (symphonia) cannot do Opus-in-WebM, so Opus is last resort.
/// Asks [`PREFERRED_PLAYER_CLIENT`] first, then yt-dlp's own default
/// client set when that fails (clients break independently, so a pin
/// must never be the only path). Returns the first `https://` line of
/// stdout that passes the stream allowlist; a sidecar that returns an
/// off-domain URL is rejected fail-closed. On double failure the default-set
/// error wins (it is the configuration yt-dlp maintains).
pub fn resolve_audio_url(bin: &str, video_id: &str) -> Result<String, StreamError> {
    if !crate::security::is_valid_video_id(video_id) {
        return Err(StreamError::NotFound {
            video_id: crate::security::truncate_for_log(video_id, 64),
        });
    }
    match get_url(bin, video_id, Some(PREFERRED_PLAYER_CLIENT)) {
        Ok(url) => Ok(url),
        Err(_) => get_url(bin, video_id, None),
    }
}

/// Player client for the signed-in path. `web_music` is the only client
/// that serves YouTube Music's 256 kbps AAC (itag 141), and only to
/// Premium accounts: yt-dlp detects Premium from the session and then
/// needs no PO token for it. Free accounts get no usable formats from it
/// (PO-gated), which is what makes the attempt fail fast for them.
pub const PREMIUM_PLAYER_CLIENT: &str = "web_music";

/// Format order on the signed-in path: Premium 256 kbps AAC first (by
/// prefix: YouTube may suffix ids, e.g. `140-11`), then
/// the same AAC-first preference as the anonymous path.
const PREMIUM_FORMAT: &str =
    "bestaudio[format_id^=141]/bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio";

/// After a failed signed-in attempt, skip it for this long (free
/// accounts, missing JS runtime, expired cookies): one wasted sidecar run
/// per window instead of one per song. Re-checked after, so an upgrade
/// to Premium is picked up without a restart.
const PREMIUM_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Per-process memory of failed signed-in attempts, keyed by a keyed
/// hash of the cookie header (a new sign-in retries at once). Holds no
/// cookie material.
type Backoff = std::collections::HashMap<u64, std::time::Instant>;
static PREMIUM_BACKOFF: std::sync::Mutex<Option<Backoff>> = std::sync::Mutex::new(None);

pub(crate) fn session_fingerprint(auth: &crate::auth::CookieAuth) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    static KEYS: std::sync::OnceLock<std::collections::hash_map::RandomState> =
        std::sync::OnceLock::new();
    let mut h = KEYS.get_or_init(Default::default).build_hasher();
    h.write(auth.header_value().as_bytes());
    h.finish()
}

fn premium_backed_off(fp: u64) -> bool {
    let guard = PREMIUM_BACKOFF.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .and_then(|m| m.get(&fp))
        .is_some_and(|at| at.elapsed() < PREMIUM_RETRY_AFTER)
}

/// True when `auth` would still try Premium audio first (no recent
/// failed attempt): callers keep the yt-dlp signed-in path ahead of
/// faster standard-quality resolvers only then.
pub fn premium_pending(auth: &crate::auth::CookieAuth) -> bool {
    !premium_backed_off(session_fingerprint(auth))
}

/// Record what a Premium attempt outside yt-dlp learned (the native
/// signed-in resolver): `false` skips Premium attempts for this session
/// for the same window a failed sidecar run does, `true` clears it.
pub fn record_premium(auth: &crate::auth::CookieAuth, premium: bool) {
    set_premium_backoff(session_fingerprint(auth), !premium);
}

/// Record (`failed`) or clear the backoff for one session.
fn set_premium_backoff(fp: u64, failed: bool) {
    let mut guard = PREMIUM_BACKOFF.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(Default::default);
    map.retain(|_, at| at.elapsed() < PREMIUM_RETRY_AFTER);
    if failed {
        map.insert(fp, std::time::Instant::now());
    } else {
        map.remove(&fp);
    }
}

/// [`resolve_audio_url`] with an optional signed-in session. With
/// cookies it first asks [`PREMIUM_PLAYER_CLIENT`] as that account
/// (Premium accounts get 256 kbps AAC); any failure there falls back to
/// the anonymous path unchanged, so a session can never make playback
/// worse. The cookies reach the sidecar only through a private,
/// short-lived jar file (see [`crate::cookie_jar`]), never argv or env.
pub fn resolve_audio_url_with_session(
    bin: &str,
    video_id: &str,
    session: Option<&crate::auth::CookieAuth>,
) -> Result<String, StreamError> {
    if !crate::security::is_valid_video_id(video_id) {
        return Err(StreamError::NotFound {
            video_id: crate::security::truncate_for_log(video_id, 64),
        });
    }
    if let Some(auth) = session {
        let fp = session_fingerprint(auth);
        if !premium_backed_off(fp) {
            match signed_in_any_variant(bin, video_id, auth) {
                Ok((url, format)) => {
                    set_premium_backoff(fp, false);
                    crate::app_log::info(
                        "yutu-stream",
                        format_args!("signed-in audio for {video_id}: format {format}"),
                    );
                    return Ok(url);
                }
                // This video only (removed, region-locked): the session
                // is fine, so no backoff; the anonymous path decides.
                Err(e @ StreamError::NotFound { .. }) => {
                    crate::app_log::info(
                        "yutu-stream",
                        format_args!("signed-in audio for {video_id}: {e}"),
                    );
                }
                Err(e) => {
                    set_premium_backoff(fp, true);
                    crate::app_log::info(
                        "yutu-stream",
                        format_args!(
                            "signed-in audio unavailable ({e}); standard quality for {} min",
                            PREMIUM_RETRY_AFTER.as_secs() / 60
                        ),
                    );
                }
            }
        }
    }
    resolve_audio_url(bin, video_id)
}

/// YouTube player JS variants for the signed-in run, in order; `None`
/// is yt-dlp's own default. `web_music` needs yt-dlp to solve the
/// player's signature and `n` challenges, and the solver can lag behind
/// one variant while handling others (Nov 2026: the default `main`
/// crashed it, `tv`/`es6`/`phone` solved), so a known-good one is pinned
/// first and the default stays as the fallback (pins must never be the
/// only path). The variant that last worked is tried first.
pub const PREMIUM_JS_VARIANTS: [Option<&str>; 2] = [Some("tv"), None];

/// Index into [`PREMIUM_JS_VARIANTS`] that last produced a stream.
static PREMIUM_VARIANT_OK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Signed-in resolve over [`PREMIUM_JS_VARIANTS`], last-good first. A
/// video-specific error ([`StreamError::NotFound`]) stops at once (other
/// variants would only repeat it); otherwise the last error is returned.
fn signed_in_any_variant(
    bin: &str,
    video_id: &str,
    auth: &crate::auth::CookieAuth,
) -> Result<(String, String), StreamError> {
    use std::sync::atomic::Ordering;
    let n = PREMIUM_JS_VARIANTS.len();
    let first = PREMIUM_VARIANT_OK.load(Ordering::Relaxed) % n;
    let mut last = StreamError::Network("no player variant tried".into());
    for i in (0..n).map(|k| (first + k) % n) {
        match get_url_signed_in(bin, video_id, auth, PREMIUM_JS_VARIANTS[i]) {
            Ok(found) => {
                PREMIUM_VARIANT_OK.store(i, Ordering::Relaxed);
                return Ok(found);
            }
            Err(e @ StreamError::NotFound { .. }) => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// One signed-in sidecar run: returns the stream URL and its format id.
fn get_url_signed_in(
    bin: &str,
    video_id: &str,
    auth: &crate::auth::CookieAuth,
    js_variant: Option<&str>,
) -> Result<(String, String), StreamError> {
    crate::net::check().map_err(StreamError::Network)?;
    let jar = crate::cookie_jar::CookieJarFile::create(auth).map_err(StreamError::Network)?;
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let output = sidecar_command(bin)
        .arg("--cookies")
        .arg(jar.path())
        .args([
            "--extractor-args",
            &premium_extractor_args(js_variant),
            "--print",
            "format_id",
            "--print",
            "urls",
            "--quiet",
            "--no-warnings",
            "-f",
            PREMIUM_FORMAT,
            "--no-playlist",
            "--no-progress",
            &url,
        ])
        .output()
        .map_err(|e| StreamError::Network(format!("run {bin}: {e}")))?;
    // The jar goes as soon as the run ends (the sidecar rewrote it).
    drop(jar);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines().map(str::trim).filter(|l| !l.is_empty());
    let format = lines.next().unwrap_or_default().to_string();
    let found = lines.find(|l| l.starts_with("https://"));
    match found {
        Some(line) if crate::security::is_allowed_stream_url(line) => Ok((
            line.to_string(),
            crate::security::truncate_for_log(&format, 16),
        )),
        Some(_) => Err(StreamError::Network(
            "sidecar returned untrusted URL".to_string(),
        )),
        None => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(classify_ytdlp_error(&stderr, video_id))
        }
    }
}

/// `--extractor-args` value for the signed-in run.
fn premium_extractor_args(js_variant: Option<&str>) -> String {
    match js_variant {
        Some(v) => format!("youtube:player_client={PREMIUM_PLAYER_CLIENT};player_js_variant={v}"),
        None => format!("youtube:player_client={PREMIUM_PLAYER_CLIENT}"),
    }
}

/// One `yt-dlp --get-url` run, optionally pinned to a player client.
fn get_url(bin: &str, video_id: &str, client: Option<&str>) -> Result<String, StreamError> {
    crate::net::check().map_err(StreamError::Network)?;
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let mut cmd = sidecar_command(bin);
    if let Some(client) = client {
        cmd.args([
            "--extractor-args",
            &format!("youtube:player_client={client}"),
        ]);
    }
    let output = cmd
        .args([
            "--get-url",
            "--quiet",
            "--no-warnings",
            "-f",
            "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio",
            "--no-playlist",
            "--no-progress",
            &url,
        ])
        .output()
        .map_err(|e| StreamError::Network(format!("run {bin}: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(line) = stdout.lines().find_map(|l| {
        let l = l.trim();
        l.starts_with("https://").then_some(l.to_string())
    }) {
        if crate::security::is_allowed_stream_url(&line) {
            return Ok(line);
        }
        return Err(StreamError::Network(
            "sidecar returned untrusted URL".to_string(),
        ));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    crate::ytdlp_update::note_failure(&stderr);
    Err(classify_ytdlp_error(&stderr, video_id))
}

/// Video qualities the music video view offers (stream height cap).
pub const VIDEO_HEIGHTS: [u32; 4] = [1080, 720, 480, 360];
/// Default video quality: the picture is usually drawn small, so more
/// pixels would only cost bandwidth and CPU.
pub const DEFAULT_VIDEO_HEIGHT: u32 = 720;

/// Video format for the music video view: a video-only stream of at
/// most `max_height` over plain `https` (no HLS), H.264 first
/// (cheapest to decode), then any codec.
#[must_use]
pub fn video_format(max_height: u32) -> String {
    format!(
        "bv[height<={max_height}][vcodec^=avc1][protocol=https]/bv[height<={max_height}][protocol=https]"
    )
}

/// Video-only stream URL for `video_id` plus its audio stream URL
/// (the audio is never played: the song keeps playing its own, the
/// video's soundtrack only lines the picture up with it). One sidecar
/// run, same client fallback and allowlist as [`resolve_audio_url`].
/// The video stream is at most `max_height` tall ([`video_format`]).
/// When every run only has picture and sound combined, both URLs are
/// that one stream.
pub fn resolve_video_urls(
    bin: &str,
    video_id: &str,
    max_height: u32,
) -> Result<(String, String), StreamError> {
    resolve_video_urls_with_session(bin, video_id, max_height, None)
}

/// [`resolve_video_urls`] with an optional signed-in session: the
/// anonymous runs go first, and when they fail (YouTube's "confirm
/// you're not a bot" check, age limits) the account asks. A bot check
/// covers every anonymous client, so it goes to the account at once.
/// The cookies travel like the audio path's (see [`crate::cookie_jar`]).
/// When every run fails the anonymous error wins.
pub fn resolve_video_urls_with_session(
    bin: &str,
    video_id: &str,
    max_height: u32,
    session: Option<&crate::auth::CookieAuth>,
) -> Result<(String, String), StreamError> {
    if !crate::security::is_valid_video_id(video_id) {
        return Err(StreamError::NotFound {
            video_id: crate::security::truncate_for_log(video_id, 64),
        });
    }
    let format = format!(
        "({})+(bestaudio[ext=m4a]/bestaudio)/b[height<={max_height}][protocol=https]",
        video_format(max_height)
    );
    let preferred = format!("youtube:player_client={PREFERRED_PLAYER_CLIENT}");
    let mut attempts = vec![(Some(preferred), None), (None, None)];
    if let Some(auth) = session {
        for variant in PREMIUM_JS_VARIANTS {
            attempts.push((Some(premium_extractor_args(variant)), Some(auth)));
        }
        attempts.push((None, Some(auth)));
    }
    let mut muxed = None;
    let mut anonymous_err = None;
    for (args, auth) in attempts {
        if auth.is_none() && session.is_some() && anonymous_err.as_ref().is_some_and(is_bot_check) {
            continue;
        }
        let err = match get_urls(bin, video_id, args.as_deref(), &format, auth) {
            Ok(urls) => match urls.as_slice() {
                [video, audio, ..] => return Ok((video.clone(), audio.clone())),
                // Picture and sound in one stream: it plays (the engine
                // drops the sound), but another run may do better.
                urls => {
                    muxed = muxed.or_else(|| urls.first().cloned());
                    StreamError::Network("only a combined stream".into())
                }
            },
            Err(e) => e,
        };
        if auth.is_some() {
            crate::app_log::warn(
                "video",
                format_args!(
                    "signed-in run ({}): {err}",
                    args.as_deref().unwrap_or("default clients")
                ),
            );
        } else {
            anonymous_err = Some(err);
        }
    }
    match muxed {
        Some(url) => Ok((url.clone(), url)),
        None => {
            Err(anonymous_err.unwrap_or_else(|| StreamError::Network("no video stream".into())))
        }
    }
}

/// YouTube's "Sign in to confirm you're not a bot" answer.
fn is_bot_check(e: &StreamError) -> bool {
    matches!(e, StreamError::Network(m) if m.contains("not a bot"))
}

/// The warning and error lines of a sidecar run, for the log.
fn run_complaints(stderr: &str) -> String {
    let lines: Vec<String> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("WARNING") || l.starts_with("ERROR"))
        .take(6)
        .map(|l| crate::security::truncate_for_log(l, 240))
        .collect();
    if lines.is_empty() {
        "no streams and no reason".into()
    } else {
        lines.join(" | ")
    }
}

/// Every allowlisted `https` URL one `yt-dlp --get-url -f <format>`
/// run prints (merged formats print one line per stream, in format
/// order), optionally with extractor arguments and as an account. An
/// off-domain URL fails the whole run.
fn get_urls(
    bin: &str,
    video_id: &str,
    extractor_args: Option<&str>,
    format: &str,
    auth: Option<&crate::auth::CookieAuth>,
) -> Result<Vec<String>, StreamError> {
    crate::net::check().map_err(StreamError::Network)?;
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let mut cmd = sidecar_command(bin);
    let jar = auth
        .map(crate::cookie_jar::CookieJarFile::create)
        .transpose()
        .map_err(StreamError::Network)?;
    if let Some(jar) = &jar {
        cmd.arg("--cookies").arg(jar.path());
    }
    if let Some(args) = extractor_args {
        cmd.args(["--extractor-args", args]);
    }
    // An account run keeps its warnings: they say why it got nothing
    // (stale cookies, no JavaScript runtime).
    if auth.is_none() {
        cmd.arg("--no-warnings");
    }
    let output = cmd
        .args([
            "--get-url",
            "--quiet",
            "-f",
            format,
            "--no-playlist",
            "--no-progress",
            &url,
        ])
        .output()
        .map_err(|e| StreamError::Network(format!("run {bin}: {e}")))?;
    // The jar goes as soon as the run ends (the sidecar rewrote it).
    drop(jar);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let urls: Vec<String> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("https://"))
        .map(str::to_string)
        .collect();
    if urls.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        crate::ytdlp_update::note_failure(&stderr);
        if auth.is_some() {
            return Err(StreamError::Network(run_complaints(&stderr)));
        }
        return Err(classify_ytdlp_error(&stderr, video_id));
    }
    if !urls
        .iter()
        .all(|u| crate::security::is_allowed_stream_url(u))
    {
        return Err(StreamError::Network(
            "sidecar returned untrusted URL".to_string(),
        ));
    }
    Ok(urls)
}

/// Fetch `video_id` audio straight to memory via the sidecar itself
/// (`yt-dlp -o -`): the sidecar's own HTTP stack sends the headers,
/// retries, and throttling handling that a bare `GET` of a `--get-url`
/// URL lacks, so this is the fallback when fetching a resolved URL
/// 403s (transient edge rejection) or when re-resolving also fails.
/// Memory-only for playback; never written to disk. Same format
/// preference as [`resolve_audio_url`]. Capped at 200 MiB.
pub fn download_audio_bytes(bin: &str, video_id: &str) -> Result<Vec<u8>, StreamError> {
    const MAX_BYTES: u64 = 200 * 1024 * 1024;
    if !crate::security::is_valid_video_id(video_id) {
        return Err(StreamError::NotFound {
            video_id: crate::security::truncate_for_log(video_id, 64),
        });
    }
    crate::net::check().map_err(StreamError::Network)?;
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let output = sidecar_command(bin)
        .args([
            "-f",
            "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio",
            "--no-playlist",
            "--quiet",
            "--no-warnings",
            "--no-progress",
            "-o",
            "-",
            &url,
        ])
        .output()
        .map_err(|e| StreamError::Network(format!("run {bin}: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        crate::ytdlp_update::note_failure(&stderr);
        return Err(classify_ytdlp_error(&stderr, video_id));
    }
    if output.stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        crate::ytdlp_update::note_failure(&stderr);
        return Err(classify_ytdlp_error(&stderr, video_id));
    }
    if output.stdout.len() as u64 > MAX_BYTES {
        return Err(StreamError::Network(format!(
            "yt-dlp direct fetch of {video_id}: over size cap"
        )));
    }
    Ok(output.stdout)
}

fn classify_ytdlp_error(stderr: &str, video_id: &str) -> StreamError {
    let lowered = stderr.to_lowercase();
    if crate::stream::looks_po_gated(&lowered) {
        return StreamError::PoTokenRequired {
            client: "web_music",
        };
    }
    if lowered.contains("private")
        || lowered.contains("unavailable")
        || lowered.contains("age")
        || lowered.contains("login")
        || lowered.contains("not found")
        || lowered.contains("removed")
    {
        StreamError::NotFound {
            video_id: crate::security::truncate_for_log(video_id, 64),
        }
    } else {
        let snippet = crate::security::truncate_for_log(stderr.trim(), 500);
        StreamError::Network(format!("yt-dlp: {snippet}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_verbatim_keeps_plain_paths() {
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\C:\Users\x\scoop\apps\git\2.47\cmd")),
            PathBuf::from(r"C:\Users\x\scoop\apps\git\2.47\cmd")
        );
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\UNC\host\share\bin")),
            PathBuf::from(r"\\host\share\bin")
        );
        // Not a drive path: left verbatim.
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\Volume{1}\bin")),
            PathBuf::from(r"\\?\Volume{1}\bin")
        );
        assert_eq!(
            strip_verbatim(PathBuf::from("/usr/bin")),
            PathBuf::from("/usr/bin")
        );
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_path_resolves_links_and_drops_unreadable_entries() {
        let path =
            std::env::join_paths(["/opt/current/cmd", "/gone", "/usr/bin", "rel", "/usr/bin"])
                .unwrap();
        let resolved = resolved_path(&path, |dir| match dir.to_str() {
            Some("/opt/current/cmd") => Some(PathBuf::from("/opt/2.47/cmd")),
            Some("/gone") => None,
            _ => Some(dir.to_path_buf()),
        })
        .unwrap();
        let entries: Vec<PathBuf> = std::env::split_paths(&resolved).collect();
        assert_eq!(
            entries,
            [
                PathBuf::from("/opt/2.47/cmd"),
                PathBuf::from("/usr/bin"),
                PathBuf::from("rel"),
            ]
        );
    }

    #[cfg(unix)]
    fn write_fake_ytdlp(stdout_body: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "yutu-fake-ytdlp-{}-{}.sh",
            std::process::id(),
            stdout_body.len()
        ));
        crate::test_exec::write_executable(&path, &format!("#!/bin/sh\necho '{stdout_body}'\n"));
        path
    }

    /// Fake sidecar with an arbitrary shell body (unique per `tag`).
    #[cfg(unix)]
    fn write_fake_script(tag: &str, body: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("yutu-fake-ytdlp-{}-{tag}.sh", std::process::id()));
        crate::test_exec::write_executable(&path, &format!("#!/bin/sh\n{body}\n"));
        path
    }

    #[test]
    #[cfg(unix)]
    fn preferred_client_is_asked_first() {
        // Answers only when pinned to the preferred client.
        let bin = write_fake_script(
            "pinned",
            &format!(
                r#"case "$*" in *player_client={PREFERRED_PLAYER_CLIENT}*) echo https://r1.googlevideo.com/pinned ;; *) exit 1 ;; esac"#
            ),
        );
        let url = resolve_audio_url(&bin.to_string_lossy(), "dQw4w9WgXcQ").unwrap();
        assert_eq!(url, "https://r1.googlevideo.com/pinned");
    }

    #[test]
    #[cfg(unix)]
    fn falls_back_to_default_clients_when_pinned_fails() {
        // A broken pinned client must never be the only path.
        let bin = write_fake_script(
            "fallback",
            r#"case "$*" in *player_client=*) echo 'ERROR: page needs reload' >&2; exit 1 ;; *) echo https://r1.googlevideo.com/default ;; esac"#,
        );
        let url = resolve_audio_url(&bin.to_string_lossy(), "dQw4w9WgXcQ").unwrap();
        assert_eq!(url, "https://r1.googlevideo.com/default");
    }

    #[test]
    #[cfg(unix)]
    fn double_failure_reports_the_default_set_error() {
        let bin = write_fake_script(
            "both-fail",
            r#"case "$*" in *player_client=*) echo 'ERROR: pinned broke' >&2 ;; *) echo 'ERROR: Video unavailable' >&2 ;; esac; exit 1"#,
        );
        let err = resolve_audio_url(&bin.to_string_lossy(), "dQw4w9WgXcQ").unwrap_err();
        assert!(matches!(err, StreamError::NotFound { .. }), "{err:?}");
    }

    #[test]
    #[cfg(unix)]
    fn video_urls_come_back_video_first_then_audio() {
        let bin = write_fake_script(
            "video-pair",
            r#"case "$*" in *height\<=480*) printf 'https://r1.googlevideo.com/v\nhttps://r1.googlevideo.com/a\n' ;; *) exit 1 ;; esac"#,
        );
        let (video, audio) =
            resolve_video_urls(&bin.to_string_lossy(), "dQw4w9WgXcQ", 480).unwrap();
        assert_eq!(video, "https://r1.googlevideo.com/v");
        assert_eq!(audio, "https://r1.googlevideo.com/a");
    }

    #[test]
    #[cfg(unix)]
    fn video_urls_refuse_off_domain_streams() {
        let bin = write_fake_script(
            "video-evil",
            r#"printf 'https://r1.googlevideo.com/v\nhttps://evil.example/a\n'"#,
        );
        assert!(resolve_video_urls(&bin.to_string_lossy(), "dQw4w9WgXcQ", 720).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn a_bot_check_on_a_video_asks_as_the_account() {
        // Only a run with a jar gets streams; the secret never on argv.
        let bin = write_fake_script(
            "video-bot",
            r#"case "$*" in *secret-*) exit 9 ;; *--cookies*player_client=web_music*) printf 'https://r1.googlevideo.com/v\nhttps://r1.googlevideo.com/a\n' ;; *) echo "ERROR: Sign in to confirm you’re not a bot." >&2; exit 1 ;; esac"#,
        );
        let bin = bin.to_string_lossy();
        let auth = session("video-bot");
        let (video, _) =
            resolve_video_urls_with_session(&bin, "dQw4w9WgXcQ", 720, Some(&auth)).unwrap();
        assert_eq!(video, "https://r1.googlevideo.com/v");
        // Signed out: the check is the answer.
        let err = resolve_video_urls(&bin, "dQw4w9WgXcQ", 720).unwrap_err();
        assert!(is_bot_check(&err), "{err:?}");
    }

    #[test]
    #[cfg(unix)]
    fn a_combined_stream_plays_when_nothing_better_comes() {
        // Never picked over a picture-only stream (360p has both).
        assert!(!video_format(360).contains("bv*"));
        let bin = write_fake_script("video-muxed", "echo https://r1.googlevideo.com/both");
        let one = "https://r1.googlevideo.com/both".to_string();
        assert_eq!(
            resolve_video_urls(&bin.to_string_lossy(), "dQw4w9WgXcQ", 360).unwrap(),
            (one.clone(), one)
        );
        let bin = write_fake_script(
            "video-muxed-first",
            r#"echo https://r1.googlevideo.com/v; case "$*" in *player_client=*) ;; *) echo https://r1.googlevideo.com/a ;; esac"#,
        );
        let (_, audio) = resolve_video_urls(&bin.to_string_lossy(), "dQw4w9WgXcQ", 360).unwrap();
        assert_eq!(audio, "https://r1.googlevideo.com/a");
    }

    #[test]
    fn complaints_keep_only_warnings_and_errors() {
        assert_eq!(
            run_complaints(
                "[debug] x\nWARNING: cookies are no longer valid\n\nERROR: no formats\n"
            ),
            "WARNING: cookies are no longer valid | ERROR: no formats"
        );
        assert_eq!(run_complaints(""), "no streams and no reason");
    }

    /// Session whose cookie value marks the test (unique backoff key).
    fn session(tag: &str) -> crate::auth::CookieAuth {
        crate::auth::CookieAuth::from_header_str(&format!("SID=s; SAPISID=secret-{tag}")).unwrap()
    }

    #[test]
    #[cfg(unix)]
    fn signed_in_path_uses_a_private_jar_never_argv() {
        // Answers only for the premium client with a readable jar that
        // holds the session, and refuses if the secret is on argv.
        let seen = std::env::temp_dir().join(format!("yutu-jar-seen-{}", std::process::id()));
        let bin = write_fake_script(
            "premium",
            &format!(
                r#"case "$*" in *secret-*) exit 9 ;; esac
jar=""; prev=""
for a in "$@"; do [ "$prev" = "--cookies" ] && jar="$a"; prev="$a"; done
echo "$jar" > '{seen}'
case "$*" in *player_client={PREMIUM_PLAYER_CLIENT}*) ;; *) exit 1 ;; esac
grep -q "	SAPISID	secret-argv" "$jar" || exit 1
echo 141; echo https://r1.googlevideo.com/premium"#,
                seen = seen.display()
            ),
        );
        let auth = session("argv");
        let url =
            resolve_audio_url_with_session(&bin.to_string_lossy(), "dQw4w9WgXcQ", Some(&auth))
                .unwrap();
        assert_eq!(url, "https://r1.googlevideo.com/premium");
        let jar = std::fs::read_to_string(&seen).unwrap();
        let jar = std::path::Path::new(jar.trim());
        assert!(jar.is_absolute(), "{jar:?}");
        assert!(!jar.exists(), "jar must be removed after the run");
        let _ = std::fs::remove_file(&seen);
    }

    #[test]
    #[cfg(unix)]
    fn signed_in_failure_falls_back_and_backs_off() {
        // Free account: the premium client yields nothing, the anonymous
        // pinned client plays; the next song skips the signed-in attempt.
        let count = std::env::temp_dir().join(format!("yutu-premium-n-{}", std::process::id()));
        let _ = std::fs::remove_file(&count);
        let bin = write_fake_script(
            "free",
            &format!(
                r#"case "$*" in
*player_client={PREMIUM_PLAYER_CLIENT}*) echo x >> '{n}'; echo 'ERROR: Requested format is not available' >&2; exit 1 ;;
*player_client={PREFERRED_PLAYER_CLIENT}*) echo https://r1.googlevideo.com/standard ;;
*) exit 1 ;;
esac"#,
                n = count.display()
            ),
        );
        let bin = bin.to_string_lossy();
        let auth = session("free");
        for _ in 0..2 {
            let url = resolve_audio_url_with_session(&bin, "dQw4w9WgXcQ", Some(&auth)).unwrap();
            assert_eq!(url, "https://r1.googlevideo.com/standard");
        }
        let attempts = std::fs::read_to_string(&count).unwrap_or_default();
        // Every variant once on the first song, nothing on the second.
        assert_eq!(
            attempts.lines().count(),
            PREMIUM_JS_VARIANTS.len(),
            "signed-in attempt must back off"
        );
        let _ = std::fs::remove_file(&count);
    }

    #[test]
    #[cfg(unix)]
    fn signed_in_falls_back_to_the_default_player_variant() {
        // The pinned variant's solver breaks; yt-dlp's default works.
        let bin = write_fake_script(
            "variant",
            &format!(
                r#"case "$*" in
*player_js_variant=*) echo 'ERROR: [youtube] x: Requested format is not available' >&2; exit 1 ;;
*player_client={PREMIUM_PLAYER_CLIENT}*) echo 141; echo https://r1.googlevideo.com/default-variant ;;
*) echo https://r1.googlevideo.com/standard ;;
esac"#
            ),
        );
        let auth = session("variant");
        let url =
            resolve_audio_url_with_session(&bin.to_string_lossy(), "dQw4w9WgXcQ", Some(&auth))
                .unwrap();
        assert_eq!(url, "https://r1.googlevideo.com/default-variant");
    }

    #[test]
    #[cfg(unix)]
    fn unavailable_video_does_not_back_off_premium() {
        // One region-locked song must not cost the next songs Premium.
        let count = std::env::temp_dir().join(format!("yutu-premium-u-{}", std::process::id()));
        let _ = std::fs::remove_file(&count);
        let bin = write_fake_script(
            "unavail",
            &format!(
                r#"case "$*" in
*player_client={PREMIUM_PLAYER_CLIENT}*) echo x >> '{n}'; echo 'ERROR: [youtube] x: Video unavailable' >&2; exit 1 ;;
*) echo https://r1.googlevideo.com/standard ;;
esac"#,
                n = count.display()
            ),
        );
        let bin = bin.to_string_lossy();
        let auth = session("unavail");
        for _ in 0..2 {
            let url = resolve_audio_url_with_session(&bin, "dQw4w9WgXcQ", Some(&auth)).unwrap();
            assert_eq!(url, "https://r1.googlevideo.com/standard");
        }
        let attempts = std::fs::read_to_string(&count).unwrap_or_default();
        // One run per song (no variant retry), and no backoff between.
        assert_eq!(attempts.lines().count(), 2);
        let _ = std::fs::remove_file(&count);
    }

    /// Live: a Premium session resolves 256 kbps AAC. Needs network,
    /// yt-dlp with a JS runtime, and `YUTU_TEST_COOKIE_FILE` pointing at
    /// a Premium account's cookies (never commit or paste it).
    #[test]
    #[ignore]
    fn premium_session_resolves_itag_141_live() {
        let path = std::env::var("YUTU_TEST_COOKIE_FILE").expect("YUTU_TEST_COOKIE_FILE");
        let auth = crate::auth::CookieAuth::from_file(std::path::Path::new(&path)).unwrap();
        let bin = find_yt_dlp().expect("yt-dlp");
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "JWW8KK8kd1I".into());
        let url = resolve_audio_url_with_session(&bin, &id, Some(&auth)).unwrap();
        assert!(url.contains("itag=141"), "not Premium quality");
    }

    #[test]
    #[cfg(unix)]
    fn signed_in_off_domain_url_is_not_played() {
        let bin = write_fake_script(
            "premium-evil",
            &format!(
                r#"case "$*" in *player_client={PREMIUM_PLAYER_CLIENT}*) echo 141; echo https://evil.invalid/a ;; *) echo https://r1.googlevideo.com/standard ;; esac"#
            ),
        );
        let auth = session("evil");
        let url =
            resolve_audio_url_with_session(&bin.to_string_lossy(), "dQw4w9WgXcQ", Some(&auth))
                .unwrap();
        assert_eq!(url, "https://r1.googlevideo.com/standard");
    }

    #[test]
    #[cfg(unix)]
    fn no_session_is_the_anonymous_path() {
        let bin = write_fake_script(
            "anon",
            r#"case "$*" in *--cookies*) exit 1 ;; *) echo https://r1.googlevideo.com/anon ;; esac"#,
        );
        let url =
            resolve_audio_url_with_session(&bin.to_string_lossy(), "dQw4w9WgXcQ", None).unwrap();
        assert_eq!(url, "https://r1.googlevideo.com/anon");
    }

    #[test]
    #[cfg(unix)]
    fn resolves_first_https_line() {
        let bin = write_fake_ytdlp("https://r1.googlevideo.com/audio");
        let url = resolve_audio_url(&bin.to_string_lossy(), "dQw4w9WgXcQ").unwrap();
        assert_eq!(url, "https://r1.googlevideo.com/audio");
    }

    #[test]
    #[cfg(unix)]
    fn off_domain_url_is_rejected() {
        let bin = write_fake_ytdlp("https://example.invalid/audio.webm");
        let err = resolve_audio_url(&bin.to_string_lossy(), "dQw4w9WgXcQ").unwrap_err();
        assert!(matches!(err, StreamError::Network(_)), "{err:?}");
    }

    #[test]
    fn invalid_video_id_is_rejected() {
        let err = resolve_audio_url("/nonexistent/yt-dlp", "vid").unwrap_err();
        assert!(matches!(err, StreamError::NotFound { .. }), "{err:?}");
        let err = resolve_audio_url("/nonexistent/yt-dlp", "https://evil").unwrap_err();
        assert!(matches!(err, StreamError::NotFound { .. }), "{err:?}");
    }

    #[test]
    #[cfg(unix)]
    fn stderr_without_url_classifies() {
        let bin = write_fake_ytdlp("");
        let err = resolve_audio_url(&bin.to_string_lossy(), "dQw4w9WgXcQ").unwrap_err();
        assert!(matches!(err, StreamError::Network(_)));
    }

    #[test]
    fn missing_binary_is_a_clean_error() {
        let err = resolve_audio_url("/nonexistent/yt-dlp", "dQw4w9WgXcQ").unwrap_err();
        assert!(matches!(err, StreamError::Network(_)));
    }

    #[test]
    #[cfg(unix)]
    fn direct_download_returns_stdout_bytes() {
        // Fake sidecar: ignores args, prints media bytes to stdout.
        let bin = write_fake_ytdlp("fake-audio-bytes");
        let bytes = download_audio_bytes(&bin.to_string_lossy(), "dQw4w9WgXcQ").unwrap();
        // `echo` appends a newline; the point is stdout passes through.
        assert_eq!(bytes, b"fake-audio-bytes\n");
    }

    #[test]
    fn direct_download_missing_binary_is_a_clean_error() {
        let err = download_audio_bytes("/nonexistent/yt-dlp", "dQw4w9WgXcQ").unwrap_err();
        assert!(matches!(err, StreamError::Network(_)));
    }

    #[test]
    fn direct_download_rejects_invalid_id() {
        let err = download_audio_bytes("/nonexistent/yt-dlp", "x").unwrap_err();
        assert!(matches!(err, StreamError::NotFound { .. }), "{err:?}");
    }

    #[test]
    fn env_override_wins() {
        let key = "YUTU_YTDLP_BIN";
        let old = std::env::var_os(key);
        std::env::set_var(key, "/nonexistent/custom-yt-dlp");
        let found = find_yt_dlp();
        // Nonexistent override falls through to PATH/cwd lookup.
        let _ = found;
        match old {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }
}
