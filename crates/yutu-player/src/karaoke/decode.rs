//! Song decode for separation: a second, silent mpv writes the song as
//! raw 16-bit stereo PCM at the model's sample rate into the job's mix
//! file, as fast as it can decode (about a second for a four minute
//! song once downloaded). Playback reads the file as it grows.

use super::dsp::SAMPLE_RATE;
use super::job::{fnv, Job, FNV_SEED};
use std::io::Read as _;
use std::time::{Duration, Instant};

/// Songs longer than this are not separated.
pub const MAX_SECS: usize = 30 * 60;

/// Decode `job.source` into `job`'s mix file: the length as soon as mpv
/// knows it, progress as the file grows, then the whole-song statistics.
pub fn decode_into(job: &Job) -> Result<(), String> {
    let err = |e: libmpv2::Error| format!("karaoke decode failed: {e}");
    let out = job.mix_path.to_string_lossy().into_owned();
    let mpv = libmpv2::Mpv::with_initializer(|init| {
        init.set_option("vo", "null")?;
        init.set_option("vid", "no")?;
        init.set_option("sid", "no")?;
        init.set_option("audio-display", "no")?;
        init.set_option("ao", "pcm")?;
        init.set_option("ao-pcm-file", out.as_str())?;
        init.set_option("ao-pcm-waveheader", "no")?;
        init.set_option("untimed", "yes")?;
        init.set_option("audio-format", "s16")?;
        init.set_option("audio-samplerate", SAMPLE_RATE as i64)?;
        init.set_option("audio-channels", "stereo")?;
        init.set_option("replaygain", "no")?;
        init.set_option("volume", 100i64)?;
        let _ = init.set_option("ytdl", "no");
        crate::mpv::no_scripts(&init);
        Ok(())
    })
    .map_err(err)?;
    mpv.command("loadfile", &[job.source.as_str(), "replace"])
        .map_err(err)?;
    let deadline = Instant::now() + Duration::from_secs(300);
    let written = || {
        std::fs::metadata(&job.mix_path)
            .map(|m| m.len() as usize / 4)
            .unwrap_or(0)
    };
    loop {
        if Instant::now() > deadline {
            return Err("karaoke decode failed: timed out".into());
        }
        if job.is_retired() {
            return Err("karaoke decode stopped".into());
        }
        let event = mpv.wait_event(0.05);
        job.set_decoded(written());
        match event {
            Some(Ok(libmpv2::events::Event::FileLoaded)) => {
                let secs: f64 = mpv.get_property("duration").unwrap_or(0.0);
                if secs > MAX_SECS as f64 {
                    return Err("karaoke: song too long".into());
                }
                if secs > 0.0 {
                    job.set_frames((secs * SAMPLE_RATE as f64).round() as usize);
                }
            }
            Some(Ok(libmpv2::events::Event::EndFile(reason))) => {
                // 0: reached the end of the file.
                if reason != 0 {
                    return Err(format!("karaoke decode failed: ended early ({reason})"));
                }
                break;
            }
            Some(Err(e)) => return Err(err(e)),
            Some(Ok(libmpv2::events::Event::Shutdown)) => {
                return Err("karaoke decode failed: decoder shut down".into())
            }
            _ => {}
        }
    }
    drop(mpv);
    let frames = written();
    if frames == 0 {
        return Err("karaoke decode failed: no audio".into());
    }
    // No duration from the container: the length is what decoded.
    job.set_frames(frames);
    let (mean, std, hash) = scan(&job.mix_path)?;
    job.finish_decode(frames.min(job.frames()), mean, std, hash);
    Ok(())
}

/// One pass over the raw mix: mean, deviation and fingerprint.
fn scan(path: &std::path::Path) -> Result<(f32, f32, u64), String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("karaoke decode failed: {e}"))?;
    let mut buf = vec![0u8; 1 << 20];
    let (mut sum, mut sq, mut n) = (0.0f64, 0.0f64, 0u64);
    let mut hash = FNV_SEED;
    let mut carry: Option<u8> = None;
    loop {
        let got = f
            .read(&mut buf)
            .map_err(|e| format!("karaoke decode failed: {e}"))?;
        if got == 0 {
            break;
        }
        hash = fnv(hash, &buf[..got]);
        let mut bytes = &buf[..got];
        if let Some(lo) = carry.take() {
            let s = f64::from(i16::from_le_bytes([lo, bytes[0]])) / 32768.0;
            sum += s;
            sq += s * s;
            n += 1;
            bytes = &bytes[1..];
        }
        let (pairs, rest) = bytes.as_chunks::<2>();
        for p in pairs {
            let s = f64::from(i16::from_le_bytes(*p)) / 32768.0;
            sum += s;
            sq += s * s;
        }
        n += pairs.len() as u64;
        carry = rest.first().copied();
    }
    let n = n.max(1) as f64;
    let mean = sum / n;
    let var = (sq / n - mean * mean).max(0.0);
    Ok((mean as f32, var.sqrt() as f32, hash))
}
