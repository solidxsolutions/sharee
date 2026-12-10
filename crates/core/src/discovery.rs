//! LAN discovery: UDP multicast (239.255.77.17) + subnet broadcast announcements.
//!
//! Every few seconds each PC announces `{id, name, fingerprint, tcp port}` on every
//! IPv4 interface — Wi-Fi, Ethernet, and the Wi-Fi Direct group once joined. A probe
//! makes others answer immediately (used at start-up and when interfaces change).

use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashSet;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;

use crate::engine::Inner;
use crate::identity::{DeviceId, Fingerprint};
use crate::peers::LanSighting;
use crate::settings::ReceiveMode;

pub const MCAST_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 17);
const MAGIC: [u8; 6] = *b"SHAREE";
const ANNOUNCE_EVERY: Duration = Duration::from_secs(3);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Announce {
    pub magic: [u8; 6],
    pub version: u16,
    /// 0 = announce, 1 = probe (please announce back now).
    pub kind: u8,
    pub id: DeviceId,
    pub name: String,
    pub fingerprint: Fingerprint,
    pub tcp_port: u16,
    pub bt_addr: Option<u64>,
    pub receiving: bool,
    /// Effective link speed (Mbit/s) of the interface this announcement was sent on, so
    /// the other side can pick the fastest path. Added last: older builds ignore it.
    pub link_mbps: u32,
    /// `netif::LINK_*`: whether that interface is wired or Wi-Fi.
    pub link_kind: u8,
}

/// Layout of builds that announced the speed but not the kind of link.
#[derive(Deserialize)]
struct AnnounceV2 {
    magic: [u8; 6],
    version: u16,
    kind: u8,
    id: DeviceId,
    name: String,
    fingerprint: Fingerprint,
    tcp_port: u16,
    bt_addr: Option<u64>,
    receiving: bool,
    link_mbps: u32,
}

/// Announcement layout of builds that predate `link_mbps`.
#[derive(Deserialize)]
struct AnnounceV1 {
    magic: [u8; 6],
    version: u16,
    kind: u8,
    id: DeviceId,
    name: String,
    fingerprint: Fingerprint,
    tcp_port: u16,
    bt_addr: Option<u64>,
    receiving: bool,
}

impl Announce {
    pub fn encode(&self) -> Vec<u8> {
        postcard::to_stdvec(self).unwrap_or_default()
    }
    pub fn decode(b: &[u8]) -> Option<Self> {
        let a: Announce = match postcard::from_bytes(b) {
            Ok(a) => a,
            Err(_) if postcard::from_bytes::<AnnounceV2>(b).is_ok() => {
                let o: AnnounceV2 = postcard::from_bytes(b).ok()?;
                Announce {
                    magic: o.magic,
                    version: o.version,
                    kind: o.kind,
                    id: o.id,
                    name: o.name,
                    fingerprint: o.fingerprint,
                    tcp_port: o.tcp_port,
                    bt_addr: o.bt_addr,
                    receiving: o.receiving,
                    link_mbps: o.link_mbps,
                    link_kind: 0,
                }
            }
            Err(_) => {
                let o: AnnounceV1 = postcard::from_bytes(b).ok()?;
                Announce {
                    magic: o.magic,
                    version: o.version,
                    kind: o.kind,
                    id: o.id,
                    name: o.name,
                    fingerprint: o.fingerprint,
                    tcp_port: o.tcp_port,
                    bt_addr: o.bt_addr,
                    receiving: o.receiving,
                    link_mbps: 0,
                    link_kind: 0,
                }
            }
        };
        (a.magic == MAGIC).then_some(a)
    }
}

/// False for a phone's mobile-data and VPN links: nothing nearby is on those.
fn is_local_network(name: &str) -> bool {
    if !cfg!(target_os = "android") {
        return true;
    }
    ["wlan", "swlan", "ap", "p2p", "eth", "usb", "rndis", "bt-pan"]
        .iter()
        .any(|p| name.starts_with(p))
}

/// IPv4 interfaces worth announcing on: (address, broadcast address).
pub fn ipv4_interfaces() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let mut out = Vec::new();
    if let Ok(list) = if_addrs::get_if_addrs() {
        for iface in list {
            if iface.is_loopback() || !is_local_network(&iface.name) {
                continue;
            }
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                if v4.ip.is_link_local() || v4.ip.is_unspecified() {
                    continue;
                }
                let ip = u32::from(v4.ip);
                let mask = u32::from(v4.netmask);
                let bcast = Ipv4Addr::from(ip | !mask);
                out.push((v4.ip, bcast));
            }
        }
    }
    out
}

/// First non-loopback IPv4 address (for the BLE beacon's LAN hint).
pub fn primary_ipv4() -> Option<Ipv4Addr> {
    ipv4_interfaces().first().map(|(ip, _)| *ip)
}

fn listener(port: u16) -> io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    s.set_broadcast(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    s.set_nonblocking(true)?;
    UdpSocket::from_std(s.into())
}

fn send_on_iface(ip: Ipv4Addr, bcast: Ipv4Addr, port: u16, payload: &[u8]) -> io::Result<()> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_broadcast(true)?;
    s.bind(&SocketAddr::from((ip, 0)).into())?;
    let _ = s.set_multicast_if_v4(&ip);
    let _ = s.set_multicast_ttl_v4(1);
    let _ = s.set_multicast_loop_v4(true);
    let _ = s.send_to(payload, &SocketAddr::from((MCAST_GROUP, port)).into());
    let _ = s.send_to(payload, &SocketAddr::from((bcast, port)).into());
    Ok(())
}

