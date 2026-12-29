//! The cache's audio codec for separated vocals: 12-bit samples
//! (the rounding sits about 57 dB under the music, far below the
//! model's own error) coded without further loss the way FLAC does it:
//! per block, the stereo pair that codes smallest (left/right or with
//! mid/side), a fixed polynomial predictor per channel and its
//! residuals Rice coded. About 12 MB for four minutes of dense singing
//! (raw 16-bit: 42 MB), less with instrumental passages. Streamed one
//! block at a time, so a whole song never sits in RAM.

use std::io::{Read, Write};

/// Frames per block.
pub const BLOCK: usize = 4096;
/// Low bits dropped from each 16-bit sample.
const DROP: u32 = 4;
const MAX_Q: i32 = (1 << (15 - DROP)) - 1;
const MIN_Q: i32 = -(1 << (15 - DROP));
const MAX_ORDER: usize = 4;
const MAX_RICE: u32 = 24;
/// A Rice quotient this large is written as this many ones and the
/// raw 32-bit value instead (no run of ones goes on forever).
const ESCAPE: u32 = 31;
/// Residuals split into up to `2^MAX_SPLIT` runs, each with its own
/// Rice parameter (quiet and loud stretches of a block code apart).
const MAX_SPLIT: u32 = 4;

/// A 16-bit sample on the 12-bit grid (as the stored integer).
#[must_use]
pub fn quantize(x: i16) -> i32 {
    ((i32::from(x) + (1 << (DROP - 1))) >> DROP).clamp(MIN_Q, MAX_Q)
}

/// The 16-bit sample a stored integer stands for.
#[must_use]
pub fn dequantize(q: i32) -> i16 {
    (q << DROP).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

pub struct BitWriter<W: Write> {
    out: W,
    acc: u64,
    n: u32,
}

impl<W: Write> BitWriter<W> {
    pub fn new(out: W) -> Self {
        Self { out, acc: 0, n: 0 }
    }

    /// The low `bits` bits of `v` (at most 32).
    pub fn put(&mut self, v: u32, bits: u32) -> std::io::Result<()> {
        if bits == 0 {
            return Ok(());
        }
        let v = u64::from(v) & ((1u64 << bits) - 1);
        self.acc = (self.acc << bits) | v;
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.out.write_all(&[(self.acc >> self.n) as u8])?;
        }
        self.acc &= (1u64 << self.n) - 1;
        Ok(())
    }

    /// Pad the last byte and hand back the output.
    pub fn finish(mut self) -> std::io::Result<W> {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put(0, pad)?;
        }
        Ok(self.out)
    }
}

pub struct BitReader<R: Read> {
    input: R,
    acc: u64,
    n: u32,
}

impl<R: Read> BitReader<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            acc: 0,
            n: 0,
        }
    }

    /// The next `bits` bits (at most 32); `None` past the end.
    pub fn get(&mut self, bits: u32) -> Option<u32> {
        while self.n < bits {
            let mut b = [0u8];
            self.input.read_exact(&mut b).ok()?;
            self.acc = (self.acc << 8) | u64::from(b[0]);
            self.n += 8;
        }
        self.n -= bits;
        let v = (self.acc >> self.n) & ((1u64 << bits) - 1);
        self.acc &= (1u64 << self.n) - 1;
        Some(v as u32)
    }
}

fn zigzag(r: i32) -> u32 {
    ((r << 1) ^ (r >> 31)) as u32
}

fn unzigzag(u: u32) -> i32 {
    ((u >> 1) as i32) ^ -((u & 1) as i32)
}

/// Fixed predictor of `order` at `i` (needs `order` earlier samples).
fn predict(x: &[i32], i: usize, order: usize) -> i32 {
    match order {
        0 => 0,
        1 => x[i - 1],
        2 => 2 * x[i - 1] - x[i - 2],
        3 => 3 * x[i - 1] - 3 * x[i - 2] + x[i - 3],
        _ => 4 * x[i - 1] - 6 * x[i - 2] + 4 * x[i - 3] - x[i - 4],
    }
}

