//! Local network interfaces and their link speeds, used to send over the fastest path
//! when a device is reachable on several (e.g. Ethernet and Wi-Fi).

use parking_lot::Mutex;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct LocalIf {
    pub ip: Ipv4Addr,
    pub prefix: u8,
    /// Negotiated link rate, Mbit/s (0 = unknown).
    pub mbps: u32,
    pub wired: bool,
    pub wireless: bool,
}

impl LocalIf {
    /// Rate used for ranking. Wi-Fi reports its negotiated PHY rate, and real TCP
    /// throughput is at best about half of that, so wireless links count at half.
    pub fn effective_mbps(&self) -> u32 {
        if self.wireless {
            self.mbps / 2
        } else {
            self.mbps
        }
    }

    fn contains(&self, ip: Ipv4Addr) -> bool {
        let p = self.prefix.min(32) as u32;
        if p == 0 {
            return false; // a default route is not "the same network"
        }
        let mask = if p == 32 { u32::MAX } else { !(u32::MAX >> p) };
        u32::from(self.ip) & mask == u32::from(ip) & mask
    }
}

static CACHE: Mutex<Option<(Instant, Vec<LocalIf>)>> = Mutex::new(None);

/// Up IPv4 interfaces (cached for a few seconds).
pub fn local_interfaces() -> Vec<LocalIf> {
    let mut c = CACHE.lock();
    if let Some((t, v)) = &*c {
        if t.elapsed() < Duration::from_secs(5) {
            return v.clone();
        }
    }
    let v = query();
    *c = Some((Instant::now(), v.clone()));
    v
}

/// The local interface on the same subnet as `ip` (longest prefix wins).
pub fn local_link_for(ip: Ipv4Addr, ifs: &[LocalIf]) -> Option<&LocalIf> {
    ifs.iter().filter(|l| l.contains(ip)).max_by_key(|l| l.prefix)
}

/// Kind of link, as announced to other devices.
pub const LINK_UNKNOWN: u8 = 0;
pub const LINK_WIRED: u8 = 1;
pub const LINK_WIRELESS: u8 = 2;

impl LocalIf {
    pub fn kind(&self) -> u8 {
        if self.wired {
            LINK_WIRED
        } else if self.wireless {
            LINK_WIRELESS
        } else {
            LINK_UNKNOWN
        }
    }
}

/// Kind of the interface that owns local address `ip`.
pub fn kind_of_local_ip(ip: Ipv4Addr) -> u8 {
    local_interfaces().iter().find(|l| l.ip == ip).map(|l| l.kind()).unwrap_or(LINK_UNKNOWN)
}

/// Kind of the local interface that reaches `ip` directly.
pub fn kind_towards(ip: Ipv4Addr) -> u8 {
    let ifs = local_interfaces();
    local_link_for(ip, &ifs).map(|l| l.kind()).unwrap_or(LINK_UNKNOWN)
}

/// The network path to one address of another device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathInfo {
    pub addr: SocketAddr,
    /// Slower end of the path, Mbit/s (0 = unknown).
    pub mbps: u32,
    pub local: u8,
    pub peer: u8,
}

impl PathInfo {
    /// Both PCs are on Wi-Fi: traffic crosses the air twice through the access point,
    /// so a direct Wi-Fi link is usually faster.
    pub fn wifi_both_ends(&self) -> bool {
        self.local == LINK_WIRELESS && self.peer == LINK_WIRELESS
    }
}

/// Describes the path to `addr` given what the device announced for it.
pub fn path_info(addr: SocketAddr, peer_mbps: u32, peer_kind: u8) -> PathInfo {
    let ifs = local_interfaces();
    let local = match addr.ip() {
        IpAddr::V4(v4) => local_link_for(v4, &ifs).cloned(),
        IpAddr::V6(_) => None,
    };
    let local_mbps = local.as_ref().map(|l| l.effective_mbps()).unwrap_or(0);
    let mbps = match (local_mbps, peer_mbps) {
        (0, p) => p,
        (l, 0) => l,
        (l, p) => l.min(p),
    };
    PathInfo { addr, mbps, local: local.map(|l| l.kind()).unwrap_or(LINK_UNKNOWN), peer: peer_kind }
}

/// Effective speed of the interface that owns local address `ip` (0 = unknown).
pub fn speed_of_local_ip(ip: Ipv4Addr) -> u32 {
    local_interfaces()
        .iter()
        .find(|l| l.ip == ip)
        .map(|l| l.effective_mbps())
        .unwrap_or(0)
}

/// Effective speed of the local interface that reaches `ip` directly (0 = unknown).
pub fn speed_towards(ip: Ipv4Addr) -> u32 {
    let ifs = local_interfaces();
    local_link_for(ip, &ifs).map(|l| l.effective_mbps()).unwrap_or(0)
}

/// Orders a device's addresses fastest path first. Each address comes with the link
/// speed the device announced for it (0 = unknown). A path's speed is the slower of
/// the two ends; on a tie wired beats wireless, then the most recently seen wins.
/// Addresses not on any local subnet (routed) go last.
pub fn rank(addrs: &[(SocketAddr, u32)]) -> Vec<SocketAddr> {
    rank_with(addrs, &local_interfaces())
}

