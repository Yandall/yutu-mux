//! One listening run, IO-free: samples go in, and it says when there
//! is enough to ask about (`ASK_AFTER_SECS`), how loud it is now (the
//! meter), whether anything was heard at all and when to give up.

use super::signature::{Resampler, Signature, SignatureBuilder, SAMPLE_RATE};
use super::{ASK_AFTER_SECS, MAX_LISTEN_SECS};
use std::time::Duration;

/// Meter block (100 ms at 16 kHz).
const BLOCK: usize = SAMPLE_RATE as usize / 10;
/// RMS above this counts as sound (about -50 dBFS).
const SOUND_RMS: f32 = 0.003;
/// Sound needed before an ask is worth it.
const MIN_SOUND_SECS: f32 = 1.5;

pub struct Session {
    resampler: Resampler,
    builder: SignatureBuilder,
    /// Samples of the meter block being summed.
    block_sq: f32,
    block_len: usize,
    level: f32,
    /// 100 ms blocks that had sound.
    sound_blocks: usize,
    /// Index into `ASK_AFTER_SECS` of the next ask.
    next_ask: usize,
    /// No ask before this many samples (the service's retry hint).
    hold_until: usize,
}

impl Session {
    /// A run over audio at `rate` Hz (mono).
    pub fn new(rate: u32) -> Self {
        Self {
            resampler: Resampler::new(rate),
            builder: SignatureBuilder::new(),
            block_sq: 0.0,
            block_len: 0,
            level: 0.0,
            sound_blocks: 0,
            next_ask: 0,
            hold_until: 0,
        }
    }

    /// Feeds samples; `Some` with the signature of everything so far
    /// when it is time to ask.
    pub fn feed(&mut self, samples: &[f32]) -> Option<Signature> {
        let resampled = self.resampler.push(samples);
        for &s in &resampled {
            self.block_sq += s * s;
            self.block_len += 1;
            if self.block_len == BLOCK {
                let rms = (self.block_sq / BLOCK as f32).sqrt();
                self.level = rms;
                if rms > SOUND_RMS {
                    self.sound_blocks += 1;
                }
                self.block_sq = 0.0;
                self.block_len = 0;
            }
        }
        self.builder.push(&resampled);
        self.due().then(|| {
            self.next_ask += 1;
            self.builder.signature()
        })
    }

    fn due(&self) -> bool {
        let done = self.builder.samples();
        let Some(&at) = ASK_AFTER_SECS.get(self.next_ask) else {
            return false;
        };
        done >= at as usize * SAMPLE_RATE as usize
            && done >= self.hold_until
            && self.sound_secs() >= MIN_SOUND_SECS
    }

    /// The service asked to wait: skip the asks inside `wait`.
    pub fn defer(&mut self, wait: Duration) {
        self.hold_until =
            self.builder.samples() + (wait.as_secs_f64() * SAMPLE_RATE as f64) as usize;
    }

    /// Seconds recorded.
    pub fn secs(&self) -> f32 {
        self.builder.samples() as f32 / SAMPLE_RATE as f32
    }

    /// Seconds that had sound.
    pub fn sound_secs(&self) -> f32 {
        self.sound_blocks as f32 * BLOCK as f32 / SAMPLE_RATE as f32
    }

    /// Meter level `0..=1` (RMS of the last 100 ms, scaled so music at
    /// a normal level reads around the middle).
    pub fn level(&self) -> f32 {
        (self.level * 4.0).sqrt().clamp(0.0, 1.0)
    }

    /// Past the longest recording: the last ask has been made (or no
    /// sound ever came).
    pub fn finished(&self) -> bool {
        self.builder.samples() >= MAX_LISTEN_SECS as usize * SAMPLE_RATE as usize
    }

    /// Whether anything audible came in.
    pub fn heard_sound(&self) -> bool {
        self.sound_secs() >= MIN_SOUND_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn music(secs: f32, rate: u32) -> Vec<f32> {
        // A chord with a beat: enough to count as sound.
        (0..(secs * rate as f32) as usize)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let beat = if (t * 4.0).fract() < 0.5 { 1.0 } else { 0.3 };
                beat * 0.1
                    * [220.0f32, 277.0, 330.0]
                        .iter()
                        .map(|f| (2.0 * std::f32::consts::PI * f * t).sin())
                        .sum::<f32>()
            })
            .collect()
    }

    /// Feeds `samples` in 20 ms chunks, collecting ask times.
    fn run(s: &mut Session, samples: &[f32], rate: u32) -> Vec<f32> {
        let mut asks = Vec::new();
        for c in samples.chunks(rate as usize / 50) {
            if s.feed(c).is_some() {
                asks.push(s.secs());
            }
        }
        asks
    }

    #[test]
    fn asks_on_schedule_with_sound() {
        let mut s = Session::new(48_000);
        let asks = run(&mut s, &music(16.0, 48_000), 48_000);
        let want: Vec<f32> = ASK_AFTER_SECS.iter().map(|&a| a as f32).collect();
        assert_eq!(asks.len(), want.len(), "{asks:?}");
        for (got, want) in asks.iter().zip(want) {
            assert!((got - want).abs() < 0.05, "{got} vs {want}");
        }
        assert!(s.finished());
        assert!(s.heard_sound());
        assert!(s.level() > 0.2, "{}", s.level());
    }

    #[test]
    fn silence_never_asks() {
        let mut s = Session::new(16_000);
        let asks = run(&mut s, &vec![0.0; 16_000 * 16], 16_000);
        assert!(asks.is_empty());
        assert!(s.finished());
        assert!(!s.heard_sound());
        assert_eq!(s.level(), 0.0);
    }

    #[test]
    fn late_sound_asks_once_it_is_enough() {
        let mut s = Session::new(16_000);
        let mut audio = vec![0.0; 16_000 * 4];
        audio.extend(music(6.0, 16_000));
        let asks = run(&mut s, &audio, 16_000);
        // The 3 s ask had nothing; the next one fires once 1.5 s of
        // sound came in (5.5 s), then the schedule goes on.
        assert!((asks[0] - 5.5).abs() < 0.15, "{asks:?}");
        assert!((asks[1] - 6.0).abs() < 0.05, "{asks:?}");
    }

    #[test]
    fn a_retry_hint_skips_asks_inside_it() {
        let mut s = Session::new(16_000);
        let audio = music(16.0, 16_000);
        let mut asks = Vec::new();
        for c in audio.chunks(320) {
            if s.feed(c).is_some() {
                asks.push(s.secs());
                if asks.len() == 1 {
                    s.defer(Duration::from_secs(5));
                }
            }
        }
        // 3 s, then nothing before 8 s (the 6 s ask waits), then 10.
        assert!((asks[0] - 3.0).abs() < 0.05, "{asks:?}");
        assert!((asks[1] - 8.0).abs() < 0.05, "{asks:?}");
    }
}