fn make_announce(inner: &Inner, kind: u8, link_mbps: u32, link_kind: u8) -> Announce {
    let s = inner.settings.read();
    Announce {
        magic: MAGIC,
        version: crate::protocol::PROTOCOL_VERSION,
        kind,
        id: inner.identity.device_id,
        name: s.device_name.clone(),
        fingerprint: inner.identity.fingerprint,
        tcp_port: inner.port,
        bt_addr: *inner.bt_addr.lock(),
        receiving: s.effective_receive_mode() != ReceiveMode::Off,
        link_mbps,
        link_kind,
    }
}

/// Runs until engine shutdown.
pub(crate) async fn run(inner: Arc<Inner>) {
    let port = inner.settings.read().discovery_port;
    let sock = match listener(port) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("LAN discovery disabled: cannot bind UDP {port}: {e}");
            inner.emit(crate::EngineEvent::Warning(format!(
                "LAN discovery could not start (UDP port {port} busy): {e}"
            )));
            return;
        }
    };
    let mut joined: HashSet<Ipv4Addr> = HashSet::new();
    let mut known_ifaces: Vec<(Ipv4Addr, Ipv4Addr)> = Vec::new();
    let mut buf = vec![0u8; 2048];
    let mut ticker = tokio::time::interval(ANNOUNCE_EVERY);
    let mut first = true;

    loop {
        tokio::select! {
            _ = inner.shutdown.cancelled() => break,
            _ = ticker.tick() => {
                let ifaces = ipv4_interfaces();
                for (ip, _) in &ifaces {
                    if joined.insert(*ip) {
                        if let Err(e) = sock.join_multicast_v4(MCAST_GROUP, *ip) {
                            tracing::debug!("join multicast on {ip}: {e}");
                        }
                    }
                }
                let changed = ifaces != known_ifaces;
                known_ifaces = ifaces.clone();
                if !inner.settings.read().lan_enabled { continue; }
                let mode = inner.settings.read().effective_receive_mode();
                // Probe when networks change so peers show up immediately.
                let kind = if first || changed { 1 } else { 0 };
                first = false;
                if mode == ReceiveMode::Off && kind == 0 { continue; }
                for (ip, b) in &ifaces {
                    let payload = make_announce(
                        &inner,
                        kind,
                        crate::netif::speed_of_local_ip(*ip),
                        crate::netif::kind_of_local_ip(*ip),
                    )
                    .encode();
                    let _ = send_on_iface(*ip, *b, port, &payload);
                }
            }
            _ = inner.disc_nudge.notified() => {
                ticker.reset_immediately();
            }
            r = sock.recv_from(&mut buf) => {
                let (n, src) = match r { Ok(v) => v, Err(_) => continue };
                if !inner.settings.read().lan_enabled { continue; }
                let Some(a) = Announce::decode(&buf[..n]) else { continue };
                if a.id == inner.identity.device_id { continue; }
                // The device ID must match the fingerprint it claims.
                if DeviceId::from_fingerprint(&a.fingerprint) != a.id { continue; }
                let ip = match src.ip() { IpAddr::V4(v) => v, _ => continue };
                if a.receiving || a.kind == 1 {
                    inner.registry.upsert_lan(LanSighting {
                        id: a.id,
                        name: &a.name,
                        fingerprint: a.fingerprint,
                        addr: SocketAddr::from((ip, a.tcp_port)),
                        bt_addr: a.bt_addr,
                        receiving: a.receiving,
                        link_mbps: a.link_mbps,
                        link_kind: a.link_kind,
                    });
                }
                if a.kind == 1 && inner.settings.read().effective_receive_mode() != ReceiveMode::Off {
                    let reply = make_announce(&inner, 0, crate::netif::speed_towards(ip), crate::netif::kind_towards(ip)).encode();
                    let _ = sock.send_to(&reply, SocketAddr::from((ip, port))).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn announce_round_trip() {
        let a = Announce {
            magic: MAGIC,
            version: 1,
            kind: 0,
            id: DeviceId([1; 8]),
            name: "PC".into(),
            fingerprint: [2; 32],
            tcp_port: 47800,
            bt_addr: Some(5),
            receiving: true,
            link_mbps: 1000,
            link_kind: 1,
        };
        assert_eq!(Announce::decode(&a.encode()), Some(a.clone()));
        assert_eq!(Announce::decode(b"hello"), None);
        // An older build's announcement (no link speed) still decodes.
        #[derive(Serialize)]
        struct Old<'a> {
            magic: [u8; 6],
            version: u16,
            kind: u8,
            id: DeviceId,
            name: &'a str,
            fingerprint: Fingerprint,
            tcp_port: u16,
            bt_addr: Option<u64>,
            receiving: bool,
        }
        let old = postcard::to_stdvec(&Old {
            magic: MAGIC,
            version: 1,
            kind: 0,
            id: a.id,
            name: "PC",
            fingerprint: a.fingerprint,
            tcp_port: 47800,
            bt_addr: Some(5),
            receiving: true,
        })
        .unwrap();
        assert_eq!(Announce::decode(&old), Some(Announce { link_mbps: 0, link_kind: 0, ..a.clone() }));
    }
}
