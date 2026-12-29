//! Gapless-capable mpv audio backend (opt-in `mpv` feature).
//!
//! License note: this module talks to libmpv, which is licensed LGPL-2.1+
//! and provided as a dynamically linked system library (`/usr/lib/libmpv.so`,
//! it is NOT vendored and no libmpv source is included here). All code in
//! this file remains MIT like the rest of the workspace, but a binary built
//! with `--features mpv` links a copyleft (LGPL) library at runtime: the
//! same opt-in pattern this project previously used for GPL-adjacent code:
//! default builds stay pure MIT with no libmpv dependency, and only an
//! explicit `mpv` feature flag pulls the LGPL link in.
//!
//! Backend notes (v1):
//! - Synchronous, small API surface; no background threads are spawned (mpv
//!   runs its own internal playback core, but we never poll events in v1).
//! - Gapless transitions: the handle is created with `gapless-audio=yes` so
//!   consecutive `loadfile ... append` playlist additions play gaplessly.
//!   v1 `load_url`/`load_file` use `replace` (single-track) semantics;
//!   true queued-gapless playback is future work.
//! - Headless: video output is disabled (`vo=null`, `audio-display=no`); mpv
//!   is used as an audio engine only.
//! - Volume mapping: caller range `0.0..=1.0` is clamped and scaled to mpv's
//!   `volume` property range `0..=100` (see [`volume_to_mpv`]).
//! - EQ mapping: the 10 bands of [`crate::eq::EqPreset`] map to one mpv `af`
//!   filter chain of 10 FFmpeg `equalizer` biquad sections, one per band:
//!   `equalizer=f={FREQ}:t=o:w=1:g={GAIN}` joined with commas and applied via
//!   the `af` property (see [`af_chain_for_gains`]). This reuses the exact
//!   format of [`crate::eq::EqPreset::to_mpv_af_chain`]. Each section is a
//!   1-octave-wide peaking filter at its band center (the centers are
//!   octave-spaced, so the chain is a true octave graphic EQ); gains are
//!   defensively clamped to +/-12 dB because `EqPreset` fields are public
//!   and may bypass validation. Applying a preset replaces
//!   the whole `af` chain and may cause a brief audible re-init glitch.
//! - Volume leveling: an optional FFmpeg `loudnorm` stage (see
//!   [`LEVELING_FILTER`]) appended after the EQ in the same `af` chain,
//!   so every song plays near one loudness target (Spotify-style "normalize
//!   volume"). EQ and leveling share the one property, so the backend
//!   remembers both halves and always pushes the full chain
//!   (see [`af_chain_with_leveling`]).
//! - Karaoke (`karaoke` feature): songs play through the separation
//!   engine ([`crate::karaoke`]) as a 4-channel stream (music pair,
//!   vocals pair), and a stage at the front of the chain
//!   ([`karaoke_filter`]) mixes the vocals back in at the slider's
//!   level. The level changes live through `af-command` (no chain
//!   re-init, no glitch); a limiter keeps the remix from clipping.
//! - `load_bytes` spills audio to a temp file (`std::env::temp_dir`) because
//!   libmpv loads from paths/URLs, not memory; spilled files are removed
//!   best-effort on `stop`/`Drop`.

use crate::backend::{AudioBackend, PlayerError};
use crate::eq::{EqPreset, BAND_COUNT, EQ_FREQUENCIES, MAX_GAIN_DB, MIN_GAIN_DB};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

/// Clamp a caller volume (`0.0..=1.0`) and scale it to mpv's `volume`
/// property range (`0..=100`). Non-finite input maps to silence (0.0).
#[must_use]
pub fn volume_to_mpv(volume: f32) -> f64 {
    let clamped = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    f64::from(clamped) * 100.0
}

/// Clamp one EQ gain to the valid +/-12 dB range. Non-finite input maps to
/// `0.0 dB` (no cut/boost) instead of propagating NaN into the filter chain.
#[must_use]
pub fn clamp_eq_gain(gain_db: f32) -> f32 {
    if !gain_db.is_finite() {
        return 0.0;
    }
    gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB)
}

/// Spectrum analyzer bands (Winamp's 19 bars), log-spaced centers
/// from [`SPECTRUM_LOW_HZ`] to [`SPECTRUM_HIGH_HZ`].
pub const SPECTRUM_BANDS: usize = 19;
pub const SPECTRUM_LOW_HZ: f32 = 40.0;
pub const SPECTRUM_HIGH_HZ: f32 = 16000.0;

/// Center frequency of one analyzer band.
#[must_use]
pub fn spectrum_band_hz(band: usize) -> f32 {
    let t = band as f32 / (SPECTRUM_BANDS - 1) as f32;
    SPECTRUM_LOW_HZ * (SPECTRUM_HIGH_HZ / SPECTRUM_LOW_HZ).powf(t)
}

/// The analyzer at the end of every `af` chain. libmpv hands out no
/// raw audio, so the bands are measured inside the filter graph: a
/// mono copy of the sound splits into [`SPECTRUM_BANDS`] half-octave
/// `bandpass` filters, merged as extra channels beside the real ones
/// so one `astats` (reset per frame) tags each band's level as frame
/// metadata, then `pan` keeps only the real stereo pair. The audio
/// heard is untouched (forced to stereo); the app reads the levels
/// back as `af-metadata` ([`MpvBackend::spectrum_db`]). Last in the
/// chain: it measures what is heard, after the EQ and preamp.
#[must_use]
pub fn meter_filter() -> String {
    let n = SPECTRUM_BANDS;
    let splits: String = (0..n).map(|i| format!("[b{i}]")).collect();
    let bands: Vec<String> = (0..n)
        .map(|i| {
            format!(
                "[b{i}]bandpass=f={:.0}:t=o:w=0.5[c{i}]",
                spectrum_band_hz(i)
            )
        })
        .collect();
    let merged: String = (0..n).map(|i| format!("[c{i}]")).collect();
    format!(
        "@yutumeter:lavfi=[aformat=channel_layouts=stereo,asplit=2[o][m];\
         [m]pan=mono|c0=0.5*c0+0.5*c1,asplit={n}{splits};{};\
         [o]{merged}amerge=inputs={},\
         astats=metadata=1:reset=1:measure_perchannel=RMS_level:measure_overall=none,\
         pan=stereo|c0=c0|c1=c1]",
        bands.join(";"),
        n + 1
    )
}

/// A chain with the analyzer appended.
pub fn with_meter(chain: &str) -> String {
    if chain.is_empty() {
        meter_filter()
    } else {
        format!("{chain},{}", meter_filter())
    }
}

/// The `af` label of the karaoke stage (target of `af-command`).
const KARAOKE_LABEL: &str = "yutukaraoke";

/// Peak the karaoke remix is limited to: music without its vocals can
/// peak above the original mix. Full scale, so a remix at full vocals
/// (karaoke just turned off) is the original song, untouched.
pub const KARAOKE_LIMIT: f64 = 1.0;

/// Vocals gain for a level (`0.0..=1.0`, 1 = as mixed).
#[must_use]
pub fn karaoke_gain(vocals: f32) -> f64 {
    if vocals.is_finite() {
        f64::from(vocals.clamp(0.0, 1.0))
    } else {
        1.0
    }
}

/// Share of the vocals' reduction taken off the whole remix as
/// headroom (see [`karaoke_headroom`]).
const KARAOKE_HEADROOM: f64 = 0.25;

/// Gain of the whole remix in front of the limiter: music without its
/// vocals peaks above the original mix (1.4 on a loud master at 10%
/// vocals), and limiting every such peak pumps the drums. Turned down
/// in step with the vocals (-2.2 dB at 10%), the limiter acts on 0.2%
/// of 50 ms stretches instead of a third of them; at full vocals
/// (karaoke off) it is 1, the song untouched.
#[must_use]
pub fn karaoke_headroom(vocals: f32) -> f64 {
    1.0 - KARAOKE_HEADROOM * (1.0 - karaoke_gain(vocals))
}

/// The karaoke stage: channels 1-2 of the karaoke stream are the music,
/// 3-4 the vocals; the vocals come back in at the level's gain, the
/// remix is turned down by [`karaoke_headroom`] and a limiter catches
/// what peaks remain. A plain stereo song passes through unchanged
/// (its extra channels are silent).
#[must_use]
pub fn karaoke_filter(vocals: f32) -> String {
    format!(
        "@{KARAOKE_LABEL}:lavfi=[aformat=sample_fmts=flt:channel_layouts=4.0,asplit=2[a][b];\
         [a]pan=stereo|c0=c0|c1=c1[m];\
         [b]pan=stereo|c0=c2|c1=c3,volume=volume={:.6}[v];\
         [m][v]amix=inputs=2:normalize=0,\
         alimiter=level_in={:.6}:limit={KARAOKE_LIMIT:.2}:level=disabled:attack=1:release=50]",
        karaoke_gain(vocals),
        karaoke_headroom(vocals)
    )
}