fn rice_bits(u: &[u32], k: u32) -> u64 {
    u.iter()
        .map(|&v| {
            let q = v >> k;
            if q >= ESCAPE {
                u64::from(ESCAPE) + 32
            } else {
                u64::from(q) + 1 + u64::from(k)
            }
        })
        .sum()
}

/// The residual runs `u` splits into at `split`.
fn runs(u: &[u32], split: u32) -> std::slice::Chunks<'_, u32> {
    let n = 1usize << split;
    u.chunks(u.len().div_ceil(n).max(1))
}

/// Best Rice parameter for one run: (bits, parameter).
fn best_rice(u: &[u32]) -> (u64, u32) {
    let mean = u.iter().map(|&v| u64::from(v)).sum::<u64>() / (u.len() as u64).max(1);
    let guess = (64 - mean.leading_zeros()).min(MAX_RICE);
    (guess.saturating_sub(1)..=(guess + 1).min(MAX_RICE))
        .map(|k| (rice_bits(u, k), k))
        .min()
        .unwrap_or((0, 0))
}

fn residuals(x: &[i32], order: usize) -> Vec<u32> {
    (order..x.len())
        .map(|i| zigzag(x[i] - predict(x, i, order)))
        .collect()
}

/// A channel's cheapest coding: (bits, order, split).
fn plan(x: &[i32]) -> (u64, usize, u32) {
    let mut best = (u64::MAX, 0, 0);
    for order in 0..=MAX_ORDER.min(x.len()) {
        let u = residuals(x, order);
        for split in 0..=MAX_SPLIT {
            let bits = 3
                + 3
                + 16 * order as u64
                + runs(&u, split).map(|run| 5 + best_rice(run).0).sum::<u64>();
            if bits < best.0 {
                best = (bits, order, split);
            }
        }
    }
    best
}

fn put_channel<W: Write>(w: &mut BitWriter<W>, x: &[i32]) -> std::io::Result<()> {
    let (_, order, split) = plan(x);
    w.put(order as u32, 3)?;
    w.put(split, 3)?;
    for &s in &x[..order] {
        w.put(s as u32 & 0xffff, 16)?;
    }
    let u = residuals(x, order);
    for run in runs(&u, split) {
        let k = best_rice(run).1;
        w.put(k, 5)?;
        for &v in run {
            let q = v >> k;
            if q >= ESCAPE {
                w.put(u32::MAX, ESCAPE)?;
                w.put(v, 32)?;
            } else {
                w.put(u32::MAX, q)?;
                w.put(0, 1)?;
                w.put(v, k)?;
            }
        }
    }
    Ok(())
}

fn get_channel<R: Read>(r: &mut BitReader<R>, len: usize) -> Option<Vec<i32>> {
    let order = r.get(3)? as usize;
    let split = r.get(3)?;
    if order > MAX_ORDER || order > len || split > MAX_SPLIT {
        return None;
    }
    let mut x = Vec::with_capacity(len);
    for _ in 0..order {
        x.push(i32::from(r.get(16)? as u16 as i16));
    }
    let n = len - order;
    let run_len = n.div_ceil(1 << split).max(1);
    let mut k = 0;
    for j in 0..n {
        if j % run_len == 0 {
            k = r.get(5)?;
            if k > MAX_RICE {
                return None;
            }
        }
        let mut q = 0;
        while q < ESCAPE && r.get(1)? == 1 {
            q += 1;
        }
        let u = if q == ESCAPE {
            r.get(32)?
        } else {
            (q << k) | r.get(k)?
        };
        let i = order + j;
        let p = predict(&x, i, order);
        x.push(p.checked_add(unzigzag(u))?);
    }
    Some(x)
}

