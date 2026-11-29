//! Google Cast (CASTV2) sender: Chromecast, Google Nest / Home
//! speakers, Google TV, speaker groups and Cast-enabled TVs.
//!
//! Wire format: TLS to the device (port from mDNS, 8009 for single
//! devices), then 4-byte big-endian length-prefixed protobuf
//! `CastMessage` frames carrying JSON payloads in four namespaces
//! (connection, heartbeat, receiver, media). The sender launches the
//! Default Media Receiver (`CC1AD845`) and hands it a URL on our relay.
//! Devices present self-signed certificates, so (like every open
//! sender: pychromecast, catt, VLC) the certificate is not verified;
//! the connection only ever goes to an address mDNS reported on the
//! LAN, and no credential travels over it.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::status::{lock, PendingLoad, PlayState, Shared, LOAD_SETTLE};
use crate::{Cmd, MediaMeta};

pub(crate) const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
pub(crate) const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
pub(crate) const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
pub(crate) const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
/// Google's Default Media Receiver: plays a media URL, shows title and
/// art on screens. Free to use, no app registration.
pub(crate) const DEFAULT_MEDIA_RECEIVER: &str = "CC1AD845";
const SENDER: &str = "sender-0";
const RECEIVER: &str = "receiver-0";
/// Largest frame accepted (status messages are a few KB).
const MAX_FRAME: usize = 64 * 1024;
const PING_EVERY: Duration = Duration::from_secs(5);
/// No frame (not even a pong) for this long: the device is gone.
const SILENCE_LIMIT: Duration = Duration::from_secs(20);
/// Media status poll while the device holds the media (corrects the
/// extrapolated clock; devices also push on every state change).
const POLL_EVERY: Duration = Duration::from_secs(3);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);
const READ_SLICE: Duration = Duration::from_millis(50);

/// Virtual-connection CONNECT (the `origin` object is what Google's
/// own senders and pychromecast send; some receivers expect it).
fn connect_payload() -> Value {
    json!({ "type": "CONNECT", "origin": {}, "userAgent": "yutu-mux" })
}

/// One decoded `CastMessage` (string payloads only; binary payloads
/// are device auth, which we never request).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CastMessage {
    pub source: String,
    pub destination: String,
    pub namespace: String,
    pub payload: String,
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn put_str(out: &mut Vec<u8>, field: u32, s: &str) {
    put_varint(out, u64::from(field << 3 | 2));
    put_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

/// Encode a frame: length prefix + protobuf
/// (`protocol_version=CASTV2_1_0`, ids, namespace,
/// `payload_type=STRING`, `payload_utf8`).
pub(crate) fn encode(source: &str, destination: &str, namespace: &str, payload: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(64 + payload.len());
    body.extend_from_slice(&[0x08, 0x00]);
    put_str(&mut body, 2, source);
    put_str(&mut body, 3, destination);
    put_str(&mut body, 4, namespace);
    body.extend_from_slice(&[0x28, 0x00]);
    put_str(&mut body, 6, payload);
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    frame
}

fn get_varint(buf: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *buf.get(*i)?;
        *i += 1;
        v |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Decode a protobuf `CastMessage` body (no length prefix). Unknown
/// fields are skipped; malformed input is `None`.
pub(crate) fn decode(body: &[u8]) -> Option<CastMessage> {
    let mut msg = CastMessage {
        source: String::new(),
        destination: String::new(),
        namespace: String::new(),
        payload: String::new(),
    };
    let mut i = 0;
    while i < body.len() {
        let key = get_varint(body, &mut i)?;
        let field = key >> 3;
        match key & 7 {
            0 => {
                get_varint(body, &mut i)?;
            }
            1 => i = i.checked_add(8)?,
            5 => i = i.checked_add(4)?,
            2 => {
                let len = usize::try_from(get_varint(body, &mut i)?).ok()?;
                let end = i.checked_add(len)?;
                let bytes = body.get(i..end)?;
                i = end;
                let s = || String::from_utf8_lossy(bytes).into_owned();
                match field {
                    2 => msg.source = s(),
                    3 => msg.destination = s(),
                    4 => msg.namespace = s(),
                    6 => msg.payload = s(),
                    _ => {}
                }
            }
            _ => return None,
        }
    }
    (i == body.len()).then_some(msg)
}

/// Pop one complete frame off `buf`. `Err` = oversized frame (the
/// stream cannot be trusted after it).
pub(crate) fn take_frame(buf: &mut Vec<u8>) -> Result<Option<CastMessage>, ()> {
    if buf.len() < 4 {
        return Ok(None);
    }
    let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if len > MAX_FRAME {
        return Err(());
    }
    if buf.len() < 4 + len {
        return Ok(None);
    }
    let msg = decode(&buf[4..4 + len]);
    buf.drain(..4 + len);
    // A frame we cannot parse is skipped, not fatal.
    Ok(msg.or(Some(CastMessage {
        source: String::new(),
        destination: String::new(),
        namespace: String::new(),
        payload: String::new(),
    })))
}

/// Byte stream to the device (TLS in the app, plain TCP in tests).
pub(crate) trait Transport: Read + Write + Send {}
impl<T: Read + Write + Send> Transport for T {}

/// Accept-any certificate verifier (see the module docs for why).
#[derive(Debug)]
struct AcceptDeviceCert(Vec<rustls::SignatureScheme>);

impl rustls::client::danger::ServerCertVerifier for AcceptDeviceCert {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    // The certificate is not trusted anyway, so its handshake signature
    // proves nothing; skipping the check keeps older devices (unusual
    // certificate encodings) working.
    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.clone()
    }
}

/// TCP + TLS to a Cast device, handshake finished.
pub(crate) fn connect_tls(addr: SocketAddr) -> io::Result<Box<dyn Transport>> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let schemes = provider
        .signature_verification_algorithms
        .supported_schemes();
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptDeviceCert(schemes)))
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::IpAddress(addr.ip().into());
    let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    while tls.conn.is_handshaking() {
        tls.conn.complete_io(&mut tls.sock)?;
    }
    tls.sock.set_read_timeout(Some(READ_SLICE))?;
    Ok(Box::new(tls))
}