/// A chain with the karaoke stage in front (`None`: karaoke off).
#[must_use]
pub fn with_karaoke(chain: &str, vocals: Option<f32>) -> String {
    match vocals {
        None => chain.to_string(),
        Some(v) if chain.is_empty() => karaoke_filter(v),
        Some(v) => format!("{},{chain}", karaoke_filter(v)),
    }
}

/// An `astats` level string (dB, `-inf` for silence) as a number.
fn parse_level(raw: &str) -> Option<f32> {
    let v = raw.trim().parse::<f32>().ok()?;
    (!v.is_nan()).then_some(v)
}

/// The EQ chain with a preamp in front: a lavfi `volume` filter (dB)
/// before the bands, left out at 0 dB so a flat EQ stays an exact
/// pass-through chain.
pub fn af_chain_with_preamp(gains: &[f32; BAND_COUNT], preamp_db: f32) -> String {
    let bands = af_chain_for_gains(gains);
    let pre = clamp_eq_gain(preamp_db);
    if pre == 0.0 {
        bands
    } else {
        format!("volume=volume={pre}dB,{bands}")
    }
}

/// Build the mpv `af` filter chain for 10 band gains (order matches
/// [`crate::eq::EQ_FREQUENCIES`]). Output always equals
/// [`crate::eq::EqPreset::to_mpv_af_chain`] (both sides clamp);
/// out-of-range gains are clamped via [`clamp_eq_gain`]. Bands are 1-octave-wide
/// (`t=o:w=1`): Hertz widths are inaudible slivers on music.
#[must_use]
pub fn af_chain_for_gains(gains: &[f32; BAND_COUNT]) -> String {
    EQ_FREQUENCIES
        .iter()
        .zip(gains.iter())
        .map(|(freq, gain)| format!("equalizer=f={freq}:t=o:w=1:g={}", clamp_eq_gain(*gain)))
        .collect::<Vec<_>>()
        .join(",")
}

/// FFmpeg loudness normalizer (EBU R128, single-pass dynamic mode):
/// target -14 LUFS (the common streaming reference level), true peak
/// capped at -1 dBTP, a wide loudness range so songs keep their own
/// dynamics. It runs after the EQ so EQ boosts are leveled too.
pub const LEVELING_FILTER: &str = "loudnorm=I=-14:TP=-1:LRA=11";

/// Join the EQ chain (may be empty: nothing pushed yet) with the optional
/// leveling stage into one `af` value. Empty output clears all filters.
#[must_use]
pub fn af_chain_with_leveling(eq_chain: &str, leveling: bool) -> String {
    match (eq_chain.is_empty(), leveling) {
        (true, false) => String::new(),
        (true, true) => LEVELING_FILTER.to_string(),
        (false, false) => eq_chain.to_string(),
        (false, true) => format!("{eq_chain},{LEVELING_FILTER}"),
    }
}

fn mpv_op_err(op: &str, err: libmpv2::Error) -> PlayerError {
    PlayerError::Stream(format!("mpv {op} failed: {err}"))
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Spill in-memory audio to a uniquely named temp file for `loadfile`.
/// Uses `create_new` plus 0600 on unix so a planted symlink in the shared
/// temp dir cannot redirect the write.
fn spill_temp_bytes(bytes: &[u8]) -> Result<PathBuf, PlayerError> {
    let mut path = std::env::temp_dir();
    // Try a few counter values with exclusive create: pid reuse plus a
    // stale file must never overwrite.
    for _ in 0..100 {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        path.push(format!("yutu-mux-{}-{n}.media", std::process::id()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(mut f) => {
                    use std::io::Write as _;
                    f.write_all(bytes)
                        .map_err(|e| PlayerError::Stream(format!("mpv temp spill failed: {e}")))?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    path.pop();
                    continue;
                }
                Err(e) => {
                    return Err(PlayerError::Stream(format!("mpv temp spill failed: {e}")));
                }
            }
        }
        #[cfg(not(unix))]
        {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    use std::io::Write as _;
                    f.write_all(bytes)
                        .map_err(|e| PlayerError::Stream(format!("mpv temp spill failed: {e}")))?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    path.pop();
                    continue;
                }
                Err(e) => {
                    return Err(PlayerError::Stream(format!("mpv temp spill failed: {e}")));
                }
            }
        }
    }
    Err(PlayerError::Stream(
        "mpv temp spill failed: no fresh name".to_string(),
    ))
}

/// Gapless-capable audio backend over libmpv (`--features mpv` only).
pub struct MpvBackend {
    mpv: libmpv2::Mpv,
    temp_files: Mutex<Vec<PathBuf>>,
    /// Last EQ chain pushed (empty until the first EQ push) and the
    /// leveling flag: both halves of the one `af` property.
    eq_chain: Mutex<String>,
    leveling: AtomicBool,
    /// The spectrum analyzer ([`meter_filter`]) ends the chain. Off by
    /// default: its 19 band filters cost real CPU on every audio frame,
    /// so it only runs while something shows the bars.
    meter: AtomicBool,
    /// Vocals gain of the chain's karaoke stage (`None`: no stage).
    /// After karaoke turns off the stage stays at full vocals until
    /// the next song, so the stream keeps playing without a reload.
    karaoke: Mutex<Option<f32>>,
    /// The vocals gain written in the `af` property. Live changes
    /// (`af-command`) leave the property as it was, and mpv rebuilds
    /// the chain from it on every load: a load that needs another gain
    /// pushes it first.
    karaoke_chain: Mutex<Option<f32>>,
    /// The vocals level the user chose (karaoke on).
    karaoke_level: Mutex<f32>,
    /// The separation engine while karaoke is on, and while the song
    /// that played through it still plays.
    #[cfg(feature = "karaoke")]
    engine: Mutex<Option<crate::karaoke::KaraokeEngine>>,
    /// Karaoke's model runs on the CPU (the user's choice).
    #[cfg(feature = "karaoke")]
    karaoke_cpu: AtomicBool,
    /// Karaoke lowers only the lead vocal (the user's choice).
    #[cfg(feature = "karaoke")]
    karaoke_lead: AtomicBool,
    /// What is loaded, to reload it with or without karaoke.
    #[cfg(feature = "karaoke")]
    source: Mutex<Option<Source>>,
}

/// The loaded song: its plain target (URL or temp file), its track id,
/// and the karaoke job playing it (if any).
#[cfg(feature = "karaoke")]
#[derive(Debug, Clone)]
struct Source {
    target: String,
    key: Option<String>,
    job: Option<u64>,
}

/// No Lua in an embedded mpv: it starts one LuaJIT VM and thread per
/// built-in script (OSC, stats, console, select, positioning,
/// commands, context menu, auto profiles) plus any user scripts, and
/// none of them can show through our audio backend or video surface.
/// Best-effort like `ytdl`: older or Lua-less builds may not know
/// every option.
pub(crate) fn no_scripts(init: &libmpv2::MpvInitializer) {
    for opt in [
        "load-scripts",
        "osc",
        "load-stats-overlay",
        "load-console",
        "load-select",
        "load-positioning",
        "load-commands",
        "load-context-menu",
        "load-auto-profiles",
    ] {
        let _ = init.set_option(opt, "no");
    }
}

impl MpvBackend {
    /// Create and initialize a headless mpv instance (`vo=null`,
    /// `gapless-audio=yes`). Returns `Err` (never panics) when mpv cannot be
    /// created/initialized: e.g. headless environments or a broken install.
    pub fn new() -> Result<Self, PlayerError> {
        let mpv = libmpv2::Mpv::with_initializer(|init| {
            init.set_option("vo", "null")?;
            init.set_option("audio-display", "no")?;
            init.set_option("gapless-audio", "yes")?;
            // Read-ahead caps: the defaults (150 MiB ahead, 50 MiB
            // behind) are sized for video. 4 MiB is about two minutes
            // of 256 kbps audio ahead (one minute behind): plenty to
            // ride out network stalls, while 16 MiB held whole songs
            // (~18 MB resident). Seeks outside the window refetch by
            // range.
            init.set_option("demuxer-max-bytes", "4MiB")?;
            init.set_option("demuxer-max-back-bytes", "2MiB")?;
            // We hand mpv resolved googlevideo URLs: its ytdl_hook
            // fallback re-runs yt-dlp on those (which cannot work) after
            // any open failure, delaying the error. Best-effort: builds
            // without Lua lack the option and must still start.
            let _ = init.set_option("ytdl", "no");
            no_scripts(&init);
            Ok(())
        })
        .map_err(|e| PlayerError::NoDevice(format!("mpv init failed: {e}")))?;
        Ok(Self::from_mpv(mpv))
    }

