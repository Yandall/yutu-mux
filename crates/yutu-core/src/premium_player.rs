//! Signed-in Premium audio (256 kbps AAC, itag 141) without a yt-dlp
//! run: one signed-in `player` POST as the YouTube Music web client
//! (`WEB_REMIX`), then the stream URL's `n` and signature challenges
//! solved by yt-dlp's own EJS solver (bundled, `assets/ejs/`) in a
//! sandboxed Deno or Node. A yt-dlp run does the same steps but starts
//! Python, downloads the watch page and re-reads the player each time
//! (~3-4s); here the player script is downloaded and preprocessed once
//! per player version (memory + `<data>/player/`), so a song costs one
//! request plus one short solve.
//!
//! Rules:
//! - Cookies only go to the `player` POST (same `SAPISIDHASH` scheme as
//!   search). The JS runtime only sees the player script and the
//!   challenges, with no permissions (Deno's default sandbox, Node's
//!   `--permission`), never cookies.
//! - Premium is read from the answer itself: itag 141 is offered only to
//!   Premium accounts. A plain song (ATV) without it, from a session that
//!   never showed Premium, means the account has none ([`PremiumMiss::NotPremium`]);
//!   other videos without it just play at standard quality.
//! - Any engine failure (no runtime, solver, network, player script) is
//!   [`PremiumMiss::Engine`]: the caller falls back to yt-dlp's signed-in
//!   run, and repeated ones rest this path for [`BACKOFF`].
//! - Player variants mirror [`crate::ytdlp::PREMIUM_JS_VARIANTS`]: `tv`
//!   first (the solver lagged behind `main` before), `main` as fallback,
//!   the last one that solved tried first.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::auth::CookieAuth;
use crate::raw_search::{with_auth, SearchAuth, ORIGIN};

const PLAYER_URL: &str = "https://music.youtube.com/youtubei/v1/player?prettyPrint=false";
const IFRAME_API_URL: &str = "https://www.youtube.com/iframe_api";
/// `INNERTUBE_CONTEXT_CLIENT_NAME` of `WEB_REMIX`.
const CLIENT_ID: &str = "67";
/// The Premium-only 256 kbps AAC format.
pub const PREMIUM_ITAG: u64 = 141;

/// Bundled yt-dlp/ejs version; part of the disk cache key, so a solver
/// update never reuses a player preprocessed by the old one.
pub const SOLVER_VERSION: &str = "0.8.0";
const SOLVER_LIB: &str = include_str!("../assets/ejs/yt.solver.lib.min.js");
const SOLVER_CORE: &str = include_str!("../assets/ejs/yt.solver.core.min.js");

/// Player script variants (yt-dlp's names and paths), best first.
const VARIANTS: [(&str, &str); 2] = [
    ("tv", "tv-player-ias.vflset/tv-player-ias.js"),
    ("main", "player_ias.vflset/en_US/base.js"),
];
/// Index into [`VARIANTS`] that last solved.
static VARIANT_OK: AtomicUsize = AtomicUsize::new(0);

/// How long a looked-up player version is trusted (YouTube rolls new
/// players every few days).
const PLAYER_ID_TTL: Duration = Duration::from_secs(3600);
/// Rest after an engine failure.
pub const BACKOFF: Duration = Duration::from_secs(10 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const PLAYER_JS_TIMEOUT: Duration = Duration::from_secs(30);
/// Preprocessing parses the whole player (a few MB): once per version.
const PREPARE_TIMEOUT: Duration = Duration::from_secs(60);
const SOLVE_TIMEOUT: Duration = Duration::from_secs(15);

/// A Premium stream ready to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PremiumStream {
    pub url: String,
    pub content_length: Option<u64>,
}

/// Why no Premium stream came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PremiumMiss {
    /// A plain song without Premium audio, from a session that never
    /// showed Premium: the account has none.
    NotPremium,
    /// This video has no Premium audio (or does not play signed in):
    /// standard quality plays it.
    NoPremiumAudio,
    /// The path itself failed; yt-dlp's signed-in run may still work.
    Engine(String),
}

static BACKED_OFF_AT: Mutex<Option<Instant>> = Mutex::new(None);
/// Sessions (keyed fingerprints) that were served Premium audio.
static PREMIUM_SEEN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static PLAYER_ID: Mutex<Option<(String, Instant)>> = Mutex::new(None);
/// The preprocessed player in memory (one at a time).
static PREPARED: Mutex<Option<Prepared>> = Mutex::new(None);
/// One preparation at a time: a boot warm-up and the first song share it.
static PREPARE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Debug, Clone)]
struct Prepared {
    key: String,
    sts: u64,
    code: Arc<String>,
}

