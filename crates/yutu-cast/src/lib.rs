//! yutu-cast: play the app's audio on network speakers.
//!
//! Protocols: Google Cast (Chromecast, Google Nest / Home, Google TV,
//! Cast TVs and speaker groups) and DLNA / UPnP AV renderers (Sonos,
//! smart TVs, AV receivers, Kodi, many network speakers). AirPlay and
//! Alexa are not here: AirPlay 2 has no public sender protocol and
//! Amazon offers no local cast protocol to third-party apps.
//!
//! Shape: [`discover`] scans the LAN; [`CastSink::connect`] opens a
//! session (blocking, run it off the UI thread); the sink's methods
//! never block (commands go to a worker thread, state comes back
//! through a shared snapshot), so the UI drives it exactly like a
//! local audio backend. The device fetches audio from a relay on this
//! computer (`relay.rs`), never from YouTube directly.

mod castv2;
mod discovery;
mod dlna;
mod relay;
mod status;

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use discovery::discover;
use status::{lock, PendingLoad, PlayState, Shared, Status};

/// Protocol family of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    GoogleCast,
    Dlna,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Endpoint {
    GoogleCast {
        addr: SocketAddr,
    },
    Dlna {
        av_control: String,
        av_service: String,
        rc_control: Option<String>,
        rc_service: Option<String>,
    },
}

/// A speaker found on the LAN.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastDevice {
    /// Stable id (`cast:<id>` / `dlna:<udn>`), unique per device.
    pub id: String,
    /// Name the user gave the device ("Living Room").
    pub name: String,
    /// Model when the device says ("Google Nest Mini", "Sonos One").
    pub model: Option<String>,
    pub kind: DeviceKind,
    pub ip: IpAddr,
    pub(crate) endpoint: Endpoint,
}

/// What the device shows for the song (screens and apps that list the
/// speaker's activity).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaMeta {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub art_url: Option<String>,
    pub duration_secs: Option<f64>,
}

/// Worker commands (loads travel through the shared state instead, see
/// [`status::PendingLoad`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cmd {
    Play,
    Pause,
    Stop,
    Seek(f64),
    Volume(f32),
    Disconnect,
}

/// The address of this computer on the route to `target` (no packet is
/// sent: connecting a UDP socket only picks the route).
fn local_ip_for(target: IpAddr) -> std::io::Result<IpAddr> {
    let bind: SocketAddr = if target.is_ipv4() {
        "0.0.0.0:0".parse().expect("static addr")
    } else {
        "[::]:0".parse().expect("static addr")
    };
    let sock = UdpSocket::bind(bind)?;
    sock.connect(SocketAddr::new(target, 9))?;
    Ok(sock.local_addr()?.ip())
}

/// An open session with one device, usable like an audio backend.
/// Dropping the sink closes the device's player and the relay.
pub struct CastSink {
    device: CastDevice,
    cmd: Sender<Cmd>,
    shared: Shared,
    relay: relay::Relay,
    /// Last volume sent, so drags do not flood the device with repeats.
    last_volume: Mutex<Option<f32>>,
}

impl std::fmt::Debug for CastSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CastSink")
            .field("device", &self.device.name)
            .finish_non_exhaustive()
    }
}

