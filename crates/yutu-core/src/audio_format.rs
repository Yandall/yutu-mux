//! What a song is playing as: codec, bitrate and sample rate, read from
//! the stream URL the resolver picked (googlevideo URLs carry `itag` and
//! `mime`) or, on the bytes path, sniffed from the fetched file. Shown in
//! the Song info dialog so a listener can tell 256 kbps AAC (itag 141,
//! the Premium stream) from the standard 128 kbps one.

/// Audio codec of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    Aac,
    Opus,
}

impl AudioCodec {
    pub fn label(self) -> &'static str {
        match self {
            Self::Aac => "AAC",
            Self::Opus => "Opus",
        }
    }
}

/// A stream's format, as far as it is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub codec: AudioCodec,
    /// Nominal bitrate in kbps.
    pub kbps: Option<u32>,
    /// Sample rate in Hz.
    pub sample_rate: Option<u32>,
}

impl AudioFormat {
    /// "AAC · 256 kbps · 44.1 kHz" (unknown parts left out).
    pub fn label(&self) -> String {
        let mut parts = vec![self.codec.label().to_string()];
        if let Some(k) = self.kbps {
            parts.push(format!("{k} kbps"));
        }
        if let Some(hz) = self.sample_rate {
            let khz = hz as f64 / 1000.0;
            parts.push(if hz % 1000 == 0 {
                format!("{khz:.0} kHz")
            } else {
                format!("{khz:.1} kHz")
            });
        }
        parts.join(" · ")
    }

    /// YouTube's audio-only itags.
    pub fn from_itag(itag: u64) -> Option<Self> {
        let (codec, kbps, sample_rate) = match itag {
            139 => (AudioCodec::Aac, 48, 22_050),
            140 => (AudioCodec::Aac, 128, 44_100),
            141 => (AudioCodec::Aac, 256, 44_100),
            599 => (AudioCodec::Aac, 30, 22_050),
            249 => (AudioCodec::Opus, 50, 48_000),
            250 => (AudioCodec::Opus, 70, 48_000),
            251 => (AudioCodec::Opus, 160, 48_000),
            600 => (AudioCodec::Opus, 35, 48_000),
            774 => (AudioCodec::Opus, 256, 48_000),
            _ => return None,
        };
        Some(Self {
            codec,
            kbps: Some(kbps),
            sample_rate: Some(sample_rate),
        })
    }

    /// From a stream URL's `itag`, else its `mime` (codec only).
    pub fn from_stream_url(url: &str) -> Option<Self> {
        let query = url.split_once('?')?.1;
        let param = |key: &str| {
            query
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v)
        };
        if let Some(f) = param("itag")
            .and_then(|v| v.parse().ok())
            .and_then(Self::from_itag)
        {
            return Some(f);
        }
        let mime = param("mime")?.replace("%2F", "/").to_ascii_lowercase();
        let codec = if mime.starts_with("audio/webm") {
            AudioCodec::Opus
        } else if mime.starts_with("audio/mp4") {
            AudioCodec::Aac
        } else {
            return None;
        };
        Some(Self {
            codec,
            kbps: None,
            sample_rate: None,
        })
    }

    /// From fetched bytes: the container tells the codec (WebM = Opus,
    /// MP4 = AAC), the size over the length the nearest YouTube bitrate.
    pub fn from_bytes(bytes: &[u8], duration_secs: u32) -> Option<Self> {
        let codec = if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            AudioCodec::Opus
        } else if bytes.get(4..8) == Some(b"ftyp") {
            AudioCodec::Aac
        } else {
            return None;
        };
        let (ladder, sample_rate): (&[u32], u32) = match codec {
            AudioCodec::Aac => (&[48, 128, 256], 44_100),
            AudioCodec::Opus => (&[50, 70, 160, 256], 48_000),
        };
        let kbps = (duration_secs > 0).then(|| {
            let avg = bytes.len() as f64 * 8.0 / 1000.0 / f64::from(duration_secs);
            *ladder
                .iter()
                .min_by(|a, b| {
                    (f64::from(**a) - avg)
                        .abs()
                        .total_cmp(&(f64::from(**b) - avg).abs())
                })
                .unwrap_or(&ladder[0])
        });
        // 48 kbps AAC is HE-AAC at half rate.
        let sample_rate = match (codec, kbps) {
            (AudioCodec::Aac, Some(48)) => 22_050,
            _ => sample_rate,
        };
        Some(Self {
            codec,
            kbps,
            sample_rate: Some(sample_rate),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premium_itag_reads_as_256_kbps_aac() {
        let url = "https://rr1.googlevideo.com/videoplayback?expire=1&itag=141&mime=audio%2Fmp4";
        let f = AudioFormat::from_stream_url(url).unwrap();
        assert_eq!(f.label(), "AAC · 256 kbps · 44.1 kHz");
    }

    #[test]
    fn standard_itags_read_their_quality() {
        assert_eq!(
            AudioFormat::from_itag(140).unwrap().label(),
            "AAC · 128 kbps · 44.1 kHz"
        );
        assert_eq!(
            AudioFormat::from_itag(251).unwrap().label(),
            "Opus · 160 kbps · 48 kHz"
        );
    }

    #[test]
    fn unknown_itag_falls_back_to_the_mime() {
        let url = "https://x.googlevideo.com/videoplayback?itag=9999&mime=audio%2Fwebm";
        let f = AudioFormat::from_stream_url(url).unwrap();
        assert_eq!(f.label(), "Opus");
        assert!(AudioFormat::from_stream_url("https://example.com/a.mp3").is_none());
    }

    #[test]
    fn itag_param_is_matched_whole() {
        let url = "https://x/videoplayback?xitag=141&itag=140";
        assert_eq!(AudioFormat::from_stream_url(url).unwrap().kbps, Some(128));
    }

    #[test]
    fn bytes_sniff_container_and_nearest_bitrate() {
        // 200 s at 256 kbps.
        let mut mp4 = vec![0u8; 256_000 / 8 * 200];
        mp4[4..8].copy_from_slice(b"ftyp");
        let f = AudioFormat::from_bytes(&mp4, 200).unwrap();
        assert_eq!((f.codec, f.kbps), (AudioCodec::Aac, Some(256)));
        // 100 s at ~140 kbps (VBR Opus) rounds to 160.
        let mut webm = vec![0u8; 140_000 / 8 * 100];
        webm[..4].copy_from_slice(&[0x1A, 0x45, 0xDF, 0xA3]);
        let f = AudioFormat::from_bytes(&webm, 100).unwrap();
        assert_eq!(f.label(), "Opus · 160 kbps · 48 kHz");
        assert!(AudioFormat::from_bytes(b"ID3....", 100).is_none());
        assert_eq!(AudioFormat::from_bytes(&mp4, 0).unwrap().kbps, None);
    }
}
