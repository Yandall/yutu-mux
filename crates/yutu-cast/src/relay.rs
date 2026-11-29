//! Local HTTP relay that serves the current song to a cast device.
//!
//! Speakers fetch media by URL themselves. Handing them the YouTube
//! stream URL directly is fragile (it is minted for this computer's
//! address and client, and expires), so the device gets a URL on this
//! relay instead, and the relay fetches upstream for it (forwarding
//! `Range`, so device-side seeking works) or serves fetched bytes.
//!
//! Rules: binds only to the LAN address that routes to the device
//! (never 0.0.0.0), serves exactly one random 128-bit token at a time
//! (the previous song's link is dead the moment a new one is
//! published), GET/HEAD only, bounded request heads and connection
//! count.

use std::io::{self, BufWriter, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Longest request head we read (devices send a few short headers).
const MAX_HEAD: usize = 8 * 1024;
/// Concurrent device connections served (Chromecast opens a couple
/// of range requests; anything past this is refused).
const MAX_CONNECTIONS: usize = 16;
/// The video edge refuses a freshly minted URL for a second or two
/// (see `yutu_core::ytdlp::PREFERRED_PLAYER_CLIENT`): retry 403s.
const UPSTREAM_403_RETRIES: usize = 4;
const UPSTREAM_403_DELAY: Duration = Duration::from_millis(800);

#[derive(Clone, Debug)]
pub(crate) enum Source {
    Url(String),
    Bytes(Arc<Vec<u8>>),
}

#[derive(Debug)]
struct Current {
    token: String,
    source: Source,
    mime: String,
}

#[derive(Debug, Default)]
struct Inner {
    current: Mutex<Option<Current>>,
    stop: AtomicBool,
    connections: AtomicUsize,
}

/// Running relay. Dropping it stops the accept loop.
#[derive(Debug)]
pub(crate) struct Relay {
    inner: Arc<Inner>,
    addr: SocketAddr,
}

impl Relay {
    /// Bind on `local_ip` (port chosen by the OS) and start serving.
    pub(crate) fn start(local_ip: IpAddr) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::new(local_ip, 0))?;
        let addr = listener.local_addr()?;
        let inner = Arc::new(Inner::default());
        let accept_inner = inner.clone();
        std::thread::Builder::new()
            .name("yutu-cast-relay".into())
            .spawn(move || accept_loop(listener, accept_inner))?;
        Ok(Self { inner, addr })
    }

    /// Serve `source` under a fresh token; returns the device URL.
    pub(crate) fn publish(&self, source: Source, mime: &str) -> String {
        let token = random_token();
        let url = format!(
            "http://{}/media/{token}.{}",
            host_port(self.addr),
            extension_for(mime)
        );
        *self.inner.current.lock().unwrap_or_else(|e| e.into_inner()) = Some(Current {
            token,
            source,
            mime: mime.to_string(),
        });
        url
    }

    /// Stop serving anything (the device link goes dead).
    pub(crate) fn clear(&self) {
        *self.inner.current.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.clear();
        // Wake the blocking accept so the thread sees the stop flag.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
    }
}

fn host_port(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V4(a) => a.to_string(),
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
    }
}

fn random_token() -> String {
    let mut buf = [0u8; 16];
    if getrandom::fill(&mut buf).is_err() {
        // No OS randomness (should never happen): fall back to a
        // keyed hash of the clock, still unguessable off-host.
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        buf[..8].copy_from_slice(&h.finish().to_le_bytes());
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// File extension for the device URL (some DLNA renderers pick a
/// decoder from it).
pub(crate) fn extension_for(mime: &str) -> &'static str {
    match mime {
        "audio/webm" => "webm",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        _ => "m4a",
    }
}

/// MIME type of a YouTube stream URL (`mime=` query parameter), else
/// AAC-in-MP4 (what the resolver prefers).
pub(crate) fn mime_from_url(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "mime")
                .map(|(_, v)| v.into_owned())
        })
        .filter(|m| m.starts_with("audio/"))
        .unwrap_or_else(|| "audio/mp4".to_string())
}