impl CastSink {
    /// Open a session with `device`: connects (and for Google Cast,
    /// completes the TLS handshake and a status round trip) before
    /// returning, so a device that is off fails here, not on the first
    /// song. Blocking, a few seconds at most.
    pub fn connect(device: &CastDevice) -> Result<Self, String> {
        let local = local_ip_for(device.ip).map_err(|e| format!("no route to the device ({e})"))?;
        let relay = relay::Relay::start(local)
            .map_err(|e| format!("could not start the stream relay ({e})"))?;
        let shared: Shared = Arc::new(Mutex::new(Status::new()));
        let (tx, rx) = mpsc::channel();
        match &device.endpoint {
            Endpoint::GoogleCast { addr } => {
                let io =
                    castv2::connect_tls(*addr).map_err(|e| format!("could not connect ({e})"))?;
                let mut session = castv2::Session::new(io, shared.clone());
                session
                    .handshake(Duration::from_secs(5))
                    .map_err(|e| format!("the device did not answer ({e})"))?;
                spawn_worker(move || session.run(rx))?;
            }
            Endpoint::Dlna { .. } => {
                let renderer = dlna::Renderer::new(&device.endpoint)
                    .ok_or("could not set up the connection")?;
                renderer
                    .transport_state()
                    .map_err(|e| format!("the device did not answer ({e})"))?;
                lock(&shared).volume = renderer.volume();
                let session = dlna::Session::new(renderer, shared.clone());
                spawn_worker(move || session.run(rx))?;
            }
        }
        yutu_core::app_log::info(
            "yutu-cast",
            format_args!("casting to {} ({:?})", device.name, device.kind),
        );
        Ok(Self {
            device: device.clone(),
            cmd: tx,
            shared,
            relay,
            last_volume: Mutex::new(None),
        })
    }

    #[cfg(any(test, feature = "test-fixtures"))]
    fn with_worker(device: CastDevice, shared: Shared, cmd: Sender<Cmd>) -> Self {
        Self {
            device,
            cmd,
            shared,
            relay: relay::Relay::start(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)).expect("relay"),
            last_volume: Mutex::new(None),
        }
    }

    pub fn device(&self) -> &CastDevice {
        &self.device
    }

    fn send(&self, cmd: Cmd) -> Result<(), String> {
        self.cmd
            .send(cmd)
            .map_err(|_| "the cast connection is closed".to_string())
    }

    fn queue_load(&self, url: String, mime: String, meta: MediaMeta) -> Result<(), String> {
        let mut st = lock(&self.shared);
        if !st.connected {
            return Err("the cast connection is closed".into());
        }
        st.state = PlayState::Loading;
        st.pos = 0.0;
        st.at = Instant::now();
        st.duration = meta.duration_secs.unwrap_or(0.0).max(0.0);
        st.desired_paused = false;
        st.error = None;
        st.pending_load = Some(PendingLoad {
            url,
            mime,
            meta,
            queued_at: Instant::now(),
        });
        Ok(())
    }

    /// Play a stream URL (fetched by the relay on the device's behalf).
    pub fn load_url(&self, url: &str, meta: MediaMeta) -> Result<(), String> {
        let mime = relay::mime_from_url(url);
        let device_url = self
            .relay
            .publish(relay::Source::Url(url.to_string()), &mime);
        self.queue_load(device_url, mime, meta)
    }

    /// Play fetched bytes (served by the relay).
    pub fn load_bytes(&self, bytes: Vec<u8>, meta: MediaMeta) -> Result<(), String> {
        let mime = relay::mime_from_bytes(&bytes);
        let device_url = self
            .relay
            .publish(relay::Source::Bytes(Arc::new(bytes)), &mime);
        self.queue_load(device_url, mime, meta)
    }

    pub fn play(&self) {
        {
            let mut st = lock(&self.shared);
            st.desired_paused = false;
            if st.state == PlayState::Paused {
                st.transition(PlayState::Playing);
            }
        }
        let _ = self.send(Cmd::Play);
    }

    pub fn pause(&self) {
        {
            let mut st = lock(&self.shared);
            st.desired_paused = true;
            if matches!(st.state, PlayState::Playing | PlayState::Buffering) {
                st.transition(PlayState::Paused);
            }
        }
        let _ = self.send(Cmd::Pause);
    }

    /// Stop the current song (the session stays open).
    pub fn stop(&self) {
        {
            let mut st = lock(&self.shared);
            st.pending_load = None;
            st.state = PlayState::Empty;
            st.pos = 0.0;
            st.duration = 0.0;
        }
        self.relay.clear();
        let _ = self.send(Cmd::Stop);
    }

    /// Seek; refused (`Err`) until the device holds the media, which
    /// the UI treats like mpv's not-ready seek (queued and retried).
    pub fn seek(&self, secs: f64) -> Result<(), String> {
        {
            let mut st = lock(&self.shared);
            if !st.connected {
                return Err("the cast connection is closed".into());
            }
            if !st.has_media() || st.duration <= 1.0 {
                return Err("the device is still loading".into());
            }
            let target = secs.clamp(0.0, st.duration);
            st.set_pos(target);
        }
        self.send(Cmd::Seek(secs.max(0.0)))
    }

    /// Device volume, 0..=1 (the speaker's own level).
    pub fn set_volume(&self, volume: f32) {
        let v = (volume.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        {
            let mut last = self.last_volume.lock().unwrap_or_else(|e| e.into_inner());
            if *last == Some(v) {
                return;
            }
            *last = Some(v);
        }
        lock(&self.shared).volume = Some(v);
        let _ = self.send(Cmd::Volume(v));
    }

    /// Volume the device reported (or the last one we set).
    pub fn device_volume(&self) -> Option<f32> {
        lock(&self.shared).volume
    }

    pub fn position_secs(&self) -> f64 {
        lock(&self.shared).position_at(Instant::now())
    }

    /// Media length, 0.0 until the device holds the media (a load in
    /// flight must not read as a seekable song: the UI's seek retry
    /// treats a known length as "ready" and would give up).
    pub fn duration_secs(&self) -> f64 {
        let st = lock(&self.shared);
        if st.has_media() {
            st.duration
        } else {
            0.0
        }
    }

    /// True when the device holds nothing playable: the song finished,
    /// failed, or was taken over by another app. Loading never counts.
    pub fn is_idle(&self) -> bool {
        matches!(
            lock(&self.shared).state,
            PlayState::Idle | PlayState::Failed | PlayState::Empty
        )
    }

    /// False once the device connection is gone (switched off, Wi-Fi
    /// dropped): the UI moves playback back to this computer.
    pub fn is_connected(&self) -> bool {
        lock(&self.shared).connected
    }

    /// Last device-side failure (human readable), cleared on read.
    pub fn take_error(&self) -> Option<String> {
        lock(&self.shared).error.take()
    }
}

