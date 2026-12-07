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
            // behind) are sized for video. A song is a few MB, so this
            // still buffers whole tracks; long mixes refetch by range
            // on seeks outside the window instead of growing RAM.
            init.set_option("demuxer-max-bytes", "16MiB")?;
            init.set_option("demuxer-max-back-bytes", "4MiB")?;
            // We hand mpv resolved googlevideo URLs: its ytdl_hook
            // fallback re-runs yt-dlp on those (which cannot work) after
            // any open failure, delaying the error. Best-effort: builds
            // without Lua lack the option and must still start.
            let _ = init.set_option("ytdl", "no");
            Ok(())
        })
        .map_err(|e| PlayerError::NoDevice(format!("mpv init failed: {e}")))?;
        Ok(Self {
            mpv,
            temp_files: Mutex::new(Vec::new()),
            eq_chain: Mutex::new(String::new()),
            leveling: AtomicBool::new(false),
        })
    }

    /// Load a stream URL, replacing the current playlist entry.
    /// Playback starts unless the player is paused (see [`MpvBackend::play`]).
    /// Barrier: only googlevideo `https` URLs are handed to libmpv, so a
    /// compromised resolver cannot make the C backend open an attacker host
    /// or a `file://`/`edl://`/`lavf://` protocol URL.
    pub fn load_url(&self, url: &str) -> Result<(), PlayerError> {
        if !yutu_core::security::is_allowed_stream_url(url) {
            return Err(PlayerError::Stream("blocked untrusted URL".to_string()));
        }
        self.mpv
            .command("loadfile", &[url, "replace"])
            .map_err(|e| mpv_op_err("loadfile", e))
    }

    /// Load a local file path, replacing the current playlist entry.
    /// Barrier: only files inside the OS temp dir (where [`load_bytes`]
    /// spills) are accepted, resolved without following a final symlink
    /// and rejected if the canonical path escapes. Anything else is
    /// rejected so a compromised playlist row cannot make libmpv open
    /// arbitrary paths.
    pub fn load_file(&self, path: &str) -> Result<(), PlayerError> {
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
        let temp = std::env::temp_dir();
        let canonical_temp = temp.canonicalize().unwrap_or(temp);
        let canonical_candidate = candidate
            .canonicalize()
            .map_err(|_| PlayerError::Stream("blocked untrusted file".to_string()))?;
        if !canonical_candidate.is_file() || !canonical_candidate.starts_with(&canonical_temp) {
            return Err(PlayerError::Stream("blocked untrusted file".to_string()));
        }
        self.mpv
            .command("loadfile", &[path, "replace"])
            .map_err(|e| mpv_op_err("loadfile", e))
    }

    /// Load in-memory audio by spilling it to a temp file and loading that.
    /// Spilled files are tracked and removed best-effort on `stop`/`Drop`.
    pub fn load_bytes(&self, bytes: &[u8]) -> Result<(), PlayerError> {
        // Cap in-memory spills: a compromised fetcher must not fill the disk.
        const MAX_SPILL_BYTES: usize = 200 * 1024 * 1024;
        if bytes.len() > MAX_SPILL_BYTES {
            return Err(PlayerError::Stream("over size cap".to_string()));
        }
        let path = spill_temp_bytes(bytes)?;
        let path_str = path.to_string_lossy().into_owned();
        let result = self.load_file(&path_str);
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
        let chain = af_chain_for_gains(gains);
        let full = af_chain_with_leveling(&chain, self.leveling.load(Ordering::Relaxed));
        self.mpv
            .set_property("af", full.as_str())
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
        let full = af_chain_with_leveling(&eq, on);
        self.mpv
            .set_property("af", full.as_str())
            .map_err(|e| mpv_op_err("set volume leveling", e))?;
        self.leveling.store(on, Ordering::Relaxed);
        Ok(())
    }

    /// Whether volume leveling is on.
    #[must_use]
    pub fn leveling(&self) -> bool {
        self.leveling.load(Ordering::Relaxed)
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