/// MIME type sniffed from fetched bytes.
pub(crate) fn mime_from_bytes(bytes: &[u8]) -> String {
    let mime = if bytes.len() >= 8 && &bytes[4..8] == b"ftyp" {
        "audio/mp4"
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        "audio/webm"
    } else if bytes.starts_with(b"ID3") || bytes.starts_with(&[0xFF, 0xFB]) {
        "audio/mpeg"
    } else if bytes.starts_with(b"OggS") {
        "audio/ogg"
    } else {
        "audio/mp4"
    };
    mime.to_string()
}

fn accept_loop(listener: TcpListener, inner: Arc<Inner>) {
    // The upstream client lives on relay threads only: a blocking
    // reqwest client must never be dropped on an async runtime thread.
    let client = match reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            yutu_core::app_log::warn("yutu-cast", format_args!("relay client failed: {e}"));
            return;
        }
    };
    for conn in listener.incoming() {
        if inner.stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(conn) = conn else { continue };
        if inner.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            inner.connections.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let inner = inner.clone();
        let client = client.clone();
        let spawned = std::thread::Builder::new()
            .name("yutu-cast-relay-conn".into())
            .spawn({
                let inner = inner.clone();
                move || {
                    if let Err(e) = handle(conn, &inner, &client) {
                        // Devices hang up mid-body all the time (seeks,
                        // track changes): debug noise, not an error.
                        if e.kind() != io::ErrorKind::BrokenPipe
                            && e.kind() != io::ErrorKind::ConnectionReset
                        {
                            yutu_core::app_log::info(
                                "yutu-cast",
                                format_args!("relay connection ended: {e}"),
                            );
                        }
                    }
                    inner.connections.fetch_sub(1, Ordering::SeqCst);
                }
            });
        if spawned.is_err() {
            inner.connections.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub range: Option<String>,
}

/// Parse a request head (bytes up to and including the blank line).
pub(crate) fn parse_request(head: &[u8]) -> Option<Request> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let mut range = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range = Some(v.trim().to_string());
            }
        }
    }
    Some(Request {
        method,
        path,
        range,
    })
}

/// Resolve a `Range: bytes=...` header against `total` bytes into an
/// inclusive `(start, end)`. `None` = unsatisfiable. Only the first
/// range of a multi-range request is honored (devices never send more).
pub(crate) fn parse_range(header: &str, total: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let spec = spec.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if total == 0 {
        return None;
    }
    if a.is_empty() {
        let suffix: u64 = b.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        return Some((total.saturating_sub(suffix), total - 1));
    }
    let start: u64 = a.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if b.is_empty() {
        total - 1
    } else {
        b.parse::<u64>().ok()?.min(total - 1)
    };
    (start <= end).then_some((start, end))
}

fn read_head(conn: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(512);
    let mut buf = [0u8; 1024];
    loop {
        let n = conn.read(&mut buf)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        head.extend_from_slice(&buf[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            head.truncate(end + 4);
            return Ok(head);
        }
        if head.len() > MAX_HEAD {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "head too long"));
        }
    }
}

/// DLNA renderers want these on media responses (streaming transfer,
/// byte seek supported); every other client ignores them.
const DLNA_HEADERS: &str = "transferMode.dlna.org: Streaming\r\ncontentFeatures.dlna.org: DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000\r\n";

fn write_status(conn: &mut TcpStream, code: u16, reason: &str) -> io::Result<()> {
    write!(
        conn,
        "HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

fn handle(
    mut conn: TcpStream,
    inner: &Inner,
    client: &reqwest::blocking::Client,
) -> io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(10)))?;
    conn.set_write_timeout(Some(Duration::from_secs(30)))?;
    let head = read_head(&mut conn)?;
    let Some(req) = parse_request(&head) else {
        return write_status(&mut conn, 400, "Bad Request");
    };
    let head_only = match req.method.as_str() {
        "GET" => false,
        "HEAD" => true,
        _ => return write_status(&mut conn, 405, "Method Not Allowed"),
    };
    let (source, mime) = {
        let guard = inner.current.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(cur) if path_matches(&req.path, &cur.token) => {
                (cur.source.clone(), cur.mime.clone())
            }
            _ => {
                drop(guard);
                return write_status(&mut conn, 404, "Not Found");
            }
        }
    };
    match source {
        Source::Bytes(bytes) => {
            serve_bytes(&mut conn, &bytes, &mime, req.range.as_deref(), head_only)
        }
        Source::Url(url) => serve_upstream(
            &mut conn,
            client,
            &url,
            &mime,
            req.range.as_deref(),
            head_only,
        ),
    }
}