impl CastSink {
    /// Close the session and wait (up to `wait`) for the worker to tell
    /// the device, so quitting the app stops the speaker instead of
    /// leaving it on a dead link.
    pub fn close(&self, wait: Duration) {
        let _ = self.cmd.send(Cmd::Disconnect);
        let deadline = Instant::now() + wait;
        while self.is_connected() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for CastSink {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Disconnect);
    }
}

/// Test double for UI tests: a sink whose "device" lives in-process
/// (loads start playing after the usual settle, commands apply at once).
#[cfg(any(test, feature = "test-fixtures"))]
pub mod fake {
    use super::*;

    /// Handle on the fake device.
    #[derive(Clone)]
    pub struct FakeDevice {
        shared: Shared,
        loads: Arc<Mutex<Vec<(String, MediaMeta)>>>,
    }

    impl FakeDevice {
        /// Loads the device received, oldest first (relay URL, meta).
        pub fn loads(&self) -> Vec<(String, MediaMeta)> {
            self.loads.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }
        /// The device vanishes (switched off, Wi-Fi gone).
        pub fn drop_connection(&self) {
            let mut st = lock(&self.shared);
            st.connected = false;
            st.error = Some("lost the connection to the device".into());
        }
        /// The device finishes the current song.
        pub fn finish(&self) {
            lock(&self.shared).transition(PlayState::Idle);
        }
        pub fn paused(&self) -> bool {
            lock(&self.shared).state == PlayState::Paused
        }
        pub fn volume(&self) -> Option<f32> {
            lock(&self.shared).volume
        }
    }

