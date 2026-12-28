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
pub use local::{scan_folder, AUDIO_EXTENSIONS};
#[cfg(feature = "mpv")]
pub use mpv::MpvBackend;
pub use queue::{Queue, RepeatMode};
#[cfg(feature = "mpv")]
pub use video::{FrameSlot, MpvVideo, VideoFrame};
