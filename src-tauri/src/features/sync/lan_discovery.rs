//! LAN UDP device discovery (port 45889) & multi-NIC IPv4 filtering.
//!
//! Broadcasts a compact JSON beacon without the pairing PIN every 1.5 s while
//! hosting; removes stale peers after 5 s of silence while listening.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio_util::sync::CancellationToken;

pub const LAN_DISCOVERY_PORT: u16 = 45889;
pub const LAN_BEACON_APP_ID: &str = "mimir_lan_sync";
const BEACON_INTERVAL: Duration = Duration::from_millis(1500);
const PEER_TTL_MS: i64 = 5_000;

const VIRTUAL_ADAPTER_KEYWORDS: &[&str] = &[
    "vethernet",
    "wsl",
    "hyper-v",
    "clash",
    "meta",
    "tailscale",
    "zerotier",
    "bluetooth",
    "loopback",
    "teredo",
    "vmware",
    "virtualbox",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanBeacon {
    pub app: String,
    pub schema_version: u32,
    pub device_id: String,
    pub device_name: String,
    pub http_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredDevice {
    pub ip: String,
    pub http_port: u16,
    pub device_id: String,
    pub device_name: String,
    pub schema_version: u32,
    pub last_seen_ms: i64,
}

/// Human-friendly local device name without extra dependencies.
pub fn local_device_name() -> String {
    if let Ok(name) = std::env::var("COMPUTERNAME") {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(name) = std::env::var("HOSTNAME") {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "Mimir 设备".to_string()
}

/// Exclude loopback, link-local, proxy TUN (`198.18.0.0/15`), multicast, and unspecified.
pub fn is_usable_lan_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    // Common proxy TUN / benchmark range 198.18.0.0/15
    if a == 198 && (b == 18 || b == 19) {
        return false;
    }
    true
}

/// Priority: `192.168.x.x` > `10.x.x.x` > `172.16.0.0/12` > other.
pub fn lan_ip_priority(ip: Ipv4Addr) -> u8 {
    let [a, b, _, _] = ip.octets();
    if a == 192 && b == 168 {
        0
    } else if a == 10 {
        1
    } else if a == 172 && (16..=31).contains(&b) {
        2
    } else {
        3
    }
}

fn is_virtual_adapter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIRTUAL_ADAPTER_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Return sorted candidate LAN IPv4 addresses (best physical adapter first).
pub fn list_lan_ipv4_candidates() -> Vec<String> {
    let mut ips: Vec<Ipv4Addr> = Vec::new();

    #[cfg(target_os = "windows")]
    {
        if let Ok(output) = std::process::Command::new("ipconfig").output() {
            let text = String::from_utf8_lossy(&output.stdout);
            ips.extend(parse_ipconfig_ipv4(&text));
        }
    }

    // Fallback UDP route probe (no packet actually leaves the host).
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("192.168.1.1:80").is_ok() {
            if let Ok(SocketAddr::V4(addr)) = sock.local_addr() {
                let ip = *addr.ip();
                if is_usable_lan_ipv4(ip) && !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
    }

    ips.sort_by_key(|ip| (lan_ip_priority(*ip), ip.octets()));
    ips.dedup();
    ips.into_iter().map(|ip| ip.to_string()).collect()
}

/// Parse Windows `ipconfig` output, filtering virtual adapter blocks.
pub fn parse_ipconfig_ipv4(text: &str) -> Vec<Ipv4Addr> {
    let mut result = Vec::new();
    let mut skip_adapter = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Adapter header lines start at column 0 and end with ':'.
        if !line.starts_with(' ') && !line.starts_with('\t') && trimmed.ends_with(':') {
            skip_adapter = is_virtual_adapter_name(trimmed);
            continue;
        }
        if skip_adapter {
            continue;
        }
        if trimmed.contains("IPv4") {
            if let Some((_, rhs)) = trimmed.split_once(':') {
                let token = rhs
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches("(Preferred)")
                    .trim();
                if let Ok(ip) = token.parse::<Ipv4Addr>() {
                    if is_usable_lan_ipv4(ip) && !result.contains(&ip) {
                        result.push(ip);
                    }
                }
            }
        }
    }
    result
}

fn broadcast_targets(ips: &[String]) -> Vec<SocketAddrV4> {
    let mut targets = vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, LAN_DISCOVERY_PORT)];
    for raw in ips {
        if let Ok(ip) = raw.parse::<Ipv4Addr>() {
            let [a, b, c, _] = ip.octets();
            let bcast = Ipv4Addr::new(a, b, c, 255);
            let addr = SocketAddrV4::new(bcast, LAN_DISCOVERY_PORT);
            if !targets.contains(&addr) {
                targets.push(addr);
            }
        }
    }
    targets
}

/// Broadcast beacons every 1.5 s until `cancel` is triggered.
pub fn spawn_beacon_broadcaster(
    beacon: LanBeacon,
    ips: Vec<String>,
    cancel: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let Ok(payload) = serde_json::to_vec(&beacon) else {
            return;
        };
        let Ok(socket) = UdpSocket::bind("0.0.0.0:0").await else {
            log::warn!("局域网发现：无法绑定 UDP 广播套接字");
            return;
        };
        if let Err(err) = socket.set_broadcast(true) {
            log::warn!("局域网发现：开启 UDP 广播失败：{err}");
            return;
        }
        let targets = broadcast_targets(&ips);
        let mut ticker = tokio::time::interval(BEACON_INTERVAL);
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                _ = ticker.tick() => {
                    for target in &targets {
                        let _ = socket.send_to(&payload, SocketAddr::V4(*target)).await;
                    }
                }
            }
        }
    })
}

