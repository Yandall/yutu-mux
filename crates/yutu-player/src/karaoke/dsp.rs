//! SCNet's spectrogram framing and the song's segment plan.
//!
//! The model sees fixed 11 second windows as complex spectrograms:
//! 4096-point frames every 1024 samples, no window function, scaled by
//! `1/sqrt(4096)`, centered with reflect padding (the framing of its
//! PyTorch export). Windows overlap by a quarter and crossfade so the
//! seams between them never click.

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// Sample rate the model was trained at (the decoder resamples to it).
pub const SAMPLE_RATE: usize = 44_100;
/// FFT size and hop of the model's spectrogram.
pub const N_FFT: usize = 4096;
pub const HOP: usize = 1024;
/// Frequency bins per frame.
pub const BINS: usize = N_FFT / 2 + 1;
/// Frames per model window (its export fixes the time axis).
pub const FRAMES: usize = 476;
/// Samples the model's training windows held (11 s).
pub const SEG: usize = 485_100;
/// Samples one window of [`FRAMES`] centered frames spans.
pub const PADDED: usize = (FRAMES - 1) * HOP;
/// Window start spacing: a quarter of each window overlaps the next.
pub const STEP: usize = SEG * 3 / 4;
/// Crossfade length at the inner window edges.
pub const FADE: usize = SEG / 10;
/// Values in one spectrogram tensor: (L re, L im, R re, R im) planes.
pub const SPEC_LEN: usize = 4 * BINS * FRAMES;

/// The windows covering a song of `frames` stereo samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub frames: usize,
}

impl Plan {
    /// How many windows: the last one ends at the song's end.
    #[must_use]
    pub fn segments(&self) -> usize {
        if self.frames <= SEG {
            1
        } else {
            (self.frames - SEG).div_ceil(STEP) + 1
        }
    }

    /// Sample range `[start, end)` window `k` covers.
    #[must_use]
    pub fn range(&self, k: usize) -> (usize, usize) {
        let start = k * STEP;
        (start, (start + SEG).min(self.frames))
    }

    /// Crossfade weight of window `k` at sample `i` (inside its range):
    /// fades in over [`FADE`] samples unless it starts the song, out
    /// unless it ends it.
    #[must_use]
    pub fn weight(&self, k: usize, i: usize) -> f32 {
        let (start, end) = self.range(k);
        let ramp = |j: usize| j as f32 / (FADE - 1) as f32;
        let mut w = 1.0;
        if start > 0 && i - start < FADE {
            w = ramp(i - start);
        }
        if end < self.frames && i >= end - FADE {
            w = 1.0 - ramp(i - (end - FADE));
        }
        w
    }

    /// Windows covering sample `i`, as `first..=last`.
    #[must_use]
    pub fn covering(&self, i: usize) -> (usize, usize) {
        let last = (i / STEP).min(self.segments() - 1);
        let first = if i < SEG { 0 } else { (i - SEG) / STEP + 1 };
        (first.min(last), last)
    }

    /// Sum of every covering window's weight at `i` (the crossfade's
    /// normalizer).
    #[must_use]
    pub fn weight_sum(&self, i: usize) -> f32 {
        let (a, b) = self.covering(i);
        (a..=b).map(|k| self.weight(k, i)).sum()
    }
}

/// The model's STFT and its inverse, with reusable buffers.
pub struct Spectrum {
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    frame: Vec<f32>,
    bins: Vec<Complex32>,
    /// Per output sample: 1 / how many frames overlap it (4 inside,
    /// fewer at the window's first and last hop), like `torch.istft`'s
    /// window envelope for a rectangular window.
    overlap: Vec<f32>,
}

impl Default for Spectrum {
    fn default() -> Self {
        Self::new()
    }
}