    /// A connected fake sink named `name` reporting `volume`.
    pub fn sink(name: &str, volume: Option<f32>) -> (CastSink, FakeDevice) {
        let ip = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let device = CastDevice {
            id: format!("cast:{name}"),
            name: name.to_string(),
            model: None,
            kind: DeviceKind::GoogleCast,
            ip,
            endpoint: Endpoint::GoogleCast {
                addr: SocketAddr::new(ip, 8009),
            },
        };
        let shared: Shared = Arc::new(Mutex::new(Status::new()));
        lock(&shared).volume = volume;
        let loads = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel::<Cmd>();
        let worker_shared = shared.clone();
        let worker_loads = loads.clone();
        std::thread::spawn(move || loop {
            let cmd = match rx.recv_timeout(Duration::from_millis(5)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
            let mut st = lock(&worker_shared);
            match cmd {
                Some(Cmd::Disconnect) => {
                    st.connected = false;
                    return;
                }
                Some(Cmd::Play) if st.has_media() => st.transition(PlayState::Playing),
                Some(Cmd::Pause) if st.has_media() => st.transition(PlayState::Paused),
                Some(Cmd::Volume(v)) => st.volume = Some(v),
                _ => {}
            }
            let due = st
                .pending_load
                .as_ref()
                .is_some_and(|p| p.queued_at.elapsed() >= status::LOAD_SETTLE);
            if due {
                if let Some(load) = st.pending_load.take() {
                    worker_loads
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((load.url, load.meta));
                    let next = if st.desired_paused {
                        PlayState::Paused
                    } else {
                        PlayState::Playing
                    };
                    st.transition(next);
                    st.set_pos(0.0);
                }
            }
        });
        let fake = FakeDevice {
            shared: shared.clone(),
            loads,
        };
        (CastSink::with_worker(device, shared, tx), fake)
    }
}

fn spawn_worker(f: impl FnOnce() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new()
        .name("yutu-cast-session".into())
        .spawn(f)
        .map(|_| ())
        .map_err(|e| format!("could not start the cast session ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    use serde_json::{json, Value};

    fn device() -> CastDevice {
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        CastDevice {
            id: "cast:test".into(),
            name: "Test speaker".into(),
            model: None,
            kind: DeviceKind::GoogleCast,
            ip,
            endpoint: Endpoint::GoogleCast {
                addr: SocketAddr::new(ip, 8009),
            },
        }
    }

    fn meta() -> MediaMeta {
        MediaMeta {
            title: "Song".into(),
            artist: "Artist".into(),
            duration_secs: Some(180.0),
            ..Default::default()
        }
    }

    /// Minimal fake Cast receiver over plain TCP: answers the handshake,
    /// launches the Default Media Receiver, accepts LOAD and reports
    /// PLAYING, then FINISHED when asked through `finish`.
    struct FakeReceiver {
        sock: TcpStream,
        buf: Vec<u8>,
    }

    impl FakeReceiver {
        fn next(&mut self) -> castv2::CastMessage {
            loop {
                if let Ok(Some(m)) = castv2::take_frame(&mut self.buf) {
                    return m;
                }
                let mut tmp = [0u8; 4096];
                let n = self.sock.read(&mut tmp).expect("fake read");
                assert!(n > 0, "sender hung up");
                self.buf.extend_from_slice(&tmp[..n]);
            }
        }

        /// Next message of `ns` with `type == kind` (skips others).
        fn expect(&mut self, ns: &str, kind: &str) -> Value {
            loop {
                let m = self.next();
                let v: Value = serde_json::from_str(&m.payload).unwrap_or(Value::Null);
                if m.namespace == ns && v["type"] == kind {
                    return v;
                }
            }
        }

        fn send(&mut self, source: &str, ns: &str, payload: Value) {
            let frame = castv2::encode(source, "sender-0", ns, &payload.to_string());
            self.sock.write_all(&frame).unwrap();
        }
    }

    fn wait_for(mut f: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !f() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn cast_session_launches_loads_plays_and_finishes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut r = FakeReceiver {
                sock,
                buf: Vec::new(),
            };
            let st = r.expect(castv2::NS_RECEIVER, "GET_STATUS");
            r.send(
                "receiver-0",
                castv2::NS_RECEIVER,
                json!({"type":"RECEIVER_STATUS","requestId":st["requestId"],
                       "status":{"volume":{"level":0.4,"muted":false}}}),
            );
            let launch = r.expect(castv2::NS_RECEIVER, "LAUNCH");
            assert_eq!(launch["appId"], castv2::DEFAULT_MEDIA_RECEIVER);
            r.send(
                "receiver-0",
                castv2::NS_RECEIVER,
                json!({"type":"RECEIVER_STATUS","requestId":launch["requestId"],
                       "status":{"applications":[{"appId":"CC1AD845","sessionId":"S1","transportId":"T1"}],
                                 "volume":{"level":0.4}}}),
            );
            let load = r.expect(castv2::NS_MEDIA, "LOAD");
            assert_eq!(load["autoplay"], true);
            assert_eq!(load["media"]["metadata"]["title"], "Song");
            assert!(load["media"]["contentId"]
                .as_str()
                .unwrap()
                .starts_with("http://127.0.0.1:"));
            r.send(
                "T1",
                castv2::NS_MEDIA,
                json!({"type":"MEDIA_STATUS","requestId":load["requestId"],
                       "status":[{"mediaSessionId":7,"playerState":"PLAYING","currentTime":1.0,
                                  "media":{"duration":180.0}}]}),
            );
            let seek = r.expect(castv2::NS_MEDIA, "SEEK");
            assert_eq!(seek["mediaSessionId"], 7);
            assert_eq!(seek["currentTime"], 60.0);
            // A stale status for another media session is ignored.
            r.send(
                "T1",
                castv2::NS_MEDIA,
                json!({"type":"MEDIA_STATUS","requestId":0,
                       "status":[{"mediaSessionId":6,"playerState":"IDLE","idleReason":"FINISHED"}]}),
            );
            r.send(
                "T1",
                castv2::NS_MEDIA,
                json!({"type":"MEDIA_STATUS","requestId":0,
                       "status":[{"mediaSessionId":7,"playerState":"IDLE","idleReason":"FINISHED"}]}),
            );
            r.expect(castv2::NS_RECEIVER, "STOP");
        });

        let shared: Shared = Arc::new(Mutex::new(Status::new()));
        let sock = TcpStream::connect(addr).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut session = castv2::Session::new(Box::new(sock), shared.clone());
        session.handshake(Duration::from_secs(5)).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || session.run(rx));
        let sink = CastSink::with_worker(device(), shared, tx);
        assert_eq!(sink.device_volume(), Some(0.4));

        sink.load_url(
            "https://rr1.googlevideo.com/videoplayback?mime=audio%2Fmp4",
            meta(),
        )
        .unwrap();
        assert!(!sink.is_idle(), "loading is not idle");
        assert!(
            sink.seek(10.0).is_err(),
            "no seek before the device holds the media"
        );
        wait_for(|| sink.position_secs() > 0.5);
        assert!(!sink.is_idle());
        assert_eq!(sink.duration_secs(), 180.0);
        sink.seek(60.0).unwrap();
        assert!(sink.position_secs() >= 60.0);
        wait_for(|| sink.is_idle());
        assert_eq!(sink.position_secs(), 0.0);
        drop(sink);
        fake.join().unwrap();
    }

