//! Audio fingerprints in the signature format Shazam's recognition
//! service reads: spectral peaks of a 16 kHz mono recording, grouped
//! into four frequency bands.
//!
//! How it works: every 128 samples (8 ms) the latest 2048 samples go
//! through a Hann-windowed FFT. Each spectrum is smeared a little over
//! frequency and time (`spread`), so a bin only counts as a peak when it
//! towers over that smeared neighborhood a short while later: loud,
//! isolated points of the spectrogram, the ones that survive a room,
//! a cheap speaker or a lossy codec. Each peak keeps its frame number,
//! a log magnitude and a sub-bin frequency (parabolic interpolation),
//! and the peaks are packed into the service's binary layout.
//!
//! Only peaks leave the machine: they cannot be played back.

/// The only rate signatures are made at: callers resample to it.
pub const SAMPLE_RATE: u32 = 16_000;

/// FFT size (128 ms).
const WINDOW: usize = 2048;
/// Samples between two spectra (8 ms).
const HOP: usize = 128;
/// Bins of a real FFT of `WINDOW` samples.
const BINS: usize = WINDOW / 2 + 1;
/// Spectra kept for the look-back below (about 2 s).
const HISTORY: usize = 256;
/// A spectrum is judged this many frames after it was taken, once the
/// frames after it have smeared their energy back over it.
const LAG: usize = 46;
/// The smeared spectrum it is compared with (a little older).
const SPREAD_LAG: usize = 49;
/// Weakest energy that can be a peak.
const FLOOR: f32 = 1.0 / 64.0;
/// Frequency neighbors (in bins) a peak must beat in the smeared frame.
const FREQ_NEIGHBORS: [isize; 8] = [-10, -7, -4, -3, 1, 2, 5, 8];
/// Time neighbors (frames from the newest) a peak must beat, one bin
/// below it in the smeared history.
const TIME_NEIGHBORS: [isize; 14] = [
    -53, -45, 165, 172, 179, 186, 193, 200, 214, 221, 228, 235, 242, 249,
];
/// Lowest and highest bins searched (the bands below cover 250 Hz to
/// 5.5 kHz anyway).
const FIRST_BIN: usize = 10;
const LAST_BIN: usize = 1014;

/// Band edges in Hz: a peak outside them is dropped.
const BANDS: [(f32, f32); 4] = [
    (250.0, 520.0),
    (520.0, 1450.0),
    (1450.0, 3500.0),
    (3500.0, 5500.0),
];

/// One spectral peak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peak {
    /// Spectrum number (8 ms steps from the start).
    pub frame: u32,
    /// Log energy, `ln(e) * 1477.3 + 6144`.
    pub magnitude: u16,
    /// Frequency in 1/64 bin steps (`bin * 64` + interpolation).
    pub bin: u16,
}

/// A real FFT of `WINDOW` points, as a half-size complex FFT
/// (iterative radix 2) plus the usual split step.
struct Fft {
    /// `e^(-2πik/WINDOW)` for k in `0..WINDOW/2`.
    twiddles: Vec<(f32, f32)>,
    /// Bit reversal of `0..WINDOW/2`.
    reversed: Vec<usize>,
    buf: Vec<(f32, f32)>,
}

impl Fft {
    fn new() -> Self {
        let half = WINDOW / 2;
        let twiddles = (0..half)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / WINDOW as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .collect();
        let bits = half.trailing_zeros();
        let reversed = (0..half)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();
        Self {
            twiddles,
            reversed,
            buf: vec![(0.0, 0.0); half],
        }
    }

