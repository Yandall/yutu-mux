//! Short recordings for Recognize song: what this computer plays (its
//! default output, "loopback") or the default microphone, as mono f32.
//!
//! Linux: `parec` (PulseAudio and PipeWire's Pulse server) reading
//! `@DEFAULT_MONITOR@` / `@DEFAULT_SOURCE@` as raw 16 kHz mono, else
//! `pw-record` (PipeWire) with `stream.capture.sink` for the output.
//! A child process, so no audio server library is linked. Windows and
//! macOS: cpal (rodio's), whose input stream on an output device is a
//! loopback (WASAPI; a Core Audio tap on macOS 14.2+).
//!
//! Nothing is written to disk: samples only travel the channel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// What to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureSource {
    /// What this computer plays.
    #[default]
    System,
    Microphone,
}

impl CaptureSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Microphone => "mic",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "system" | "computer" | "output" | "loopback" => Some(Self::System),
            "mic" | "microphone" | "input" => Some(Self::Microphone),
            _ => None,
        }
    }
}

/// Why a recording could not start or stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    /// This system has no way to record that source (detail for logs).
    Unsupported(String),
    /// No device to record from.
    NoDevice,
    /// The recorder failed after starting (detail for logs).
    Failed(String),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(d) => write!(f, "unsupported: {d}"),
            Self::NoDevice => write!(f, "no device"),
            Self::Failed(d) => write!(f, "failed: {d}"),
        }
    }
}

/// One message from the recorder.
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureEvent {
    /// Mono samples in `-1.0..=1.0` at `Capture::rate`.
    Audio(Vec<f32>),
    /// The recorder stopped on its own.
    Ended(CaptureError),
}

/// A running recording. Dropping it stops the recorder.
pub struct Capture {
    rate: u32,
    stop: Arc<AtomicBool>,
    events: tokio::sync::mpsc::UnboundedReceiver<CaptureEvent>,
}

impl Capture {
    /// Sample rate of the `Audio` events.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Next event; `None` once the recorder is gone.
    pub async fn next(&mut self) -> Option<CaptureEvent> {
        self.events.recv().await
    }

    /// For tests: a capture fed by hand.
    pub fn from_channel(
        rate: u32,
        events: tokio::sync::mpsc::UnboundedReceiver<CaptureEvent>,
    ) -> Self {
        Self {
            rate,
            stop: Arc::new(AtomicBool::new(false)),
            events,
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Starts recording `source`. Blocks briefly while the recorder opens
/// (call it off the UI thread).
pub fn start(source: CaptureSource) -> Result<Capture, CaptureError> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let rate = platform::start(source, stop.clone(), tx)?;
    Ok(Capture {
        rate,
        stop,
        events: rx,
    })
}

/// s16le bytes to f32 samples (a trailing odd byte is kept for later).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn s16le_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect()
}

/// Interleaved frames to mono (channel average).
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks_exact(channels)
        .map(|f| f.iter().sum::<f32>() / channels as f32)
        .collect()
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::io::Read;
    use std::process::{Command, Stdio};

    /// Rate both recorders are asked for (what signatures use).
    const RATE: u32 = 16_000;

    /// The recorder command lines to try, in order.
    pub(super) fn commands(source: CaptureSource) -> Vec<(&'static str, Vec<String>)> {
        let device = match source {
            CaptureSource::System => "@DEFAULT_MONITOR@",
            CaptureSource::Microphone => "@DEFAULT_SOURCE@",
        };
        let parec = vec![
            format!("--device={device}"),
            "--raw".into(),
            "--format=s16le".into(),
            format!("--rate={RATE}"),
            "--channels=1".into(),
            "--latency-msec=50".into(),
            "--client-name=yutu-mux".into(),
            "--stream-name=Recognize song".into(),
        ];
        let mut pw = vec![
            "--rate".into(),
            RATE.to_string(),
            "--channels".into(),
            "1".into(),
            "--format".into(),
            "s16".into(),
            "--latency".into(),
            "50ms".into(),
        ];
        if source == CaptureSource::System {
            pw.push("-P".into());
            pw.push("{ stream.capture.sink = true }".into());
        }
        pw.push("-".into());
        vec![("parec", parec), ("pw-record", pw)]
    }