    /// Wrap an initialized handle (registers the karaoke stream).
    fn from_mpv(mpv: libmpv2::Mpv) -> Self {
        #[cfg(feature = "karaoke")]
        if let Err(e) = crate::karaoke::stream::register(&mpv) {
            eprintln!("{e}");
        }
        Self {
            mpv,
            temp_files: Mutex::new(Vec::new()),
            eq_chain: Mutex::new(String::new()),
            leveling: AtomicBool::new(false),
            meter: AtomicBool::new(false),
            karaoke: Mutex::new(None),
            karaoke_chain: Mutex::new(None),
            karaoke_level: Mutex::new(1.0),
            #[cfg(feature = "karaoke")]
            engine: Mutex::new(None),
            #[cfg(feature = "karaoke")]
            karaoke_cpu: AtomicBool::new(false),
            #[cfg(feature = "karaoke")]
            karaoke_lead: AtomicBool::new(false),
            #[cfg(feature = "karaoke")]
            source: Mutex::new(None),
        }
    }

    /// Load a stream URL, replacing the current playlist entry.
    /// Playback starts unless the player is paused (see [`MpvBackend::play`]).
    /// Barrier: only googlevideo `https` URLs are handed to libmpv, so a
    /// compromised resolver cannot make the C backend open an attacker host
    /// or a `file://`/`edl://`/`lavf://` protocol URL.
    pub fn load_url(&self, url: &str) -> Result<(), PlayerError> {
        self.load_url_keyed(url, None)
    }

    /// [`Self::load_url`] for a known track id (`key`): karaoke caches
    /// separated vocals under it.
    pub fn load_url_keyed(&self, url: &str, key: Option<&str>) -> Result<(), PlayerError> {
        if !yutu_core::security::is_allowed_stream_url(url) {
            return Err(PlayerError::Stream("blocked untrusted URL".to_string()));
        }
        self.load_source(url, key)
    }

    /// Load a vetted target, through karaoke when it is on.
    fn load_source(&self, target: &str, key: Option<&str>) -> Result<(), PlayerError> {
        #[cfg(feature = "karaoke")]
        {
            let job = self.karaoke_job_for(target, key);
            self.stage_for_load(job.is_some());
            let url = job.map(crate::karaoke::stream::url);
            self.mpv
                .command("loadfile", &[url.as_deref().unwrap_or(target), "replace"])
                .map_err(|e| mpv_op_err("loadfile", e))?;
            if let Ok(mut slot) = self.source.lock() {
                *slot = Some(Source {
                    target: target.to_string(),
                    key: key.map(str::to_string),
                    job,
                });
            }
            Ok(())
        }
        #[cfg(not(feature = "karaoke"))]
        {
            let _ = key;
            self.mpv
                .command("loadfile", &[target, "replace"])
                .map_err(|e| mpv_op_err("loadfile", e))
        }
    }

    /// Load a local file path, replacing the current playlist entry.
    /// Barrier: only files inside the OS temp dir (where [`load_bytes`]
    /// spills) are accepted, resolved without following a final symlink
    /// and rejected if the canonical path escapes. Anything else is
    /// rejected so a compromised playlist row cannot make libmpv open
    /// arbitrary paths.
    pub fn load_file(&self, path: &str) -> Result<(), PlayerError> {
        self.load_file_keyed(path, None)
    }

    fn load_file_keyed(&self, path: &str, key: Option<&str>) -> Result<(), PlayerError> {
        self.load_file_within(path, &std::env::temp_dir(), key)
    }

    /// Load a song saved on this device: a regular file inside `root`
    /// (the downloads folder), under the same barrier as
    /// [`Self::load_file`].
    pub fn load_saved_keyed(
        &self,
        path: &str,
        root: &std::path::Path,
        key: Option<&str>,
    ) -> Result<(), PlayerError> {
        self.load_file_within(path, root, key)
    }