/// Code one block of interleaved stereo 16-bit samples.
pub fn put_block<W: Write>(w: &mut BitWriter<W>, frames: &[i16]) -> std::io::Result<()> {
    let l: Vec<i32> = frames.iter().step_by(2).map(|&s| quantize(s)).collect();
    let r: Vec<i32> = frames
        .iter()
        .skip(1)
        .step_by(2)
        .map(|&s| quantize(s))
        .collect();
    let mid: Vec<i32> = l.iter().zip(&r).map(|(a, b)| (a + b) >> 1).collect();
    let side: Vec<i32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
    let cost = |x: &[i32]| plan(x).0;
    let (cl, cr, cm, cs) = (cost(&l), cost(&r), cost(&mid), cost(&side));
    let modes = [(cl + cr, 0), (cl + cs, 1), (cr + cs, 2), (cm + cs, 3)];
    let mode = modes.iter().min_by_key(|m| m.0).map_or(0, |m| m.1);
    w.put(mode, 2)?;
    let (a, b) = match mode {
        0 => (&l, &r),
        1 => (&l, &side),
        2 => (&r, &side),
        _ => (&mid, &side),
    };
    put_channel(w, a)?;
    put_channel(w, b)
}

/// Decode one block of `len` frames into interleaved stereo samples.
pub fn get_block<R: Read>(r: &mut BitReader<R>, len: usize) -> Option<Vec<i16>> {
    let mode = r.get(2)?;
    let a = get_channel(r, len)?;
    let b = get_channel(r, len)?;
    let mut out = Vec::with_capacity(len * 2);
    for i in 0..len {
        let (left, right) = match mode {
            0 => (a[i], b[i]),
            1 => (a[i], a[i] - b[i]),
            2 => (a[i] + b[i], a[i]),
            _ => {
                let mid = (a[i] << 1) | (b[i] & 1);
                ((mid + b[i]) >> 1, (mid - b[i]) >> 1)
            }
        };
        out.push(dequantize(left));
        out.push(dequantize(right));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(frames: &[i16]) -> (Vec<i16>, usize) {
        let mut w = BitWriter::new(Vec::new());
        for block in frames.chunks(BLOCK * 2) {
            put_block(&mut w, block).unwrap();
        }
        let bytes = w.finish().unwrap();
        let mut r = BitReader::new(bytes.as_slice());
        let mut out = Vec::new();
        for block in frames.chunks(BLOCK * 2) {
            out.extend(get_block(&mut r, block.len() / 2).unwrap());
        }
        (out, bytes.len())
    }

    #[test]
    fn samples_come_back_on_the_12_bit_grid() {
        // A voice-like tone, near-silence, both extremes and noise.
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as i16
        };
        let mut frames = Vec::new();
        for i in 0..BLOCK * 3 + 77 {
            let t = i as f32 * 0.03;
            let (l, r) = match i / 3000 {
                0 => ((t.sin() * 20000.0) as i16, (t.cos() * 12000.0) as i16),
                1 => (3, -2),
                2 => (i16::MAX, i16::MIN),
                _ => (noise(), noise()),
            };
            frames.extend([l, r]);
        }
        let (out, _) = round_trip(&frames);
        assert_eq!(out.len(), frames.len());
        for (a, b) in frames.iter().zip(&out) {
            assert_eq!(*b, dequantize(quantize(*a)));
            assert!((i32::from(*a) - i32::from(*b)).abs() <= 16, "{a} {b}");
        }
    }

    #[test]
    fn smooth_audio_codes_small() {
        let frames: Vec<i16> = (0..BLOCK * 4)
            .flat_map(|i| {
                let v = ((i as f32 * 0.02).sin() * 9000.0) as i16;
                [v, v / 2]
            })
            .collect();
        let (_, bytes) = round_trip(&frames);
        // Raw: 4 bytes a frame.
        assert!(bytes * 5 < frames.len() * 2, "{bytes}");
    }

    /// Live: `YUTU_VOX_SAMPLE` is raw 16-bit stereo vocals (44.1 kHz);
    /// prints the coded size per four minutes.
    #[test]
    #[ignore = "needs a vocals file"]
    fn real_vocals_size() {
        let raw = std::fs::read(std::env::var("YUTU_VOX_SAMPLE").unwrap()).unwrap();
        let frames: Vec<i16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let (out, bytes) = round_trip(&frames);
        assert_eq!(out.len(), frames.len());
        let secs = frames.len() as f64 / 2.0 / 44_100.0;
        eprintln!("{:.1} MB per 4 min", bytes as f64 / secs * 240.0 / 1e6);
    }
}