/// Listen on UDP 45889 and invoke `on_update` whenever the active device list changes.
pub async fn spawn_discovery_listener<F>(
    self_device_id: String,
    on_update: F,
    cancel: CancellationToken,
) -> Result<tokio::task::JoinHandle<()>, String>
where
    F: Fn(Vec<DiscoveredDevice>) + Send + Sync + 'static,
{
    let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, LAN_DISCOVERY_PORT))
        .await
        .map_err(|err| format!("无法监听局域网发现端口 {LAN_DISCOVERY_PORT}：{err}"))?;

    Ok(tokio::spawn(async move {
        let mut peers: BTreeMap<String, DiscoveredDevice> = BTreeMap::new();
        let mut buf = [0u8; 1024];
        let mut prune_tick = tokio::time::interval(Duration::from_secs(2));

        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                recv = socket.recv_from(&mut buf) => {
                    if let Ok((len, src)) = recv {
                        let Some(slice) = buf.get(..len) else {
                            continue;
                        };
                        let Ok(beacon) = serde_json::from_slice::<LanBeacon>(slice) else {
                            continue;
                        };
                        if beacon.app != LAN_BEACON_APP_ID || beacon.device_id == self_device_id || beacon.http_port == 0 {
                            continue;
                        }
                        let ip = src.ip().to_string();
                        let now = crate::clock::now_ms();
                        let dev = DiscoveredDevice {
                            ip,
                            http_port: beacon.http_port,
                            device_id: beacon.device_id.clone(),
                            device_name: beacon.device_name,
                            schema_version: beacon.schema_version,
                            last_seen_ms: now,
                        };
                        let is_new = peers.get(&beacon.device_id).is_none_or(|old| {
                            old.ip != dev.ip
                                || old.http_port != dev.http_port
                                || old.device_name != dev.device_name
                        });
                        peers.insert(beacon.device_id, dev);
                        if is_new {
                            on_update(peers.values().cloned().collect());
                        }
                    }
                }
                _ = prune_tick.tick() => {
                    let now = crate::clock::now_ms();
                    let before = peers.len();
                    peers.retain(|_, p| now.saturating_sub(p.last_seen_ms) <= PEER_TTL_MS);
                    if peers.len() != before {
                        on_update(peers.values().cloned().collect());
                    }
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_virtual_adapters_and_ranks_lan_ipv4() {
        let sample = "\
Ethernet adapter vEthernet (WSL):
   IPv4 Address. . . . . . . . . . . : 172.26.144.1(Preferred)

Wireless LAN adapter WLAN:
   IPv4 Address. . . . . . . . . . . : 192.168.1.8(Preferred)

Unknown adapter Clash:
   IPv4 Address. . . . . . . . . . . : 198.18.0.1(Preferred)
";
        let parsed = parse_ipconfig_ipv4(sample);
        assert_eq!(parsed, vec![Ipv4Addr::new(192, 168, 1, 8)]);
        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(169, 254, 1, 2)));
        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(198, 18, 0, 5)));
        assert!(
            lan_ip_priority(Ipv4Addr::new(192, 168, 1, 8))
                < lan_ip_priority(Ipv4Addr::new(10, 0, 0, 2))
        );
        assert!(
            lan_ip_priority(Ipv4Addr::new(10, 0, 0, 2))
                < lan_ip_priority(Ipv4Addr::new(172, 16, 0, 5))
        );
    }
}