    fn load_file_within(
        &self,
        path: &str,
        root: &std::path::Path,
        key: Option<&str>,
    ) -> Result<(), PlayerError> {
        let candidate = std::path::Path::new(path);
        // Reject symlink final components: `is_file` follows them, so an
        // attacker-planted `/tmp/x.media -> /etc/passwd` would otherwise
        // pass. Spills are never symlinks.
        if candidate
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(PlayerError::Stream("blocked untrusted file".to_string()));
        }
        let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let canonical_candidate = candidate
            .canonicalize()
            .map_err(|_| PlayerError::Stream("blocked untrusted file".to_string()))?;
        if !canonical_candidate.is_file() || !canonical_candidate.starts_with(&canonical_root) {
            return Err(PlayerError::Stream("blocked untrusted file".to_string()));
        }
        self.load_source(path, key)
    }

    /// Load in-memory audio by spilling it to a temp file and loading that.
    /// Spilled files are tracked and removed best-effort on `stop`/`Drop`.
    pub fn load_bytes(&self, bytes: &[u8]) -> Result<(), PlayerError> {
        self.load_bytes_keyed(bytes, None)
    }

    /// [`Self::load_bytes`] for a known track id (see
    /// [`Self::load_url_keyed`]).
    pub fn load_bytes_keyed(&self, bytes: &[u8], key: Option<&str>) -> Result<(), PlayerError> {
        // Cap in-memory spills: a compromised fetcher must not fill the disk.
        const MAX_SPILL_BYTES: usize = 200 * 1024 * 1024;
        if bytes.len() > MAX_SPILL_BYTES {
            return Err(PlayerError::Stream("over size cap".to_string()));
        }
        let path = spill_temp_bytes(bytes)?;
        let path_str = path.to_string_lossy().into_owned();
        let result = self.load_file_keyed(&path_str, key);
        match result {
            Ok(()) => {
                if let Ok(mut guard) = self.temp_files.lock() {
                    guard.push(path);
                }
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        }
    }

    /// Resume playback.
    pub fn play(&self) -> Result<(), PlayerError> {
        self.mpv
            .set_property("pause", false)
            .map_err(|e| mpv_op_err("play", e))
    }

    /// Pause playback (position retained).
    pub fn pause(&self) -> Result<(), PlayerError> {
        self.mpv
            .set_property("pause", true)
            .map_err(|e| mpv_op_err("pause", e))
    }

    /// Stop playback, clear the playlist, and remove spilled temp files.
    pub fn stop(&self) -> Result<(), PlayerError> {
        let result = self
            .mpv
            .command("stop", &[])
            .map_err(|e| mpv_op_err("stop", e));
        #[cfg(feature = "karaoke")]
        {
            if let Ok(mut slot) = self.source.lock() {
                *slot = None;
            }
            if let Ok(engine) = self.engine.lock() {
                if let Some(e) = engine.as_ref() {
                    e.stop();
                }
            }
        }
        self.cleanup_temp_files();
        result
    }

    /// Absolute seek in seconds. Negative values clamp to `0.0`; non-finite
    /// values are rejected.
    pub fn seek_secs(&self, secs: f64) -> Result<(), PlayerError> {
        if !secs.is_finite() {
            return Err(PlayerError::Stream(format!(
                "mpv seek failed: non-finite position {secs}"
            )));
        }
        // A seek rebuilds the karaoke stage from the `af` property:
        // write the live gain into it first (the seek hides the swap).
        let live = self.karaoke();
        if self.karaoke_chain.lock().map_or(None, |c| *c) != live {
            let _ = self.push_karaoke_stage(live);
        }
        let arg = secs.max(0.0).to_string();
        self.mpv
            .command("seek", &[arg.as_str(), "absolute"])
            .map_err(|e| mpv_op_err("seek", e))
    }

    /// Set volume (`0.0..=1.0`, clamped) mapped to mpv's `0..=100` range.
    pub fn set_volume(&self, volume: f32) -> Result<(), PlayerError> {
        self.mpv
            .set_property("volume", volume_to_mpv(volume))
            .map_err(|e| mpv_op_err("set volume", e))
    }

    /// Apply a 10-band EQ preset as the mpv `af` equalizer chain (replaces any
    /// existing audio filters). See the module docs for the mapping.
    pub fn apply_eq_preset(&self, preset: &EqPreset) -> Result<(), PlayerError> {
        self.apply_eq_gains(&preset.bands)
    }

    /// Apply raw 10-band gains as the mpv `af` equalizer chain (custom
    /// curves go through here; presets delegate). Gains are clamped,
    /// never rejected.
    pub fn apply_eq_gains(&self, gains: &[f32; BAND_COUNT]) -> Result<(), PlayerError> {
        self.apply_eq_gains_preamp(gains, 0.0)
    }

    /// Apply 10-band gains plus a preamp (dB, clamped like the bands)
    /// as one mpv `af` chain (leveling and the analyzer after them).
    pub fn apply_eq_gains_preamp(
        &self,
        gains: &[f32; BAND_COUNT],
        preamp_db: f32,
    ) -> Result<(), PlayerError> {
        let chain = af_chain_with_preamp(gains, preamp_db);
        self.push_af(
            &chain,
            self.leveling.load(Ordering::Relaxed),
            self.meter.load(Ordering::Relaxed),
        )
        .map_err(|e| mpv_op_err("apply EQ", e))?;
        if let Ok(mut slot) = self.eq_chain.lock() {
            *slot = chain;
        }
        Ok(())
    }

    /// Turn volume leveling ([`LEVELING_FILTER`]) on or off, keeping the
    /// current EQ chain. The flag only flips once mpv accepted the chain.
    pub fn set_leveling(&self, on: bool) -> Result<(), PlayerError> {
        let eq = self.eq_chain.lock().map(|c| c.clone()).unwrap_or_default();
        self.push_af(&eq, on, self.meter.load(Ordering::Relaxed))
            .map_err(|e| mpv_op_err("set volume leveling", e))?;
        self.leveling.store(on, Ordering::Relaxed);
        Ok(())
    }

    /// Run the spectrum analyzer or take it out of the chain, keeping
    /// the EQ and leveling. Best effort like the analyzer itself (a
    /// build without lavfi shows no bars). The flag flips even when mpv
    /// refuses the chain, so a caller syncing it every update asks once.
    pub fn set_meter(&self, on: bool) -> Result<(), PlayerError> {
        self.meter.store(on, Ordering::Relaxed);
        let eq = self.eq_chain.lock().map(|c| c.clone()).unwrap_or_default();
        self.push_af(&eq, self.leveling.load(Ordering::Relaxed), on)
            .map_err(|e| mpv_op_err("set analyzer", e))
    }

    /// Whether the spectrum analyzer runs.
    #[must_use]
    pub fn meter(&self) -> bool {
        self.meter.load(Ordering::Relaxed)
    }

    /// Push the chain with the karaoke stage at `vocals` (`None`:
    /// without it); the state only changes once mpv accepted it.
    fn push_karaoke_stage(&self, vocals: Option<f32>) -> Result<(), PlayerError> {
        let eq = self.eq_chain.lock().map(|c| c.clone()).unwrap_or_default();
        let full = Self::full_chain(
            &eq,
            self.leveling.load(Ordering::Relaxed),
            self.meter.load(Ordering::Relaxed),
            vocals,
        );
        self.mpv
            .set_property("af", full.as_str())
            .map_err(|e| mpv_op_err("set karaoke", e))?;
        self.set_stage_state(vocals);
        Ok(())
    }

    /// The live gain and the property's are `vocals` again.
    fn set_stage_state(&self, vocals: Option<f32>) {
        if let Ok(mut slot) = self.karaoke.lock() {
            *slot = vocals;
        }
        if let Ok(mut slot) = self.karaoke_chain.lock() {
            *slot = vocals;
        }
    }

    /// Change the vocals level (`0.0..=1.0`) while karaoke is on: the
    /// running filter takes it live (no re-init, no glitch).
    pub fn set_karaoke_vocals(&self, vocals: f32) -> Result<(), PlayerError> {
        if let Ok(mut l) = self.karaoke_level.lock() {
            *l = vocals;
        }
        if !self.karaoke_active() {
            return Ok(());
        }
        self.set_stage_gain(vocals)
    }

    /// Karaoke is on (an engine separating).
    fn karaoke_active(&self) -> bool {
        #[cfg(feature = "karaoke")]
        {
            self.engine
                .lock()
                .ok()
                .is_some_and(|e| e.as_ref().is_some_and(|e| e.is_active()))
        }
        #[cfg(not(feature = "karaoke"))]
        {
            self.karaoke().is_some()
        }
    }

    /// Set the stage's vocals gain, live when the filter runs.
    fn set_stage_gain(&self, vocals: f32) -> Result<(), PlayerError> {
        let gain = format!("{:.6}", karaoke_gain(vocals));
        let headroom = format!("{:.6}", karaoke_headroom(vocals));
        let live = self
            .mpv
            .command(
                "af-command",
                &[KARAOKE_LABEL, "volume", gain.as_str(), "volume"],
            )
            .and_then(|()| {
                self.mpv.command(
                    "af-command",
                    &[KARAOKE_LABEL, "level_in", headroom.as_str(), "alimiter"],
                )
            });
        if live.is_ok() {
            if let Ok(mut slot) = self.karaoke.lock() {
                *slot = Some(vocals);
            }
            return Ok(());
        }
        self.push_karaoke_stage(Some(vocals))
    }

    /// The karaoke vocals level, `None` while karaoke is off.
    #[must_use]
    pub fn karaoke(&self) -> Option<f32> {
        self.karaoke.lock().map(|k| *k).unwrap_or(None)
    }

    /// The whole `af` value: karaoke, EQ, leveling, then the analyzer.
    #[must_use]
    fn full_chain(eq: &str, leveling: bool, meter: bool, karaoke: Option<f32>) -> String {
        let chain = with_karaoke(&af_chain_with_leveling(eq, leveling), karaoke);
        if meter {
            with_meter(&chain)
        } else {
            chain
        }
    }

    /// Push the whole `af` chain (see [`Self::full_chain`]).
    fn push_af(&self, eq: &str, leveling: bool, meter: bool) -> Result<(), libmpv2::Error> {
        let vocals = self.karaoke();
        let full = Self::full_chain(eq, leveling, meter, vocals);
        self.mpv.set_property("af", full.as_str())?;
        if let Ok(mut slot) = self.karaoke_chain.lock() {
            *slot = vocals;
        }
        Ok(())
    }

    /// Whether volume leveling is on.
    #[must_use]
    pub fn leveling(&self) -> bool {
        self.leveling.load(Ordering::Relaxed)
    }

    /// Level of each analyzer band in the audio just played, in dB
    /// (`-inf` for silence), low to high. `None` before any audio went
    /// through the analyzer. Band `i` is `astats` channel `i + 3`
    /// (channels 1 and 2 are the real left / right).
    #[must_use]
    pub fn spectrum_db(&self) -> Option<[f32; SPECTRUM_BANDS]> {
        let mut out = [f32::NEG_INFINITY; SPECTRUM_BANDS];
        for (i, v) in out.iter_mut().enumerate() {
            let raw = self
                .mpv
                .get_property::<String>(&format!(
                    "af-metadata/yutumeter/by-key/lavfi.astats.{}.RMS_level",
                    i + 3
                ))
                .ok()?;
            *v = parse_level(&raw)?;
        }
        Some(out)
    }

    /// Current playback position in seconds (`time-pos` property).
    /// Returns `0.0` when mpv reports an error (idle, no file loaded),
    /// a negative value, or a non-finite value.
    #[must_use]
    pub fn position_secs(&self) -> f64 {
        self.mpv
            .get_property::<f64>("time-pos")
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0)
    }

    /// Current track duration in seconds (`duration` property).
    /// Returns `0.0` when mpv reports an error (idle, no file loaded),
    /// a negative value, or a non-finite value.
    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        self.mpv
            .get_property::<f64>("duration")
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0)
    }

    /// `true` when audio is currently playing (not paused and not idle).
    /// Property read failures conservatively report `false`.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        let paused = self.mpv.get_property::<bool>("pause").unwrap_or(true);
        if paused {
            return false;
        }
        let idle = self.mpv.get_property::<bool>("idle-active").unwrap_or(true);
        !idle
    }

    /// `true` when mpv holds no file (empty playlist after EOF or stop).
    /// This is the EOF net's second witness besides the 0/0 clock: the
    /// `duration` property can outlive the file on some builds, so a
    /// stale duration plus a zeroed `time-pos` would otherwise never
    /// advance. Property read failures conservatively report `false`
    /// (clock-only behavior, never a false skip).
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.mpv
            .get_property::<bool>("idle-active")
            .unwrap_or(false)
    }

    /// Reload what is loaded (as `target`) at the current position,
    /// keeping the pause state. mpv 0.38 added an index argument
    /// before the options; older builds take the options third.
    #[cfg(feature = "karaoke")]
    fn reload_at(&self, target: &str) -> Result<(), PlayerError> {
        let start = format!("start={:.3}", self.position_secs());
        self.mpv
            .command("loadfile", &[target, "replace", "-1", start.as_str()])
            .or_else(|_| {
                self.mpv
                    .command("loadfile", &[target, "replace", start.as_str()])
            })
            .map_err(|e| mpv_op_err("loadfile", e))
    }

    /// The karaoke job for a new load (`None`: play it plain).
    /// With karaoke off, a song whose vocals are cached still plays
    /// through the engine (vocals at full, no model), so turning karaoke
    /// on is a glide, not a reload.
    #[cfg(feature = "karaoke")]
    fn karaoke_job_for(&self, target: &str, key: Option<&str>) -> Option<u64> {
        let engine = self.engine.lock().ok()?;
        let e = engine.as_ref()?;
        let usable = if e.is_active() {
            e.broken().is_none()
        } else {
            key.is_some_and(|k| e.has_cached(k))
        };
        if !usable {
            return None;
        }
        match e.start(target, key) {
            Ok(job) => Some(job.id),
            Err(err) => {
                eprintln!("{err}");
                None
            }
        }
    }

    /// The stage a new load needs: karaoke on keeps it at the user's
    /// level; off, it stays at full vocals only for a song played
    /// through the engine, and goes for a plain one.
    #[cfg(feature = "karaoke")]
    fn stage_for_load(&self, through_engine: bool) {
        let want = if self.karaoke_active() {
            Some(self.karaoke_level.lock().map_or(1.0, |l| *l))
        } else if through_engine {
            Some(1.0)
        } else {
            None
        };
        // The new file's chain comes from the property, not from the
        // live gain (a slider move or the off glide changed only that).
        let chain = self.karaoke_chain.lock().map_or(None, |c| *c);
        if chain != want {
            let _ = self.push_karaoke_stage(want);
        } else {
            self.set_stage_state(want);
        }
    }

    /// Karaoke off with the engine files ready: keep an idle engine (no
    /// model process) so songs prepared earlier play through it and
    /// turning karaoke on for them is instant.
    #[cfg(feature = "karaoke")]
    pub fn karaoke_standby(
        &self,
        files: crate::karaoke::ModelFiles,
        work_dir: PathBuf,
        cache_dir: Option<PathBuf>,
    ) {
        if let Ok(mut slot) = self.engine.lock() {
            if let Some(e) = slot.as_ref() {
                e.set_files(files);
            } else {
                let e = self.new_engine(files, work_dir, cache_dir);
                e.set_active(false);
                *slot = Some(e);
            }
        }
    }

    /// The loaded song plays through the engine's current job.
    #[cfg(feature = "karaoke")]
    fn playing_through_engine(&self) -> bool {
        let job = self.source.lock().ok().and_then(|s| s.as_ref()?.job);
        let current = self
            .engine
            .lock()
            .ok()
            .and_then(|e| e.as_ref()?.current().map(|j| j.id));
        job.is_some() && job == current && !self.is_idle()
    }

    /// Move the stage's vocals gain from `from` to `to` in small steps
    /// (no click where the vocals come back or go).
    #[cfg(feature = "karaoke")]
    fn glide_vocals(&self, from: f32, to: f32) -> Result<(), PlayerError> {
        const STEPS: u32 = 5;
        for i in 1..=STEPS {
            let v = from + (to - from) * i as f32 / STEPS as f32;
            self.set_stage_gain(v)?;
            if i < STEPS {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        Ok(())
    }

    /// Turn karaoke on with the downloaded engine files (song files go
    /// to `work_dir`). A song still streaming from the engine (karaoke
    /// was just off) only glides its vocals down; otherwise the stage
    /// joins the chain and the song reloads through the engine at the
    /// same position. `Ok(true)` when it reloaded.
    #[cfg(feature = "karaoke")]
    pub fn karaoke_on(
        &self,
        files: crate::karaoke::ModelFiles,
        work_dir: PathBuf,
        cache_dir: Option<PathBuf>,
        vocals: f32,
    ) -> Result<bool, PlayerError> {
        if let Ok(mut l) = self.karaoke_level.lock() {
            *l = vocals;
        }
        let state = self.engine.lock().ok().and_then(|e| {
            e.as_ref().map(|e| {
                // Newer files (the lead vocal model just downloaded).
                e.set_files(files.clone());
                e.is_active()
            })
        });
        match state {
            Some(true) => {
                self.set_stage_gain(vocals)?;
                Ok(false)
            }
            Some(false) => {
                if let Ok(e) = self.engine.lock() {
                    if let Some(e) = e.as_ref() {
                        e.set_active(true);
                    }
                }
                if self.playing_through_engine() {
                    let from = self.karaoke().unwrap_or(1.0);
                    self.glide_vocals(from, vocals)?;
                    return Ok(false);
                }
                self.install_engine(None, vocals)
            }
            None => self.install_engine(Some(self.new_engine(files, work_dir, cache_dir)), vocals),
        }
    }

    #[cfg(feature = "karaoke")]
    fn new_engine(
        &self,
        files: crate::karaoke::ModelFiles,
        work_dir: PathBuf,
        cache_dir: Option<PathBuf>,
    ) -> crate::karaoke::KaraokeEngine {
        let e = crate::karaoke::KaraokeEngine::new(files, work_dir, cache_dir);
        e.set_prefer_cpu(self.karaoke_cpu.load(Ordering::Relaxed));
        e.set_lead_only(self.karaoke_lead.load(Ordering::Relaxed));
        e
    }

    /// Lower only the lead vocal (its model must be in the engine
    /// files), or all vocals. The playing song is separated again.
    #[cfg(feature = "karaoke")]
    pub fn set_karaoke_lead(&self, on: bool) {
        self.karaoke_lead.store(on, Ordering::Relaxed);
        if let Ok(e) = self.engine.lock() {
            if let Some(e) = e.as_ref() {
                e.set_lead_only(on);
            }
        }
    }

    /// Run karaoke's model on the CPU, or try the GPU first (which also
    /// retries a GPU that failed before).
    #[cfg(feature = "karaoke")]
    pub fn set_karaoke_cpu(&self, cpu: bool) {
        self.karaoke_cpu.store(cpu, Ordering::Relaxed);
        if let Ok(e) = self.engine.lock() {
            if let Some(e) = e.as_ref() {
                e.set_prefer_cpu(cpu);
            }
        }
    }

    /// Why karaoke's model cannot run on the GPU, once it could not.
    #[cfg(feature = "karaoke")]
    #[must_use]
    pub fn karaoke_gpu_problem(&self) -> Option<String> {
        self.engine
            .lock()
            .ok()
            .and_then(|e| e.as_ref().and_then(|e| e.gpu_problem()))
    }
    #[cfg(feature = "karaoke")]
    fn install_engine(
        &self,
        engine: Option<crate::karaoke::KaraokeEngine>,
        vocals: f32,
    ) -> Result<bool, PlayerError> {
        if let Ok(mut l) = self.karaoke_level.lock() {
            *l = vocals;
        }
        self.push_karaoke_stage(Some(vocals))?;
        if let Some(engine) = engine {
            if let Ok(mut slot) = self.engine.lock() {
                *slot = Some(engine);
            }
        }
        let Some(src) = self.source.lock().ok().and_then(|s| s.clone()) else {
            return Ok(false);
        };
        if self.is_idle() {
            return Ok(false);
        }
        let Some(job) = self.karaoke_job_for(&src.target, src.key.as_deref()) else {
            return Ok(false);
        };
        self.reload_at(&crate::karaoke::stream::url(job))?;
        if let Ok(mut slot) = self.source.lock() {
            *slot = Some(Source {
                job: Some(job),
                ..src
            });
        }
        Ok(true)
    }

    /// Turn karaoke off without a reload: the model process ends and
    /// the engine idles (see [`Self::karaoke_standby`]). A song playing
    /// through it keeps streaming with its vocals glided back to full;
    /// the next song plays through it only if its vocals are cached.
    /// `Ok(true)` when the song reloaded (never, kept for the caller).
    #[cfg(feature = "karaoke")]
    pub fn karaoke_off(&self) -> Result<bool, PlayerError> {
        if let Ok(e) = self.engine.lock() {
            if let Some(e) = e.as_ref() {
                e.set_active(false);
            }
        }
        if self.playing_through_engine() {
            let from = self.karaoke().unwrap_or(1.0);
            self.glide_vocals(from, 1.0)?;
        } else {
            self.push_karaoke_stage(None)?;
        }
        Ok(false)
    }

    /// Swap a karaoke stream for its plain source (same position).
    #[cfg(feature = "karaoke")]
    fn play_plain(&self) -> Result<bool, PlayerError> {
        let Some(src) = self.source.lock().ok().and_then(|s| s.clone()) else {
            return Ok(false);
        };
        if src.job.is_none() || self.is_idle() {
            return Ok(false);
        }
        // A failed job's reader waits: free it before mpv switches.
        if let Ok(engine) = self.engine.lock() {
            if let Some(job) = engine.as_ref().and_then(|e| e.current()) {
                if Some(job.id) == src.job {
                    job.retire();
                }
            }
        }
        self.reload_at(&src.target)?;
        if let Ok(mut slot) = self.source.lock() {
            *slot = Some(Source { job: None, ..src });
        }
        Ok(true)
    }

    /// What karaoke is doing ([`crate::karaoke::KaraokeStatus::Idle`]
    /// while off or nothing plays through it).
    #[cfg(feature = "karaoke")]
    #[must_use]
    pub fn karaoke_status(&self) -> crate::karaoke::KaraokeStatus {
        use crate::karaoke::KaraokeStatus;
        let through = self
            .source
            .lock()
            .ok()
            .and_then(|s| s.as_ref().and_then(|s| s.job))
            .is_some();
        let engine = self.engine.lock();
        match engine.as_ref().ok().and_then(|e| e.as_ref()) {
            Some(e) if !e.is_active() => KaraokeStatus::Idle,
            Some(e) if through => e.status(),
            Some(e) => e
                .broken()
                .map_or(KaraokeStatus::Idle, KaraokeStatus::Failed),
            None => KaraokeStatus::Idle,
        }
    }

    /// Poll from the UI clock: a karaoke song that could not be
    /// decoded goes back to plain playback at the same position (a
    /// model failure needs nothing: the song already plays as it is).
    /// Returns the error once, when it swapped.
    #[cfg(feature = "karaoke")]
    pub fn karaoke_check(&self) -> Option<String> {
        let job = self.source.lock().ok().and_then(|s| s.as_ref()?.job)?;
        let current = self
            .engine
            .lock()
            .ok()
            .and_then(|e| e.as_ref()?.current())
            .filter(|j| j.id == job)?;
        if let crate::karaoke::Phase::Failed(e) = current.phase() {
            if self.play_plain().unwrap_or(false) {
                return Some(e);
            }
        }
        None
    }

    /// Separate the next queued song ahead of time (karaoke on only).
    #[cfg(feature = "karaoke")]
    pub fn karaoke_prepare_url(&self, url: &str, key: Option<&str>) {
        if !yutu_core::security::is_allowed_stream_url(url) {
            return;
        }
        if let Ok(engine) = self.engine.lock() {
            if let Some(e) = engine.as_ref().filter(|e| e.broken().is_none()) {
                e.prepare(url, key);
            }
        }
    }

    /// "GPU" or "CPU" once karaoke's model loaded.
    #[cfg(feature = "karaoke")]
    #[must_use]
    pub fn karaoke_device(&self) -> Option<&'static str> {
        self.engine
            .lock()
            .ok()
            .and_then(|e| e.as_ref().and_then(|e| e.device()))
    }

    fn cleanup_temp_files(&self) {
        if let Ok(mut guard) = self.temp_files.lock() {
            for path in guard.drain(..) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

impl Drop for MpvBackend {
    fn drop(&mut self) {
        self.cleanup_temp_files();
    }
}

impl AudioBackend for MpvBackend {
    fn is_ok(&self) -> bool {
        // The mpv handle is owned by `self`; it is alive until `Drop`.
        true
    }

    fn position_secs(&self) -> f64 {
        MpvBackend::position_secs(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eq::EqPreset;

    #[test]
    fn meter_ends_every_chain() {
        let meter = meter_filter();
        assert_eq!(with_meter(""), meter);
        let chain = with_meter(&af_chain_with_preamp(&EqPreset::flat().bands, 2.0));
        assert!(chain.starts_with("volume=volume=2dB,"));
        assert!(chain.ends_with(&format!(",{meter}")));
        // One bandpass per bar, merged after the real pair, which is
        // all that leaves the graph.
        assert_eq!(meter.matches("bandpass=").count(), SPECTRUM_BANDS);
        assert!(meter.contains(&format!("amerge=inputs={}", SPECTRUM_BANDS + 1)));
        assert!(meter.ends_with("pan=stereo|c0=c0|c1=c1]"), "{meter}");
        assert!(!meter.contains('\n') && !meter.contains("  "), "{meter}");
        assert!((spectrum_band_hz(0) - SPECTRUM_LOW_HZ).abs() < 0.01);
        assert!((spectrum_band_hz(SPECTRUM_BANDS - 1) - SPECTRUM_HIGH_HZ).abs() < 1.0);
        assert_eq!(parse_level("-7.31"), Some(-7.31));
        assert_eq!(parse_level("-inf"), Some(f32::NEG_INFINITY));
        assert_eq!(parse_level("nan"), None);
        assert_eq!(parse_level("x"), None);
    }

    /// Real libmpv (no audio device: `ao=null`): 100 Hz on the left,
    /// 1 kHz on the right; the analyzer's loudest bands sit at those
    /// two frequencies and the top band stays quiet.
    #[test]
    #[ignore = "needs libmpv at runtime"]
    fn analyzer_reads_band_levels_from_mpv() {
        let rate = 44100u32;
        let mut data = Vec::new();
        for i in 0..rate * 2 {
            let t = i as f32 * std::f32::consts::TAU / rate as f32;
            data.extend_from_slice(&(((t * 100.0).sin() * 8000.0) as i16).to_le_bytes());
            data.extend_from_slice(&(((t * 1000.0).sin() * 8000.0) as i16).to_le_bytes());
        }
        let mut wav = Vec::new();
        for part in [
            &b"RIFF"[..],
            &(36 + data.len() as u32).to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
            &1u16.to_le_bytes(),
            &2u16.to_le_bytes(),
            &rate.to_le_bytes(),
            &(rate * 4).to_le_bytes(),
            &4u16.to_le_bytes(),
            &16u16.to_le_bytes(),
            b"data",
            &(data.len() as u32).to_le_bytes(),
            &data,
        ] {
            wav.extend_from_slice(part);
        }
        let path = std::env::temp_dir().join(format!("yutu-meter-{}.wav", std::process::id()));
        std::fs::write(&path, wav).unwrap();
        let mpv = libmpv2::Mpv::with_initializer(|init| {
            init.set_option("vo", "null")?;
            init.set_option("ao", "null")?;
            Ok(())
        })
        .unwrap();
        mpv.set_property("af", meter_filter().as_str()).unwrap();
        mpv.command("loadfile", &[path.to_str().unwrap(), "replace"])
            .unwrap();
        let backend = MpvBackend::from_mpv(mpv);
        backend.meter.store(true, Ordering::Relaxed);
        let mut got = None;
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if let Some(bands) = backend.spectrum_db() {
                got = Some(bands);
                break;
            }
        }
        let _ = std::fs::remove_file(&path);
        let bands = got.expect("analyzer metadata");
        let nearest = |hz: f32| {
            (0..SPECTRUM_BANDS)
                .min_by(|&a, &b| {
                    let d = |i| (spectrum_band_hz(i) / hz).ln().abs();
                    d(a).total_cmp(&d(b))
                })
                .unwrap()
        };
        let (low, mid) = (nearest(100.0), nearest(1000.0));
        let mut order: Vec<usize> = (0..SPECTRUM_BANDS).collect();
        order.sort_by(|&a, &b| bands[b].total_cmp(&bands[a]));
        assert!(
            order[..2].contains(&low) && order[..2].contains(&mid),
            "{bands:?}"
        );
        assert!(bands[SPECTRUM_BANDS - 1] < bands[mid] - 20.0, "{bands:?}");
    }

    #[test]
    fn preamp_leads_the_chain_and_vanishes_at_zero() {
        let flat = EqPreset::flat().bands;
        assert_eq!(af_chain_with_preamp(&flat, 0.0), af_chain_for_gains(&flat));
        let chain = af_chain_with_preamp(&flat, 3.5);
        assert!(
            chain.starts_with("volume=volume=3.5dB,equalizer=f=31:"),
            "{chain}"
        );
        assert!(af_chain_with_preamp(&flat, 99.0).starts_with("volume=volume=12dB,"));
        assert_eq!(
            af_chain_with_preamp(&flat, f32::NAN),
            af_chain_for_gains(&flat)
        );
    }

    #[test]
    fn volume_mapping_clamps_and_scales() {
        assert_eq!(volume_to_mpv(0.0), 0.0);
        assert_eq!(volume_to_mpv(1.0), 100.0);
        assert_eq!(volume_to_mpv(0.5), 50.0);
        assert_eq!(volume_to_mpv(-0.25), 0.0);
        assert_eq!(volume_to_mpv(2.0), 100.0);
        assert_eq!(volume_to_mpv(f32::NAN), 0.0);
        assert_eq!(volume_to_mpv(f32::INFINITY), 0.0);
        // Spot-check linearity.
        assert!((volume_to_mpv(0.2) - 20.0).abs() < 1e-6);
    }

    #[test]
    fn eq_gain_clamping() {
        assert_eq!(clamp_eq_gain(0.0), 0.0);
        assert_eq!(clamp_eq_gain(12.0), 12.0);
        assert_eq!(clamp_eq_gain(-12.0), -12.0);
        assert_eq!(clamp_eq_gain(99.0), 12.0);
        assert_eq!(clamp_eq_gain(-99.0), -12.0);
        assert_eq!(clamp_eq_gain(f32::NAN), 0.0);
        assert_eq!(clamp_eq_gain(f32::INFINITY), 0.0);
        assert_eq!(clamp_eq_gain(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    fn af_chain_shape_matches_eq_module() {
        for preset in EqPreset::builtin_presets() {
            let chain = af_chain_for_gains(&preset.bands);
            // Same mapping as the canonical `EqPreset` helpers.
            assert_eq!(chain, preset.to_mpv_af_chain(), "preset {}", preset.name);
            assert_eq!(chain.split(',').count(), BAND_COUNT);
        }
        let flat = af_chain_for_gains(&EqPreset::flat().bands);
        assert!(flat.starts_with("equalizer=f=31:t=o:w=1:g=0"));
        for freq in EQ_FREQUENCIES {
            assert!(flat.contains(&format!("f={freq}:")), "missing band {freq}");
        }
    }

    #[test]
    fn leveling_appends_after_the_eq() {
        let eq = af_chain_for_gains(&EqPreset::rock().bands);
        assert_eq!(af_chain_with_leveling(&eq, false), eq);
        assert_eq!(
            af_chain_with_leveling(&eq, true),
            format!("{eq},{LEVELING_FILTER}")
        );
        assert_eq!(af_chain_with_leveling("", true), LEVELING_FILTER);
        assert_eq!(af_chain_with_leveling("", false), "");
    }

    #[test]
    fn af_chain_clamps_out_of_range_gains() {
        let mut bands = [0.0f32; BAND_COUNT];
        bands[0] = 99.0;
        bands[9] = -99.0;
        let chain = af_chain_for_gains(&bands);
        let segs: Vec<&str> = chain.split(',').collect();
        assert_eq!(segs.len(), BAND_COUNT);
        assert!(segs[0].ends_with("g=12"), "got {}", segs[0]);
        assert!(segs[9].ends_with("g=-12"), "got {}", segs[9]);
    }

    #[test]
    fn fresh_backend_is_idle_with_zero_clock() {
        let backend = match MpvBackend::new() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("SKIP: mpv unavailable in this environment: {e}");
                return;
            }
        };
        // No file loaded: idle witness on, clock at zero, not playing.
        assert!(backend.is_idle());
        assert_eq!(backend.position_secs(), 0.0);
        assert_eq!(backend.duration_secs(), 0.0);
        assert!(!backend.is_playing());
    }

    #[test]
    fn karaoke_stage_leads_the_chain() {
        assert_eq!(with_karaoke("", None), "");
        assert_eq!(with_karaoke("loudnorm", None), "loudnorm");
        let k = karaoke_filter(0.25);
        assert_eq!(with_karaoke("", Some(0.25)), k);
        assert_eq!(
            with_karaoke("loudnorm", Some(0.25)),
            format!("{k},loudnorm")
        );
        assert!(k.starts_with("@yutukaraoke:lavfi=["), "{k}");
        assert!(k.contains("channel_layouts=4.0"), "{k}");
        assert!(k.contains("volume=volume=0.250000[v]"), "{k}");
        assert!(!k.contains(' ') && !k.contains('\n'), "{k}");
        assert_eq!(karaoke_gain(-1.0), 0.0);
        assert_eq!(karaoke_gain(2.0), 1.0);
        assert_eq!(karaoke_gain(f32::NAN), 1.0);
        // Headroom only while the vocals are down.
        assert_eq!(karaoke_headroom(1.0), 1.0);
        assert!((karaoke_headroom(0.1) - 0.775).abs() < 1e-9);
        assert!((karaoke_headroom(0.0) - 0.75).abs() < 1e-9);
        assert!(k.contains("alimiter=level_in=0.812500:limit=1.00"), "{k}");
        // The analyzer stays last, after the karaoke stage.
        let full = MpvBackend::full_chain("", false, true, Some(0.5));
        assert!(full.starts_with("@yutukaraoke:"), "{full}");
        assert!(full.ends_with(&meter_filter()), "{full}");
    }

    #[test]
    fn libmpv_accepts_the_karaoke_chain() {
        let backend = match MpvBackend::new() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("SKIP: mpv unavailable in this environment: {e}");
                return;
            }
        };
        backend
            .push_karaoke_stage(Some(0.2))
            .expect("karaoke alone");
        backend.set_leveling(true).expect("leveling keeps karaoke");
        backend
            .apply_eq_preset(&EqPreset::rock())
            .expect("EQ keeps karaoke");
        assert_eq!(backend.karaoke(), Some(0.2));
        backend.set_stage_gain(0.6).expect("level change");
        assert_eq!(backend.karaoke(), Some(0.6));
        backend.push_karaoke_stage(None).expect("karaoke off");
        assert_eq!(backend.karaoke(), None);
        assert!(backend.leveling());
    }

    /// Real libmpv end to end, no model: a fake separator calls half of
    /// every sound vocals, the engine serves the 4-channel stream, and
    /// mpv (writing PCM instead of playing) remixes it with the vocals
    /// at 20% and the headroom (1 - 0.25 * 0.8 = 0.8): the output is the
    /// input at (1 - 0.5 * 0.8) * 0.8 = 48%. Turning
    /// karaoke off keeps the stream (vocals back to full, no reload);
    /// the next song plays plain.
    #[cfg(feature = "karaoke")]
    #[test]
    #[ignore = "needs libmpv at runtime"]
    fn karaoke_stream_remixes_the_vocals_live() {
        use crate::karaoke::{KaraokeEngine, KaraokeStatus, Separator};
        use std::sync::Arc;
        struct Half;
        impl Separator for Half {
            fn vocals(&mut self, l: &[f32], r: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
                let half = |x: &[f32]| x.iter().map(|v| v * 0.5).collect();
                Ok((half(l), half(r)))
            }
            fn device(&self) -> &'static str {
                "CPU"
            }
        }
        let rate = 44_100usize;
        let tone: Vec<i16> = (0..rate * 3 * 2)
            .map(|i| {
                let t = (i / 2) as f32 * std::f32::consts::TAU / rate as f32;
                ((t * 440.0).sin() * 8000.0) as i16
            })
            .collect();
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let input: Vec<f32> = tone.iter().map(|s| f32::from(*s) / 32768.0).collect();
        let tmp = std::env::temp_dir().join(format!("yutu-karaoke-mpv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let out_path = tmp.join("out.pcm");
        std::fs::create_dir_all(&tmp).unwrap();
        let out_str = out_path.to_string_lossy().into_owned();
        let mpv = libmpv2::Mpv::with_initializer(|init| {
            init.set_option("vo", "null")?;
            init.set_option("ao", "pcm")?;
            init.set_option("ao-pcm-file", out_str.as_str())?;
            init.set_option("ao-pcm-waveheader", "no")?;
            init.set_option("audio-format", "floatp")?;
            init.set_option("untimed", "yes")?;
            Ok(())
        })
        .unwrap();
        let backend = MpvBackend::from_mpv(mpv);
        let fixture = tone.clone();
        let engine = KaraokeEngine::with_parts(
            Box::new(|_, _| Ok(Box::new(Half) as Box<dyn Separator>)),
            Arc::new(move |job: &crate::karaoke::Job| {
                crate::karaoke::job::tests::fill(job, &fixture);
                Ok(())
            }),
            tmp.join("work"),
            Some(tmp.join("cache")),
        );
        // Separate it once ahead (the disk cache then serves the
        // vocals from the first sample: untimed output reads at once).
        let first = engine.start("fixture", Some("t1")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !tmp.join("cache/t1.vox").exists() {
            assert!(std::time::Instant::now() < deadline, "never cached");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        drop(first);
        backend.install_engine(Some(engine), 0.2).unwrap();
        backend.load_source("fixture", Some("t1")).unwrap();
        let job = |b: &MpvBackend| b.source.lock().unwrap().as_ref().unwrap().job;
        assert!(job(&backend).is_some());
        loop {
            match backend.mpv.wait_event(10.0) {
                Some(Ok(libmpv2::events::Event::EndFile(r))) => {
                    assert_eq!(r, 0, "karaoke stream ended with an error");
                    break;
                }
                Some(Err(e)) => panic!("{e}"),
                None => panic!("timed out"),
                _ => {}
            }
        }
        assert_eq!(backend.karaoke_status(), KaraokeStatus::Playing);
        let bytes = std::fs::read(&out_path).unwrap();
        let out: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        assert!(
            out.len() > input.len() * 9 / 10,
            "{} of {}",
            out.len(),
            input.len()
        );
        let ratio = rms(&out[rate..]) / rms(&input[rate..]);
        assert!((ratio - 0.48).abs() < 0.02, "level ratio {ratio}");
        // The slider goes to the running filter: replay paused, so the
        // chain is up while the level changes.
        backend.mpv.set_property("pause", true).unwrap();
        backend.load_source("fixture", Some("t1")).unwrap();
        loop {
            match backend.mpv.wait_event(10.0) {
                Some(Ok(libmpv2::events::Event::PlaybackRestart)) => break,
                Some(Err(e)) => panic!("{e}"),
                None => panic!("timed out"),
                _ => {}
            }
        }
        backend.set_karaoke_vocals(0.7).unwrap();
        let af: String = backend.mpv.get_property("af").unwrap();
        // Both live commands took (a fallback would rebuild the chain).
        assert!(af.contains("volume=volume=0.200000"), "{af}");
        assert!(af.contains("level_in=0.800000"), "{af}");
        assert_eq!(backend.karaoke(), Some(0.7));
        // Off: same stream, vocals back to full, no reload.
        let playing = job(&backend);
        assert!(!backend.karaoke_off().unwrap());
        assert_eq!(job(&backend), playing);
        assert_eq!(backend.karaoke(), Some(1.0));
        assert_eq!(backend.karaoke_status(), KaraokeStatus::Idle);
        // The level is kept for next time, not applied while off.
        backend.set_karaoke_vocals(0.3).unwrap();
        assert_eq!(backend.karaoke(), Some(1.0));
        // Prev restarting the song (a seek) rebuilds the stage from the
        // property: it holds the live full vocals, not the old 0.2.
        backend.seek_secs(0.0).unwrap();
        let af: String = backend.mpv.get_property("af").unwrap();
        assert!(af.contains("volume=volume=1.000000"), "{af}");
        assert_eq!(job(&backend), playing, "the same stream");
        // Replaying it too (it is cached: through the idle engine).
        backend.set_karaoke_vocals(0.3).unwrap();
        backend.load_source("fixture", Some("t1")).unwrap();
        let af: String = backend.mpv.get_property("af").unwrap();
        assert!(af.contains("volume=volume=1.000000"), "{af}");
        // A song never prepared plays plain: no stage, the engine idles.
        backend.load_source("fixture", Some("t2")).unwrap();
        assert_eq!(job(&backend), None);
        assert_eq!(backend.karaoke(), None);
        assert!(backend.engine.lock().unwrap().is_some());
        // A prepared one plays through it at full vocals, so turning
        // karaoke on is a glide on the same stream, not a reload.
        backend.load_source("fixture", Some("t1")).unwrap();
        let prepared = job(&backend);
        assert!(prepared.is_some());
        assert_eq!(backend.karaoke(), Some(1.0));
        let af: String = backend.mpv.get_property("af").unwrap();
        assert!(af.contains("volume=volume=1.000000"), "{af}");
        loop {
            match backend.mpv.wait_event(10.0) {
                Some(Ok(libmpv2::events::Event::PlaybackRestart)) => break,
                Some(Err(e)) => panic!("{e}"),
                None => panic!("timed out"),
                _ => {}
            }
        }
        let unused = crate::karaoke::ModelFiles {
            runtime: "x".into(),
            gpu_plugin: None,
            model: "y".into(),
            lead_model: None,
        };
        assert!(!backend
            .karaoke_on(unused, tmp.join("work"), None, 0.3)
            .unwrap());
        assert_eq!(job(&backend), prepared);
        assert_eq!(backend.karaoke(), Some(0.3));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn libmpv_accepts_the_leveling_chain() {
        let backend = match MpvBackend::new() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("SKIP: mpv unavailable in this environment: {e}");
                return;
            }
        };
        backend.set_leveling(true).expect("leveling alone");
        backend
            .apply_eq_preset(&EqPreset::rock())
            .expect("EQ keeps leveling");
        assert!(backend.leveling());
        backend.set_leveling(false).expect("leveling off");
        assert!(!backend.leveling());
    }

    /// Minimal 0.1s mono 16-bit 44.1kHz WAV, built by hand (no deps).
    fn wav_bytes() -> Vec<u8> {
        let rate: u32 = 44_100;
        let n: usize = (rate as usize) / 10;
        let mut data = Vec::with_capacity(44 + n * 2);
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&((36 + n * 2) as u32).to_le_bytes());
        data.extend_from_slice(b"WAVEfmt ");
        data.extend_from_slice(&16u32.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&rate.to_le_bytes());
        data.extend_from_slice(&(rate * 2).to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&16u16.to_le_bytes());
        data.extend_from_slice(b"data");
        data.extend_from_slice(&((n * 2) as u32).to_le_bytes());
        for i in 0..n {
            let s = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin();
            data.extend_from_slice(&((s * 0.2 * i16::MAX as f32) as i16).to_le_bytes());
        }
        data
    }

    #[test]
    #[ignore = "needs real libmpv + audio stack; run manually with --features mpv"]
    fn live_mpv_smoke() {
        let backend = match MpvBackend::new() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("SKIP: mpv unavailable in this environment: {e}");
                return;
            }
        };
        assert!(backend.is_ok());
        // Lenient by design: without an audio device, ops may fail; the point
        // is exercising the API without failing headless CI if ever un-ignored.
        if let Err(e) = backend.load_bytes(&wav_bytes()) {
            eprintln!("SKIP: mpv load failed headless: {e}");
            return;
        }
        if let Err(e) = backend.set_volume(0.5) {
            eprintln!("SKIP: mpv volume failed headless: {e}");
            return;
        }
        if let Err(e) = backend.apply_eq_preset(&EqPreset::rock()) {
            eprintln!("SKIP: mpv EQ failed headless: {e}");
            return;
        }
        if let Err(e) = backend.seek_secs(0.0) {
            eprintln!("SKIP: mpv seek failed headless: {e}");
            return;
        }
        let _ = backend.play();
        let _ = backend.pause();
        let _ = backend.play();
        let _ = backend.stop();
        assert!(backend.is_ok());
    }

    #[test]
    #[ignore = "needs real libmpv; run manually with --features mpv"]
    fn live_mpv_seek_rejects_non_finite() {
        let backend = match MpvBackend::new() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("SKIP: mpv unavailable in this environment: {e}");
                return;
            }
        };
        assert!(backend.seek_secs(f64::NAN).is_err());
        assert!(backend.seek_secs(f64::INFINITY).is_err());
    }

    #[test]
    #[ignore = "needs real libmpv; run manually with --features mpv"]
    fn live_mpv_position_and_duration() {
        let backend = match MpvBackend::new() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("SKIP: mpv unavailable in this environment: {e}");
                return;
            }
        };
        // Idle (nothing loaded): both fall back to 0.0, never negative/NaN.
        assert_eq!(backend.position_secs(), 0.0);
        assert_eq!(backend.duration_secs(), 0.0);
        // Trait view agrees with the inherent method.
        let via_trait: &dyn AudioBackend = &backend;
        assert_eq!(via_trait.position_secs(), backend.position_secs());
        if let Err(e) = backend.load_bytes(&wav_bytes()) {
            eprintln!("SKIP: mpv load failed headless: {e}");
            return;
        }
        if let Err(e) = backend.play() {
            eprintln!("SKIP: mpv play failed headless: {e}");
            return;
        }
        // Position is a real `time-pos` read: finite and non-negative.
        let pos = backend.position_secs();
        assert!(pos.is_finite() && pos >= 0.0, "got {pos}");
        let dur = backend.duration_secs();
        assert!(dur.is_finite() && dur >= 0.0, "got {dur}");
        let _ = backend.stop();
    }
}
