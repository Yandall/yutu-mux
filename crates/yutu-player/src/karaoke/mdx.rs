//! The lead vocal model (UVR MDX-Net Karaoke 2, "KARA_2"): it returns
//! the music with the backing vocals and harmonies, so the lead vocal
//! is the mix minus that. Used for "Lead vocal only".
//!
//! Its spectrogram: a periodic Hann window of 5120 samples, hop 1024,
//! centered (reflect padding), the first 2048 bins of 256 frames laid
//! out `[channel * 2 + re/im][bin][frame]` (like `torch.stft`). The
//! model takes 261,120 samples at a time; a job window is cut into
//! such chunks whose first and last 2560 samples (the STFT's edges) are
//! dropped, so the kept middles tile the window seamlessly. It takes
//! the raw mix, not normalized samples ([`super::Separator::wants_raw`]).

use super::dsp::PADDED;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const N_FFT: usize = 5120;
pub const HOP: usize = 1024;
/// Bins the model sees (of `N_FFT / 2 + 1`); the rest are zero.
pub const DIM_F: usize = 2048;
pub const DIM_T: usize = 256;
/// Samples per model run.
pub const CHUNK: usize = HOP * (DIM_T - 1);
/// Dropped at each end of a chunk.
pub const TRIM: usize = N_FFT / 2;
/// Samples each run contributes.
pub const GEN: usize = CHUNK - 2 * TRIM;
/// One run's input (and output) values.
pub const SPEC: usize = 4 * DIM_F * DIM_T;
/// KARA_2's level correction for its output (UVR's `compensate`).
pub const COMPENSATE: f32 = 1.065;

const BINS: usize = N_FFT / 2 + 1;

/// The STFT and its inverse, with reusable buffers.
pub struct MdxSpectrum {
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    /// 1 / the summed squared window over each output sample.
    envelope: Vec<f32>,
    frame: Vec<f32>,
    bins: Vec<Complex32>,
}

impl Default for MdxSpectrum {
    fn default() -> Self {
        Self::new()
    }
}

impl MdxSpectrum {
    #[must_use]
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(N_FFT);
        let inv = planner.plan_fft_inverse(N_FFT);
        let window: Vec<f32> = (0..N_FFT)
            .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / N_FFT as f32).cos())
            .collect();
        let mut sum = vec![0.0f32; N_FFT + HOP * (DIM_T - 1)];
        for t in 0..DIM_T {
            for (n, w) in window.iter().enumerate() {
                sum[t * HOP + n] += w * w;
            }
        }
        let envelope = (0..CHUNK)
            .map(|j| 1.0 / sum[j + N_FFT / 2].max(1e-8))
            .collect();
        Self {
            frame: fwd.make_input_vec(),
            bins: fwd.make_output_vec(),
            fwd,
            inv,
            window,
            envelope,
        }
    }

    /// One chunk (`CHUNK` samples a channel) to the model's input.
    pub fn forward(&mut self, left: &[f32], right: &[f32], out: &mut [f32]) {
        debug_assert_eq!(left.len(), CHUNK);
        debug_assert_eq!(out.len(), SPEC);
        let half = (N_FFT / 2) as isize;
        let len = CHUNK as isize;
        let reflect = |j: isize| -> usize {
            let j = if j < 0 { -j } else { j };
            (if j >= len { 2 * (len - 1) - j } else { j }) as usize
        };
        let plane = DIM_F * DIM_T;
        for (c, x) in [left, right].into_iter().enumerate() {
            for t in 0..DIM_T {
                let origin = (t * HOP) as isize - half;
                for (n, s) in self.frame.iter_mut().enumerate() {
                    *s = x[reflect(origin + n as isize)] * self.window[n];
                }
                let _ = self.fwd.process(&mut self.frame, &mut self.bins);
                for (f, b) in self.bins.iter().take(DIM_F).enumerate() {
                    out[(2 * c) * plane + f * DIM_T + t] = b.re;
                    out[(2 * c + 1) * plane + f * DIM_T + t] = b.im;
                }
            }
        }
    }

    /// The model's output back to `CHUNK` samples of one channel
    /// (`c`: 0 left, 1 right).
    pub fn inverse(&mut self, spec: &[f32], c: usize, out: &mut [f32]) {
        debug_assert_eq!(out.len(), CHUNK);
        let plane = DIM_F * DIM_T;
        let half = N_FFT / 2;
        out.fill(0.0);
        for t in 0..DIM_T {
            for (f, b) in self.bins.iter_mut().enumerate() {
                *b = if f < DIM_F {
                    Complex32::new(
                        spec[(2 * c) * plane + f * DIM_T + t],
                        spec[(2 * c + 1) * plane + f * DIM_T + t],
                    )
                } else {
                    Complex32::new(0.0, 0.0)
                };
            }
            self.bins[0].im = 0.0;
            self.bins[BINS - 1].im = 0.0;
            let _ = self.inv.process(&mut self.bins, &mut self.frame);
            for (n, s) in self.frame.iter().enumerate() {
                let at = t * HOP + n;
                if at >= half && at - half < CHUNK {
                    // irfft is unnormalized: 1/N, then the window again.
                    out[at - half] += s / N_FFT as f32 * self.window[n];
                }
            }
        }
        for (o, e) in out.iter_mut().zip(&self.envelope) {
            *o *= e;
        }
    }
}