/// `/media/<token>.<ext>` (any extension, query ignored).
fn path_matches(path: &str, token: &str) -> bool {
    let path = path.split('?').next().unwrap_or("");
    path.strip_prefix("/media/")
        .map(|rest| rest.split('.').next() == Some(token))
        .unwrap_or(false)
}

fn serve_bytes(
    conn: &mut TcpStream,
    bytes: &[u8],
    mime: &str,
    range: Option<&str>,
    head_only: bool,
) -> io::Result<()> {
    let total = bytes.len() as u64;
    let (status, start, end) = match range {
        Some(r) => match parse_range(r, total) {
            Some((s, e)) => ("206 Partial Content", s, e),
            None => {
                return write!(
                    conn,
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        },
        None => ("200 OK", 0, total.saturating_sub(1)),
    };
    let len = if total == 0 { 0 } else { end - start + 1 };
    let mut out = BufWriter::new(conn);
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\n"
    )?;
    if status.starts_with("206") {
        write!(out, "Content-Range: bytes {start}-{end}/{total}\r\n")?;
    }
    write!(
        out,
        "{DLNA_HEADERS}Access-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
    )?;
    if !head_only && len > 0 {
        out.write_all(&bytes[start as usize..=end as usize])?;
    }
    out.flush()
}

/// Total length from `Content-Range: bytes a-b/TOTAL`.
pub(crate) fn content_range_total(value: &str) -> Option<u64> {
    value.rsplit('/').next()?.trim().parse().ok()
}

fn serve_upstream(
    conn: &mut TcpStream,
    client: &reqwest::blocking::Client,
    url: &str,
    mime: &str,
    range: Option<&str>,
    head_only: bool,
) -> io::Result<()> {
    use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
    // HEAD is answered from a 1-byte ranged GET: it yields the total
    // length on every edge, which a HEAD upstream may not.
    let upstream_range = if head_only {
        Some("bytes=0-0".to_string())
    } else {
        range.map(str::to_string)
    };
    let mut attempt = 0;
    let resp = loop {
        let mut req = client.get(url);
        if let Some(r) = &upstream_range {
            req = req.header(RANGE, r);
        }
        match req.send() {
            Ok(r) if r.status().as_u16() == 403 && attempt < UPSTREAM_403_RETRIES => {
                attempt += 1;
                std::thread::sleep(UPSTREAM_403_DELAY);
            }
            Ok(r) => break r,
            Err(e) => {
                yutu_core::app_log::warn("yutu-cast", format_args!("relay upstream failed: {e}"));
                return write_status(conn, 502, "Bad Gateway");
            }
        }
    };
    let code = resp.status().as_u16();
    if code == 416 {
        let cr = header_str(&resp, CONTENT_RANGE).unwrap_or_else(|| "bytes */0".into());
        return write!(
            conn,
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: {cr}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
    }
    if code != 200 && code != 206 {
        yutu_core::app_log::warn(
            "yutu-cast",
            format_args!("relay upstream answered HTTP {code}"),
        );
        return write_status(conn, 502, "Bad Gateway");
    }
    let length = header_str(&resp, CONTENT_LENGTH);
    let content_range = header_str(&resp, CONTENT_RANGE);
    let mut out = BufWriter::new(&mut *conn);
    if head_only {
        let total = content_range
            .as_deref()
            .and_then(content_range_total)
            .or_else(|| length.as_deref().and_then(|l| l.parse().ok()));
        write!(
            out,
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\n"
        )?;
        if let Some(total) = total {
            write!(out, "Content-Length: {total}\r\n")?;
        }
        write!(
            out,
            "{DLNA_HEADERS}Access-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
        )?;
        return out.flush();
    }
    let status = if code == 206 {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\n"
    )?;
    if let Some(l) = &length {
        write!(out, "Content-Length: {l}\r\n")?;
    }
    if let Some(cr) = &content_range {
        write!(out, "Content-Range: {cr}\r\n")?;
    }
    write!(
        out,
        "{DLNA_HEADERS}Access-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
    )?;
    out.flush()?;
    let mut resp = resp;
    io::copy(&mut resp, &mut out)?;
    out.flush()
}

fn header_str(
    resp: &reqwest::blocking::Response,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn ranges_resolve_like_rfc_7233() {
        assert_eq!(parse_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(parse_range("bytes=90-500", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=-500", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("bytes=20-10", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
        assert_eq!(parse_range("bytes=0-", 0), None);
        assert_eq!(parse_range("bytes=5-9, 20-30", 100), Some((5, 9)));
    }

    #[test]
    fn request_head_parses_method_path_and_range() {
        let head = b"GET /media/abc.m4a HTTP/1.1\r\nHost: x\r\nrange: bytes=5-\r\n\r\n";
        assert_eq!(
            parse_request(head),
            Some(Request {
                method: "GET".into(),
                path: "/media/abc.m4a".into(),
                range: Some("bytes=5-".into()),
            })
        );
        assert!(path_matches("/media/abc.m4a?x=1", "abc"));
        assert!(!path_matches("/media/abcd.m4a", "abc"));
        assert!(!path_matches("/other/abc.m4a", "abc"));
    }

    #[test]
    fn mime_comes_from_the_stream_url_or_the_bytes() {
        assert_eq!(
            mime_from_url(
                "https://rr1.googlevideo.com/videoplayback?itag=251&mime=audio%2Fwebm&x=1"
            ),
            "audio/webm"
        );
        assert_eq!(mime_from_url("https://example.com/a"), "audio/mp4");
        assert_eq!(mime_from_url("https://x/v?mime=video%2Fmp4"), "audio/mp4");
        assert_eq!(mime_from_bytes(b"\0\0\0\x20ftypM4A "), "audio/mp4");
        assert_eq!(mime_from_bytes(&[0x1A, 0x45, 0xDF, 0xA3, 0]), "audio/webm");
        assert_eq!(extension_for("audio/webm"), "webm");
        assert_eq!(extension_for("audio/mp4"), "m4a");
        assert_eq!(content_range_total("bytes 0-0/12345"), Some(12345));
    }

    fn get(addr: SocketAddr, path: &str, extra: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n").unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn relay_serves_only_the_current_token_with_ranges() {
        let relay = Relay::start(IpAddr::V4(Ipv4Addr::LOCALHOST)).unwrap();
        let bytes: Vec<u8> = (0..=255u8).collect();
        let url = relay.publish(Source::Bytes(Arc::new(bytes)), "audio/mp4");
        let path = url
            .split_once(&relay.addr.to_string())
            .unwrap()
            .1
            .to_string();
        assert!(path.ends_with(".m4a"));

        let full = get(relay.addr, &path, "");
        assert!(full.starts_with("HTTP/1.1 200 OK"), "{full}");
        assert!(full.contains("Content-Length: 256"));

        let part = get(relay.addr, &path, "Range: bytes=250-\r\n");
        assert!(part.starts_with("HTTP/1.1 206"), "{part}");
        assert!(part.contains("Content-Range: bytes 250-255/256"));
        assert!(part.contains("Content-Length: 6"));

        let bad = get(relay.addr, &path, "Range: bytes=900-\r\n");
        assert!(bad.starts_with("HTTP/1.1 416"), "{bad}");

        // A new publish kills the old link.
        let url2 = relay.publish(Source::Bytes(Arc::new(vec![1, 2, 3])), "audio/mp4");
        assert_ne!(url, url2);
        assert!(get(relay.addr, &path, "").starts_with("HTTP/1.1 404"));
        relay.clear();
        let path2 = url2
            .split_once(&relay.addr.to_string())
            .unwrap()
            .1
            .to_string();
        assert!(get(relay.addr, &path2, "").starts_with("HTTP/1.1 404"));
    }
}