/// True while the path rests after an engine failure.
pub fn backed_off() -> bool {
    BACKED_OFF_AT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|at| at.elapsed() < BACKOFF)
}

/// Rest the path for [`BACKOFF`]; `reason` is logged, never shown.
pub fn back_off(reason: &str) {
    let mut at = BACKED_OFF_AT.lock().unwrap_or_else(|e| e.into_inner());
    if at.is_none_or(|t| t.elapsed() >= BACKOFF) {
        crate::app_log::warn(
            "yutu-stream",
            format_args!(
                "native Premium resolver paused for {} min: {reason}",
                BACKOFF.as_secs() / 60
            ),
        );
    }
    *at = Some(Instant::now());
}

fn clear_backoff() {
    *BACKED_OFF_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn premium_seen(fp: u64) -> bool {
    PREMIUM_SEEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|s| s.contains(&fp))
}

fn mark_premium(fp: u64) {
    PREMIUM_SEEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(fp);
}

// region: JS runtime

/// A JavaScript runtime the solver runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsRuntime {
    pub path: String,
    pub kind: RuntimeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    Deno,
    /// Node with its major and minor version (the permission flag
    /// changed name in 23.5).
    Node(u32, u32),
}

impl JsRuntime {
    /// Arguments that run a script from stdin with no permissions.
    fn args(&self) -> Vec<&'static str> {
        match self.kind {
            RuntimeKind::Deno => vec![
                "run",
                "--ext=js",
                "--no-code-cache",
                "--no-prompt",
                "--no-remote",
                "--no-lock",
                "--node-modules-dir=none",
                "--no-config",
                "--no-npm",
                "-",
            ],
            RuntimeKind::Node(major, minor) if (major, minor) >= (23, 5) => {
                vec!["--permission", "-"]
            }
            RuntimeKind::Node(..) => vec![
                "--experimental-permission",
                "--no-warnings=ExperimentalWarning",
                "-",
            ],
        }
    }
}

/// Deno first (sandboxed by default), then Node 20+. Looked up like the
/// yt-dlp sidecar: `YUTU_JS_RUNTIME` (absolute), the executable's own
/// directory, then absolute `PATH` entries, never the current directory.
/// Cached for the process (it runs a `node --version` once).
pub fn find_js_runtime() -> Option<JsRuntime> {
    static FOUND: OnceLock<Option<JsRuntime>> = OnceLock::new();
    FOUND.get_or_init(locate_js_runtime).clone()
}

fn locate_js_runtime() -> Option<JsRuntime> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("YUTU_JS_RUNTIME").map(PathBuf::from) {
        if path.is_absolute() && crate::ytdlp::is_executable_file(&path) {
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            if let Some(rt) = runtime_at(&path, name.starts_with("node")) {
                return Some(rt);
            }
        }
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        dirs.push(dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|d| d.is_absolute()));
    }
    for (name, node) in [("deno", false), ("node", true)] {
        for dir in &dirs {
            for file in [name.to_string(), format!("{name}.exe")] {
                let candidate = dir.join(file);
                if crate::ytdlp::is_executable_file(&candidate) {
                    if let Some(rt) = runtime_at(&candidate, node) {
                        return Some(rt);
                    }
                }
            }
        }
    }
    None
}

fn runtime_at(path: &Path, node: bool) -> Option<JsRuntime> {
    let path_str = path.to_string_lossy().into_owned();
    if !node {
        return Some(JsRuntime {
            path: path_str,
            kind: RuntimeKind::Deno,
        });
    }
    let out = crate::ytdlp::sidecar_command(&path_str)
        .arg("--version")
        .output()
        .ok()?;
    let (major, minor) = parse_node_version(&String::from_utf8_lossy(&out.stdout))?;
    // Node's permission model arrived in 20.
    (major >= 20).then_some(JsRuntime {
        path: path_str,
        kind: RuntimeKind::Node(major, minor),
    })
}

/// `v22.23.3` into `(22, 23)`.
fn parse_node_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

// endregion

// region: solver

/// The script handed to the runtime: the solver, then one `jsc` call
/// whose result (or thrown error) is printed as one JSON line.
fn solver_script(input: &Value) -> String {
    format!(
        "{SOLVER_LIB}\nObject.assign(globalThis, lib);\n{SOLVER_CORE}\n\
         let __out;\n\
         try {{ __out = jsc({input}); }} catch (e) {{ __out = {{ type: \"error\", error: String((e && e.stack) || e) }}; }}\n\
         console.log(JSON.stringify(__out));\n"
    )
}

