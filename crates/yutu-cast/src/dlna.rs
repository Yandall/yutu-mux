//! DLNA / UPnP AV MediaRenderer control: Sonos, smart TVs, AV
//! receivers, Kodi, and most "network speakers".
//!
//! Discovery is SSDP (`M-SEARCH` for the AVTransport service), then the
//! device description XML names the control URLs. Control is SOAP over
//! HTTP: `SetAVTransportURI` (with DIDL-Lite metadata) + `Play`,
//! `Pause`, `Stop`, `Seek` (REL_TIME), and polling `GetTransportInfo` /
//! `GetPositionInfo`. Volume goes through RenderingControl when the
//! device has it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::status::{lock, PendingLoad, PlayState, Shared, LOAD_SETTLE};
use crate::{CastDevice, Cmd, DeviceKind, Endpoint};

pub(crate) const SSDP_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 255, 250)), 1900);
const AV_TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:1";
/// Largest description document accepted.
const MAX_DESCRIPTION: usize = 256 * 1024;
const POLL_EVERY: Duration = Duration::from_secs(1);
/// A load that never reaches PLAYING within this long failed.
const START_TIMEOUT: Duration = Duration::from_secs(25);
/// Consecutive failed polls before the device counts as gone.
const MAX_POLL_FAILURES: u32 = 5;
const SOAP_TIMEOUT: Duration = Duration::from_secs(5);

/// The `M-SEARCH` datagram for AVTransport renderers.
pub(crate) fn msearch(mx: u8) -> String {
    format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: {mx}\r\nST: {AV_TRANSPORT}\r\nUSER-AGENT: yutu-mux UPnP/1.1\r\n\r\n"
    )
}

/// `LOCATION` header of an SSDP response, only when it points back at
/// the host that answered (a LAN device must not send us elsewhere).
pub(crate) fn ssdp_location(datagram: &str, from: IpAddr) -> Option<String> {
    let mut lines = datagram.split("\r\n");
    if !lines
        .next()?
        .to_ascii_uppercase()
        .starts_with("HTTP/1.1 200")
    {
        return None;
    }
    let location = lines.find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case("location")
            .then(|| v.trim().to_string())
    })?;
    let url = reqwest::Url::parse(&location).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let host_ok = match url.host()? {
        url::Host::Ipv4(ip) => IpAddr::V4(ip) == from,
        url::Host::Ipv6(ip) => IpAddr::V6(ip) == from,
        url::Host::Domain(_) => false,
    };
    host_ok.then_some(location)
}

/// Send `M-SEARCH` and collect locations until `timeout`.
pub(crate) fn search(timeout: Duration) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        return found;
    };
    let _ = sock.set_multicast_ttl_v4(2);
    let query = msearch(2);
    // Twice: SSDP is UDP and a single datagram gets lost on busy Wi-Fi.
    for _ in 0..2 {
        let _ = sock.send_to(query.as_bytes(), SSDP_ADDR);
    }
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 2048];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if left.is_zero() || sock.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some(loc) = ssdp_location(&text, from.ip()) {
                    if !found.contains(&loc) {
                        found.push(loc);
                    }
                }
            }
            Err(_) => break,
        }
    }
    found
}

/// Parsed renderer description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Description {
    pub udn: String,
    pub name: String,
    pub model: Option<String>,
    pub av_control: String,
    pub av_service: String,
    pub rc_control: Option<String>,
    pub rc_service: Option<String>,
}