impl Spectrum {
    #[must_use]
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(N_FFT);
        let inv = planner.plan_fft_inverse(N_FFT);
        let half = N_FFT / 2;
        let overlap = (0..PADDED)
            .map(|j| {
                let at = j + half;
                // Frames t with t*HOP <= at < t*HOP + N_FFT.
                let first = (at + 1).saturating_sub(N_FFT).div_ceil(HOP);
                let last = (at / HOP).min(FRAMES - 1);
                1.0 / (last + 1).saturating_sub(first).max(1) as f32
            })
            .collect();
        Self {
            overlap,
            frame: fwd.make_input_vec(),
            bins: fwd.make_output_vec(),
            fwd,
            inv,
        }
    }

    /// Spectrogram of one window: `left`/`right` hold [`PADDED`]
    /// (normalized) samples; `out` gets [`SPEC_LEN`] values laid out
    /// `[channel * 2 + re/im][bin][frame]`.
    pub fn forward(&mut self, left: &[f32], right: &[f32], out: &mut [f32]) {
        debug_assert_eq!(left.len(), PADDED);
        debug_assert_eq!(out.len(), SPEC_LEN);
        let scale = 1.0 / (N_FFT as f32).sqrt();
        let half = (N_FFT / 2) as isize;
        let len = PADDED as isize;
        // Reflect padding without the edge sample (numpy "reflect").
        let reflect = |j: isize| -> usize {
            let j = if j < 0 { -j } else { j };
            (if j >= len { 2 * (len - 1) - j } else { j }) as usize
        };
        for (c, x) in [left, right].into_iter().enumerate() {
            let (re_plane, rest) = out[c * 2 * BINS * FRAMES..].split_at_mut(BINS * FRAMES);
            let im_plane = &mut rest[..BINS * FRAMES];
            for t in 0..FRAMES {
                let origin = (t * HOP) as isize - half;
                for (n, s) in self.frame.iter_mut().enumerate() {
                    *s = x[reflect(origin + n as isize)];
                }
                // Lengths are fixed by construction: cannot fail.
                let _ = self.fwd.process(&mut self.frame, &mut self.bins);
                for (f, b) in self.bins.iter().enumerate() {
                    re_plane[f * FRAMES + t] = b.re * scale;
                    im_plane[f * FRAMES + t] = b.im * scale;
                }
            }
        }
    }

    /// Inverse of [`Self::forward`] for one channel's planes: overlap-adds
    /// every frame and returns the [`PADDED`] samples (the centered
    /// padding trimmed).
    pub fn inverse(&mut self, re: &[f32], im: &[f32], out: &mut [f32]) {
        debug_assert_eq!(out.len(), PADDED);
        // irfft's 1/N and the forward's 1/sqrt(N) undone; the overlap
        // is divided out at the end.
        let scale = (N_FFT as f32).sqrt() / N_FFT as f32;
        let half = N_FFT / 2;
        out.fill(0.0);
        for t in 0..FRAMES {
            for (f, b) in self.bins.iter_mut().enumerate() {
                *b = Complex32::new(re[f * FRAMES + t], im[f * FRAMES + t]);
            }
            // A real signal's DC and Nyquist bins have no imaginary part.
            self.bins[0].im = 0.0;
            self.bins[BINS - 1].im = 0.0;
            let _ = self.inv.process(&mut self.bins, &mut self.frame);
            let start = t * HOP;
            for (n, s) in self.frame.iter().enumerate() {
                let at = start + n;
                if at >= half && at - half < PADDED {
                    out[at - half] += s * scale;
                }
            }
        }
        for (o, w) in out.iter_mut().zip(&self.overlap) {
            *o *= w;
        }
    }
}

/// Below this the separated vocals are dropped: bass and kick (almost
/// never singing) always play as in the original, whatever the model
/// made of them.
pub const LOW_END_HZ: f32 = 100.0;

/// Keep only the vocals above [`LOW_END_HZ`]: a 2nd-order Butterworth
/// high-pass run forward then backward (zero phase, so the low part
/// left in the music lines up with the mix exactly).
pub fn protect_low_end(x: &mut [f32]) {
    let w = std::f32::consts::TAU * LOW_END_HZ / SAMPLE_RATE as f32;
    let (sin, cos) = w.sin_cos();
    let alpha = sin / std::f32::consts::SQRT_2;
    let a0 = 1.0 + alpha;
    let b0 = (1.0 + cos) / 2.0 / a0;
    let b1 = -(1.0 + cos) / a0;
    let b2 = b0;
    let a1 = -2.0 * cos / a0;
    let a2 = (1.0 - alpha) / a0;
    // Each pass starts settled on its first sample (a high-pass of a
    // constant is 0), so an edge that starts off zero does not ring.
    let pass = |x: &mut dyn Iterator<Item = &mut f32>| {
        let mut x = x.peekable();
        let first = x.peek().map_or(0.0, |s| **s);
        let (mut x1, mut x2, mut y1, mut y2) = (first, first, 0.0f32, 0.0f32);
        for s in x {
            let y = b0 * *s + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = *s;
            y2 = y1;
            y1 = y;
            *s = y;
        }
    };
    pass(&mut x.iter_mut());
    pass(&mut x.iter_mut().rev());
}

/// The shifted second pass starts this much later (half a second: off
/// the model's STFT grid and its window edges).
pub const SHIFT: usize = SAMPLE_RATE / 2;
/// The second pass fades in over this many samples (its first ones sit
/// on its own window edge).
pub const SHIFT_RAMP: usize = 4096;

