//! LAN device discovery: mDNS for Google Cast, SSDP for DLNA, run in
//! parallel and merged.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crate::{dlna, CastDevice, DeviceKind, Endpoint};

const GOOGLECAST_SERVICE: &str = "_googlecast._tcp.local.";

/// Scan the LAN for `timeout` and return every device found, sorted by
/// name. Blocking (run it off the UI thread). Never fails: a protocol
/// that cannot run (no multicast, firewall) just finds nothing.
pub fn discover(timeout: Duration) -> Vec<CastDevice> {
    let cast = std::thread::spawn(move || discover_googlecast(timeout));
    let dlna = std::thread::spawn(move || discover_dlna(timeout));
    let cast = cast.join().unwrap_or_default();
    let dlna = dlna.join().unwrap_or_default();
    merge(cast, dlna)
}

/// Cast first; a DLNA entry on a Cast device's address is the same box
/// (Android TVs expose both) and Cast is the better protocol.
pub(crate) fn merge(cast: Vec<CastDevice>, dlna: Vec<CastDevice>) -> Vec<CastDevice> {
    let cast_ips: HashSet<IpAddr> = cast.iter().map(|d| d.ip).collect();
    let mut seen = HashSet::new();
    let mut all: Vec<CastDevice> = cast
        .into_iter()
        .chain(dlna.into_iter().filter(|d| !cast_ips.contains(&d.ip)))
        .filter(|d| seen.insert(d.id.clone()))
        .collect();
    all.sort_by_key(|d| d.name.to_lowercase());
    all
}

fn discover_googlecast(timeout: Duration) -> Vec<CastDevice> {
    let mut found = Vec::new();
    let Ok(daemon) = mdns_sd::ServiceDaemon::new() else {
        return found;
    };
    let Ok(events) = daemon.browse(GOOGLECAST_SERVICE) else {
        let _ = daemon.shutdown();
        return found;
    };
    let deadline = Instant::now() + timeout;
    while let Ok(event) = events.recv_deadline(deadline) {
        if let mdns_sd::ServiceEvent::ServiceResolved(info) = event {
            let mut ips: Vec<IpAddr> = info.addresses.iter().map(|a| a.to_ip_addr()).collect();
            // IPv4 first: the relay binds where the device can reach it.
            ips.sort_by_key(|ip| !ip.is_ipv4());
            let Some(ip) = ips.into_iter().next() else {
                continue;
            };
            let txt = |k: &str| {
                info.txt_properties
                    .get_property_val_str(k)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
            };
            let id = txt("id").unwrap_or_else(|| info.fullname.clone());
            let name =
                txt("fn").unwrap_or_else(|| mdns_sd::instance_name_unescaped(&info.fullname));
            found.push(CastDevice {
                id: format!("cast:{id}"),
                name,
                model: txt("md"),
                kind: DeviceKind::GoogleCast,
                ip,
                endpoint: Endpoint::GoogleCast {
                    addr: SocketAddr::new(ip, info.port),
                },
            });
        }
    }
    let _ = daemon.stop_browse(GOOGLECAST_SERVICE);
    let _ = daemon.shutdown();
    found
}

fn discover_dlna(timeout: Duration) -> Vec<CastDevice> {
    // Leave a second of the budget for fetching descriptions.
    let search_for = timeout
        .saturating_sub(Duration::from_secs(1))
        .max(Duration::from_millis(500));
    let locations = dlna::search(search_for);
    let Ok(client) = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .build()
    else {
        return Vec::new();
    };
    let handles: Vec<_> = locations
        .into_iter()
        .take(32)
        .map(|loc| {
            let client = client.clone();
            std::thread::spawn(move || dlna::describe(&client, &loc))
        })
        .collect();
    handles
        .into_iter()
        .filter_map(|h| h.join().ok().flatten())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str, ip: &str, kind: DeviceKind) -> CastDevice {
        let ip: IpAddr = ip.parse().unwrap();
        CastDevice {
            id: id.into(),
            name: name.into(),
            model: None,
            kind,
            ip,
            endpoint: Endpoint::GoogleCast {
                addr: SocketAddr::new(ip, 8009),
            },
        }
    }

    #[test]
    fn merge_prefers_cast_and_sorts_by_name() {
        let cast = vec![dev("cast:a", "kitchen", "10.0.0.5", DeviceKind::GoogleCast)];
        let dlna = vec![
            dev("dlna:tv", "TV (DLNA)", "10.0.0.5", DeviceKind::Dlna),
            dev("dlna:sonos", "Living Room", "10.0.0.9", DeviceKind::Dlna),
            dev("dlna:sonos", "Living Room", "10.0.0.9", DeviceKind::Dlna),
        ];
        let all = merge(cast, dlna);
        let names: Vec<_> = all.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["kitchen", "Living Room"]);
        assert_eq!(all[0].kind, DeviceKind::GoogleCast);
    }
}