/// Chunk start offsets (into the window padded by `TRIM` in front)
/// covering [`PADDED`] samples.
pub fn chunks() -> impl Iterator<Item = usize> {
    (0..PADDED.div_ceil(GEN)).map(|i| i * GEN)
}

/// Lead vocals of one window: `run` maps one chunk's spectrogram to the
/// model's (the music with backing vocals); the lead is the mix minus
/// that (level corrected).
pub fn lead_vocals(
    spectrum: &mut MdxSpectrum,
    left: &[f32],
    right: &[f32],
    run: &mut dyn FnMut(Vec<f32>) -> Result<Vec<f32>, String>,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    if left.len() != PADDED || right.len() != PADDED {
        return Err("karaoke separation failed: wrong window size".into());
    }
    let padded = |x: &[f32]| {
        let total = TRIM + PADDED.div_ceil(GEN) * GEN + TRIM;
        let mut p = vec![0.0f32; total];
        p[TRIM..TRIM + PADDED].copy_from_slice(x);
        p
    };
    let (pl, pr) = (padded(left), padded(right));
    let mut l = vec![0.0f32; PADDED];
    let mut r = vec![0.0f32; PADDED];
    let mut music = vec![0.0f32; CHUNK];
    for start in chunks() {
        let mut spec = vec![0.0f32; SPEC];
        spectrum.forward(
            &pl[start..start + CHUNK],
            &pr[start..start + CHUNK],
            &mut spec,
        );
        let y = run(spec)?;
        if y.len() < SPEC {
            return Err("karaoke separation failed: short output".into());
        }
        for (c, (out, mix)) in [(&mut l, &pl), (&mut r, &pr)].into_iter().enumerate() {
            spectrum.inverse(&y, c, &mut music);
            // Kept middle: chunk samples TRIM..TRIM + GEN are window
            // samples start..start + GEN.
            for j in 0..GEN {
                let at = start + j;
                if at >= PADDED {
                    break;
                }
                out[at] = mix[TRIM + at] - COMPENSATE * music[TRIM + j];
            }
        }
    }
    Ok((l, r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spectrogram_round_trips_a_chunk() {
        let mut sp = MdxSpectrum::new();
        let x: Vec<f32> = (0..CHUNK)
            .map(|i| (i as f32 * 0.013).sin() * 0.3 + (i as f32 * 0.21).cos() * 0.1)
            .collect();
        let mut spec = vec![0.0; SPEC];
        sp.forward(&x, &x, &mut spec);
        let mut back = vec![0.0; CHUNK];
        sp.inverse(&spec, 1, &mut back);
        // The dropped top bins hold nothing for these tones.
        let err = (TRIM..CHUNK - TRIM)
            .map(|i| (back[i] - x[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-3, "{err}");
    }

    #[test]
    fn the_lead_is_what_the_model_leaves_out() {
        // A model that keeps 40% of the mix as "music": the lead is the
        // rest, across chunk seams, the window's whole length.
        let mut sp = MdxSpectrum::new();
        let x: Vec<f32> = (0..PADDED).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let (l, r) = lead_vocals(&mut sp, &x, &x, &mut |s| {
            Ok(s.into_iter().map(|v| v * 0.4).collect())
        })
        .unwrap();
        for i in [3000, GEN - 1, GEN, GEN + 1, PADDED / 2, PADDED - 3000] {
            let want = x[i] * (1.0 - COMPENSATE * 0.4);
            assert!((l[i] - want).abs() < 2e-3, "{i}: {} vs {want}", l[i]);
            assert!((r[i] - want).abs() < 2e-3);
        }
    }
}