/// Receiver app we drive (the Default Media Receiver once launched).
#[derive(Clone, Debug, PartialEq, Eq)]
struct App {
    session_id: String,
    transport_id: String,
}

pub(crate) struct Session {
    io: Box<dyn Transport>,
    rx_buf: Vec<u8>,
    shared: Shared,
    next_request: i64,
    app: Option<App>,
    /// Transport id we sent CONNECT to (once per app instance).
    joined: Option<String>,
    launch_sent: Option<Instant>,
    /// Load waiting for the app to come up.
    queued: Option<PendingLoad>,
    /// requestId of the LOAD in flight.
    load_request: Option<i64>,
    media_session: Option<i64>,
    last_rx: Instant,
    last_ping: Instant,
    last_poll: Instant,
}

impl Session {
    pub(crate) fn new(io: Box<dyn Transport>, shared: Shared) -> Self {
        let now = Instant::now();
        Self {
            io,
            rx_buf: Vec::new(),
            shared,
            next_request: 1,
            app: None,
            joined: None,
            launch_sent: None,
            queued: None,
            load_request: None,
            media_session: None,
            last_rx: now,
            last_ping: now,
            last_poll: now,
        }
    }

    fn request_id(&mut self) -> i64 {
        let id = self.next_request;
        self.next_request += 1;
        id
    }

    fn send(&mut self, destination: &str, namespace: &str, payload: &Value) -> io::Result<()> {
        let frame = encode(SENDER, destination, namespace, &payload.to_string());
        self.io.write_all(&frame)?;
        self.io.flush()
    }

    fn send_receiver(&mut self, mut payload: Value) -> io::Result<i64> {
        let id = self.request_id();
        payload["requestId"] = json!(id);
        self.send(RECEIVER, NS_RECEIVER, &payload)?;
        Ok(id)
    }

    fn send_media(&mut self, mut payload: Value) -> io::Result<Option<i64>> {
        let Some(app) = self.app.clone() else {
            return Ok(None);
        };
        let id = self.request_id();
        payload["requestId"] = json!(id);
        self.send(&app.transport_id, NS_MEDIA, &payload)?;
        Ok(Some(id))
    }