/// Average a window's vocals `first` with a second pass over the input
/// shifted by [`SHIFT`] (`shifted[j]` is sample `j + SHIFT`), over the
/// window's `len` samples of audio. Each pass's artifacts fall in
/// different places, so the average has fewer. Before the shift there
/// is only the first pass.
pub fn average_shifted(first: &mut [f32], shifted: &[f32], len: usize) {
    let len = len.min(first.len()).min(shifted.len() + SHIFT);
    for j in SHIFT..len {
        let w = ((j - SHIFT) as f32 / SHIFT_RAMP as f32).min(1.0) * 0.5;
        first[j] += w * (shifted[j - SHIFT] - first[j]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tile_the_song_with_quarter_overlaps() {
        let p = Plan {
            frames: 264 * SAMPLE_RATE,
        };
        let n = p.segments();
        assert_eq!(p.range(0).0, 0);
        assert_eq!(p.range(n - 1).1, p.frames);
        // The window before the last still ends short of the song.
        assert!(p.range(n - 2).1 < p.frames);
        for k in 1..n {
            assert!(p.range(k).0 < p.range(k - 1).1);
        }
        // Short songs: one window.
        assert_eq!(Plan { frames: 1000 }.segments(), 1);
        assert_eq!(Plan { frames: SEG }.segments(), 1);
        assert_eq!(Plan { frames: SEG + 1 }.segments(), 2);
    }

    #[test]
    fn covering_windows_match_their_ranges() {
        let p = Plan {
            frames: 100 * SAMPLE_RATE + 17,
        };
        for i in (0..p.frames).step_by(9973).chain([p.frames - 1]) {
            let (a, b) = p.covering(i);
            for k in 0..p.segments() {
                let (s, e) = p.range(k);
                assert_eq!((s..e).contains(&i), (a..=b).contains(&k), "i {i} k {k}");
            }
            assert!(p.weight_sum(i) > 0.99, "i {i}");
        }
    }

    #[test]
    fn crossfades_sum_to_one_through_every_seam() {
        let p = Plan {
            frames: 60 * SAMPLE_RATE,
        };
        let (s1, _) = p.range(1);
        assert_eq!(p.weight(1, s1), 0.0);
        assert_eq!(p.weight(0, 0), 1.0);
        let last = p.segments() - 1;
        assert_eq!(p.weight(last, p.frames - 1), 1.0);
    }

    #[test]
    fn spectrum_round_trips_a_window() {
        let mut sp = Spectrum::new();
        let left: Vec<f32> = (0..PADDED)
            .map(|i| (i as f32 * 0.013).sin() * 0.5 + (i as f32 * 0.0007).cos() * 0.2)
            .collect();
        let right: Vec<f32> = (0..PADDED)
            .map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5)
            .collect();
        let mut spec = vec![0.0; SPEC_LEN];
        sp.forward(&left, &right, &mut spec);
        let plane = BINS * FRAMES;
        let mut back = vec![0.0; PADDED];
        sp.inverse(&spec[0..plane], &spec[plane..2 * plane], &mut back);
        let err = left
            .iter()
            .zip(&back)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-4, "left max error {err}");
        sp.inverse(&spec[2 * plane..3 * plane], &spec[3 * plane..], &mut back);
        let err = right
            .iter()
            .zip(&back)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-4, "right max error {err}");
    }

    #[test]
    fn overlap_counts_frames_per_sample() {
        let sp = Spectrum::new();
        // Inside: 4 frames; the window's first hop sees 3.
        assert_eq!(sp.overlap[N_FFT], 0.25);
        assert_eq!(sp.overlap[0], 1.0 / 3.0);
        assert_eq!(sp.overlap[HOP], 0.25);
        assert_eq!(sp.overlap[SEG - 1], 0.25);
    }

    #[test]
    fn spectrum_matches_numpy_framing() {
        // numpy: rfft(reflect_pad(x)[t*H : t*H+N]) / sqrt(N); a DC
        // signal of 1.0 puts sqrt(N) in bin 0 of every frame.
        let mut sp = Spectrum::new();
        let ones = vec![1.0; PADDED];
        let mut spec = vec![0.0; SPEC_LEN];
        sp.forward(&ones, &ones, &mut spec);
        for t in [0, 200, FRAMES - 1] {
            assert!((spec[t] - 64.0).abs() < 1e-3, "frame {t}: {}", spec[t]);
            assert!(spec[FRAMES + t].abs() < 1e-3);
        }
    }

    #[test]
    fn the_low_end_stays_with_the_music() {
        let tone = |hz: f32| -> Vec<f32> {
            (0..SAMPLE_RATE)
                .map(|i| (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE as f32).sin())
                .collect()
        };
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let mid = SAMPLE_RATE / 4..SAMPLE_RATE * 3 / 4;
        // A 40 Hz bass line mostly leaves the vocals.
        let mut bass = tone(40.0);
        protect_low_end(&mut bass);
        assert!(
            rms(&bass[mid.clone()]) < 0.04,
            "{}",
            rms(&bass[mid.clone()])
        );
        // A voice at 1 kHz passes untouched, in phase.
        let voice = tone(1000.0);
        let mut v = voice.clone();
        protect_low_end(&mut v);
        let err = v[mid.clone()]
            .iter()
            .zip(&voice[mid])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 0.01, "{err}");
    }

    #[test]
    fn the_shifted_pass_averages_in_after_the_shift() {
        let len = SHIFT * 3;
        let mut first = vec![1.0; len];
        // The shifted pass hears the same song: 3 where the first has 1.
        let shifted = vec![3.0; len - SHIFT];
        average_shifted(&mut first, &shifted, len);
        assert_eq!(
            first[SHIFT - 1],
            1.0,
            "only the first pass before the shift"
        );
        assert_eq!(first[SHIFT], 1.0, "the second pass fades in");
        assert!((first[SHIFT + SHIFT_RAMP / 2] - 1.5).abs() < 1e-3);
        assert!((first[len - 1] - 2.0).abs() < 1e-6, "an even average");
    }
}