/// Run the solver on `input`; errors carry the solver's own message.
async fn run_solver(rt: &JsRuntime, input: &Value, limit: Duration) -> Result<Value, String> {
    use tokio::io::AsyncWriteExt;
    let mut cmd = tokio::process::Command::from(crate::ytdlp::sidecar_command(&rt.path));
    cmd.args(rt.args())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("start {}: {e}", rt.path))?;
    let script = solver_script(input);
    let mut stdin = child.stdin.take().ok_or("solver stdin missing")?;
    let run = async move {
        stdin
            .write_all(script.as_bytes())
            .await
            .map_err(|e| format!("solver stdin: {e}"))?;
        drop(stdin);
        child
            .wait_with_output()
            .await
            .map_err(|e| format!("solver run: {e}"))
    };
    let out = tokio::time::timeout(limit, run)
        .await
        .map_err(|_| format!("solver timed out after {}s", limit.as_secs()))??;
    parse_solver_output(&String::from_utf8_lossy(&out.stdout)).map_err(|e| {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: String = stderr.trim().chars().take(300).collect();
        if tail.is_empty() {
            e
        } else {
            format!("{e} ({tail})")
        }
    })
}

/// The last JSON line of the solver's output; a `type: "error"` answer
/// is an error.
fn parse_solver_output(stdout: &str) -> Result<Value, String> {
    let line = stdout
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with('{'))
        .ok_or("solver printed no answer")?;
    let value: Value = serde_json::from_str(line).map_err(|e| format!("solver answer: {e}"))?;
    if value["type"] == "error" {
        return Err(format!(
            "solver: {}",
            value["error"]
                .as_str()
                .unwrap_or("unknown error")
                .lines()
                .next()
                .unwrap_or("")
        ));
    }
    Ok(value)
}

/// What a song's stream URL asks to be solved.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Challenge {
    /// Base stream URL (signature not applied yet).
    url: String,
    /// The `n` throttling parameter, when present.
    n: Option<String>,
    /// The ciphered signature and the query key it goes under.
    sig: Option<(String, String)>,
    content_length: Option<u64>,
}

/// The solver input for one song's challenges on a preprocessed player.
fn solve_input(code: &str, ch: &Challenge) -> Value {
    let mut requests = Vec::new();
    if let Some(n) = &ch.n {
        requests.push(json!({"type": "n", "challenges": [n]}));
    }
    if let Some((s, _)) = &ch.sig {
        requests.push(json!({"type": "sig", "challenges": [s]}));
    }
    json!({"type": "preprocessed", "preprocessed_player": code, "requests": requests})
}

/// `(n answer, sig answer)` from a solve answer, in request order.
fn read_answers(
    answer: &Value,
    ch: &Challenge,
) -> Result<(Option<String>, Option<String>), String> {
    let responses = answer["responses"]
        .as_array()
        .ok_or("solver: no responses")?;
    let mut it = responses.iter();
    let mut take = |challenge: &str| -> Result<String, String> {
        let r = it.next().ok_or("solver: missing response")?;
        if r["type"] != "result" {
            return Err(format!(
                "solver: {}",
                r["error"]
                    .as_str()
                    .unwrap_or("error")
                    .lines()
                    .next()
                    .unwrap_or("")
            ));
        }
        r["data"][challenge]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| "solver: no answer for the challenge".to_string())
    };
    let n = ch.n.as_deref().map(&mut take).transpose()?;
    let sig = ch.sig.as_ref().map(|(s, _)| take(s)).transpose()?;
    Ok((n, sig))
}

/// The playable URL: `n` replaced by its answer, the signature added
/// under its key.
fn apply_answers(ch: &Challenge, n: Option<&str>, sig: Option<&str>) -> Result<String, String> {
    let mut url = url::Url::parse(&ch.url).map_err(|e| format!("stream URL: {e}"))?;
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| {
            let v = match (k.as_ref(), n) {
                ("n", Some(answer)) => answer.to_string(),
                _ => v.into_owned(),
            };
            (k.into_owned(), v)
        })
        .collect();
    {
        let mut q = url.query_pairs_mut();
        q.clear();
        for (k, v) in &pairs {
            q.append_pair(k, v);
        }
        if let (Some((_, key)), Some(answer)) = (&ch.sig, sig) {
            q.append_pair(key, answer);
        }
    }
    let out = String::from(url);
    if !crate::security::is_allowed_stream_url(&out) {
        return Err("solved URL left googlevideo".into());
    }
    Ok(out)
}

// endregion

// region: player script

/// The current player version out of the iframe API script
/// (`player\/0004de42\/` or `player/0004de42/`).
fn parse_player_id(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(i) = rest.find("player") {
        let after = rest[i + "player".len()..].trim_start_matches('\\');
        if let Some(tail) = after.strip_prefix('/') {
            let id: String = tail.chars().take_while(char::is_ascii_hexdigit).collect();
            let next = tail[id.len()..].trim_start_matches('\\');
            if id.len() == 8 && next.starts_with('/') {
                return Some(id);
            }
        }
        rest = &rest[i + 1..];
    }
    None
}