pub fn rank_with(addrs: &[(SocketAddr, u32)], ifs: &[LocalIf]) -> Vec<SocketAddr> {
    let mut scored: Vec<(u64, usize, SocketAddr)> = addrs
        .iter()
        .enumerate()
        .map(|(i, (a, peer_mbps))| {
            let score = match a.ip() {
                IpAddr::V4(v4) => match local_link_for(v4, ifs) {
                    Some(l) => {
                        let local = l.effective_mbps().max(1) as u64;
                        let peer = if *peer_mbps > 0 { *peer_mbps as u64 } else { local };
                        local.min(peer) * 4 + if l.wired { 2 } else { 1 }
                    }
                    None => 0,
                },
                IpAddr::V6(_) => 0,
            };
            (score, i, *a)
        })
        .collect();
    scored.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    scored.into_iter().map(|(_, _, a)| a).collect()
}

#[cfg(windows)]
fn query() -> Vec<LocalIf> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    const IF_TYPE_ETHERNET: u32 = 6;
    const IF_TYPE_WIFI: u32 = 71;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;

    let mut out = Vec::new();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u64> = Vec::new(); // u64 elements keep the structs aligned
    let mut ok = false;
    for _ in 0..4 {
        buf.resize((size as usize).div_ceil(8), 0);
        let r = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
        if r == 0 {
            ok = true;
            break;
        }
        if r != ERROR_BUFFER_OVERFLOW {
            break;
        }
    }
    if !ok {
        return out;
    }
    let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !p.is_null() {
        // SAFETY: GetAdaptersAddresses filled `buf` with a linked list of adapters.
        let a = unsafe { &*p };
        if a.OperStatus == 1 {
            let bps = a.TransmitLinkSpeed.min(a.ReceiveLinkSpeed);
            let mbps = if bps == u64::MAX { 0 } else { (bps / 1_000_000).min(u32::MAX as u64) as u32 };
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let ua = unsafe { &*u };
                let sa = ua.Address.lpSockaddr;
                if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
                    let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
                    let ip = Ipv4Addr::from(u32::from_be(unsafe { sin.sin_addr.S_un.S_addr }));
                    if !ip.is_loopback() {
                        out.push(LocalIf {
                            ip,
                            prefix: ua.OnLinkPrefixLength,
                            mbps,
                            wired: a.IfType == IF_TYPE_ETHERNET,
                            wireless: a.IfType == IF_TYPE_WIFI,
                        });
                    }
                }
                u = ua.Next;
            }
        }
        p = a.Next;
    }
    out
}

#[cfg(not(windows))]
fn query() -> Vec<LocalIf> {
    let mut out = Vec::new();
    if let Ok(list) = if_addrs::get_if_addrs() {
        for iface in list {
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                if v4.ip.is_loopback() {
                    continue;
                }
                out.push(LocalIf {
                    ip: v4.ip,
                    prefix: u32::from(v4.netmask).count_ones() as u8,
                    mbps: 0,
                    wired: iface.name.starts_with("eth"),
                    wireless: ["wl", "swlan", "ap", "p2p"]
                        .iter()
                        .any(|p| iface.name.starts_with(p)),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lif(ip: [u8; 4], prefix: u8, mbps: u32, wired: bool) -> LocalIf {
        LocalIf { ip: Ipv4Addr::from(ip), prefix, mbps, wired, wireless: !wired }
    }

    #[test]
    fn prefers_fastest_path_then_wired() {
        let ifs = vec![
            lif([192, 168, 1, 10], 24, 866, false), // Wi-Fi, counts as 433
            lif([10, 0, 0, 5], 24, 1000, true),     // Ethernet
        ];
        let wifi: SocketAddr = "192.168.1.20:47800".parse().unwrap();
        let eth: SocketAddr = "10.0.0.7:47800".parse().unwrap();
        let routed: SocketAddr = "172.16.5.5:47800".parse().unwrap();
        // Most recently seen first in the input; ranking still puts Ethernet first.
        assert_eq!(rank_with(&[(routed, 0), (wifi, 433), (eth, 1000)], &ifs), vec![eth, wifi, routed]);
        // The peer's end is slow on the Ethernet subnet (100 Mbit/s): Wi-Fi wins.
        assert_eq!(rank_with(&[(eth, 100), (wifi, 433)], &ifs), vec![wifi, eth]);
        // Unknown speeds keep the given order.
        let ifs0 = vec![lif([192, 168, 1, 10], 24, 0, true)];
        let a: SocketAddr = "192.168.1.2:1".parse().unwrap();
        let b: SocketAddr = "192.168.1.3:1".parse().unwrap();
        assert_eq!(rank_with(&[(a, 0), (b, 0)], &ifs0), vec![a, b]);
    }

    #[test]
    fn reads_local_interfaces() {
        // Must not crash; on a machine with any network it finds an address.
        let _ = local_interfaces();
    }
}