    /// Energies `|X(k)|²` of `input` (`WINDOW` reals) into `out` (`BINS`).
    fn energies(&mut self, input: &[f32], out: &mut [f32]) {
        let half = WINDOW / 2;
        // Pack even/odd samples as one complex sequence, bit-reversed.
        for i in 0..half {
            self.buf[self.reversed[i]] = (input[2 * i], input[2 * i + 1]);
        }
        let mut len = 2;
        while len <= half {
            // Twiddles of a `len` point FFT are every (WINDOW/len)th
            // twiddle of the full size table.
            let step = WINDOW / len;
            for start in (0..half).step_by(len) {
                for j in 0..len / 2 {
                    let (wr, wi) = self.twiddles[j * step];
                    let (ar, ai) = self.buf[start + j];
                    let (br, bi) = self.buf[start + j + len / 2];
                    let (tr, ti) = (br * wr - bi * wi, br * wi + bi * wr);
                    self.buf[start + j] = (ar + tr, ai + ti);
                    self.buf[start + j + len / 2] = (ar - tr, ai - ti);
                }
            }
            len *= 2;
        }
        // Split: X(k) = E(k) + W^k O(k), with E/O from Z(k), Z(N/2-k).
        for (k, o) in out.iter_mut().enumerate() {
            let (zr, zi) = self.buf[k % half];
            let (cr, ci) = self.buf[(half - k % half) % half];
            let (er, ei) = ((zr + cr) * 0.5, (zi - ci) * 0.5);
            let (or, oi) = ((zi + ci) * 0.5, (cr - zr) * 0.5);
            let (wr, wi) = if k < half {
                self.twiddles[k]
            } else {
                (-1.0, 0.0)
            };
            let (xr, xi) = (er + or * wr - oi * wi, ei + or * wi + oi * wr);
            *o = xr * xr + xi * xi;
        }
    }
}

/// Builds a signature from samples as they come.
pub struct SignatureBuilder {
    /// The last `WINDOW` samples, oldest first (int16 scale).
    recent: Vec<f32>,
    /// Samples waiting to fill the next hop.
    pending: Vec<f32>,
    window: Vec<f32>,
    fft: Fft,
    scratch: Vec<f32>,
    /// Raw energies, a ring of `HISTORY`.
    spectra: Vec<Vec<f32>>,
    /// Smeared energies, same ring.
    spread: Vec<Vec<f32>>,
    /// Spectra taken so far (the ring's next slot is `frames % HISTORY`).
    frames: usize,
    samples: usize,
    bands: [Vec<Peak>; 4],
}

impl Default for SignatureBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SignatureBuilder {
    pub fn new() -> Self {
        // Hann window over WINDOW + 2 points with its two zero ends cut.
        let window = (0..WINDOW)
            .map(|n| {
                let x = 2.0 * std::f64::consts::PI * (n + 1) as f64 / (WINDOW + 1) as f64;
                (0.5 - 0.5 * x.cos()) as f32
            })
            .collect();
        Self {
            recent: vec![0.0; WINDOW],
            pending: Vec::with_capacity(HOP),
            window,
            fft: Fft::new(),
            scratch: vec![0.0; WINDOW],
            spectra: vec![vec![0.0; BINS]; HISTORY],
            spread: vec![vec![0.0; BINS]; HISTORY],
            frames: 0,
            samples: 0,
            bands: Default::default(),
        }
    }