/// `signatureTimestamp:20384` (or `sts:20384`) out of the player script.
fn parse_sts(code: &str) -> Option<u64> {
    for key in ["signatureTimestamp", "sts"] {
        let mut rest = code;
        while let Some(i) = rest.find(key) {
            let tail = rest[i + key.len()..].trim_start();
            if let Some(tail) = tail.strip_prefix(':') {
                let digits: String = tail
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                if digits.len() == 5 {
                    return digits.parse().ok();
                }
            }
            rest = &rest[i + key.len()..];
        }
    }
    None
}

async fn http_text(url: &str, limit: Duration) -> Result<String, String> {
    let resp = crate::shared_client()
        .get(url)
        .timeout(limit)
        .header("User-Agent", crate::innertube::USER_AGENT)
        .send()
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{url}: HTTP {}", resp.status()));
    }
    resp.text().await.map_err(|e| format!("{url}: {e}"))
}

async fn player_id() -> Result<String, String> {
    let cached = PLAYER_ID.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some((id, at)) = cached {
        if at.elapsed() < PLAYER_ID_TTL {
            return Ok(id);
        }
    }
    let text = http_text(IFRAME_API_URL, REQUEST_TIMEOUT).await?;
    let id = parse_player_id(&text).ok_or("no player version in the iframe API")?;
    *PLAYER_ID.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.clone(), Instant::now()));
    Ok(id)
}

fn cache_key(id: &str, variant: &str) -> String {
    format!("{id}-{variant}-ejs{SOLVER_VERSION}")
}

/// The preprocessed player for `id` + `variant`: memory, then disk,
/// then download + preprocess (written back, older players removed).
async fn prepare(
    rt: &JsRuntime,
    cache_dir: &Path,
    id: &str,
    variant: usize,
) -> Result<Prepared, String> {
    let key = cache_key(id, VARIANTS[variant].0);
    let in_memory = || {
        PREPARED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|p| p.key == key)
    };
    if let Some(p) = in_memory() {
        return Ok(p);
    }
    let _guard = PREPARE_LOCK.lock().await;
    if let Some(p) = in_memory() {
        return Ok(p);
    }
    let (code_path, sts_path) = (
        cache_dir.join(format!("{key}.js")),
        cache_dir.join(format!("{key}.sts")),
    );
    let from_disk = std::fs::read_to_string(&code_path).ok().zip(
        std::fs::read_to_string(&sts_path)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok()),
    );
    let prepared = match from_disk {
        Some((code, sts)) => Prepared {
            key: key.clone(),
            sts,
            code: Arc::new(code),
        },
        None => {
            let started = Instant::now();
            let url = format!(
                "https://www.youtube.com/s/player/{id}/{}",
                VARIANTS[variant].1
            );
            let player = http_text(&url, PLAYER_JS_TIMEOUT).await?;
            let sts = parse_sts(&player).ok_or("no signature timestamp in the player")?;
            let input = json!({"type": "player", "player": player, "requests": [], "output_preprocessed": true});
            let answer = run_solver(rt, &input, PREPARE_TIMEOUT).await?;
            let code = answer["preprocessed_player"]
                .as_str()
                .ok_or("solver returned no preprocessed player")?
                .to_string();
            store_prepared(cache_dir, &key, &code, sts);
            crate::app_log::info(
                "yutu-stream",
                format_args!(
                    "prepared player {key} in {} ms",
                    started.elapsed().as_millis()
                ),
            );
            Prepared {
                key: key.clone(),
                sts,
                code: Arc::new(code),
            }
        }
    };
    *PREPARED.lock().unwrap_or_else(|e| e.into_inner()) = Some(prepared.clone());
    Ok(prepared)
}