fn child_text<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|c| c.tag_name().name() == name)
        .and_then(|c| c.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// Resolve a control URL against the description location (and its
/// `URLBase`), keeping it on the same host.
fn resolve(base: &reqwest::Url, path: &str) -> Option<String> {
    let url = base.join(path).ok()?;
    (url.scheme() == "http" && url.host() == base.host()).then(|| url.to_string())
}

/// Parse a device description: the (possibly embedded) device that
/// offers AVTransport, its RenderingControl, friendly name and model.
pub(crate) fn parse_description(xml: &str, location: &str) -> Option<Description> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let mut base = reqwest::Url::parse(location).ok()?;
    if let Some(url_base) = doc
        .descendants()
        .find(|n| n.tag_name().name() == "URLBase")
        .and_then(|n| n.text())
    {
        if let Ok(b) = reqwest::Url::parse(url_base.trim()) {
            if b.host() == base.host() {
                base = b;
            }
        }
    }
    for device in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "device")
    {
        let services: Vec<_> = device
            .children()
            .filter(|c| c.tag_name().name() == "serviceList")
            .flat_map(|l| l.children().filter(|s| s.tag_name().name() == "service"))
            .collect();
        let find = |prefix: &str| {
            services.iter().find_map(|s| {
                let ty = child_text(*s, "serviceType")?;
                if !ty.starts_with(prefix) {
                    return None;
                }
                Some((
                    resolve(&base, child_text(*s, "controlURL")?)?,
                    ty.to_string(),
                ))
            })
        };
        let Some((av_control, av_service)) = find("urn:schemas-upnp-org:service:AVTransport:")
        else {
            continue;
        };
        let rc = find("urn:schemas-upnp-org:service:RenderingControl:");
        return Some(Description {
            udn: child_text(device, "UDN").unwrap_or(location).to_string(),
            name: child_text(device, "friendlyName")
                .unwrap_or("Network speaker")
                .to_string(),
            model: child_text(device, "modelName").map(str::to_string),
            av_control,
            av_service,
            rc_control: rc.as_ref().map(|r| r.0.clone()),
            rc_service: rc.map(|r| r.1),
        });
    }
    None
}

/// Fetch and parse one description.
pub(crate) fn describe(client: &reqwest::blocking::Client, location: &str) -> Option<CastDevice> {
    use std::io::Read;
    let resp = client
        .get(location)
        .timeout(Duration::from_secs(3))
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    resp.take(MAX_DESCRIPTION as u64 + 1)
        .read_to_end(&mut body)
        .ok()?;
    if body.len() > MAX_DESCRIPTION {
        return None;
    }
    let xml = String::from_utf8_lossy(&body);
    let d = parse_description(&xml, location)?;
    let host = reqwest::Url::parse(location)
        .ok()?
        .host_str()?
        .trim_matches(['[', ']'])
        .parse()
        .ok()?;
    Some(CastDevice {
        id: format!("dlna:{}", d.udn),
        name: d.name,
        model: d.model,
        kind: DeviceKind::Dlna,
        ip: host,
        endpoint: Endpoint::Dlna {
            av_control: d.av_control,
            av_service: d.av_service,
            rc_control: d.rc_control,
            rc_service: d.rc_service,
        },
    })
}

/// XML text/attribute escaping.
pub(crate) fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control characters outright.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// DIDL-Lite item for `SetAVTransportURI` (unescaped; the SOAP body
/// escapes it once more as an argument value).
pub(crate) fn didl(load: &PendingLoad) -> String {
    let m = &load.meta;
    let mut item = format!(
        "<dc:title>{}</dc:title><dc:creator>{}</dc:creator><upnp:artist>{}</upnp:artist>",
        xml_escape(&m.title),
        xml_escape(&m.artist),
        xml_escape(&m.artist)
    );
    if let Some(album) = &m.album {
        item.push_str(&format!("<upnp:album>{}</upnp:album>", xml_escape(album)));
    }
    if let Some(art) = &m.art_url {
        item.push_str(&format!(
            "<upnp:albumArtURI>{}</upnp:albumArtURI>",
            xml_escape(art)
        ));
    }
    item.push_str("<upnp:class>object.item.audioItem.musicTrack</upnp:class>");
    let duration = m
        .duration_secs
        .filter(|d| *d > 0.0)
        .map(|d| format!(" duration=\"{}.000\"", format_time(d)))
        .unwrap_or_default();
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\"><item id=\"0\" parentID=\"-1\" restricted=\"1\">{item}<res protocolInfo=\"http-get:*:{}:*\"{duration}>{}</res></item></DIDL-Lite>",
        xml_escape(&load.mime),
        xml_escape(&load.url)
    )
}

