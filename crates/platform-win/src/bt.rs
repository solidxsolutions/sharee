//! Local Bluetooth adapter capabilities.

use windows::Devices::Bluetooth::BluetoothAdapter;
use windows::Devices::Radios::RadioState;

#[derive(Clone, Debug, Default)]
pub struct BtCaps {
    pub present: bool,
    pub radio_on: bool,
    pub le: bool,
    pub classic: bool,
    pub peripheral: bool,
    pub extended_adv: bool,
    /// Bluetooth Classic MAC address (for RFCOMM).
    pub address: Option<u64>,
}

impl BtCaps {
    pub fn summary(&self) -> String {
        if !self.present {
            return "No Bluetooth adapter".into();
        }
        if !self.radio_on {
            return "Bluetooth is turned off".into();
        }
        let mut v = vec!["On".to_string()];
        if self.peripheral {
            v.push("LE advertising".into());
        } else if self.le {
            v.push("LE scan only".into());
        }
        if self.extended_adv {
            v.push("extended adv".into());
        }
        if self.classic {
            v.push("Classic".into());
        }
        v.join(" · ")
    }
}

/// Queries the default adapter (blocking; call from a worker thread).
pub fn query() -> BtCaps {
    let Ok(op) = BluetoothAdapter::GetDefaultAsync() else {
        return BtCaps::default();
    };
    let Ok(a) = op.get() else {
        return BtCaps::default();
    };
    let radio_on = a
        .GetRadioAsync()
        .and_then(|op| op.get())
        .and_then(|r| r.State())
        .map(|s| s == RadioState::On)
        .unwrap_or(false);
    BtCaps {
        present: true,
        radio_on,
        le: a.IsLowEnergySupported().unwrap_or(false),
        classic: a.IsClassicSupported().unwrap_or(false),
        peripheral: a.IsPeripheralRoleSupported().unwrap_or(false),
        extended_adv: a.IsExtendedAdvertisingSupported().unwrap_or(false),
        address: a.BluetoothAddress().ok().filter(|v| *v != 0),
    }
}

pub fn format_addr(a: u64) -> String {
    let b = a.to_be_bytes();
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        b[2], b[3], b[4], b[5], b[6], b[7]
    )
}

pub fn parse_addr(s: &str) -> Option<u64> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    (hex.len() == 12).then(|| u64::from_str_radix(&hex, 16).ok()).flatten()
}
