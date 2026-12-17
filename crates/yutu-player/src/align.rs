//! Song to music video alignment by ear. A music video often opens
//! with an intro (or cuts one), so its clock runs ahead of or behind
//! the song's. With no server segment map, the offset is found by
//! comparing the two soundtracks: both openings are decoded to a
//! loudness-onset envelope ([`onset_envelope`]) and the lag with the
//! strongest correlation wins ([`best_offset`]). Weak or ambiguous
//! peaks give `None` (the caller keeps the clocks together).

/// Envelope frames per second (20 ms frames).
pub const ENV_FPS: usize = 50;
/// Song span compared (seconds from the start).
pub const SONG_SPAN_SECS: usize = 75;
/// Video span searched (seconds from the start).
pub const VIDEO_SPAN_SECS: usize = 200;
/// Furthest the video may run behind the song (a cut intro).
pub const MAX_LEAD_SECS: usize = 20;
/// Bytes to download for the song / video spans (192 kbps worth: the
/// streams are 128 to 160 kbps AAC or Opus).
#[must_use]
pub fn song_prefix_bytes() -> u64 {
    (SONG_SPAN_SECS as u64 + 5) * 24_000
}
#[must_use]
pub fn video_prefix_bytes() -> u64 {
    (VIDEO_SPAN_SECS as u64 + 5) * 24_000
}
/// Least overlap (seconds) a lag must compare to count.
const MIN_OVERLAP_SECS: usize = 25;
/// The winning lag must stand this many deviations above the rest.
const MIN_PEAK_Z: f32 = 6.0;
/// And correlate at least this well.
const MIN_PEAK_CORR: f32 = 0.2;

/// Decode up to `max_secs` of audio (any format the pure-Rust decoder
/// reads; a truncated file just ends early) into a normalized onset
/// envelope at [`ENV_FPS`]. `None` when nothing decodes.
#[must_use]
pub fn onset_envelope(bytes: Vec<u8>, max_secs: usize) -> Option<Vec<f32>> {
    use rodio::Source;
    let decoder = crate::backend::decode_bytes(bytes).ok()?;
    let channels = usize::from(decoder.channels().get());
    let rate = decoder.sample_rate().get() as usize;
    if channels == 0 || rate == 0 {
        return None;
    }
    let frame_len = (rate / ENV_FPS).max(1) * channels;
    let max_samples = max_secs * rate * channels;
    let mut energy = Vec::with_capacity(max_secs * ENV_FPS);
    let (mut acc, mut n) = (0.0f64, 0usize);
    for (i, s) in decoder.enumerate() {
        if i >= max_samples {
            break;
        }
        acc += f64::from(s) * f64::from(s);
        n += 1;
        if n == frame_len {
            energy.push(((acc / n as f64) + 1e-10).log10() as f32);
            acc = 0.0;
            n = 0;
        }
    }
    onsets(&energy)
}

/// Positive loudness steps, zero mean and unit deviation.
fn onsets(log_energy: &[f32]) -> Option<Vec<f32>> {
    if log_energy.len() < MIN_OVERLAP_SECS * ENV_FPS {
        return None;
    }
    let mut out: Vec<f32> = std::iter::once(0.0)
        .chain(log_energy.windows(2).map(|w| (w[1] - w[0]).max(0.0)))
        .collect();
    normalize(&mut out)?;
    Some(out)
}

fn normalize(v: &mut [f32]) -> Option<()> {
    let n = v.len() as f32;
    let mean = v.iter().sum::<f32>() / n;
    let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n;
    let sd = var.sqrt();
    if !sd.is_finite() || sd < 1e-6 {
        return None;
    }
    for x in v.iter_mut() {
        *x = (*x - mean) / sd;
    }
    Some(())
}