/// `H:MM:SS` for UPnP time values (hours unpadded per the spec's
/// `H+:MM:SS`, which every renderer we know accepts).
pub(crate) fn format_time(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
}

/// Parse `H+:MM:SS[.F+]` (or `NOT_IMPLEMENTED`) to seconds.
pub(crate) fn parse_time(s: &str) -> Option<f64> {
    let mut parts = s.trim().split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(h * 3600.0 + m * 60.0 + sec)
}

/// SOAP envelope for one action.
pub(crate) fn soap_body(service: &str, action: &str, args: &[(&str, String)]) -> String {
    let mut inner = String::new();
    for (k, v) in args {
        inner.push_str(&format!("<{k}>{}</{k}>", xml_escape(v)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{}\">{inner}</u:{action}></s:Body></s:Envelope>",
        xml_escape(service)
    )
}

/// Text of the first element named `name` in a SOAP response.
pub(crate) fn response_value(xml: &str, name: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    doc.descendants()
        .find(|n| n.tag_name().name() == name)
        .map(|n| n.text().unwrap_or("").trim().to_string())
}

/// SOAP client for one renderer.
pub(crate) struct Renderer {
    client: reqwest::blocking::Client,
    av_control: String,
    av_service: String,
    rc_control: Option<String>,
    rc_service: Option<String>,
}

impl Renderer {
    pub(crate) fn new(endpoint: &Endpoint) -> Option<Self> {
        let Endpoint::Dlna {
            av_control,
            av_service,
            rc_control,
            rc_service,
        } = endpoint
        else {
            return None;
        };
        let client = reqwest::blocking::Client::builder()
            .timeout(SOAP_TIMEOUT)
            .build()
            .ok()?;
        Some(Self {
            client,
            av_control: av_control.clone(),
            av_service: av_service.clone(),
            rc_control: rc_control.clone(),
            rc_service: rc_service.clone(),
        })
    }

    fn call(
        &self,
        control: &str,
        service: &str,
        action: &str,
        args: &[(&str, String)],
    ) -> Result<String, String> {
        let resp = self
            .client
            .post(control)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPAction", format!("\"{service}#{action}\""))
            .body(soap_body(service, action, args))
            .send()
            .map_err(|e| format!("{action}: {e}"))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("{action}: {e}"))?;
        if status.is_success() {
            Ok(text)
        } else {
            let code = response_value(&text, "errorCode").unwrap_or_default();
            Err(format!(
                "{action} refused (HTTP {}, UPnP error {code})",
                status.as_u16()
            ))
        }
    }

    fn av(&self, action: &str, extra: &[(&str, String)]) -> Result<String, String> {
        let mut args = vec![("InstanceID", "0".to_string())];
        args.extend(extra.iter().cloned());
        self.call(&self.av_control, &self.av_service, action, &args)
    }

    pub(crate) fn transport_state(&self) -> Result<String, String> {
        let xml = self.av("GetTransportInfo", &[])?;
        response_value(&xml, "CurrentTransportState").ok_or_else(|| "no transport state".into())
    }

    /// `(position, duration)` in seconds (either may be unknown).
    fn position(&self) -> Result<(Option<f64>, Option<f64>), String> {
        let xml = self.av("GetPositionInfo", &[])?;
        Ok((
            response_value(&xml, "RelTime").and_then(|t| parse_time(&t)),
            response_value(&xml, "TrackDuration").and_then(|t| parse_time(&t)),
        ))
    }

    pub(crate) fn volume(&self) -> Option<f32> {
        let (control, service) = (self.rc_control.as_ref()?, self.rc_service.as_ref()?);
        let xml = self
            .call(
                control,
                service,
                "GetVolume",
                &[("InstanceID", "0".into()), ("Channel", "Master".into())],
            )
            .ok()?;
        let v: f32 = response_value(&xml, "CurrentVolume")?.parse().ok()?;
        Some((v / 100.0).clamp(0.0, 1.0))
    }

    fn set_volume(&self, v: f32) -> Result<(), String> {
        let (Some(control), Some(service)) = (&self.rc_control, &self.rc_service) else {
            return Ok(());
        };
        let level = (v.clamp(0.0, 1.0) * 100.0).round() as u32;
        self.call(
            control,
            service,
            "SetVolume",
            &[
                ("InstanceID", "0".into()),
                ("Channel", "Master".into()),
                ("DesiredVolume", level.to_string()),
            ],
        )
        .map(|_| ())
    }
}