    fn media_cmd(&mut self, kind: &str, extra: Value) -> io::Result<()> {
        let Some(msid) = self.media_session else {
            return Ok(());
        };
        let mut payload = json!({ "type": kind, "mediaSessionId": msid });
        if let Some(app) = &self.app {
            payload["sessionId"] = json!(app.session_id);
        }
        if let (Some(obj), Value::Object(more)) = (payload.as_object_mut(), extra) {
            obj.extend(more);
        }
        self.send_media(payload).map(|_| ())
    }

    /// Connect to the platform receiver and ask for its status (the
    /// reply carries the volume and any running app). Blocks until the
    /// first receiver status (or `timeout`): the caller learns at once
    /// whether the device talks.
    pub(crate) fn handshake(&mut self, timeout: Duration) -> io::Result<()> {
        self.send(RECEIVER, NS_CONNECTION, &connect_payload())?;
        self.send_receiver(json!({ "type": "GET_STATUS" }))?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            for msg in self.read_frames()? {
                let receiver_status = msg.namespace == NS_RECEIVER;
                self.handle(msg)?;
                if receiver_status {
                    return Ok(());
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the device did not answer",
        ))
    }

    /// Read what is available (up to one read slice) and split frames.
    fn read_frames(&mut self) -> io::Result<Vec<CastMessage>> {
        let mut tmp = [0u8; 8192];
        match self.io.read(&mut tmp) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                self.rx_buf.extend_from_slice(&tmp[..n]);
                self.last_rx = Instant::now();
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e),
        }
        let mut out = Vec::new();
        loop {
            match take_frame(&mut self.rx_buf) {
                Ok(Some(m)) => out.push(m),
                Ok(None) => return Ok(out),
                Err(()) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "oversized frame",
                    ));
                }
            }
        }
    }

    fn handle(&mut self, msg: CastMessage) -> io::Result<()> {
        let Ok(payload) = serde_json::from_str::<Value>(&msg.payload) else {
            return Ok(());
        };
        let kind = payload["type"].as_str().unwrap_or("");
        match msg.namespace.as_str() {
            NS_HEARTBEAT if kind == "PING" => {
                self.send(&msg.source, NS_HEARTBEAT, &json!({ "type": "PONG" }))?;
            }
            NS_CONNECTION if kind == "CLOSE" => {
                // The app's transport closed (app quit or replaced).
                if self
                    .app
                    .as_ref()
                    .is_some_and(|a| a.transport_id == msg.source)
                {
                    self.app_gone();
                }
            }
            NS_RECEIVER => self.on_receiver(kind, &payload)?,
            NS_MEDIA => self.on_media(kind, &payload)?,
            _ => {}
        }
        Ok(())
    }

    fn app_gone(&mut self) {
        self.app = None;
        self.joined = None;
        self.media_session = None;
        self.load_request = None;
        let mut st = lock(&self.shared);
        if st.has_media() || (st.state == PlayState::Loading && self.queued.is_none()) {
            // Someone else took the device (another app, the remote).
            st.transition(PlayState::Idle);
        }
    }

    fn on_receiver(&mut self, kind: &str, payload: &Value) -> io::Result<()> {
        match kind {
            "RECEIVER_STATUS" => {
                let status = &payload["status"];
                if let Some(level) = status["volume"]["level"].as_f64() {
                    lock(&self.shared).volume = Some(level.clamp(0.0, 1.0) as f32);
                }
                let ours = status["applications"].as_array().and_then(|apps| {
                    apps.iter()
                        .find(|a| a["appId"].as_str() == Some(DEFAULT_MEDIA_RECEIVER))
                });
                match ours.and_then(|a| {
                    Some(App {
                        session_id: a["sessionId"].as_str()?.to_string(),
                        transport_id: a["transportId"].as_str()?.to_string(),
                    })
                }) {
                    Some(app) => {
                        if self.app.as_ref() != Some(&app) {
                            self.media_session = None;
                            self.app = Some(app);
                        }
                        self.launch_sent = None;
                        self.join_app()?;
                        if let Some(load) = self.queued.take() {
                            self.send_load(load)?;
                        }
                    }
                    None => {
                        if self.app.is_some() {
                            self.app_gone();
                        }
                    }
                }
            }
            "LAUNCH_ERROR" => {
                self.launch_sent = None;
                if self.queued.take().is_some() {
                    self.fail("the device could not open its media player");
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn join_app(&mut self) -> io::Result<()> {
        let Some(app) = self.app.clone() else {
            return Ok(());
        };
        if self.joined.as_deref() != Some(app.transport_id.as_str()) {
            self.send(&app.transport_id, NS_CONNECTION, &connect_payload())?;
            self.joined = Some(app.transport_id);
        }
        Ok(())
    }

    fn fail(&mut self, why: &str) {
        let mut st = lock(&self.shared);
        st.transition(PlayState::Failed);
        st.error = Some(why.to_string());
    }

    fn on_media(&mut self, kind: &str, payload: &Value) -> io::Result<()> {
        let request = payload["requestId"].as_i64();
        match kind {
            "MEDIA_STATUS" => {
                let entries = payload["status"].as_array().cloned().unwrap_or_default();
                for entry in entries {
                    let msid = entry["mediaSessionId"].as_i64();
                    // The LOAD reply names the new media session. Some
                    // receivers answer with an empty list and only
                    // broadcast the session after: adopt the first live
                    // (non-idle) session seen while our LOAD is pending
                    // (a stopped old session always reads IDLE).
                    let adopt_broadcast = self.load_request.is_some()
                        && self.media_session.is_none()
                        && msid.is_some()
                        && entry["playerState"].as_str().is_some_and(|p| p != "IDLE");
                    if (request.is_some() && request == self.load_request) || adopt_broadcast {
                        self.media_session = msid;
                        self.load_request = None;
                        self.apply_status(&entry);
                        self.reconcile_pause()?;
                        continue;
                    }
                    if msid.is_some() && msid == self.media_session {
                        self.apply_status(&entry);
                    }
                }
            }
            "LOAD_FAILED" | "LOAD_CANCELLED" | "INVALID_REQUEST" | "ERROR"
                if request.is_some() && request == self.load_request =>
            {
                self.load_request = None;
                self.fail("the device could not play this song");
            }
            _ => {}
        }
        Ok(())
    }

    fn apply_status(&mut self, entry: &Value) {
        let mut st = lock(&self.shared);
        if let Some(d) = entry["media"]["duration"].as_f64() {
            if d.is_finite() && d > 0.0 {
                st.duration = d;
            }
        }
        let state = match entry["playerState"].as_str().unwrap_or("") {
            "PLAYING" => PlayState::Playing,
            "PAUSED" => PlayState::Paused,
            "BUFFERING" | "LOADING" => PlayState::Buffering,
            "IDLE" => match entry["idleReason"].as_str() {
                Some("ERROR") => {
                    st.error = Some("the device stopped: playback error".into());
                    PlayState::Failed
                }
                Some(_) => PlayState::Idle,
                // IDLE without a reason: still starting up.
                None => return,
            },
            _ => return,
        };
        st.transition(state);
        if let Some(t) = entry["currentTime"].as_f64() {
            if matches!(
                state,
                PlayState::Playing | PlayState::Paused | PlayState::Buffering
            ) {
                st.set_pos(t);
            }
        }
        if matches!(state, PlayState::Idle | PlayState::Failed) {
            drop(st);
            self.media_session = None;
        }
    }

    /// The device holds the media: make its play/pause match what the
    /// user wants now (they may have toggled while it loaded).
    fn reconcile_pause(&mut self) -> io::Result<()> {
        let (want_paused, state) = {
            let st = lock(&self.shared);
            (st.desired_paused, st.state)
        };
        match (want_paused, state) {
            (true, PlayState::Playing | PlayState::Buffering) => {
                self.media_cmd("PAUSE", json!({}))?;
                lock(&self.shared).transition(PlayState::Paused);
            }
            (false, PlayState::Paused) => {
                self.media_cmd("PLAY", json!({}))?;
                lock(&self.shared).transition(PlayState::Playing);
            }
            _ => {}
        }
        Ok(())
    }

    fn send_load(&mut self, load: PendingLoad) -> io::Result<()> {
        let autoplay = !lock(&self.shared).desired_paused;
        let payload = load_payload(
            &load,
            self.app.as_ref().map(|a| a.session_id.as_str()),
            autoplay,
        );
        self.media_session = None;
        self.load_request = self.send_media(payload)?;
        Ok(())
    }

    fn start_load(&mut self, load: PendingLoad) -> io::Result<()> {
        if self.app.is_some() {
            return self.send_load(load);
        }
        self.queued = Some(load);
        if self.launch_sent.is_none() {
            self.send_receiver(json!({ "type": "LAUNCH", "appId": DEFAULT_MEDIA_RECEIVER }))?;
            self.launch_sent = Some(Instant::now());
        }
        Ok(())
    }

    fn exec(&mut self, cmd: Cmd) -> io::Result<()> {
        match cmd {
            Cmd::Play => {
                if self.media_session.is_some() {
                    self.media_cmd("PLAY", json!({}))?;
                }
            }
            Cmd::Pause => {
                if self.media_session.is_some() {
                    self.media_cmd("PAUSE", json!({}))?;
                }
            }
            Cmd::Stop => {
                self.queued = None;
                self.load_request = None;
                if self.media_session.is_some() {
                    self.media_cmd("STOP", json!({}))?;
                    self.media_session = None;
                }
            }
            Cmd::Seek(secs) => self.media_cmd("SEEK", json!({ "currentTime": secs }))?,
            Cmd::Volume(v) => {
                self.send_receiver(json!({
                    "type": "SET_VOLUME",
                    "volume": { "level": f64::from(v.clamp(0.0, 1.0)) }
                }))?;
            }
            Cmd::Disconnect => {}
        }
        Ok(())
    }

    /// Close the receiver app (the TV/speaker leaves its player) and
    /// the connection. Best effort: the device may already be gone.
    fn shutdown(&mut self) {
        if let Some(app) = self.app.clone() {
            let _ = self.send_receiver(json!({ "type": "STOP", "sessionId": app.session_id }));
            let _ = self.send(
                &app.transport_id,
                NS_CONNECTION,
                &json!({ "type": "CLOSE", "origin": {} }),
            );
        }
        let _ = self.send(
            RECEIVER,
            NS_CONNECTION,
            &json!({ "type": "CLOSE", "origin": {} }),
        );
    }

    fn timers(&mut self) -> io::Result<()> {
        let now = Instant::now();
        if now.duration_since(self.last_ping) >= PING_EVERY {
            self.last_ping = now;
            self.send(RECEIVER, NS_HEARTBEAT, &json!({ "type": "PING" }))?;
        }
        if now.duration_since(self.last_rx) >= SILENCE_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the device stopped answering",
            ));
        }
        if self
            .launch_sent
            .is_some_and(|at| now.duration_since(at) >= LAUNCH_TIMEOUT)
        {
            self.launch_sent = None;
            if self.queued.take().is_some() {
                self.fail("the device did not open its media player");
            }
        }
        if self.media_session.is_some() && now.duration_since(self.last_poll) >= POLL_EVERY {
            self.last_poll = now;
            self.media_cmd("GET_STATUS", json!({}))?;
        }
        Ok(())
    }

    /// Worker loop: runs until the sink disconnects (or is dropped) or
    /// the device goes away.
    pub(crate) fn run(mut self, rx: Receiver<Cmd>) {
        let result = self.run_inner(&rx);
        if let Err(e) = &result {
            yutu_core::app_log::warn("yutu-cast", format_args!("cast connection ended: {e}"));
            let mut st = lock(&self.shared);
            st.connected = false;
            st.error
                .get_or_insert_with(|| "lost the connection to the device".into());
        }
    }

    fn run_inner(&mut self, rx: &Receiver<Cmd>) -> io::Result<()> {
        loop {
            for msg in self.read_frames()? {
                self.handle(msg)?;
            }
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Disconnect) | Err(TryRecvError::Disconnected) => {
                        self.shutdown();
                        lock(&self.shared).connected = false;
                        return Ok(());
                    }
                    Ok(cmd) => self.exec(cmd)?,
                    Err(TryRecvError::Empty) => break,
                }
            }
            let load = {
                let mut st = lock(&self.shared);
                match &st.pending_load {
                    Some(p) if p.queued_at.elapsed() >= LOAD_SETTLE => st.pending_load.take(),
                    _ => None,
                }
            };
            if let Some(load) = load {
                self.start_load(load)?;
            }
            self.timers()?;
        }
    }
}