    pub(super) fn start(
        source: CaptureSource,
        stop: Arc<AtomicBool>,
        tx: tokio::sync::mpsc::UnboundedSender<CaptureEvent>,
    ) -> Result<u32, CaptureError> {
        let mut missing = Vec::new();
        for (bin, args) in commands(source) {
            let child = Command::new(bin)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    missing.push(bin);
                    continue;
                }
                Err(e) => return Err(CaptureError::Failed(format!("{bin}: {e}"))),
            };
            let mut out = child.stdout.take().expect("piped stdout");
            let mut err = child.stderr.take().expect("piped stderr");
            let stop_reader = stop.clone();
            std::thread::Builder::new()
                .name("yutu-capture".into())
                .spawn(move || {
                    let mut buf = [0u8; 1280];
                    let mut carry: Option<u8> = None;
                    let ended = loop {
                        if stop_reader.load(Ordering::SeqCst) || tx.is_closed() {
                            break None;
                        }
                        match out.read(&mut buf) {
                            Ok(0) => {
                                let mut why = String::new();
                                let _ = err.read_to_string(&mut why);
                                let status = child.wait().ok();
                                let why = why.trim().lines().last().unwrap_or("").to_string();
                                let lower = why.to_lowercase();
                                break Some(
                                    if lower.contains("no such entity")
                                        || lower.contains("no such")
                                        || lower.contains("connection refused")
                                        || lower.contains("connection failure")
                                    {
                                        CaptureError::NoDevice
                                    } else {
                                        CaptureError::Failed(format!(
                                            "{bin} {}: {why}",
                                            status.map(|s| s.to_string()).unwrap_or_default()
                                        ))
                                    },
                                );
                            }
                            Ok(n) => {
                                let mut bytes = Vec::with_capacity(n + 1);
                                bytes.extend(carry.take());
                                bytes.extend_from_slice(&buf[..n]);
                                if bytes.len() % 2 == 1 {
                                    carry = bytes.pop();
                                }
                                let _ = tx.send(CaptureEvent::Audio(s16le_to_f32(&bytes)));
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                            Err(e) => break Some(CaptureError::Failed(format!("{bin}: {e}"))),
                        }
                    };
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(e) = ended {
                        let _ = tx.send(CaptureEvent::Ended(e));
                    }
                })
                .map_err(|e| CaptureError::Failed(format!("thread: {e}")))?;
            return Ok(RATE);
        }
        Err(CaptureError::Unsupported(format!(
            "none of {} installed",
            missing.join(", ")
        )))
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;
    use rodio::cpal;
    use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    pub(super) fn start(
        source: CaptureSource,
        stop: Arc<AtomicBool>,
        tx: tokio::sync::mpsc::UnboundedSender<CaptureEvent>,
    ) -> Result<u32, CaptureError> {
        // cpal streams are not Send on every host: build and hold the
        // stream on its own thread, report the rate (or the failure)
        // back once it runs.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<u32, CaptureError>>();
        std::thread::Builder::new()
            .name("yutu-capture".into())
            .spawn(move || {
                let host = cpal::default_host();
                let device = match source {
                    CaptureSource::System => host.default_output_device(),
                    CaptureSource::Microphone => host.default_input_device(),
                };
                let Some(device) = device else {
                    let _ = ready_tx.send(Err(CaptureError::NoDevice));
                    return;
                };
                // Loopback records in the output's own format; the mic
                // in its default input one.
                let config = match source {
                    CaptureSource::System => device.default_output_config(),
                    CaptureSource::Microphone => device.default_input_config(),
                };
                let config = match config {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = ready_tx.send(Err(CaptureError::Unsupported(e.to_string())));
                        return;
                    }
                };
                let channels = config.channels() as usize;
                let rate = config.sample_rate();
                let err_tx = tx.clone();
                let on_error = move |e: cpal::StreamError| {
                    let _ = err_tx.send(CaptureEvent::Ended(CaptureError::Failed(e.to_string())));
                };
                let data_tx = tx.clone();
                let stream = match config.sample_format() {
                    cpal::SampleFormat::F32 => device.build_input_stream(
                        &config.config(),
                        move |data: &[f32], _: &cpal::InputCallbackInfo| {
                            let _ = data_tx.send(CaptureEvent::Audio(downmix(data, channels)));
                        },
                        on_error,
                        None,
                    ),
                    cpal::SampleFormat::I16 => device.build_input_stream(
                        &config.config(),
                        move |data: &[i16], _: &cpal::InputCallbackInfo| {
                            let f: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                            let _ = data_tx.send(CaptureEvent::Audio(downmix(&f, channels)));
                        },
                        on_error,
                        None,
                    ),
                    other => {
                        let _ = ready_tx.send(Err(CaptureError::Unsupported(format!(
                            "sample format {other:?}"
                        ))));
                        return;
                    }
                };
                let stream = match stream {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(CaptureError::Unsupported(e.to_string())));
                        return;
                    }
                };
                if let Err(e) = stream.play() {
                    let _ = ready_tx.send(Err(CaptureError::Failed(e.to_string())));
                    return;
                }
                let _ = ready_tx.send(Ok(rate));
                while !stop.load(Ordering::SeqCst) && !tx.is_closed() {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                drop(stream);
            })
            .map_err(|e| CaptureError::Failed(format!("thread: {e}")))?;
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| CaptureError::Failed("recorder did not start".into()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_round_trip_their_names() {
        for s in [CaptureSource::System, CaptureSource::Microphone] {
            assert_eq!(CaptureSource::parse(s.as_str()), Some(s));
        }
        assert_eq!(
            CaptureSource::parse("Microphone"),
            Some(CaptureSource::Microphone)
        );
        assert_eq!(CaptureSource::parse("tape"), None);
    }

    #[test]
    fn samples_convert_and_downmix() {
        let bytes = [0x00, 0x40, 0x00, 0xc0];
        assert_eq!(s16le_to_f32(&bytes), vec![0.5, -0.5]);
        assert_eq!(downmix(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
        assert_eq!(downmix(&[0.25], 1), vec![0.25]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_records_the_output_monitor_or_the_mic() {
        let cmds = platform::commands(CaptureSource::System);
        assert_eq!(cmds[0].0, "parec");
        assert!(cmds[0]
            .1
            .contains(&"--device=@DEFAULT_MONITOR@".to_string()));
        assert!(cmds[1].1.iter().any(|a| a.contains("stream.capture.sink")));
        let cmds = platform::commands(CaptureSource::Microphone);
        assert!(cmds[0].1.contains(&"--device=@DEFAULT_SOURCE@".to_string()));
        assert!(!cmds[1].1.iter().any(|a| a.contains("stream.capture.sink")));
        // Raw 16 kHz mono everywhere: what signatures are made from.
        assert!(cmds[0].1.contains(&"--rate=16000".to_string()));
    }
}
