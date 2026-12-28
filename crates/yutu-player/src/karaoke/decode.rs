//! Whole-song decode for separation: a second, silent mpv writes the
//! song as raw 16-bit stereo PCM at the model's sample rate into a
//! private temp file, as fast as it can decode (about a second for a
//! four minute song once downloaded).

use super::dsp::SAMPLE_RATE;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// Songs longer than this are not separated (memory: about 21 MB a
/// minute while playing).
pub const MAX_SECS: usize = 30 * 60;

/// Decode `source` (a stream URL or a local file mpv may open) to
/// interleaved stereo i16 at [`SAMPLE_RATE`].
pub fn decode(source: &str) -> Result<Vec<i16>, String> {
    let path = private_temp()?;
    let result = run_decoder(source, &path).and_then(|()| read_pcm(&path));
    let _ = std::fs::remove_file(&path);
    result
}

fn private_temp() -> Result<PathBuf, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("yutu-karaoke-{}-{n}.pcm", std::process::id()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let _ = std::fs::remove_file(&path);
    opts.open(&path)
        .map_err(|e| format!("karaoke decode failed: {e}"))?;
    Ok(path)
}

fn run_decoder(source: &str, out: &std::path::Path) -> Result<(), String> {
    let err = |e: libmpv2::Error| format!("karaoke decode failed: {e}");
    let out = out.to_string_lossy().into_owned();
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
    mpv.command("loadfile", &[source, "replace"]).map_err(err)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        if std::time::Instant::now() > deadline {
            return Err("karaoke decode failed: timed out".into());
        }
        match mpv.wait_event(0.5) {
            Some(Ok(libmpv2::events::Event::EndFile(reason))) => {
                // 0: reached the end of the file.
                return if reason == 0 {
                    Ok(())
                } else {
                    Err(format!("karaoke decode failed: ended early ({reason})"))
                };
            }
            // Refuse long files before writing them out.
            Some(Ok(libmpv2::events::Event::FileLoaded)) => {
                let secs: f64 = mpv.get_property("duration").unwrap_or(0.0);
                if secs > MAX_SECS as f64 {
                    return Err("karaoke: song too long".into());
                }
            }
            Some(Err(e)) => return Err(err(e)),
            Some(Ok(libmpv2::events::Event::Shutdown)) => {
                return Err("karaoke decode failed: decoder shut down".into())
            }
            _ => {}
        }
    }
}

fn read_pcm(path: &std::path::Path) -> Result<Vec<i16>, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("karaoke decode failed: {e}"))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0) as usize;
    if len / 4 > MAX_SECS * SAMPLE_RATE {
        return Err("karaoke: song too long".into());
    }
    if len < 4 {
        return Err("karaoke decode failed: no audio".into());
    }
    let mut bytes = Vec::with_capacity(len);
    f.read_to_end(&mut bytes)
        .map_err(|e| format!("karaoke decode failed: {e}"))?;
    let samples = bytes.len() / 4 * 2;
    Ok(bytes[..samples * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect())
}