/// LOAD request for the Default Media Receiver (music metadata so
/// screens show title, artist, album and art).
pub(crate) fn load_payload(load: &PendingLoad, session_id: Option<&str>, autoplay: bool) -> Value {
    let MediaMeta {
        title,
        artist,
        album,
        art_url,
        duration_secs,
    } = &load.meta;
    let mut metadata = json!({
        "metadataType": 3,
        "title": title,
        "artist": artist,
    });
    if let Some(album) = album {
        metadata["albumName"] = json!(album);
    }
    if let Some(art) = art_url {
        metadata["images"] = json!([{ "url": art }]);
    }
    let mut media = json!({
        "contentId": load.url,
        "contentUrl": load.url,
        "contentType": load.mime,
        "streamType": "BUFFERED",
        "metadata": metadata,
    });
    if let Some(d) = duration_secs.filter(|d| *d > 0.0) {
        media["duration"] = json!(d);
    }
    let mut payload = json!({
        "type": "LOAD",
        "media": media,
        "autoplay": autoplay,
        "currentTime": 0,
    });
    if let Some(sid) = session_id {
        payload["sessionId"] = json!(sid);
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let frame = encode(
            "sender-0",
            "receiver-0",
            NS_RECEIVER,
            r#"{"type":"GET_STATUS"}"#,
        );
        let len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        assert_eq!(len, frame.len() - 4);
        let mut buf = frame.clone();
        buf.extend_from_slice(&frame[..3]); // partial second frame
        let msg = take_frame(&mut buf).unwrap().unwrap();
        assert_eq!(msg.source, "sender-0");
        assert_eq!(msg.destination, "receiver-0");
        assert_eq!(msg.namespace, NS_RECEIVER);
        assert_eq!(msg.payload, r#"{"type":"GET_STATUS"}"#);
        assert_eq!(take_frame(&mut buf), Ok(None));
        assert_eq!(buf.len(), 3);
    }

    #[test]
    fn decode_matches_a_hand_built_protobuf() {
        // protocol_version=0, source "a", dest "b", namespace "n",
        // payload_type=0, payload "{}", plus an unknown varint field 9.
        let body = [
            0x08, 0x00, 0x12, 1, b'a', 0x1a, 1, b'b', 0x22, 1, b'n', 0x28, 0x00, 0x32, 2, b'{',
            b'}', 0x48, 0x01,
        ];
        let msg = decode(&body).unwrap();
        assert_eq!(
            (
                msg.source.as_str(),
                msg.destination.as_str(),
                msg.namespace.as_str()
            ),
            ("a", "b", "n")
        );
        assert_eq!(msg.payload, "{}");
        // Truncated length-delimited field.
        assert_eq!(decode(&[0x12, 5, b'a']), None);
        // Long payloads use multi-byte varint lengths.
        let long = "x".repeat(300);
        let frame = encode("s", "d", "n", &long);
        assert_eq!(decode(&frame[4..]).unwrap().payload, long);
    }

    #[test]
    fn oversized_frames_are_rejected() {
        let mut buf = (MAX_FRAME as u32 + 1).to_be_bytes().to_vec();
        assert_eq!(take_frame(&mut buf), Err(()));
    }

    #[test]
    fn load_payload_carries_music_metadata() {
        let load = PendingLoad {
            url: "http://192.168.1.2:4000/media/t.m4a".into(),
            mime: "audio/mp4".into(),
            meta: MediaMeta {
                title: "Song".into(),
                artist: "Artist".into(),
                album: Some("Album".into()),
                art_url: Some("https://i.ytimg.com/a.jpg".into()),
                duration_secs: Some(200.0),
            },
            queued_at: Instant::now(),
        };
        let p = load_payload(&load, Some("sess"), false);
        assert_eq!(p["type"], "LOAD");
        assert_eq!(p["sessionId"], "sess");
        assert_eq!(p["autoplay"], false);
        assert_eq!(p["media"]["contentId"], load.url);
        assert_eq!(p["media"]["contentType"], "audio/mp4");
        assert_eq!(p["media"]["streamType"], "BUFFERED");
        assert_eq!(p["media"]["metadata"]["metadataType"], 3);
        assert_eq!(p["media"]["metadata"]["albumName"], "Album");
        assert_eq!(
            p["media"]["metadata"]["images"][0]["url"],
            "https://i.ytimg.com/a.jpg"
        );
    }
}