    /// Feeds 16 kHz mono samples in `-1.0..=1.0`.
    pub fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            self.pending.push((s * 32767.0).clamp(-32768.0, 32767.0));
            if self.pending.len() == HOP {
                self.recent.drain(..HOP);
                self.recent.append(&mut self.pending);
                self.step();
            }
        }
        self.samples += samples.len();
    }

    /// Samples fed so far.
    pub fn samples(&self) -> usize {
        self.samples
    }

    /// Peaks found so far, per band.
    pub fn peaks(&self) -> &[Vec<Peak>; 4] {
        &self.bands
    }

    fn step(&mut self) {
        for (o, (s, w)) in self
            .scratch
            .iter_mut()
            .zip(self.recent.iter().zip(&self.window))
        {
            *o = s * w;
        }
        let slot = self.frames % HISTORY;
        let mut energy = std::mem::take(&mut self.spectra[slot]);
        self.fft.energies(&self.scratch, &mut energy);
        for e in energy.iter_mut() {
            *e = (*e / (1 << 17) as f32).max(1e-10);
        }

        // Smear over frequency (a bin takes its two upper neighbors'
        // highs) then back over time (the frames 1, 3 and 6 before take
        // this one's highs).
        let mut smeared = std::mem::take(&mut self.spread[slot]);
        for i in 0..BINS {
            smeared[i] = if i + 2 < BINS {
                energy[i].max(energy[i + 1]).max(energy[i + 2])
            } else {
                energy[i]
            };
        }
        for back in [1, 3, 6] {
            let prev = &mut self.spread[(slot + HISTORY - back) % HISTORY];
            for (p, s) in prev.iter_mut().zip(&smeared) {
                *p = p.max(*s);
            }
        }
        self.spectra[slot] = energy;
        self.spread[slot] = smeared;
        self.frames += 1;
        if self.frames >= LAG {
            self.find_peaks();
        }
    }

    /// Ring slot `back` frames before the next one to be written
    /// (negative `back` means that far ahead, wrapping).
    fn slot(&self, back: isize) -> usize {
        (self.frames as isize - back).rem_euclid(HISTORY as isize) as usize
    }

    fn find_peaks(&mut self) {
        let judged = &self.spectra[self.slot(LAG as isize)];
        let older = &self.spread[self.slot(SPREAD_LAG as isize)];
        let frame = (self.frames - LAG) as u32;
        let mut found = Vec::new();
        for bin in FIRST_BIN..=LAST_BIN {
            let e = judged[bin];
            if e < FLOOR || e < older[bin - 1] {
                continue;
            }
            let beats_freq = FREQ_NEIGHBORS
                .iter()
                .all(|&d| older[(bin as isize + d) as usize] < e);
            if !beats_freq {
                continue;
            }
            let beats_time = TIME_NEIGHBORS
                .iter()
                .all(|&d| self.spread[self.slot(-d)][bin - 1] < e);
            if !beats_time {
                continue;
            }
            let level = |x: f32| x.max(FLOOR).ln() * 1477.3 + 6144.0;
            let (here, below, above) = (level(e), level(judged[bin - 1]), level(judged[bin + 1]));
            // Parabolic vertex offset, in 1/64 bins.
            let curve = here * 2.0 - below - above;
            let shift = if curve > 0.0 {
                (above - below) * 32.0 / curve
            } else {
                0.0
            };
            let fine = bin as f32 * 64.0 + shift;
            let hz = fine * (SAMPLE_RATE as f32 / 2.0 / 1024.0 / 64.0);
            let Some(band) = BANDS.iter().position(|&(lo, hi)| hz >= lo && hz < hi) else {
                continue;
            };
            found.push((
                band,
                Peak {
                    frame,
                    magnitude: here as u16,
                    bin: fine as u16,
                },
            ));
        }
        for (band, peak) in found {
            self.bands[band].push(peak);
        }
    }

    /// The signature of everything fed so far.
    pub fn signature(&self) -> Signature {
        Signature {
            samples: self.samples as u32,
            bands: self.bands.clone(),
        }
    }
}

/// A finished signature.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    /// 16 kHz samples it covers.
    pub samples: u32,
    pub bands: [Vec<Peak>; 4],
}

/// Header magic words and fixed fields of the binary layout.
const MAGIC_START: u32 = 0xcafe_2580;
const MAGIC_HEADER: u32 = 0x9411_9c00;
const MAGIC_BODY: u32 = 0x4000_0000;
const BAND_TAG: u32 = 0x6003_0040;
/// The layout's id for 16 kHz, stored shifted left by 27.
const RATE_ID_16K: u32 = 3;
const HEADER_LEN: usize = 48;

impl Signature {
    /// Length of the recording in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        self.samples as u64 * 1000 / SAMPLE_RATE as u64
    }

    /// Peaks across all bands.
    pub fn peak_count(&self) -> usize {
        self.bands.iter().map(Vec::len).sum()
    }

    /// The binary signature.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + 8 + self.peak_count() * 5);
        let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
        put(&mut out, MAGIC_START);
        put(&mut out, 0); // checksum, filled in last
        put(&mut out, 0); // length after the header, filled in last
        put(&mut out, MAGIC_HEADER);
        for _ in 0..3 {
            put(&mut out, 0);
        }
        put(&mut out, RATE_ID_16K << 27);
        for _ in 0..2 {
            put(&mut out, 0);
        }
        put(&mut out, self.samples + (SAMPLE_RATE as f32 * 0.24) as u32);
        put(&mut out, (15 << 19) + 0x40000);
        debug_assert_eq!(out.len(), HEADER_LEN);
        put(&mut out, MAGIC_BODY);
        put(&mut out, 0); // length after the header again

        for (id, peaks) in self.bands.iter().enumerate() {
            if peaks.is_empty() {
                continue;
            }
            let mut body = Vec::with_capacity(peaks.len() * 5);
            let mut last = 0u32;
            for p in peaks {
                // Frames are stored as steps from the previous peak; a
                // step that does not fit a byte resets the base.
                if p.frame - last >= 255 {
                    body.push(0xff);
                    body.extend_from_slice(&p.frame.to_le_bytes());
                    last = p.frame;
                }
                body.push((p.frame - last) as u8);
                body.extend_from_slice(&p.magnitude.to_le_bytes());
                body.extend_from_slice(&p.bin.to_le_bytes());
                last = p.frame;
            }
            put(&mut out, BAND_TAG + id as u32);
            put(&mut out, body.len() as u32);
            out.extend_from_slice(&body);
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }

        let body_len = (out.len() - HEADER_LEN) as u32;
        out[8..12].copy_from_slice(&body_len.to_le_bytes());
        out[HEADER_LEN + 4..HEADER_LEN + 8].copy_from_slice(&body_len.to_le_bytes());
        let crc = crc32(&out[8..]);
        out[4..8].copy_from_slice(&crc.to_le_bytes());
        out
    }

    /// The signature as the `data:` URI the service takes.
    pub fn data_uri(&self) -> String {
        use base64::Engine as _;
        format!(
            "data:audio/vnd.shazam.sig;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(self.encode())
        )
    }
}