/// Best effort: a failed write only costs a re-preparation next launch.
fn store_prepared(cache_dir: &Path, key: &str, code: &str, sts: u64) {
    if std::fs::create_dir_all(cache_dir).is_err() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(cache_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = name.ends_with(".js") || name.ends_with(".sts");
            if ours && !name.starts_with(key) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let _ = std::fs::write(cache_dir.join(format!("{key}.js")), code);
    let _ = std::fs::write(cache_dir.join(format!("{key}.sts")), sts.to_string());
}

/// Download and preprocess the current player ahead of the first song
/// (startup, signed-in sessions). Quiet on failure: the first resolve
/// retries it.
pub async fn warm(cache_dir: PathBuf) {
    let Some(rt) = tokio::task::spawn_blocking(find_js_runtime)
        .await
        .ok()
        .flatten()
    else {
        return;
    };
    let result = async {
        let id = player_id().await?;
        prepare(
            &rt,
            &cache_dir,
            &id,
            VARIANT_OK.load(Ordering::Relaxed) % VARIANTS.len(),
        )
        .await
    }
    .await;
    if let Err(e) = result {
        crate::app_log::info("yutu-stream", format_args!("player warm-up: {e}"));
    }
}

// endregion

// region: resolve

/// The signed-in `player` request body.
fn player_body(video_id: &str, sts: u64) -> Value {
    json!({
        "context": crate::innertube::web_context(),
        "videoId": video_id,
        "playbackContext": {
            "contentPlaybackContext": {
                "signatureTimestamp": sts,
                "html5Preference": "HTML5_PREF_WANTS",
            }
        },
        "contentCheckOk": true,
        "racyCheckOk": true,
    })
}

async fn post_player(video_id: &str, auth: &CookieAuth, sts: u64) -> Result<Value, String> {
    let body = player_body(video_id, sts);
    let version = body
        .pointer("/context/client/clientVersion")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let request = crate::shared_client()
        .post(PLAYER_URL)
        .timeout(REQUEST_TIMEOUT)
        .header("User-Agent", crate::innertube::USER_AGENT)
        .header("X-Origin", ORIGIN)
        .header("Origin", ORIGIN)
        .header("Referer", "https://music.youtube.com/")
        .header("Content-Type", "application/json")
        .header("X-Goog-AuthUser", "0")
        .header("X-YouTube-Client-Name", CLIENT_ID)
        .header("X-YouTube-Client-Version", version)
        .body(body.to_string());
    let resp = with_auth(request, &SearchAuth::from_cookie(auth))
        .send()
        .await
        .map_err(|e| format!("player request: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("player returned HTTP {}", resp.status()));
    }
    resp.json().await.map_err(|e| format!("player JSON: {e}"))
}

/// The Premium format's challenges, or why there is none. `seen` says
/// whether this session already got Premium audio.
fn pick_premium(resp: &Value, seen: bool) -> Result<Challenge, PremiumMiss> {
    if resp
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        != Some("OK")
    {
        return Err(PremiumMiss::NoPremiumAudio);
    }
    let formats = resp
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let drc = |f: &&Value| f.get("isDrc").and_then(Value::as_bool).unwrap_or(false);
    let premium: Vec<&Value> = formats
        .iter()
        .filter(|f| f.get("itag").and_then(Value::as_u64) == Some(PREMIUM_ITAG))
        .collect();
    let Some(f) = premium.iter().find(|f| !drc(f)).or(premium.first()) else {
        let song = resp
            .pointer("/videoDetails/musicVideoType")
            .and_then(Value::as_str)
            == Some("MUSIC_VIDEO_TYPE_ATV");
        return Err(if song && !seen {
            PremiumMiss::NotPremium
        } else {
            PremiumMiss::NoPremiumAudio
        });
    };
    let content_length = f
        .get("contentLength")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok());
    let (url, sig) = if let Some(url) = f.get("url").and_then(Value::as_str) {
        (url.to_string(), None)
    } else {
        let cipher = f
            .get("signatureCipher")
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut url = None;
        let mut s = None;
        let mut sp = "signature".to_string();
        for (k, v) in url::form_urlencoded::parse(cipher.as_bytes()) {
            match k.as_ref() {
                "url" => url = Some(v.into_owned()),
                "s" => s = Some(v.into_owned()),
                "sp" => sp = v.into_owned(),
                _ => {}
            }
        }
        match (url, s) {
            (Some(url), Some(s)) => (url, Some((s, sp))),
            _ => return Err(PremiumMiss::Engine("unreadable signature cipher".into())),
        }
    };
    if !crate::security::is_allowed_stream_url(&url) {
        return Err(PremiumMiss::Engine("player returned untrusted URL".into()));
    }
    let n = url::Url::parse(&url).ok().and_then(|u| {
        u.query_pairs()
            .find(|(k, _)| k == "n")
            .map(|(_, v)| v.into_owned())
    });
    Ok(Challenge {
        url,
        n,
        sig,
        content_length,
    })
}

/// Resolve `video_id` to Premium audio for `auth`. `cache_dir` holds the
/// preprocessed player across launches.
pub async fn resolve(
    video_id: &str,
    auth: &CookieAuth,
    cache_dir: &Path,
) -> Result<PremiumStream, PremiumMiss> {
    if !crate::security::is_valid_video_id(video_id) {
        return Err(PremiumMiss::NoPremiumAudio);
    }
    if backed_off() {
        return Err(PremiumMiss::Engine("resting".into()));
    }
    let rt = tokio::task::spawn_blocking(find_js_runtime)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| PremiumMiss::Engine("no Deno or Node 20+ found".into()))?;
    let fp = crate::ytdlp::session_fingerprint(auth);
    let result = resolve_with(&rt, video_id, auth, cache_dir, fp).await;
    match &result {
        Ok(_) => {
            clear_backoff();
            mark_premium(fp);
        }
        Err(PremiumMiss::Engine(e)) => back_off(e),
        Err(_) => {}
    }
    result
}

