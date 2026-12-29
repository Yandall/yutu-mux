//! yutu-ui playback_sink: split from lib.rs (no behavior change).

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use pointing_slider::pointing_slider;
#[allow(unused_imports)]
use row_button::row_button;
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use yutu_core::{
    forgotten_favorites, history_section, should_scrobble, weekly_mix, Album, Artist, HistoryEntry,
    HistorySection, LibraryStore, LyricsProvider, LyricsResult, Playlist, PlaylistHit,
    QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

/// Playback sink: mpv when the `mpv` feature is on and libmpv initializes
/// (real seek + position + audible EQ), otherwise rodio (pure Rust).
/// The UI only talks to this enum: never to a concrete backend.
pub(crate) enum AudioOut {
    Rodio(RodioBackend),
    #[cfg(feature = "mpv")]
    Mpv(MpvBackend),
    /// A network speaker (Google Cast or DLNA): the device plays the
    /// song itself, fetched through the sink's local relay.
    #[cfg(feature = "cast")]
    Cast(std::sync::Arc<yutu_cast::CastSink>),
}

/// What a cast device shows for a song.
#[cfg(feature = "cast")]
fn cast_meta(t: &Track) -> yutu_cast::MediaMeta {
    yutu_cast::MediaMeta {
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone().filter(|a| !a.is_empty()),
        art_url: t
            .thumbnail_large_url
            .clone()
            .or_else(|| t.thumbnail_url.clone())
            .filter(|u| u.starts_with("https://")),
        duration_secs: Some(f64::from(t.duration_secs)).filter(|d| *d > 0.0),
    }
}

impl AudioOut {
    pub(crate) fn try_new() -> Option<Self> {
        #[cfg(feature = "mpv")]
        if let Ok(mpv) = MpvBackend::new() {
            return Some(Self::Mpv(mpv));
        }
        RodioBackend::try_new().ok().map(Self::Rodio)
    }

    /// True when this backend plays a URL progressively (mpv). Rodio needs
    /// full bytes, so the UI fetches first on that path.
    pub(crate) fn wants_stream(&self) -> bool {
        match self {
            Self::Rodio(_) => false,
            #[cfg(feature = "mpv")]
            Self::Mpv(_) => true,
            // The relay streams the URL to the device progressively.
            #[cfg(feature = "cast")]
            Self::Cast(_) => true,
        }
    }

    /// Hand mpv a stream URL (no fetch). Rodio cannot do this.
    pub(crate) fn play_stream_url(&self, url: &str, track: &Track) -> Result<(), String> {
        let _ = (url, track);
        match self {
            Self::Rodio(_) => Err("progressive streaming needs the mpv backend".into()),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a
                .load_url_keyed(url, Some(&track.id))
                .and_then(|()| a.play())
                .map_err(|e| e.to_string()),
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.load_url(url, cast_meta(track)),
        }
    }

    pub(crate) fn backend_name(&self) -> &'static str {
        match self {
            Self::Rodio(_) => "rodio",
            #[cfg(feature = "mpv")]
            Self::Mpv(_) => "mpv",
            #[cfg(feature = "cast")]
            Self::Cast(_) => "cast",
        }
    }

    /// Play fetched bytes (resolve + fetch run in Iced tasks).
    pub(crate) fn play_track_bytes(&self, bytes: Vec<u8>, track: &Track) -> Result<(), String> {
        let _ = track;
        match self {
            Self::Rodio(a) => a.play_bytes(bytes).map_err(|e| e.to_string()),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a
                .load_bytes_keyed(&bytes, Some(&track.id))
                .and_then(|()| a.play())
                .map_err(|e| e.to_string()),
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.load_bytes(bytes, cast_meta(track)),
        }
    }

    /// Play a song saved on this device: a file inside `root`.
    pub(crate) fn play_saved_file(
        &self,
        path: &std::path::Path,
        root: &std::path::Path,
        track: &Track,
    ) -> Result<(), String> {
        match self {
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a
                .load_saved_keyed(&path.to_string_lossy(), root, Some(&track.id))
                .and_then(|()| a.play())
                .map_err(|e| e.to_string()),
            _ => {
                let _ = root;
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                self.play_track_bytes(bytes, track)
            }
        }
    }

    pub(crate) fn pause(&self) {
        match self {
            Self::Rodio(a) => a.pause(),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => {
                let _ = a.pause();
            }
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.pause(),
        }
    }

    pub(crate) fn resume(&self) {
        match self {
            Self::Rodio(a) => a.resume(),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => {
                let _ = a.play();
            }
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.play(),
        }
    }

    pub(crate) fn stop(&self) {
        match self {
            Self::Rodio(a) => a.stop(),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => {
                let _ = a.stop();
            }
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.stop(),
        }
    }

    /// Set the slider position (`0.0..=1.0`). `log` picks the
    /// logarithmic curve (`yutu_player::volume_curve`) for local
    /// output; a speaker gets the position as-is (its own curve).
    pub(crate) fn set_volume(&self, volume: f32, log: bool) {
        use yutu_player::volume_curve;
        match self {
            Self::Rodio(a) => a.set_volume(volume_curve::amplitude(volume, log)),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => {
                let _ = a.set_volume(volume_curve::mpv_level(volume, log));
            }
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.set_volume(volume),
        }
    }

    pub(crate) fn position_secs(&self) -> f64 {
        match self {
            Self::Rodio(a) => a.position_secs(),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a.position_secs(),
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.position_secs(),
        }
    }

    /// Backend duration when it knows better (mpv), else `fallback`.
    pub(crate) fn duration_secs(&self, fallback: f64) -> f64 {
        #[cfg(feature = "mpv")]
        if let Self::Mpv(a) = self {
            let d = a.duration_secs();
            if d > 1.0 {
                return d;
            }
        }
        #[cfg(feature = "cast")]
        if let Self::Cast(c) = self {
            let d = c.duration_secs();
            if d > 1.0 {
                return d;
            }
        }
        fallback
    }

    /// True when the backend holds no file (mpv idle after EOF/stop).
    /// Rodio has no idle signal (wall-clock only), so it never reports
    /// idle and keeps the clock-only EOF behavior exactly as before.
    pub(crate) fn is_idle(&self) -> bool {
        match self {
            Self::Rodio(_) => false,
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a.is_idle(),
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.is_idle(),
        }
    }

    /// Draggable seek: real on mpv, unsupported on rodio.
    pub(crate) fn seek_secs(&self, secs: f64) -> Result<(), String> {
        match self {
            Self::Rodio(a) => a.seek_secs(secs).map_err(|e| e.to_string()),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a.seek_secs(secs).map_err(|e| e.to_string()),
            #[cfg(feature = "cast")]
            Self::Cast(c) => c.seek(secs),
        }
    }

    /// Rodio decodes to raw PCM with no filter stage: EQ is mpv-only.
    /// Callers report this honestly instead of pretending it applied.
    pub(crate) fn supports_eq(&self) -> bool {
        match self {
            Self::Rodio(_) => false,
            #[cfg(feature = "mpv")]
            Self::Mpv(_) => true,
            // The speaker decodes the audio itself: no filter stage here.
            #[cfg(feature = "cast")]
            Self::Cast(_) => false,
        }
    }

    /// Spectrum band levels (dB, low to high) of what is playing, for
    /// the Winamp skin analyzer (mpv only: rodio has no filter graph to
    /// measure in).
    pub(crate) fn spectrum_db(&self) -> Option<Vec<f32>> {
        match self {
            Self::Rodio(_) => None,
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a.spectrum_db().map(|b| b.to_vec()),
            // The speaker plays the audio: nothing here to measure.
            #[cfg(feature = "cast")]
            Self::Cast(_) => None,
        }
    }

    /// Run the spectrum analyzer (mpv only) while the Winamp skin
    /// shows its bars: it costs CPU on every audio frame otherwise.
    /// No-op when it already is in that state.
    pub(crate) fn set_meter(&self, on: bool) {
        #[cfg(not(feature = "mpv"))]
        let _ = on;
        match self {
            Self::Rodio(_) => {}
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => {
                if a.meter() != on {
                    if let Err(e) = a.set_meter(on) {
                        yutu_core::app_log::warn("mpv", format_args!("{e}"));
                    }
                }
            }
            #[cfg(feature = "cast")]
            Self::Cast(_) => {}
        }
    }

    /// Apply the EQ curve with a preamp in front (dB, 0 = none).
    pub(crate) fn apply_eq(&self, preset: &EqPreset, preamp_db: f32) -> Result<(), String> {
        #[cfg(not(feature = "mpv"))]
        let _ = (preset, preamp_db);
        match self {
            Self::Rodio(_) => Err("EQ needs the mpv backend (libmpv)".into()),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a
                .apply_eq_gains_preamp(&preset.bands, preamp_db)
                .map_err(|e| e.to_string()),
            #[cfg(feature = "cast")]
            Self::Cast(_) => Err("EQ is not available while casting".into()),
        }
    }

    /// Volume leveling is an mpv filter stage like the EQ: rodio has none.
    pub(crate) fn set_leveling(&self, on: bool) -> Result<(), String> {
        #[cfg(not(feature = "mpv"))]
        let _ = on;
        match self {
            Self::Rodio(_) => Err("volume leveling needs the mpv backend (libmpv)".into()),
            #[cfg(feature = "mpv")]
            Self::Mpv(a) => a.set_leveling(on).map_err(|e| e.to_string()),
            #[cfg(feature = "cast")]
            Self::Cast(_) => Err("volume leveling is not available while casting".into()),
        }
    }

    /// Karaoke on with the downloaded engine files (mpv only: the
    /// separated stream and its filter stage). `Ok(true)` when the
    /// playing song reloaded through it.
    #[cfg(feature = "karaoke")]
    pub(crate) fn karaoke_on(
        &self,
        files: yutu_core::karaoke_assets::KaraokeFiles,
        work_dir: std::path::PathBuf,
        cache_dir: std::path::PathBuf,
        vocals: f32,
    ) -> Result<bool, String> {
        match self {
            Self::Mpv(a) => a
                .karaoke_on(
                    yutu_player::karaoke::ModelFiles {
                        runtime: files.runtime,
                        gpu_plugin: files.gpu_plugin,
                        model: files.model,
                        lead_model: files.lead_model,
                    },
                    work_dir,
                    Some(cache_dir),
                    vocals,
                )
                .map_err(|e| e.to_string()),
            _ => Err("karaoke needs the mpv backend (libmpv)".into()),
        }
    }

    /// Karaoke off with the engine files ready: songs prepared earlier
    /// still play through the idle engine, so turning karaoke on for
    /// them is instant.
    #[cfg(feature = "karaoke")]
    pub(crate) fn karaoke_standby(
        &self,
        files: yutu_core::karaoke_assets::KaraokeFiles,
        work_dir: std::path::PathBuf,
        cache_dir: std::path::PathBuf,
    ) {
        if let Self::Mpv(a) = self {
            a.karaoke_standby(
                yutu_player::karaoke::ModelFiles {
                    runtime: files.runtime,
                    gpu_plugin: files.gpu_plugin,
                    model: files.model,
                    lead_model: files.lead_model,
                },
                work_dir,
                Some(cache_dir),
            );
        }
    }

    /// Karaoke off (the model process ends; a song streaming through
    /// the engine keeps playing with full vocals). `Ok(true)` when the
    /// playing song reloaded plain.
    pub(crate) fn karaoke_off(&self) -> Result<bool, String> {
        match self {
            #[cfg(feature = "karaoke")]
            Self::Mpv(a) => a.karaoke_off().map_err(|e| e.to_string()),
            _ => Ok(false),
        }
    }

    /// Lower only the lead vocal (the lead model must be downloaded).
    pub(crate) fn set_karaoke_lead(&self, on: bool) {
        let _ = on;
        #[cfg(feature = "karaoke")]
        if let Self::Mpv(a) = self {
            a.set_karaoke_lead(on);
        }
    }

    /// Run karaoke's model on the CPU, or the GPU first.
    pub(crate) fn set_karaoke_cpu(&self, cpu: bool) {
        let _ = cpu;
        #[cfg(feature = "karaoke")]
        if let Self::Mpv(a) = self {
            a.set_karaoke_cpu(cpu);
        }
    }

    /// Why karaoke's model could not run on the GPU, once it could not.
    pub(crate) fn karaoke_gpu_problem(&self) -> Option<String> {
        match self {
            #[cfg(feature = "karaoke")]
            Self::Mpv(a) => a.karaoke_gpu_problem(),
            _ => None,
        }
    }

    /// The vocals level, live.
    pub(crate) fn set_karaoke_vocals(&self, vocals: f32) -> Result<(), String> {
        let _ = vocals;
        match self {
            #[cfg(feature = "karaoke")]
            Self::Mpv(a) => a.set_karaoke_vocals(vocals).map_err(|e| e.to_string()),
            _ => Ok(()),
        }
    }

    /// A karaoke song whose separation failed goes back to plain
    /// playback; returns the error once, when it did.
    pub(crate) fn karaoke_check(&self) -> Option<String> {
        match self {
            #[cfg(feature = "karaoke")]
            Self::Mpv(a) => a.karaoke_check(),
            _ => None,
        }
    }

    pub(crate) fn karaoke_state(&self) -> crate::KaraokeEngineState {
        use crate::KaraokeEngineState as S;
        match self {
            #[cfg(feature = "karaoke")]
            Self::Mpv(a) => {
                use yutu_player::karaoke::KaraokeStatus;
                match a.karaoke_status() {
                    KaraokeStatus::Idle => S::Idle,
                    KaraokeStatus::Preparing => S::Preparing,
                    KaraokeStatus::Playing => S::Playing,
                    KaraokeStatus::Failed(_) => S::Failed,
                }
            }
            _ => S::Idle,
        }
    }

    /// Separate an upcoming song ahead of time.
    pub(crate) fn karaoke_prepare(&self, url: &str, track_id: &str) {
        let _ = (url, track_id);
        #[cfg(feature = "karaoke")]
        if let Self::Mpv(a) = self {
            a.karaoke_prepare_url(url, Some(track_id));
        }
    }

    /// The cast session when this output is a network speaker.
    #[cfg(feature = "cast")]
    pub(crate) fn cast(&self) -> Option<&std::sync::Arc<yutu_cast::CastSink>> {
        match self {
            Self::Cast(c) => Some(c),
            _ => None,
        }
    }
}