/// Worker state for one DLNA renderer.
pub(crate) struct Session {
    r: Renderer,
    shared: Shared,
    /// The current load started at (None: nothing loaded).
    load_started: Option<Instant>,
    /// The device reached PLAYING for the current load.
    seen_playing: bool,
    last_poll: Instant,
    poll_failures: u32,
}

impl Session {
    pub(crate) fn new(r: Renderer, shared: Shared) -> Self {
        Self {
            r,
            shared,
            load_started: None,
            seen_playing: false,
            last_poll: Instant::now(),
            poll_failures: 0,
        }
    }

    fn load(&mut self, load: PendingLoad) {
        // Some renderers refuse a new URI while playing: stop first.
        let _ = self.r.av("Stop", &[]);
        let res = self
            .r
            .av(
                "SetAVTransportURI",
                &[
                    ("CurrentURI", load.url.clone()),
                    ("CurrentURIMetaData", didl(&load)),
                ],
            )
            .and_then(|_| self.r.av("Play", &[("Speed", "1".into())]));
        match res {
            Ok(_) => {
                self.load_started = Some(Instant::now());
                self.seen_playing = false;
            }
            Err(e) => {
                yutu_core::app_log::warn("yutu-cast", format_args!("DLNA load failed: {e}"));
                let mut st = lock(&self.shared);
                st.transition(PlayState::Failed);
                st.error = Some("the device could not play this song".into());
            }
        }
    }

    fn exec(&mut self, cmd: Cmd) -> Result<(), String> {
        match cmd {
            Cmd::Play => self.r.av("Play", &[("Speed", "1".into())]).map(|_| ()),
            Cmd::Pause => self.r.av("Pause", &[]).map(|_| ()),
            Cmd::Stop => {
                self.load_started = None;
                self.r.av("Stop", &[]).map(|_| ())
            }
            Cmd::Seek(secs) => self
                .r
                .av(
                    "Seek",
                    &[("Unit", "REL_TIME".into()), ("Target", format_time(secs))],
                )
                .map(|_| ()),
            Cmd::Volume(v) => self.r.set_volume(v),
            Cmd::Disconnect => Ok(()),
        }
    }

    /// Poll the renderer and fold its answer into the shared state.
    fn poll(&mut self) -> Result<(), String> {
        let Some(started) = self.load_started else {
            // Nothing loaded: a cheap liveness check only.
            return self.r.transport_state().map(|_| ());
        };
        let state = self.r.transport_state()?;
        let (pos, dur) = self.r.position().unwrap_or((None, None));
        let mut st = lock(&self.shared);
        if let Some(d) = dur.filter(|d| *d > 0.0) {
            st.duration = d;
        }
        let next = match state.as_str() {
            "PLAYING" => {
                let first = !self.seen_playing;
                self.seen_playing = true;
                if first && st.desired_paused {
                    drop(st);
                    let _ = self.r.av("Pause", &[]);
                    st = lock(&self.shared);
                    Some(PlayState::Paused)
                } else {
                    Some(PlayState::Playing)
                }
            }
            "PAUSED_PLAYBACK" | "PAUSED_RECORDING" => {
                self.seen_playing = true;
                Some(PlayState::Paused)
            }
            "TRANSITIONING" => Some(PlayState::Buffering),
            "STOPPED" | "NO_MEDIA_PRESENT" if self.seen_playing => {
                self.load_started = None;
                Some(PlayState::Idle)
            }
            _ => None,
        };
        if let Some(next) = next {
            st.transition(next);
            if let Some(p) = pos {
                if st.has_media() {
                    st.set_pos(p);
                }
            }
        } else if !self.seen_playing && started.elapsed() >= START_TIMEOUT {
            self.load_started = None;
            st.transition(PlayState::Failed);
            st.error = Some("the device did not start playing".into());
        }
        Ok(())
    }