async fn resolve_with(
    rt: &JsRuntime,
    video_id: &str,
    auth: &CookieAuth,
    cache_dir: &Path,
    fp: u64,
) -> Result<PremiumStream, PremiumMiss> {
    let engine = PremiumMiss::Engine;
    let id = player_id().await.map_err(engine)?;
    let first = VARIANT_OK.load(Ordering::Relaxed) % VARIANTS.len();
    let prepared = prepare(rt, cache_dir, &id, first).await;
    // The signature timestamp belongs to the player version, so either
    // variant's serves the request.
    let (sts, prepared) = match prepared {
        Ok(p) => (p.sts, Some(p)),
        Err(e) => {
            crate::app_log::info(
                "yutu-stream",
                format_args!("player {}: {e}", VARIANTS[first].0),
            );
            let other = prepare(rt, cache_dir, &id, (first + 1) % VARIANTS.len())
                .await
                .map_err(engine)?;
            VARIANT_OK.store((first + 1) % VARIANTS.len(), Ordering::Relaxed);
            (other.sts, Some(other))
        }
    };
    let resp = post_player(video_id, auth, sts).await.map_err(engine)?;
    let ch = pick_premium(&resp, premium_seen(fp))?;
    if ch.n.is_none() && ch.sig.is_none() {
        return Ok(PremiumStream {
            url: ch.url,
            content_length: ch.content_length,
        });
    }
    let mut last = String::from("no player variant solved");
    let start = VARIANT_OK.load(Ordering::Relaxed) % VARIANTS.len();
    for k in 0..VARIANTS.len() {
        let v = (start + k) % VARIANTS.len();
        let p = match (&prepared, k) {
            (Some(p), 0) => p.clone(),
            _ => match prepare(rt, cache_dir, &id, v).await {
                Ok(p) => p,
                Err(e) => {
                    last = e;
                    continue;
                }
            },
        };
        let solved = run_solver(rt, &solve_input(&p.code, &ch), SOLVE_TIMEOUT)
            .await
            .and_then(|answer| read_answers(&answer, &ch))
            .and_then(|(n, sig)| apply_answers(&ch, n.as_deref(), sig.as_deref()));
        match solved {
            Ok(url) => {
                VARIANT_OK.store(v, Ordering::Relaxed);
                return Ok(PremiumStream {
                    url,
                    content_length: ch.content_length,
                });
            }
            Err(e) => {
                crate::app_log::info("yutu-stream", format_args!("player {}: {e}", VARIANTS[v].0));
                last = e;
            }
        }
    }
    Err(PremiumMiss::Engine(last))
}

