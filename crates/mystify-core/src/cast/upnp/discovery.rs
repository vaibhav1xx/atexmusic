//! DLNA / UPnP MediaRenderer and Sonos speaker discovery.
//!
//! Combines three signals (mirroring Lokal Desktop):
//! 1. Active SSDP `M-SEARCH` for `MediaRenderer:1` and `ZonePlayer:1`
//! 2. Passive multicast SSDP `NOTIFY` listener on `239.255.255.250:1900` (best-effort)
//! 3. `_sonos._tcp.local.` mDNS browsing via `mdns-sd`

use super::soap::{describe, http_client, UpnpDevice};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FAILED_PROBE_RETRY: Duration = Duration::from_secs(15);

const SSDP_ADDR: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
const SONOS_MDNS: &str = "_sonos._tcp.local.";
const SEARCH_TARGETS: [&str; 2] = [
    "urn:schemas-upnp-org:device:MediaRenderer:1",
    "urn:schemas-upnp-org:device:ZonePlayer:1",
];

fn extract_location(packet: &str) -> Option<String> {
    for line in packet.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        if k.trim().eq_ignore_ascii_case("location") {
            let val = v.trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn is_relevant_notify(packet: &str) -> bool {
    let mut is_alive = true;
    let mut relevant_nt = false;
    for line in packet.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let k = k.trim();
        let v = v.trim();
        if k.eq_ignore_ascii_case("nts") && v.to_ascii_lowercase().contains("byebye") {
            is_alive = false;
        }
        if k.eq_ignore_ascii_case("nt")
            && (v.contains("MediaRenderer") || v.contains("ZonePlayer") || v.contains("AVTransport"))
        {
            relevant_nt = true;
        }
    }
    is_alive && relevant_nt
}

/// Continuously discovers UPnP/DLNA and Sonos devices until `stop` is set, calling
/// `on_change` whenever the sorted device list changes.
pub fn search(
    stop: &AtomicBool,
    before: Vec<UpnpDevice>,
    mut on_change: impl FnMut(Vec<UpnpDevice>),
) {
    let locations: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let push_location = |list: &Arc<Mutex<Vec<String>>>, loc: String| {
        if let Ok(mut guard) = list.lock() {
            if !guard.contains(&loc) {
                guard.push(loc);
            }
        }
    };

    // 1. Active SSDP M-SEARCH thread.
    let ssdp_locs = locations.clone();
    let ssdp_stop = Arc::new(AtomicBool::new(false));
    let ssdp_stop_bg = ssdp_stop.clone();
    let ssdp_thread = std::thread::spawn(move || {
        let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return };
        let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
        let send_queries = |s: &UdpSocket| {
            for st in SEARCH_TARGETS {
                let msg = format!(
                    "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n"
                );
                let _ = s.send_to(msg.as_bytes(), SSDP_ADDR);
            }
        };
        send_queries(&sock);
        let mut last_query = Instant::now();
        let mut buf = [0u8; 4096];
        while !ssdp_stop_bg.load(Ordering::Relaxed) {
            if last_query.elapsed() >= Duration::from_secs(4) {
                send_queries(&sock);
                last_query = Instant::now();
            }
            if let Ok((n, _)) = sock.recv_from(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some(loc) = extract_location(&text) {
                    push_location(&ssdp_locs, loc);
                }
            }
        }
    });

    // 2. Passive SSDP NOTIFY multicast listener (best-effort; port 1900 may be busy).
    let notify_locs = locations.clone();
    let notify_stop = ssdp_stop.clone();
    let notify_thread = std::thread::spawn(move || {
        let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 1900)) else { return };
        if sock.join_multicast_v4(&Ipv4Addr::new(239, 255, 255, 250), &Ipv4Addr::UNSPECIFIED).is_err() {
            return;
        }
        let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
        let mut buf = [0u8; 4096];
        while !notify_stop.load(Ordering::Relaxed) {
            if let Ok((n, _)) = sock.recv_from(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]);
                if text.starts_with("NOTIFY") && is_relevant_notify(&text) {
                    if let Some(loc) = extract_location(&text) {
                        push_location(&notify_locs, loc);
                    }
                }
            }
        }
    });

    // 3. Sonos mDNS browse (`_sonos._tcp.local.`).
    let daemon = ServiceDaemon::new().ok();
    let mdns_rx = daemon.as_ref().and_then(|d| d.browse(SONOS_MDNS).ok());

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok();
    let client = http_client();

    // Maps location URL -> `None` when confirmed described, or `Some(failed_at)` to retry later.
    let mut probed: HashMap<String, Option<Instant>> = HashMap::new();
    let mut found: BTreeMap<String, UpnpDevice> = BTreeMap::new();
    for dev in before {
        found.insert(dev.id.clone(), dev);
    }
    let mut last_emitted: Vec<UpnpDevice> = found.values().cloned().collect();

    while !stop.load(Ordering::Relaxed) {
        if let Some(rx) = &mdns_rx {
            while let Ok(ev) = rx.try_recv() {
                if let ServiceEvent::ServiceResolved(info) = ev {
                    if let Some(loc) = info.get_property_val_str("location") {
                        push_location(&locations, loc.to_string());
                    } else if let Some(ip) = info
                        .get_addresses()
                        .iter()
                        .find_map(|a| match a.to_ip_addr() {
                            std::net::IpAddr::V4(v4) => Some(v4),
                            _ => None,
                        })
                    {
                        push_location(
                            &locations,
                            format!("http://{ip}:1400/xml/device_description.xml"),
                        );
                    }
                }
            }
        }

        let now = Instant::now();
        let pending: Vec<String> = {
            let mut guard = locations.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .drain(..)
                .filter(|loc| match probed.get(loc) {
                    None => true,
                    Some(None) => false,
                    Some(Some(failed_at)) => now.duration_since(*failed_at) >= FAILED_PROBE_RETRY,
                })
                .collect()
        };

        if let Some(rt) = &rt {
            for loc in pending {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                match rt.block_on(describe(&client, &loc)) {
                    Ok(Some(dev)) => {
                        probed.insert(loc, None);
                        found.insert(dev.id.clone(), dev);
                    }
                    Ok(None) => {
                        // Valid XML that isn't a MediaRenderer; don't re-probe it repeatedly.
                        probed.insert(loc, None);
                    }
                    Err(_) => {
                        probed.insert(loc, Some(Instant::now()));
                    }
                }
            }
        }

        let mut list: Vec<UpnpDevice> = found.values().cloned().collect();
        list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        if list != last_emitted {
            last_emitted = list.clone();
            on_change(list);
        }

        std::thread::sleep(Duration::from_millis(150));
    }

    ssdp_stop.store(true, Ordering::Relaxed);
    let _ = ssdp_thread.join();
    let _ = notify_thread.join();
    if let Some(d) = daemon {
        let _ = d.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::upnp::soap::resolve_coordinator;

    /// Live probe against your LAN Sonos / DLNA speakers.
    #[test]
    #[ignore = "requires local network speakers"]
    fn live_discover_upnp_and_sonos() {
        let stop = AtomicBool::new(false);
        let mut latest = Vec::new();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_secs(5));
                stop.store(true, Ordering::Relaxed);
            });
            search(&stop, Vec::new(), |list| {
                latest = list;
            });
        });
        println!("Found {} UPnP/Sonos device(s):", latest.len());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = http_client();
        for dev in &latest {
            let coord = rt.block_on(resolve_coordinator(&client, dev)).ok();
            let coord_note = coord
                .as_ref()
                .map(|c| format!("coordinator={} ({}), rooms={}", c.host, c.name, c.group_members))
                .unwrap_or_else(|| "coordinator=self".into());
            println!(
                "  - {} [{}] {} (sonos={}) -> {}",
                dev.name, dev.model, dev.host, dev.sonos, coord_note
            );
        }
        assert!(!latest.is_empty(), "expected at least one UPnP/Sonos speaker on LAN");
    }
}