    #[test]
    fn pause_during_load_turns_autoplay_off() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut r = FakeReceiver {
                sock,
                buf: Vec::new(),
            };
            let st = r.expect(castv2::NS_RECEIVER, "GET_STATUS");
            r.send(
                "receiver-0",
                castv2::NS_RECEIVER,
                json!({"type":"RECEIVER_STATUS","requestId":st["requestId"],
                       "status":{"applications":[{"appId":"CC1AD845","sessionId":"S1","transportId":"T1"}]}}),
            );
            let load = r.expect(castv2::NS_MEDIA, "LOAD");
            assert_eq!(load["autoplay"], false);
            r.send(
                "T1",
                castv2::NS_MEDIA,
                json!({"type":"MEDIA_STATUS","requestId":load["requestId"],
                       "status":[{"mediaSessionId":1,"playerState":"PAUSED","currentTime":0.0}]}),
            );
            r.expect(castv2::NS_MEDIA, "PLAY");
        });
        let shared: Shared = Arc::new(Mutex::new(Status::new()));
        let sock = TcpStream::connect(addr).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut session = castv2::Session::new(Box::new(sock), shared.clone());
        session.handshake(Duration::from_secs(5)).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || session.run(rx));
        let sink = CastSink::with_worker(device(), shared.clone(), tx);
        // Load then pause in the same UI update (switching output while
        // paused): the device must never start playing.
        sink.load_bytes(vec![0, 0, 0, 0x20, b'f', b't', b'y', b'p'], meta())
            .unwrap();
        sink.pause();
        wait_for(|| lock(&shared).state == PlayState::Paused);
        sink.play();
        fake.join().unwrap();
    }

    #[test]
    fn media_session_broadcast_after_an_empty_load_reply_is_adopted() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut r = FakeReceiver {
                sock,
                buf: Vec::new(),
            };
            let st = r.expect(castv2::NS_RECEIVER, "GET_STATUS");
            r.send(
                "receiver-0",
                castv2::NS_RECEIVER,
                json!({"type":"RECEIVER_STATUS","requestId":st["requestId"],
                       "status":{"applications":[{"appId":"CC1AD845","sessionId":"S1","transportId":"T1"}]}}),
            );
            let load = r.expect(castv2::NS_MEDIA, "LOAD");
            r.send(
                "T1",
                castv2::NS_MEDIA,
                json!({"type":"MEDIA_STATUS","requestId":load["requestId"],"status":[]}),
            );
            r.send(
                "T1",
                castv2::NS_MEDIA,
                json!({"type":"MEDIA_STATUS","requestId":0,
                       "status":[{"mediaSessionId":3,"playerState":"PLAYING","currentTime":2.0,
                                  "media":{"duration":120.0}}]}),
            );
            let pause = r.expect(castv2::NS_MEDIA, "PAUSE");
            assert_eq!(pause["mediaSessionId"], 3);
            assert_eq!(pause["sessionId"], "S1");
        });
        let shared: Shared = Arc::new(Mutex::new(Status::new()));
        let sock = TcpStream::connect(addr).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut session = castv2::Session::new(Box::new(sock), shared.clone());
        session.handshake(Duration::from_secs(5)).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || session.run(rx));
        let sink = CastSink::with_worker(device(), shared, tx);
        sink.load_url("https://x/videoplayback", meta()).unwrap();
        wait_for(|| sink.position_secs() >= 2.0);
        assert_eq!(sink.duration_secs(), 120.0);
        sink.pause();
        fake.join().unwrap();
    }

    #[test]
    fn dropped_connection_is_reported() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut r = FakeReceiver {
                sock,
                buf: Vec::new(),
            };
            let st = r.expect(castv2::NS_RECEIVER, "GET_STATUS");
            r.send(
                "receiver-0",
                castv2::NS_RECEIVER,
                json!({"type":"RECEIVER_STATUS","requestId":st["requestId"],"status":{}}),
            );
            // Hang up.
        });
        let shared: Shared = Arc::new(Mutex::new(Status::new()));
        let sock = TcpStream::connect(addr).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut session = castv2::Session::new(Box::new(sock), shared.clone());
        session.handshake(Duration::from_secs(5)).unwrap();
        fake.join().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || session.run(rx));
        let sink = CastSink::with_worker(device(), shared, tx);
        wait_for(|| !sink.is_connected());
        assert!(sink.take_error().is_some());
        assert!(sink.load_url("https://x/v", meta()).is_err());
    }
}
