//! The peer registry merges every discovery source (LAN, BLE, Wi-Fi Direct) by device ID.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::identity::{DeviceId, Fingerprint};

const LAN_TTL: Duration = Duration::from_secs(12);
const BLE_TTL: Duration = Duration::from_secs(15);
const WFD_TTL: Duration = Duration::from_secs(30);
const INVITE_TTL: Duration = Duration::from_secs(20);

#[derive(Clone, Debug)]
pub struct InviteSeen {
    pub token: [u8; 6],
    pub seen: Instant,
}

#[derive(Clone, Debug)]
pub struct Peer {
    pub id: DeviceId,
    pub name: String,
    pub fingerprint: Option<Fingerprint>,
    /// LAN endpoints with last-seen time and the link speed the device announced for
    /// that address (Mbit/s, 0 = unknown), most recent first.
    pub lan_addrs: Vec<(SocketAddr, Instant, u32, u8)>,
    /// Endpoint hinted in a BLE presence beacon.
    pub ble_lan_hint: Option<SocketAddr>,
    pub bt_addr: Option<u64>,
    pub rssi: Option<i16>,
    pub receiving: bool,
    pub wifi_direct_capable: bool,
    pub bt_transfer_capable: bool,
    /// Wi-Fi Direct invite addressed to this machine.
    pub invite: Option<InviteSeen>,
    pub wfd_device_id: Option<String>,
    pub last_lan: Option<Instant>,
    pub last_ble: Option<Instant>,
    pub last_wfd: Option<Instant>,
}

impl Peer {
    fn new(id: DeviceId) -> Self {
        Peer {
            id,
            name: format!("Device {}", &id.to_hex()[..6]),
            fingerprint: None,
            lan_addrs: Vec::new(),
            ble_lan_hint: None,
            bt_addr: None,
            rssi: None,
            receiving: true,
            wifi_direct_capable: false,
            bt_transfer_capable: false,
            invite: None,
            wfd_device_id: None,
            last_lan: None,
            last_ble: None,
            last_wfd: None,
        }
    }

    /// The best network path to this device (fastest first, as [`addrs`](Self::addrs)).
    pub fn lan_path(&self) -> Option<crate::netif::PathInfo> {
        let best = *self.addrs().first()?;
        let (_, _, mbps, kind) = self.lan_addrs.iter().find(|(a, ..)| *a == best).copied()?;
        Some(crate::netif::path_info(best, mbps, kind))
    }

    pub fn has_lan(&self) -> bool {
        !self.lan_addrs.is_empty()
    }
    pub fn has_ble(&self) -> bool {
        self.last_ble.is_some()
    }
    pub fn has_wfd(&self) -> bool {
        self.last_wfd.is_some() || (self.has_ble() && self.wifi_direct_capable)
    }
    pub fn has_bt(&self) -> bool {
        self.bt_addr.is_some() && self.bt_transfer_capable
    }
    pub fn addrs(&self) -> Vec<SocketAddr> {
        // Fastest path first (e.g. Ethernet before Wi-Fi when both reach the device).
        let mut v = crate::netif::rank(&self.lan_addrs.iter().map(|(a, _, m, _)| (*a, *m)).collect::<Vec<_>>());
        if let Some(h) = self.ble_lan_hint {
            if !v.contains(&h) {
                v.push(h);
            }
        }
        v
    }
    pub fn pending_invite(&self) -> Option<[u8; 6]> {
        self.invite
            .as_ref()
            .filter(|i| i.seen.elapsed() < INVITE_TTL)
            .map(|i| i.token)
    }
}

#[derive(Default)]
pub struct PeerRegistry {
    peers: Mutex<HashMap<DeviceId, Peer>>,
    changed: AtomicBool,
}

pub struct LanSighting<'a> {
    pub id: DeviceId,
    pub name: &'a str,
    pub fingerprint: Fingerprint,
    pub addr: SocketAddr,
    pub bt_addr: Option<u64>,
    pub receiving: bool,
    /// Link speed the device announced for this address (Mbit/s, 0 = unknown).
    pub link_mbps: u32,
    /// `netif::LINK_*` the device announced for this address.
    pub link_kind: u8,
}