/// Seconds to add to a song time to get the matching video time
/// (positive: the video has an intro), or `None` when no lag stands
/// out clearly. Both envelopes come from [`onset_envelope`].
#[must_use]
pub fn best_offset(song: &[f32], video: &[f32]) -> Option<f64> {
    let min_overlap = MIN_OVERLAP_SECS * ENV_FPS;
    let lead = (MAX_LEAD_SECS * ENV_FPS) as isize;
    let max_lag = video.len() as isize - min_overlap as isize;
    let mut scores: Vec<(isize, f32)> = Vec::new();
    for lag in -lead..=max_lag {
        // song[i] lines up with video[i + lag].
        let start = (-lag).max(0) as usize;
        let end = song.len().min((video.len() as isize - lag).max(0) as usize);
        if end <= start || end - start < min_overlap {
            continue;
        }
        let sum: f32 = (start..end)
            .map(|i| song[i] * video[(i as isize + lag) as usize])
            .sum();
        scores.push((lag, sum / (end - start) as f32));
    }
    if scores.len() < 3 {
        return None;
    }
    let (best_lag, best) =
        scores
            .iter()
            .copied()
            .fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
    // Spread of the other lags (outside a small window around the peak,
    // which is the same match smeared by a frame or two).
    let others: Vec<f32> = scores
        .iter()
        .filter(|(l, _)| (l - best_lag).abs() > 5)
        .map(|(_, s)| *s)
        .collect();
    if others.is_empty() {
        return None;
    }
    let n = others.len() as f32;
    let mean = others.iter().sum::<f32>() / n;
    let sd = (others.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n).sqrt();
    let z = if sd > 1e-6 { (best - mean) / sd } else { 0.0 };
    (best >= MIN_PEAK_CORR && z >= MIN_PEAK_Z).then(|| best_lag as f64 / ENV_FPS as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pseudo-random beat track (deterministic): onsets at irregular
    /// frames, like drums and syllables.
    fn track(len: usize, seed: u64) -> Vec<f32> {
        let mut x = seed;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            out.push(if x.is_multiple_of(7) {
                1.0 + (x % 5) as f32
            } else {
                0.0
            });
        }
        normalize(&mut out).unwrap();
        out
    }

    #[test]
    fn finds_a_video_intro() {
        let song = track(SONG_SPAN_SECS * ENV_FPS, 7);
        // 12.5 s of unrelated intro, then the song.
        let mut video = track(625, 99);
        video.extend_from_slice(&song);
        video.extend(track(2000, 5));
        let off = best_offset(&song, &video).expect("clear match");
        assert!((off - 12.5).abs() < 0.03, "offset {off}");
    }

    #[test]
    fn finds_a_cut_intro() {
        let song = track(SONG_SPAN_SECS * ENV_FPS, 11);
        // The video starts 4 s into the song.
        let video: Vec<f32> = song[200..].to_vec();
        let off = best_offset(&song, &video).expect("clear match");
        assert!((off + 4.0).abs() < 0.03, "offset {off}");
    }

    #[test]
    fn unrelated_audio_gives_no_offset() {
        let song = track(SONG_SPAN_SECS * ENV_FPS, 3);
        let video = track(VIDEO_SPAN_SECS * ENV_FPS, 4);
        assert_eq!(best_offset(&song, &video), None);
    }

    #[test]
    fn short_or_flat_audio_has_no_envelope() {
        assert!(onsets(&[0.0; 10]).is_none());
        assert!(onsets(&vec![1.0; MIN_OVERLAP_SECS * ENV_FPS + 10]).is_none());
    }

    /// Live: a song and its music video line up (needs network and
    /// yt-dlp). `YUTU_TEST_SONG_ID` / `YUTU_TEST_VIDEO_ID` pick the pair.
    #[tokio::test(flavor = "current_thread")]
    #[ignore]
    async fn aligns_a_real_song_with_its_video() {
        let bin = std::env::var("YUTU_YTDLP_BIN").unwrap_or_else(|_| "yt-dlp".into());
        let song = std::env::var("YUTU_TEST_SONG_ID").unwrap_or_else(|_| "lYBUbBu4W08".into());
        let video = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "dQw4w9WgXcQ".into());
        let song_url = yutu_core::ytdlp::resolve_audio_url(&bin, &song).expect("song url");
        let (_, video_audio) =
            yutu_core::ytdlp::resolve_video_urls(&bin, &video, 720).expect("video");
        let t = std::time::Instant::now();
        let wait = std::time::Duration::from_secs(5);
        let _ = crate::warm_stream_url(&song_url, wait).await;
        let _ = crate::warm_stream_url(&video_audio, wait).await;
        let a = crate::fetch_prefix(&song_url, song_prefix_bytes())
            .await
            .unwrap();
        let b = crate::fetch_prefix(&video_audio, video_prefix_bytes())
            .await
            .unwrap();
        let fetched = t.elapsed();
        let ea = onset_envelope(a, SONG_SPAN_SECS).expect("song envelope");
        let eb = onset_envelope(b, VIDEO_SPAN_SECS).expect("video envelope");
        let off = best_offset(&ea, &eb);
        eprintln!(
            "offset {off:?} (fetch {fetched:?}, total {:?}, {} / {} frames)",
            t.elapsed(),
            ea.len(),
            eb.len()
        );
        assert!(off.is_some());
    }
}