// endregion

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://rr3---sn-x.googlevideo.com/videoplayback?expire=1791411186&itag=141&n=AbCdEf&c=WEB_REMIX";

    fn challenge(n: Option<&str>, sig: Option<(&str, &str)>) -> Challenge {
        Challenge {
            url: BASE.into(),
            n: n.map(str::to_string),
            sig: sig.map(|(s, k)| (s.to_string(), k.to_string())),
            content_length: Some(8_000_000),
        }
    }

    #[test]
    fn bundled_solver_matches_the_pinned_copy() {
        use sha1::{Digest, Sha1};
        let hex = |s: &str| format!("{:x}", Sha1::digest(s.as_bytes()));
        assert_eq!(hex(SOLVER_LIB), "25b1dc7ea75d732dd46a479c75409bc81c96c5bc");
        assert_eq!(hex(SOLVER_CORE), "898cad1fed7b2ee598244a1b8bf389da4050f5b0");
    }

    #[test]
    fn player_id_reads_escaped_and_plain_paths() {
        let escaped = r#"var scriptUrl = 'https:\/\/www.youtube.com\/s\/player\/0004de42\/www-widgetapi.vflset\/www-widgetapi.js';"#;
        assert_eq!(parse_player_id(escaped).as_deref(), Some("0004de42"));
        assert_eq!(
            parse_player_id("x /s/player/92eef845/player_ias.vflset/en_US/base.js").as_deref(),
            Some("92eef845")
        );
        assert_eq!(parse_player_id("no player here, player/xyz/"), None);
    }

    #[test]
    fn sts_reads_either_key() {
        assert_eq!(parse_sts("a,signatureTimestamp:20384,b"), Some(20384));
        assert_eq!(parse_sts("x={sts : 20391}"), Some(20391));
        assert_eq!(parse_sts("sts:1,signatureTimestamp:123456"), None);
    }

    #[test]
    fn node_versions_pick_the_permission_flag() {
        assert_eq!(parse_node_version("v22.23.3\n"), Some((22, 23)));
        let rt = |major, minor| JsRuntime {
            path: "node".into(),
            kind: RuntimeKind::Node(major, minor),
        };
        assert!(rt(22, 23).args().contains(&"--experimental-permission"));
        assert!(rt(23, 5).args().contains(&"--permission"));
        let deno = JsRuntime {
            path: "deno".into(),
            kind: RuntimeKind::Deno,
        };
        // No --allow-* flag ever: the player runs with no permissions.
        assert!(deno.args().iter().all(|a| !a.starts_with("--allow")));
    }

    fn fmt(itag: u64, url: bool) -> Value {
        let mut f = json!({"itag": itag, "mimeType": "audio/mp4", "contentLength": "8000000"});
        if url {
            f["url"] = json!(BASE);
        } else {
            let enc: String = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("s", "SIGSIG")
                .append_pair("sp", "sig")
                .append_pair("url", BASE)
                .finish();
            f["signatureCipher"] = json!(enc);
        }
        f
    }

    fn resp(formats: Vec<Value>, kind: &str) -> Value {
        json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"musicVideoType": kind},
            "streamingData": {"adaptiveFormats": formats},
        })
    }

    #[test]
    fn premium_format_with_a_plain_url_carries_its_n() {
        let r = resp(vec![fmt(140, true), fmt(141, true)], "MUSIC_VIDEO_TYPE_ATV");
        let ch = pick_premium(&r, false).unwrap();
        assert_eq!(ch.n.as_deref(), Some("AbCdEf"));
        assert_eq!(ch.sig, None);
        assert_eq!(ch.content_length, Some(8_000_000));
    }

    #[test]
    fn ciphered_premium_format_reads_its_signature() {
        let r = resp(vec![fmt(141, false)], "MUSIC_VIDEO_TYPE_ATV");
        let ch = pick_premium(&r, false).unwrap();
        assert_eq!(ch.sig, Some(("SIGSIG".into(), "sig".into())));
        assert_eq!(ch.url, BASE);
    }

    #[test]
    fn missing_premium_audio_tells_accounts_from_videos() {
        let song = resp(vec![fmt(140, true)], "MUSIC_VIDEO_TYPE_ATV");
        assert_eq!(pick_premium(&song, false), Err(PremiumMiss::NotPremium));
        // Once Premium was seen, a song without it is that song only.
        assert_eq!(pick_premium(&song, true), Err(PremiumMiss::NoPremiumAudio));
        let video = resp(vec![fmt(140, true)], "MUSIC_VIDEO_TYPE_UGC");
        assert_eq!(
            pick_premium(&video, false),
            Err(PremiumMiss::NoPremiumAudio)
        );
        let gone = json!({"playabilityStatus": {"status": "UNPLAYABLE"}});
        assert_eq!(pick_premium(&gone, false), Err(PremiumMiss::NoPremiumAudio));
    }

    #[test]
    fn answers_rewrite_n_and_add_the_signature() {
        let ch = challenge(Some("AbCdEf"), Some(("SIGSIG", "sig")));
        let answer = json!({"type": "result", "responses": [
            {"type": "result", "data": {"AbCdEf": "solvedN"}},
            {"type": "result", "data": {"SIGSIG": "solved/Sig="}},
        ]});
        let (n, sig) = read_answers(&answer, &ch).unwrap();
        let url = apply_answers(&ch, n.as_deref(), sig.as_deref()).unwrap();
        let parsed = url::Url::parse(&url).unwrap();
        let q: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(q["n"], "solvedN");
        assert_eq!(q["sig"], "solved/Sig=");
        assert_eq!(q["itag"], "141");
        assert!(url.starts_with("https://rr3---sn-x.googlevideo.com/videoplayback?"));
    }

    #[test]
    fn solver_errors_surface() {
        let ch = challenge(Some("AbCdEf"), None);
        let failed = json!({"type": "result", "responses": [
            {"type": "error", "error": "Failed to extract n function"},
        ]});
        assert!(read_answers(&failed, &ch)
            .unwrap_err()
            .contains("extract n"));
        let err = parse_solver_output(
            "noise\n{\"type\":\"error\",\"error\":\"unexpected structure\\nat x\"}\n",
        )
        .unwrap_err();
        assert_eq!(err, "solver: unexpected structure");
        assert!(parse_solver_output("").is_err());
    }

    #[test]
    fn solve_input_lists_only_the_challenges_present() {
        let input = solve_input("code", &challenge(Some("AbCdEf"), None));
        assert_eq!(input["type"], "preprocessed");
        assert_eq!(input["requests"].as_array().unwrap().len(), 1);
        assert_eq!(input["requests"][0]["type"], "n");
        let script = solver_script(&input);
        assert!(script.contains("Object.assign(globalThis, lib);"));
        assert!(script.ends_with("console.log(JSON.stringify(__out));\n"));
    }

    #[test]
    fn body_carries_the_signature_timestamp() {
        let b = player_body("JWW8KK8kd1I", 20384);
        assert_eq!(b["context"]["client"]["clientName"], "WEB_REMIX");
        assert_eq!(
            b["playbackContext"]["contentPlaybackContext"]["signatureTimestamp"],
            20384
        );
    }

    #[test]
    fn premium_seen_is_per_session() {
        mark_premium(42);
        assert!(premium_seen(42));
        assert!(!premium_seen(43));
    }

    /// Runs the bundled solver in the real local runtime (no network):
    /// a fake player must come back as a clean solver error, which
    /// proves the sandbox flags, the script wrapper and the output
    /// parsing end to end. Skips when no Deno or Node is installed.
    #[tokio::test]
    async fn local_runtime_runs_the_bundled_solver() {
        let Some(rt) = find_js_runtime() else {
            eprintln!("no Deno or Node: skipped");
            return;
        };
        let input = json!({"type": "player", "player": "var x = 1;", "requests": [], "output_preprocessed": true});
        let err = run_solver(&rt, &input, Duration::from_secs(30))
            .await
            .unwrap_err();
        assert!(err.contains("unexpected structure"), "{err}");
    }

    /// The per-song path in the real local runtime: a synthetic
    /// preprocessed player (the solver's own output shape: code that
    /// fills `_result.n` / `_result.sig`) answers both challenges, and
    /// the answers land in the URL. Skips without Deno or Node.
    #[tokio::test]
    async fn local_runtime_solves_with_a_preprocessed_player() {
        let Some(rt) = find_js_runtime() else {
            eprintln!("no Deno or Node: skipped");
            return;
        };
        let code = "_result.n = (x) => x.split('').reverse().join('');\n\
                    _result.sig = (s) => s.toLowerCase() + '=';";
        let ch = challenge(Some("AbCdEf"), Some(("SIGSIG", "sig")));
        let answer = run_solver(&rt, &solve_input(code, &ch), SOLVE_TIMEOUT)
            .await
            .unwrap();
        let (n, sig) = read_answers(&answer, &ch).unwrap();
        assert_eq!(n.as_deref(), Some("fEdCbA"));
        assert_eq!(sig.as_deref(), Some("sigsig="));
        let url = apply_answers(&ch, n.as_deref(), sig.as_deref()).unwrap();
        assert!(
            url.contains("n=fEdCbA") && url.contains("sig=sigsig%3D"),
            "{url}"
        );
    }

    /// Live: Premium audio for a real song with a Premium account's
    /// cookie file (`YUTU_TEST_COOKIE_FILE`); also checks the solved URL
    /// serves its last byte. Needs network and Deno or Node.
    #[tokio::test]
    #[ignore]
    async fn premium_resolves_itag_141_natively_live() {
        let path = std::env::var("YUTU_TEST_COOKIE_FILE").expect("YUTU_TEST_COOKIE_FILE");
        let auth = CookieAuth::from_file(Path::new(&path)).expect("cookie file");
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "JWW8KK8kd1I".into());
        let dir = std::env::temp_dir().join(format!("yutu-player-live-{}", std::process::id()));
        let cold = Instant::now();
        let s = resolve(&id, &auth, &dir).await.expect("premium resolve");
        eprintln!("cold (player prepared): {:?}", cold.elapsed());
        let warm = Instant::now();
        resolve(&id, &auth, &dir).await.expect("second resolve");
        eprintln!("warm: {:?}", warm.elapsed());
        assert!(s.url.contains("itag=141"), "{}", s.url);
        let len = s.content_length.expect("content length");
        let resp = reqwest::Client::new()
            .get(&s.url)
            .header("Range", format!("bytes={}-{}", len - 1, len - 1))
            .send()
            .await
            .expect("range request");
        assert_eq!(resp.status().as_u16(), 206, "solved URL refused");
        let _ = std::fs::remove_dir_all(dir);
    }
}