impl PeerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn touch(&self) {
        self.changed.store(true, Ordering::Release);
    }

    /// True once after any change (used to throttle UI refreshes).
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    pub fn upsert_lan(&self, s: LanSighting<'_>) {
        let mut map = self.peers.lock();
        let now = Instant::now();
        let p = map.entry(s.id).or_insert_with(|| Peer::new(s.id));
        let was_new = p.last_lan.is_none() || !p.lan_addrs.iter().any(|(a, _, _, _)| *a == s.addr);
        let changed = was_new || p.name != s.name || p.receiving != s.receiving;
        p.name = s.name.to_string();
        p.fingerprint = Some(s.fingerprint);
        if s.bt_addr.is_some() {
            p.bt_addr = s.bt_addr;
        }
        p.receiving = s.receiving;
        p.last_lan = Some(now);
        p.lan_addrs.retain(|(a, _, _, _)| *a != s.addr);
        p.lan_addrs.insert(0, (s.addr, now, s.link_mbps, s.link_kind));
        drop(map);
        if changed {
            self.touch();
        }
    }

    pub fn upsert_ble(
        &self,
        id: DeviceId,
        rssi: i16,
        flags: u8,
        lan_hint: Option<SocketAddr>,
        name: Option<&str>,
        bt_addr: Option<u64>,
    ) {
        use crate::ble_payload::*;
        let mut map = self.peers.lock();
        let p = map.entry(id).or_insert_with(|| Peer::new(id));
        let was_new = p.last_ble.is_none();
        p.last_ble = Some(Instant::now());
        let old_rssi = p.rssi;
        p.rssi = Some(rssi);
        p.receiving = flags & FLAG_RECEIVING != 0;
        p.wifi_direct_capable = flags & FLAG_WIFI_DIRECT != 0;
        p.bt_transfer_capable = flags & FLAG_BT_TRANSFER != 0;
        if lan_hint.is_some() {
            p.ble_lan_hint = lan_hint;
        }
        let mut changed = was_new || old_rssi.map(|o| (o - rssi).abs() >= 6).unwrap_or(true);
        if let Some(n) = name {
            if !n.is_empty() && p.name != n {
                p.name = n.to_string();
                changed = true;
            }
        }
        if bt_addr.is_some() {
            p.bt_addr = bt_addr;
        }
        drop(map);
        if changed {
            self.touch();
        }
    }

    pub fn record_invite(&self, from: DeviceId, token: [u8; 6]) {
        let mut map = self.peers.lock();
        let p = map.entry(from).or_insert_with(|| Peer::new(from));
        p.invite = Some(InviteSeen {
            token,
            seen: Instant::now(),
        });
        p.last_ble = Some(Instant::now());
        drop(map);
        self.touch();
    }

    pub fn clear_invite(&self, from: DeviceId) {
        if let Some(p) = self.peers.lock().get_mut(&from) {
            p.invite = None;
        }
    }

    pub fn upsert_wfd(&self, id: DeviceId, wfd_device_id: String) {
        let mut map = self.peers.lock();
        let p = map.entry(id).or_insert_with(|| Peer::new(id));
        let was_new = p.last_wfd.is_none();
        p.last_wfd = Some(Instant::now());
        p.wifi_direct_capable = true;
        p.wfd_device_id = Some(wfd_device_id);
        drop(map);
        if was_new {
            self.touch();
        }
    }

    pub fn get(&self, id: &DeviceId) -> Option<Peer> {
        self.peers.lock().get(id).cloned()
    }

    /// Find a peer whose ID starts with `prefix` (used by invites).
    pub fn find_by_prefix(&self, prefix: [u8; 4]) -> Option<Peer> {
        self.peers
            .lock()
            .values()
            .find(|p| p.id.prefix4() == prefix)
            .cloned()
    }

    /// Peers sorted: nearest (BLE signal) first, then by name.
    pub fn list(&self) -> Vec<Peer> {
        let mut v: Vec<Peer> = self.peers.lock().values().cloned().collect();
        v.sort_by(|a, b| {
            b.rssi
                .unwrap_or(-127)
                .cmp(&a.rssi.unwrap_or(-127))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        v
    }

    /// Drops sightings that went stale; removes peers no source can see.
    pub fn prune(&self) {
        let mut map = self.peers.lock();
        let mut changed = false;
        map.retain(|_, p| {
            let before = p.lan_addrs.len();
            p.lan_addrs.retain(|(_, t, _, _)| t.elapsed() < LAN_TTL);
            if p.lan_addrs.len() != before {
                changed = true;
            }
            if p.last_lan.map(|t| t.elapsed() >= LAN_TTL).unwrap_or(false) {
                p.last_lan = None;
                changed = true;
            }
            if p.last_ble.map(|t| t.elapsed() >= BLE_TTL).unwrap_or(false) {
                p.last_ble = None;
                p.rssi = None;
                p.ble_lan_hint = None;
                changed = true;
            }
            if p.last_wfd.map(|t| t.elapsed() >= WFD_TTL).unwrap_or(false) {
                p.last_wfd = None;
                changed = true;
            }
            if p.invite.as_ref().map(|i| i.seen.elapsed() >= INVITE_TTL).unwrap_or(false) {
                p.invite = None;
            }
            p.last_lan.is_some() || p.last_ble.is_some() || p.last_wfd.is_some()
        });
        drop(map);
        if changed {
            self.touch();
        }
    }

    pub fn clear(&self) {
        self.peers.lock().clear();
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_sources_by_id() {
        let r = PeerRegistry::new();
        let id = DeviceId([7; 8]);
        r.upsert_ble(id, -50, crate::ble_payload::FLAG_WIFI_DIRECT, None, Some("Laptop"), None);
        r.upsert_lan(LanSighting {
            id,
            name: "Laptop",
            fingerprint: [1; 32],
            addr: "192.168.1.5:47800".parse().unwrap(),
            bt_addr: Some(42),
            receiving: true,
            link_mbps: 1000,
            link_kind: 1,
        });
        let list = r.list();
        assert_eq!(list.len(), 1);
        let p = &list[0];
        assert!(p.has_lan() && p.has_ble() && p.has_wfd());
        assert_eq!(p.bt_addr, Some(42));
        assert!(r.take_changed());
        assert!(!r.take_changed());
    }
}
