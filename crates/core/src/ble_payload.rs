//! Bluetooth LE beacon payloads (manufacturer-specific data, company ID 0xFFFF).
//!
//! Windows only lets apps publish manufacturer data, and a legacy advertisement leaves
//! ~24 bytes for it, so the presence and invite beacons are kept to ≤ 21 bytes.
//! The device name travels in a separate extended advertisement (up to ~160 bytes).
//!
//! Layout: `[0]=0x53 magic, [1]=version<<4 | kind, [2]=flags, [3..11]=device id, ...`

use std::net::Ipv4Addr;

use crate::identity::DeviceId;

pub const BLE_COMPANY_ID: u16 = 0xFFFF;
const MAGIC: u8 = 0x53;
const VERSION: u8 = 1;

pub const FLAG_RECEIVING: u8 = 0x01;
pub const FLAG_WIFI_DIRECT: u8 = 0x02;
pub const FLAG_BT_TRANSFER: u8 = 0x04;

const KIND_PRESENCE: u8 = 1;
const KIND_INVITE: u8 = 2;
const KIND_NAME: u8 = 3;

pub const MAX_NAME_BYTES: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Beacon {
    /// "I'm here" + how to reach me on the LAN, if I'm on one.
    Presence {
        id: DeviceId,
        flags: u8,
        ipv4: Option<Ipv4Addr>,
        port: u16,
    },
    /// "Device `target_prefix`: join my Wi-Fi Direct group derived from `token`."
    Invite {
        id: DeviceId,
        flags: u8,
        target_prefix: [u8; 4],
        token: [u8; 6],
    },
    /// Extended advertisement: friendly name and Bluetooth Classic address.
    Name {
        id: DeviceId,
        flags: u8,
        bt_addr: Option<u64>,
        name: String,
    },
}

impl Beacon {
    pub fn id(&self) -> DeviceId {
        match self {
            Beacon::Presence { id, .. } | Beacon::Invite { id, .. } | Beacon::Name { id, .. } => *id,
        }
    }

