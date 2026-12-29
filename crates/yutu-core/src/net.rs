//! Is there an internet connection? One process-wide answer, plus the
//! HTTP client builder every request goes through: while offline, a
//! request fails at once without looking a name up or opening a socket.
//!
//! The app decides (see `set_offline`): no network route means offline
//! right away, and a route that leads nowhere (router up, line down) is
//! found by [`probe`] after a failed name lookup or stream.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};

/// What every blocked request fails with.
pub const OFFLINE_ERROR: &str = "no internet connection";

static OFFLINE: AtomicBool = AtomicBool::new(false);
static SUSPECT: AtomicBool = AtomicBool::new(false);

pub fn is_offline() -> bool {
    OFFLINE.load(Ordering::Relaxed)
}

pub fn set_offline(offline: bool) {
    OFFLINE.store(offline, Ordering::Relaxed);
}

/// Something failed the way a dead connection fails: worth a [`probe`].
pub fn suspect() {
    SUSPECT.store(true, Ordering::Relaxed);
}

/// Take the mark [`suspect`] left.
pub fn take_suspect() -> bool {
    SUSPECT.swap(false, Ordering::Relaxed)
}

/// `Err` while offline, for callers that would start a process or a
/// request of their own.
pub fn check() -> Result<(), String> {
    if is_offline() {
        Err(OFFLINE_ERROR.to_string())
    } else {
        Ok(())
    }
}

/// Whether the system has a way out to the internet. Connecting a UDP
/// socket only picks the route: no packet is sent.
pub fn has_route() -> bool {
    let from = |bind: IpAddr, to: IpAddr| {
        let socket = UdpSocket::bind(SocketAddr::new(bind, 0)).ok()?;
        socket.connect(SocketAddr::new(to, 443)).ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    // Any public address works; these are never contacted.
    let v4 = from(
        Ipv4Addr::UNSPECIFIED.into(),
        Ipv4Addr::new(8, 8, 8, 8).into(),
    );
    let v6 = from(
        Ipv6Addr::UNSPECIFIED.into(),
        Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888).into(),
    );
    v4.is_some_and(is_outbound) || v6.is_some_and(is_outbound)
}

/// A local address that can reach the internet. macOS keeps default
/// IPv6 routes on its tunnel interfaces with Wi-Fi off, so link-local
/// and unique-local addresses do not count.
fn is_outbound(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => !(ip.is_unspecified() || ip.is_loopback() || ip.is_link_local()),
        IpAddr::V6(ip) => {
            let head = ip.segments()[0];
            !(ip.is_unspecified()
                || ip.is_loopback()
                || head & 0xffc0 == 0xfe80
                || head & 0xfe00 == 0xfc00)
        }
    }
}

/// Requests go through a proxy, so a direct [`probe`] says nothing.
pub fn behind_proxy() -> bool {
    ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}

#[cfg(feature = "http")]
mod http {
    use super::*;
    use reqwest::dns::{Addrs, Name, Resolve, Resolving};

    /// Builder for every HTTP client of the app: requests fail with
    /// [`OFFLINE_ERROR`] while offline instead of reaching the network.
    pub fn client_builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder().dns_resolver(OnlineOnly)
    }

    /// A plain [`client_builder`] client, for when a tuned one fails to
    /// build.
    pub fn plain_client() -> reqwest::Client {
        client_builder().build().unwrap_or_default()
    }

    struct OnlineOnly;

    impl Resolve for OnlineOnly {
        fn resolve(&self, name: Name) -> Resolving {
            let offline = is_offline();
            Box::pin(async move {
                let found = lookup(name.as_str(), offline).await;
                if found.is_err() && !offline {
                    suspect();
                }
                Ok(Box::new(found?.into_iter()) as Addrs)
            })
        }
    }

    pub(super) async fn lookup(host: &str, offline: bool) -> std::io::Result<Vec<SocketAddr>> {
        if offline {
            return Err(std::io::Error::other(OFFLINE_ERROR));
        }
        Ok(tokio::net::lookup_host((host, 0)).await?.collect())
    }

    /// Whether YouTube answers: a connection opened and dropped, no
    /// request sent.
    pub async fn probe() -> bool {
        const WAIT: std::time::Duration = std::time::Duration::from_secs(5);
        let reach = |host: &'static str| async move {
            matches!(
                tokio::time::timeout(WAIT, tokio::net::TcpStream::connect((host, 443))).await,
                Ok(Ok(_))
            )
        };
        let (music, video) = tokio::join!(reach("music.youtube.com"), reach("www.youtube.com"));
        music || video
    }
}
#[cfg(feature = "http")]
pub use http::{client_builder, plain_client, probe};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_facing_addresses_count_as_a_way_out() {
        for (ip, out) in [
            ("192.168.1.20", true),
            ("10.0.0.4", true),
            ("0.0.0.0", false),
            ("127.0.0.1", false),
            ("169.254.10.2", false),
            ("2800:e2:1::5", true),
            ("::", false),
            ("::1", false),
            ("fe80::1", false),
            ("fd00::1", false),
        ] {
            assert_eq!(is_outbound(ip.parse().unwrap()), out, "{ip}");
        }
    }

    #[cfg(feature = "http")]
    #[tokio::test]
    async fn names_are_not_looked_up_while_offline() {
        let err = http::lookup("localhost", true).await.unwrap_err();
        assert_eq!(err.to_string(), OFFLINE_ERROR);
        assert!(!http::lookup("localhost", false).await.unwrap().is_empty());
    }

    /// Live: with a connection both say yes, without one
    /// (`unshare -rn <test binary>`) both say no.
    #[cfg(feature = "http")]
    #[tokio::test]
    #[ignore]
    async fn the_route_and_the_probe_agree_live() {
        let route = has_route();
        eprintln!("route: {route}");
        assert_eq!(probe().await, route);
    }

    /// Every client comes from [`client_builder`]: one built on its own
    /// would keep sending requests while offline. (`yutu-cast` talks to
    /// devices on the local network, so it is not covered.)
    #[test]
    fn every_http_client_uses_the_shared_builder() {
        fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    rust_files(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        for dir in ["yutu-core/src", "yutu-player/src", "yutu-ui/src"] {
            rust_files(&root.join(dir), &mut files);
        }
        assert!(files.len() > 50);
        for file in files {
            if file.ends_with("yutu-core/src/net.rs") {
                continue;
            }
            let src = std::fs::read_to_string(&file).unwrap();
            let app = src.split("mod tests {").next().unwrap();
            for own in ["reqwest::Client::new()", "reqwest::Client::builder()"] {
                assert!(!app.contains(own), "{} uses {own}", file.display());
            }
        }
    }
}
