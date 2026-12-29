//! yutu-player: queue state machine + audio backends.
//! v1: rodio (pure Rust). v2 (Phase 5): mpv backend behind the same trait.

pub mod align;
pub mod backend;
pub mod capture;
pub mod controller;
pub mod eq;
#[cfg(feature = "karaoke")]
pub mod karaoke;
pub mod local;
#[cfg(feature = "mpv")]
pub mod mpv;
pub mod queue;
#[cfg(feature = "mpv")]
pub mod video;
#[cfg(feature = "mpv")]
pub mod video_stream;
pub mod volume_curve;

pub use backend::{
    decode_bytes, fetch_bytes, fetch_prefix, stream_serves_byte, warm_stream_url, AudioBackend,
    PlayerError, RodioBackend, StubBackend,
};
pub use controller::{PlaybackState, Player};
pub use eq::{EqBand, EqError, EqPreset, BAND_COUNT, EQ_FREQUENCIES, MAX_GAIN_DB, MIN_GAIN_DB};
pub use local::{clean_work_dir, scan_folder, AUDIO_EXTENSIONS};
#[cfg(feature = "mpv")]
pub use mpv::MpvBackend;
pub use queue::{Queue, RepeatMode};
#[cfg(feature = "mpv")]
pub use video::{FrameSlot, MpvVideo, VideoFrame};

/// The karaoke model's worker process: when `args` (the whole command
/// line) start with `--karaoke-worker`, runs the worker and returns its
/// exit code. Call it first thing in `main`.
#[must_use]
pub fn karaoke_worker_main(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some("--karaoke-worker") {
        return None;
    }
    #[cfg(feature = "karaoke")]
    {
        Some(karaoke::worker::main(&args[2..]))
    }
    #[cfg(not(feature = "karaoke"))]
    {
        eprintln!("karaoke is not part of this build");
        Some(2)
    }
}
