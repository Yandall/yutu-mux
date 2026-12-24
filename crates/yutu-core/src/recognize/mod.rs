//! Recognize song: name what is playing from a few seconds of audio.
//! `signature` turns samples into a fingerprint (our own peak picker,
//! written to the signature format Shazam reads), `shazam` asks the
//! service. Recording lives in `yutu-player` (it owns audio), the flow
//! (when to ask, the YouTube Music lookup) in the UI's task.

pub mod session;
pub mod shazam;
pub mod signature;

pub use session::Session;
pub use shazam::{ask, Answer, AskError, Heard};
pub use signature::{resample_to_16k, Resampler, Signature, SignatureBuilder, SAMPLE_RATE};

/// Seconds of audio at which the flow asks: early for a quick answer,
/// then again with more audio if the service had none.
pub const ASK_AFTER_SECS: [u64; 4] = [3, 6, 10, 15];

/// Longest recording: past this, the song is not one the service knows.
pub const MAX_LISTEN_SECS: u64 = 15;

#[cfg(test)]
mod tests {
    use super::*;

    /// Live check against the service: `YUTU_TEST_RECOGNIZE_FILE` is
    /// raw 16 kHz mono s16le audio of a known song (e.g. `ffmpeg -ss 60
    /// -t 12 -i song.m4a -ac 1 -ar 16000 -f s16le clip.raw`), and
    /// `YUTU_TEST_RECOGNIZE_TITLE` a word of its title.
    #[tokio::test]
    #[ignore]
    async fn recognizes_a_known_clip_live() {
        let path = std::env::var("YUTU_TEST_RECOGNIZE_FILE").expect("YUTU_TEST_RECOGNIZE_FILE");
        let want = std::env::var("YUTU_TEST_RECOGNIZE_TITLE").unwrap_or_default();
        let raw = std::fs::read(path).unwrap();
        let samples: Vec<f32> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
            .collect();
        let mut b = SignatureBuilder::new();
        b.push(&samples);
        let sig = b.signature();
        eprintln!("{} peaks over {} ms", sig.peak_count(), sig.duration_ms());
        let (answer, _) = ask(&sig).await.unwrap();
        eprintln!("{answer:?}");
        match answer {
            Answer::Found(h) => assert!(
                h.title.to_lowercase().contains(&want.to_lowercase()),
                "{h:?}"
            ),
            Answer::NoMatch => panic!("no match"),
        }
    }
}