    pub fn flags(&self) -> u8 {
        match self {
            Beacon::Presence { flags, .. }
            | Beacon::Invite { flags, .. }
            | Beacon::Name { flags, .. } => *flags,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(32);
        let (kind, id, flags) = match self {
            Beacon::Presence { id, flags, .. } => (KIND_PRESENCE, id, flags),
            Beacon::Invite { id, flags, .. } => (KIND_INVITE, id, flags),
            Beacon::Name { id, flags, .. } => (KIND_NAME, id, flags),
        };
        v.push(MAGIC);
        v.push((VERSION << 4) | kind);
        v.push(*flags);
        v.extend_from_slice(&id.0);
        match self {
            Beacon::Presence { ipv4, port, .. } => {
                v.extend_from_slice(&ipv4.unwrap_or(Ipv4Addr::UNSPECIFIED).octets());
                v.extend_from_slice(&port.to_be_bytes());
            }
            Beacon::Invite {
                target_prefix,
                token,
                ..
            } => {
                v.extend_from_slice(target_prefix);
                v.extend_from_slice(token);
            }
            Beacon::Name { bt_addr, name, .. } => {
                let a = bt_addr.unwrap_or(0).to_le_bytes();
                v.extend_from_slice(&a[..6]);
                let mut end = name.len().min(MAX_NAME_BYTES);
                while !name.is_char_boundary(end) {
                    end -= 1;
                }
                v.extend_from_slice(&name.as_bytes()[..end]);
            }
        }
        v
    }

    pub fn decode(b: &[u8]) -> Option<Beacon> {
        if b.len() < 11 || b[0] != MAGIC || b[1] >> 4 != VERSION {
            return None;
        }
        let kind = b[1] & 0x0f;
        let flags = b[2];
        let id = DeviceId(b[3..11].try_into().ok()?);
        let rest = &b[11..];
        match kind {
            KIND_PRESENCE if rest.len() >= 6 => {
                let ip = Ipv4Addr::new(rest[0], rest[1], rest[2], rest[3]);
                Some(Beacon::Presence {
                    id,
                    flags,
                    ipv4: (!ip.is_unspecified()).then_some(ip),
                    port: u16::from_be_bytes([rest[4], rest[5]]),
                })
            }
            KIND_INVITE if rest.len() >= 10 => Some(Beacon::Invite {
                id,
                flags,
                target_prefix: rest[0..4].try_into().ok()?,
                token: rest[4..10].try_into().ok()?,
            }),
            KIND_NAME if rest.len() >= 6 => {
                let mut a = [0u8; 8];
                a[..6].copy_from_slice(&rest[..6]);
                let addr = u64::from_le_bytes(a);
                Some(Beacon::Name {
                    id,
                    flags,
                    bt_addr: (addr != 0).then_some(addr),
                    name: String::from_utf8_lossy(&rest[6..]).into_owned(),
                })
            }
            _ => None,
        }
    }
}

/// SSID and passphrase both sides derive from an invite token.
pub fn wifi_direct_credentials(token: &[u8; 6]) -> (String, String) {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest([b"sharee-wfd-v1".as_slice(), token.as_slice()].concat());
    let ssid = format!("DIRECT-SH-{}", hex::encode_upper(&d[..3]));
    let pass = hex::encode(&d[8..20]); // 24 hex chars, WPA2 needs 8..63
    (ssid, pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_fits_legacy_adv_and_round_trips() {
        let b = Beacon::Presence {
            id: DeviceId([1, 2, 3, 4, 5, 6, 7, 8]),
            flags: FLAG_RECEIVING | FLAG_WIFI_DIRECT,
            ipv4: Some(Ipv4Addr::new(192, 168, 1, 20)),
            port: 47800,
        };
        let e = b.encode();
        assert!(e.len() <= 21, "len {}", e.len());
        assert_eq!(Beacon::decode(&e), Some(b));
    }

    #[test]
    fn invite_fits_and_round_trips() {
        let b = Beacon::Invite {
            id: DeviceId([9; 8]),
            flags: 0,
            target_prefix: [1, 2, 3, 4],
            token: [5, 6, 7, 8, 9, 10],
        };
        let e = b.encode();
        assert!(e.len() <= 21);
        assert_eq!(Beacon::decode(&e), Some(b));
    }

    #[test]
    fn name_round_trips_and_truncates_on_char_boundary() {
        let b = Beacon::Name {
            id: DeviceId([3; 8]),
            flags: 1,
            bt_addr: Some(0x0011_2233_4455),
            name: "Büro PC".into(),
        };
        assert_eq!(Beacon::decode(&b.encode()), Some(b));
        let long = Beacon::Name {
            id: DeviceId([3; 8]),
            flags: 1,
            bt_addr: None,
            name: "é".repeat(80),
        };
        let d = Beacon::decode(&long.encode()).unwrap();
        if let Beacon::Name { name, .. } = d {
            assert!(name.len() <= MAX_NAME_BYTES && !name.contains('\u{FFFD}'));
        }
    }

    #[test]
    fn garbage_is_ignored() {
        assert_eq!(Beacon::decode(&[]), None);
        assert_eq!(Beacon::decode(&[0x53, 0x11, 0, 1, 2]), None);
        assert_eq!(Beacon::decode(&[0x00; 20]), None);
    }

    #[test]
    fn credentials_are_stable() {
        let (s1, p1) = wifi_direct_credentials(&[1, 2, 3, 4, 5, 6]);
        let (s2, p2) = wifi_direct_credentials(&[1, 2, 3, 4, 5, 6]);
        assert_eq!((s1.clone(), p1.clone()), (s2, p2));
        assert!(s1.starts_with("DIRECT-SH-"));
        assert!(p1.len() >= 8);
    }
}