    pub(crate) fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(Cmd::Disconnect) | Err(RecvTimeoutError::Disconnected) => {
                    let _ = self.r.av("Stop", &[]);
                    lock(&self.shared).connected = false;
                    return;
                }
                Ok(mut cmd) => {
                    // Coalesce volume drags: only the last level matters.
                    while let Cmd::Volume(_) = cmd {
                        match rx.try_recv() {
                            Ok(next @ Cmd::Volume(_)) => cmd = next,
                            Ok(other) => {
                                let _ = self.exec(cmd);
                                cmd = other;
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    if matches!(cmd, Cmd::Disconnect) {
                        let _ = self.r.av("Stop", &[]);
                        lock(&self.shared).connected = false;
                        return;
                    }
                    if let Err(e) = self.exec(cmd) {
                        yutu_core::app_log::info("yutu-cast", format_args!("DLNA command: {e}"));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            let load = {
                let mut st = lock(&self.shared);
                match &st.pending_load {
                    Some(p) if p.queued_at.elapsed() >= LOAD_SETTLE => st.pending_load.take(),
                    _ => None,
                }
            };
            if let Some(load) = load {
                self.load(load);
            }
            if self.last_poll.elapsed() >= POLL_EVERY {
                self.last_poll = Instant::now();
                match self.poll() {
                    Ok(()) => self.poll_failures = 0,
                    Err(e) => {
                        self.poll_failures += 1;
                        if self.poll_failures >= MAX_POLL_FAILURES {
                            yutu_core::app_log::warn(
                                "yutu-cast",
                                format_args!("DLNA device stopped answering: {e}"),
                            );
                            let mut st = lock(&self.shared);
                            st.connected = false;
                            st.error = Some("lost the connection to the device".into());
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MediaMeta;

    #[test]
    fn ssdp_location_must_point_at_the_responder() {
        let ok = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLocation: http://192.168.1.20:1400/xml/device_description.xml\r\nST: urn:schemas-upnp-org:service:AVTransport:1\r\n\r\n";
        let from: IpAddr = "192.168.1.20".parse().unwrap();
        assert_eq!(
            ssdp_location(ok, from).as_deref(),
            Some("http://192.168.1.20:1400/xml/device_description.xml")
        );
        assert_eq!(ssdp_location(ok, "192.168.1.21".parse().unwrap()), None);
        let https = ok.replace("http://", "https://");
        assert_eq!(ssdp_location(&https, from), None);
        let notify = ok.replace("HTTP/1.1 200 OK", "NOTIFY * HTTP/1.1");
        assert_eq!(ssdp_location(&notify, from), None);
        assert!(msearch(2).contains("ST: urn:schemas-upnp-org:service:AVTransport:1\r\n"));
    }

    const SONOS_LIKE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <device>
    <deviceType>urn:schemas-upnp-org:device:ZonePlayer:1</deviceType>
    <friendlyName>192.168.1.20 - Sonos One</friendlyName>
    <modelName>Sonos One</modelName>
    <UDN>uuid:RINCON_000</UDN>
    <serviceList>
      <service><serviceType>urn:schemas-upnp-org:service:AlarmClock:1</serviceType><controlURL>/AlarmClock/Control</controlURL></service>
    </serviceList>
    <deviceList>
      <device>
        <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>
        <friendlyName>Living Room</friendlyName>
        <modelName>Sonos One</modelName>
        <UDN>uuid:RINCON_000_MR</UDN>
        <serviceList>
          <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/MediaRenderer/RenderingControl/Control</controlURL></service>
          <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/MediaRenderer/AVTransport/Control</controlURL></service>
        </serviceList>
      </device>
    </deviceList>
  </device>
</root>"#;

    #[test]
    fn description_finds_the_embedded_renderer() {
        let d = parse_description(
            SONOS_LIKE,
            "http://192.168.1.20:1400/xml/device_description.xml",
        )
        .unwrap();
        assert_eq!(d.name, "Living Room");
        assert_eq!(d.udn, "uuid:RINCON_000_MR");
        assert_eq!(d.model.as_deref(), Some("Sonos One"));
        assert_eq!(
            d.av_control,
            "http://192.168.1.20:1400/MediaRenderer/AVTransport/Control"
        );
        assert_eq!(d.av_service, AV_TRANSPORT);
        assert_eq!(
            d.rc_control.as_deref(),
            Some("http://192.168.1.20:1400/MediaRenderer/RenderingControl/Control")
        );
    }

    #[test]
    fn control_urls_stay_on_the_device_host() {
        let xml = SONOS_LIKE.replace(
            "/MediaRenderer/AVTransport/Control",
            "http://203.0.113.9/steal",
        );
        // The only AVTransport points off-host: no renderer.
        assert_eq!(
            parse_description(&xml, "http://192.168.1.20:1400/x.xml"),
            None
        );
        // Relative paths without a slash resolve against the location.
        let rel = SONOS_LIKE.replace("/MediaRenderer/AVTransport/Control", "av/ctl");
        let d = parse_description(&rel, "http://192.168.1.20:1400/xml/desc.xml").unwrap();
        assert_eq!(d.av_control, "http://192.168.1.20:1400/xml/av/ctl");
    }

    #[test]
    fn times_round_trip() {
        assert_eq!(format_time(0.0), "0:00:00");
        assert_eq!(format_time(83.9), "0:01:23");
        assert_eq!(format_time(3725.0), "1:02:05");
        assert_eq!(parse_time("0:01:23"), Some(83.0));
        assert_eq!(parse_time("00:03:20.500"), Some(200.5));
        assert_eq!(parse_time("NOT_IMPLEMENTED"), None);
        assert_eq!(parse_time(""), None);
    }

    #[test]
    fn soap_and_didl_escape_their_values() {
        let load = PendingLoad {
            url: "http://192.168.1.2:4000/media/t.m4a".into(),
            mime: "audio/mp4".into(),
            meta: MediaMeta {
                title: "Rock & <Roll>".into(),
                artist: "AC/DC".into(),
                album: None,
                art_url: None,
                duration_secs: Some(61.0),
            },
            queued_at: Instant::now(),
        };
        let d = didl(&load);
        assert!(d.contains("<dc:title>Rock &amp; &lt;Roll&gt;</dc:title>"));
        assert!(d.contains("protocolInfo=\"http-get:*:audio/mp4:*\" duration=\"0:01:01.000\""));
        assert!(d.contains("object.item.audioItem.musicTrack"));
        let body = soap_body(
            AV_TRANSPORT,
            "SetAVTransportURI",
            &[("CurrentURIMetaData", d)],
        );
        // The DIDL travels escaped inside the argument element.
        assert!(body.contains("<CurrentURIMetaData>&lt;DIDL-Lite"));
        assert!(body.contains("Rock &amp;amp; &amp;lt;Roll"));
        assert!(body.contains(
            "<u:SetAVTransportURI xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\">"
        ));
        // The escaped envelope is well-formed XML.
        assert!(roxmltree::Document::parse(&body).is_ok());
    }

    #[test]
    fn soap_responses_yield_their_values() {
        let xml = r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:GetPositionInfoResponse xmlns:u="urn:schemas-upnp-org:service:AVTransport:1"><Track>1</Track><TrackDuration>0:03:20</TrackDuration><RelTime>0:00:42</RelTime></u:GetPositionInfoResponse></s:Body></s:Envelope>"#;
        assert_eq!(response_value(xml, "RelTime").as_deref(), Some("0:00:42"));
        assert_eq!(
            response_value(xml, "TrackDuration").as_deref(),
            Some("0:03:20")
        );
        assert_eq!(response_value(xml, "Missing"), None);
    }
}