/// CRC-32 (IEEE, reflected), bitwise: signatures are a few kB.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Streaming resampler to `SAMPLE_RATE`: a moving average sized to the
/// rate ratio (low-pass) then linear interpolation, with state carried
/// across chunks so chunk edges never click. Enough for peak picking
/// below 5.5 kHz.
pub struct Resampler {
    /// Input samples per output sample.
    ratio: f64,
    taps: usize,
    /// Last `taps` raw samples (moving average window) and their sum.
    window: std::collections::VecDeque<f32>,
    sum: f32,
    /// Previous filtered sample and the input index it sits at.
    prev: f32,
    /// Input samples consumed so far.
    consumed: u64,
    /// Next output position in input samples.
    next: f64,
}

impl Resampler {
    pub fn new(rate: u32) -> Self {
        let ratio = rate.max(1) as f64 / SAMPLE_RATE as f64;
        Self {
            ratio,
            taps: if ratio > 1.0 {
                ratio.ceil() as usize
            } else {
                1
            },
            window: Default::default(),
            sum: 0.0,
            prev: 0.0,
            consumed: 0,
            next: 0.0,
        }
    }

    /// Resamples a chunk (output length follows the running position).
    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        if self.ratio == 1.0 {
            return input.to_vec();
        }
        let mut out = Vec::with_capacity((input.len() as f64 / self.ratio) as usize + 1);
        for &s in input {
            self.window.push_back(s);
            self.sum += s;
            if self.window.len() > self.taps {
                self.sum -= self.window.pop_front().unwrap_or(0.0);
            }
            let cur = self.sum / self.window.len() as f32;
            // Output samples between the previous input sample and this
            // one, interpolated.
            let here = self.consumed as f64;
            while self.next <= here {
                let frac = (self.next - (here - 1.0)).clamp(0.0, 1.0) as f32;
                out.push(self.prev + (cur - self.prev) * frac);
                self.next += self.ratio;
            }
            self.prev = cur;
            self.consumed += 1;
        }
        out
    }
}

