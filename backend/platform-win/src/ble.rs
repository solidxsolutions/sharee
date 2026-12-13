//! Bluetooth LE beacons: publish our presence/invites, scan for other Sharee PCs.

use anyhow::Result;
use sharee_core::ble_payload::{Beacon, BLE_COMPANY_ID};
use sharee_core::identity::DeviceId;
use sharee_core::peers::PeerRegistry;
use std::net::SocketAddr;
use std::sync::Arc;
use windows::Devices::Bluetooth::Advertisement::*;
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Storage::Streams::{DataReader, DataWriter};

fn publisher(payload: &[u8], extended: bool) -> Result<BluetoothLEAdvertisementPublisher> {
    let p = BluetoothLEAdvertisementPublisher::new()?;
    let md = BluetoothLEManufacturerData::new()?;
    md.SetCompanyId(BLE_COMPANY_ID)?;
    let w = DataWriter::new()?;
    w.WriteBytes(payload)?;
    md.SetData(&w.DetachBuffer()?)?;
    p.Advertisement()?.ManufacturerData()?.Append(&md)?;
    if extended {
        p.SetUseExtendedAdvertisement(true)?;
    }
    p.Start()?;
    Ok(p)
}

/// Our advertisements: a legacy beacon (presence or invite) plus an optional extended
/// one carrying the device name and Bluetooth address.
pub struct BlePublisher {
    legacy: Option<BluetoothLEAdvertisementPublisher>,
    ext: Option<BluetoothLEAdvertisementPublisher>,
    legacy_payload: Vec<u8>,
    ext_payload: Vec<u8>,
}

impl BlePublisher {
    pub fn new() -> Self {
        Self {
            legacy: None,
            ext: None,
            legacy_payload: Vec::new(),
            ext_payload: Vec::new(),
        }
    }

    /// Restarts advertising only when the payload changed.
    pub fn update(&mut self, legacy: &Beacon, name: Option<&Beacon>) -> Result<()> {
        let lp = legacy.encode();
        if lp != self.legacy_payload || self.legacy.as_ref().map(is_stopped).unwrap_or(true) {
            if let Some(p) = self.legacy.take() {
                let _ = p.Stop();
            }
            self.legacy = Some(publisher(&lp, false)?);
            self.legacy_payload = lp;
        }
        match name {
            Some(n) => {
                let np = n.encode();
                if np != self.ext_payload || self.ext.as_ref().map(is_stopped).unwrap_or(true) {
                    if let Some(p) = self.ext.take() {
                        let _ = p.Stop();
                    }
                    match publisher(&np, true) {
                        Ok(p) => {
                            self.ext = Some(p);
                            self.ext_payload = np;
                        }
                        Err(e) => tracing::debug!("extended BLE advertisement unavailable: {e}"),
                    }
                }
            }
            None => {
                if let Some(p) = self.ext.take() {
                    let _ = p.Stop();
                }
                self.ext_payload.clear();
            }
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        for p in [self.legacy.take(), self.ext.take()].into_iter().flatten() {
            let _ = p.Stop();
        }
        self.legacy_payload.clear();
        self.ext_payload.clear();
    }

    pub fn status(&self) -> String {
        match &self.legacy {
            None => "Not advertising".into(),
            Some(p) => format!("{:?}", p.Status().map(|s| s.0).unwrap_or(-1)),
        }
    }
}

impl Default for BlePublisher {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for BlePublisher {
    fn drop(&mut self) {
        self.stop();
    }
}

fn is_stopped(p: &BluetoothLEAdvertisementPublisher) -> bool {
    matches!(
        p.Status(),
        Ok(BluetoothLEAdvertisementPublisherStatus::Aborted)
            | Ok(BluetoothLEAdvertisementPublisherStatus::Stopped)
            | Err(_)
    )
}

/// Invite seen in a beacon addressed to us.
pub type InviteHandler = Arc<dyn Fn(DeviceId, [u8; 6]) + Send + Sync>;

/// Passive scanner feeding the peer registry.
pub struct BleScanner {
    watcher: BluetoothLEAdvertisementWatcher,
    token: EventRegistrationToken,
}

impl BleScanner {
    pub fn start(registry: Arc<PeerRegistry>, me: DeviceId, on_invite: InviteHandler) -> Result<Self> {
        let watcher = BluetoothLEAdvertisementWatcher::new()?;
        watcher.SetScanningMode(BluetoothLEScanningMode::Passive)?;
        let _ = watcher.SetAllowExtendedAdvertisements(true);
        let token = watcher.Received(&TypedEventHandler::new(
            move |_w: &Option<BluetoothLEAdvertisementWatcher>,
                  args: &Option<BluetoothLEAdvertisementReceivedEventArgs>| {
                if let Some(args) = args {
                    let _ = handle(args, &registry, me, &on_invite);
                }
                Ok(())
            },
        ))?;
        watcher.Start()?;
        Ok(Self { watcher, token })
    }

    pub fn is_running(&self) -> bool {
        matches!(
            self.watcher.Status(),
            Ok(BluetoothLEAdvertisementWatcherStatus::Started) | Ok(BluetoothLEAdvertisementWatcherStatus::Created)
        )
    }
}

impl Drop for BleScanner {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
        let _ = self.watcher.RemoveReceived(self.token);
    }
}

fn handle(
    args: &BluetoothLEAdvertisementReceivedEventArgs,
    registry: &PeerRegistry,
    me: DeviceId,
    on_invite: &InviteHandler,
) -> Result<()> {
    let rssi = args.RawSignalStrengthInDBm()?;
    let list = args.Advertisement()?.GetManufacturerDataByCompanyId(BLE_COMPANY_ID)?;
    for i in 0..list.Size()? {
        let md = list.GetAt(i)?;
        let buf = md.Data()?;
        let n = buf.Length()? as usize;
        let reader = DataReader::FromBuffer(&buf)?;
        let mut bytes = vec![0u8; n];
        reader.ReadBytes(&mut bytes)?;
        let Some(b) = Beacon::decode(&bytes) else { continue };
        if b.id() == me {
            continue;
        }
        match b {
            Beacon::Presence { id, flags, ipv4, port } => {
                let hint = ipv4.map(|ip| SocketAddr::from((ip, port)));
                registry.upsert_ble(id, rssi, flags, hint, None, None);
            }
            Beacon::Name { id, flags, bt_addr, name } => {
                registry.upsert_ble(id, rssi, flags, None, Some(&name), bt_addr);
            }
            Beacon::Invite { id, flags, target_prefix, token } => {
                registry.upsert_ble(id, rssi, flags, None, None, None);
                if target_prefix == me.prefix4() {
                    let fresh = registry
                        .get(&id)
                        .and_then(|p| p.pending_invite())
                        .map(|t| t != token)
                        .unwrap_or(true);
                    registry.record_invite(id, token);
                    if fresh {
                        on_invite(id, token);
                    }
                }
            }
        }
    }
    Ok(())
}
