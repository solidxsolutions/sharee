//! Trusted devices: senders whose transfers can be accepted automatically.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::identity::{DeviceId, Fingerprint};
use crate::util::now_unix;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrustedDevice {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub added: u64,
}

pub struct TrustStore {
    path: PathBuf,
    devices: Vec<TrustedDevice>,
}

impl TrustStore {
    pub fn load(path: PathBuf) -> Self {
        let devices = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        Self { path, devices }
    }

    fn save(&self) {
        if let Ok(t) = serde_json::to_string_pretty(&self.devices) {
            if let Err(e) = std::fs::write(&self.path, t) {
                tracing::warn!("saving trusted devices: {e}");
            }
        }
    }

    pub fn is_trusted(&self, fp: &Fingerprint) -> bool {
        let h = hex::encode(fp);
        self.devices.iter().any(|d| d.fingerprint == h)
    }

    pub fn add(&mut self, fp: &Fingerprint, name: &str) {
        let h = hex::encode(fp);
        if let Some(d) = self.devices.iter_mut().find(|d| d.fingerprint == h) {
            d.name = name.to_string();
        } else {
            self.devices.push(TrustedDevice {
                id: DeviceId::from_fingerprint(fp).to_hex(),
                name: name.to_string(),
                fingerprint: h,
                added: now_unix(),
            });
        }
        self.save();
    }

    pub fn remove(&mut self, id: &str) {
        self.devices.retain(|d| d.id != id);
        self.save();
    }

    pub fn rename(&mut self, id: &str, name: &str) {
        if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
            d.name = name.to_string();
            self.save();
        }
    }

    pub fn list(&self) -> Vec<TrustedDevice> {
        self.devices.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_remove_persist() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("trusted.json");
        let fp = [5u8; 32];
        {
            let mut t = TrustStore::load(p.clone());
            assert!(!t.is_trusted(&fp));
            t.add(&fp, "Laptop");
            t.add(&fp, "Laptop 2");
            assert_eq!(t.list().len(), 1);
        }
        let mut t = TrustStore::load(p.clone());
        assert!(t.is_trusted(&fp));
        assert_eq!(t.list()[0].name, "Laptop 2");
        let id = t.list()[0].id.clone();
        t.remove(&id);
        assert!(!TrustStore::load(p).is_trusted(&fp));
    }

    #[test]
    fn tolerates_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("trusted.json");
        let fp = [7u8; 32];
        let json = format!(
            "\u{feff}[{{\"id\":\"0707070707070707\",\"name\":\"PC\",\"fingerprint\":\"{}\",\"added\":1}}]",
            hex::encode(fp)
        );
        std::fs::write(&p, json).unwrap();
        assert!(TrustStore::load(p).is_trusted(&fp));
    }
}