/// One-shot resampling of a whole buffer.
pub fn resample_to_16k(input: &[f32], rate: u32) -> Vec<f32> {
    Resampler::new(rate).push(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: &[f32], secs: f32) -> Vec<f32> {
        let n = (SAMPLE_RATE as f32 * secs) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                hz.iter()
                    .map(|f| (2.0 * std::f32::consts::PI * f * t).sin())
                    .sum::<f32>()
                    * 0.2
            })
            .collect()
    }

    #[test]
    fn fft_matches_a_direct_dft() {
        let input: Vec<f32> = (0..WINDOW)
            .map(|i| ((i * 7919) % 1000) as f32 / 500.0 - 1.0)
            .collect();
        let mut out = vec![0.0; BINS];
        Fft::new().energies(&input, &mut out);
        for k in [0usize, 1, 37, 512, 1023, 1024] {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (n, &x) in input.iter().enumerate() {
                let a = -2.0 * std::f64::consts::PI * (k * n) as f64 / WINDOW as f64;
                re += x as f64 * a.cos();
                im += x as f64 * a.sin();
            }
            let want = (re * re + im * im) as f32;
            assert!(
                (out[k] - want).abs() <= want.abs() * 1e-3 + 1e-2,
                "bin {k}: {} vs {want}",
                out[k]
            );
        }
    }

    #[test]
    fn crc_is_the_ieee_one() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn silence_has_no_peaks() {
        let mut b = SignatureBuilder::new();
        b.push(&vec![0.0; SAMPLE_RATE as usize * 3]);
        assert_eq!(b.signature().peak_count(), 0);
    }

    #[test]
    fn a_tone_lands_in_its_band_near_its_frequency() {
        // Pulsed so it keeps making fresh peaks (a steady tone is beaten
        // by its own smeared past).
        let mut samples = Vec::new();
        for _ in 0..12 {
            samples.extend(tone(&[1000.0], 0.25));
            samples.extend(vec![0.0; SAMPLE_RATE as usize / 4]);
        }
        let mut b = SignatureBuilder::new();
        b.push(&samples);
        let sig = b.signature();
        assert!(!sig.bands[1].is_empty(), "no peak in the 520-1450 Hz band");
        for p in &sig.bands[1] {
            let hz = p.bin as f32 * (SAMPLE_RATE as f32 / 2.0 / 1024.0 / 64.0);
            assert!((hz - 1000.0).abs() < 20.0, "peak at {hz} Hz");
        }
        assert!(sig.bands[0].is_empty() && sig.bands[2].is_empty());
    }

    #[test]
    fn encoding_has_the_layout_and_checksum() {
        let sig = Signature {
            samples: 16_000 * 3,
            bands: [
                vec![
                    Peak {
                        frame: 3,
                        magnitude: 9000,
                        bin: 1500,
                    },
                    Peak {
                        frame: 400,
                        magnitude: 9100,
                        bin: 1510,
                    },
                ],
                vec![],
                vec![],
                vec![Peak {
                    frame: 10,
                    magnitude: 1,
                    bin: 2,
                }],
            ],
        };
        let bytes = sig.encode();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(word(0), MAGIC_START);
        assert_eq!(word(4), crc32(&bytes[8..]));
        assert_eq!(word(8) as usize, bytes.len() - HEADER_LEN);
        assert_eq!(word(12), MAGIC_HEADER);
        assert_eq!(word(28), 3 << 27);
        assert_eq!(word(40), 48_000 + 3840);
        assert_eq!(word(48), MAGIC_BODY);
        assert_eq!(word(52), word(8));
        // Band 0: 5 bytes, then a reset (1 + 4) and 5 more: 15, padded.
        assert_eq!(word(56), BAND_TAG);
        assert_eq!(word(60), 15);
        assert_eq!(bytes[64], 3);
        assert_eq!(bytes[69], 0xff);
        assert_eq!(word(70), 400);
        assert_eq!(bytes[74], 0);
        // Band 3 follows the padding.
        assert_eq!(word(80), BAND_TAG + 3);
        assert_eq!(word(84), 5);
        assert_eq!(bytes.len() % 4, 0);
        assert!(sig
            .data_uri()
            .starts_with("data:audio/vnd.shazam.sig;base64,gCX+"));
    }

    #[test]
    fn resampling_keeps_length_and_pitch() {
        let rate = 48_000u32;
        let input: Vec<f32> = (0..rate as usize)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin())
            .collect();
        let out = resample_to_16k(&input, rate);
        assert_eq!(out.len(), SAMPLE_RATE as usize);
        // Zero crossings of a 440 Hz tone over one second: about 880.
        let crossings = out
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        assert!((870..=890).contains(&crossings), "{crossings}");
    }

    #[test]
    fn chunked_resampling_matches_one_shot() {
        let rate = 44_100u32;
        let input: Vec<f32> = (0..rate as usize)
            .map(|i| (2.0 * std::f32::consts::PI * 300.0 * i as f32 / rate as f32).sin())
            .collect();
        let whole = resample_to_16k(&input, rate);
        let mut r = Resampler::new(rate);
        let mut parts = Vec::new();
        for chunk in input.chunks(441) {
            parts.extend(r.push(chunk));
        }
        assert_eq!(parts, whole);
        assert!((whole.len() as i64 - 16_000).abs() <= 1, "{}", whole.len());
    }
}
