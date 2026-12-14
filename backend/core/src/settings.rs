use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::util::{default_device_name, now_unix};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ReceiveMode {
    /// Invisible and refuses everything.
    Off,
    /// Only devices in the trusted list may send.
    TrustedOnly,
    /// Anyone nearby may ask to send (you still accept/decline).
    #[default]
    Everyone,
    /// Everyone until `everyone_until`, then falls back to TrustedOnly.
    EveryoneTimed,
}

impl ReceiveMode {
    pub const ALL: [ReceiveMode; 4] = [
        ReceiveMode::Off,
        ReceiveMode::TrustedOnly,
        ReceiveMode::EveryoneTimed,
        ReceiveMode::Everyone,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ReceiveMode::Off => "Receiving off",
            ReceiveMode::TrustedOnly => "Trusted devices only",
            ReceiveMode::EveryoneTimed => "Everyone for 10 minutes",
            ReceiveMode::Everyone => "Everyone",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictPolicy {
    #[default]
    Rename,
    Overwrite,
    Skip,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PreferredLink {
    #[default]
    Auto,
    Lan,
    WifiDirect,
    /// Old setting: transfers no longer use Bluetooth, so this behaves like `Auto`.
    Bluetooth,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Compression {
    /// Probe a small sample before compressing a chunk.
    #[default]
    Auto,
    Off,
    On,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    // General
    pub device_name: String,
    pub launch_at_startup: bool,
    /// Explorer right-click "Send with Sharee".
    pub explorer_menu: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub theme: Theme,

    // Receiving
    pub receive_mode: ReceiveMode,
    pub everyone_until: u64,
    pub save_dir: PathBuf,
    pub auto_accept_trusted: bool,
    pub ask_save_location: bool,
    pub open_folder_when_done: bool,
    pub conflict_policy: ConflictPolicy,
    pub copy_text_to_clipboard: bool,

    // Connectivity
    pub lan_enabled: bool,
    pub ble_enabled: bool,
    pub wifi_direct_enabled: bool,
    pub wifi_direct_p2p_experimental: bool,
    pub bluetooth_transfer_enabled: bool,
    pub preferred_link: PreferredLink,
    pub tcp_port: u16,
    pub discovery_port: u16,

    // Performance
    /// 0 = automatic (depends on link).
    pub parallel_streams: u8,
    pub chunk_size_mib: u32,
    /// Exact chunk size in KiB, used by tests (0 = use `chunk_size_mib`). Not in the UI.
    pub chunk_size_kib: u32,
    pub compression: Compression,
    /// MB/s, 0 = unlimited.
    pub bandwidth_limit_mbs: u32,

    // Security
    pub require_code_for_new: bool,

    // Notifications
    pub notifications: bool,
    pub notification_sound: bool,

    // History & advanced
    pub history_days: u32,
    pub log_level: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            device_name: default_device_name(),
            launch_at_startup: true,
            explorer_menu: true,
            start_minimized: false,
            close_to_tray: true,
            theme: Theme::System,
            receive_mode: ReceiveMode::Everyone,
            everyone_until: 0,
            save_dir: crate::paths::default_download_dir(),
            auto_accept_trusted: true,
            ask_save_location: false,
            open_folder_when_done: false,
            conflict_policy: ConflictPolicy::Rename,
            copy_text_to_clipboard: true,
            lan_enabled: true,
            ble_enabled: true,
            wifi_direct_enabled: true,
            wifi_direct_p2p_experimental: false,
            bluetooth_transfer_enabled: false,
            preferred_link: PreferredLink::Auto,
            tcp_port: 47800,
            discovery_port: 47801,
            parallel_streams: 0,
            chunk_size_mib: 1,
            chunk_size_kib: 0,
            compression: Compression::Auto,
            bandwidth_limit_mbs: 0,
            require_code_for_new: false,
            notifications: true,
            notification_sound: true,
            history_days: 90,
            log_level: "info".into(),
        }
    }
}

impl Settings {
    /// Loads settings, falling back to defaults for a missing/corrupt file or missing keys.
    pub fn load(path: &Path) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str::<Settings>(text.trim_start_matches('\u{feff}')) {
                Ok(mut s) => {
                    s.normalize();
                    s
                }
                Err(e) => {
                    tracing::warn!("settings file is invalid ({e}); using defaults");
                    Settings::default()
                }
            },
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }

    /// Ignore legacy desktop and mobile tuning overrides. Preserve discovery
    /// permissions, upload caps, custom ports and all receiving preferences.
    pub(crate) fn use_auto_transfer(&mut self) {
        self.preferred_link = PreferredLink::Auto;
        self.parallel_streams = 0;
        self.chunk_size_mib = 1;
        self.chunk_size_kib = 0;
        self.compression = Compression::Auto;
    }

    pub fn normalize(&mut self) {
        self.device_name = self.device_name.trim().chars().take(60).collect();
        if self.device_name.is_empty() {
            self.device_name = default_device_name();
        }
        self.chunk_size_mib = self.chunk_size_mib.clamp(1, 32);
        if self.chunk_size_kib != 0 {
            self.chunk_size_kib = self.chunk_size_kib.clamp(64, 32 * 1024);
        }
        self.parallel_streams = self.parallel_streams.min(8);
        // Files only travel over fast links (LAN / Wi-Fi Direct), never Bluetooth.
        self.bluetooth_transfer_enabled = false;
        if self.preferred_link == PreferredLink::Bluetooth {
            self.preferred_link = PreferredLink::Auto;
        }
        if self.tcp_port == 0 {
            self.tcp_port = 47800;
        }
        if self.discovery_port == 0 {
            self.discovery_port = 47801;
        }
        if self.save_dir.as_os_str().is_empty() {
            self.save_dir = crate::paths::default_download_dir();
        }
    }

    /// The mode in force right now ("Everyone for 10 minutes" expires).
    pub fn effective_receive_mode(&self) -> ReceiveMode {
        match self.receive_mode {
            ReceiveMode::EveryoneTimed if now_unix() >= self.everyone_until => {
                ReceiveMode::TrustedOnly
            }
            ReceiveMode::EveryoneTimed => ReceiveMode::Everyone,
            m => m,
        }
    }

    /// Switch receive mode, starting the 10 minute timer when needed.
    pub fn set_receive_mode(&mut self, mode: ReceiveMode) {
        self.receive_mode = mode;
        if mode == ReceiveMode::EveryoneTimed {
            self.everyone_until = now_unix() + 10 * 60;
        }
    }

    pub fn chunk_size(&self) -> u32 {
        if self.chunk_size_kib != 0 {
            return self.chunk_size_kib.clamp(64, 32 * 1024) * 1024;
        }
        self.chunk_size_mib.clamp(1, 32) * 1024 * 1024
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        let mut s = Settings::default();
        s.device_name = "Test PC".into();
        s.parallel_streams = 3;
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);

        // Missing keys fall back to defaults.
        std::fs::write(&p, "device_name = \"Only name\"\n").unwrap();
        let s2 = Settings::load(&p);
        assert_eq!(s2.device_name, "Only name");
        assert_eq!(s2.tcp_port, 47800);
    }

    #[test]
    fn auto_transfer_preserves_user_limits_and_radio_permissions() {
        let mut s = Settings {
            parallel_streams: 1,
            chunk_size_mib: 16,
            compression: Compression::Off,
            preferred_link: PreferredLink::WifiDirect,
            bandwidth_limit_mbs: 7,
            wifi_direct_enabled: false,
            ..Default::default()
        };
        s.use_auto_transfer();
        assert_eq!(s.parallel_streams, 0);
        assert_eq!(s.chunk_size(), 1 << 20);
        assert_eq!(s.compression, Compression::Auto);
        assert_eq!(s.preferred_link, PreferredLink::Auto);
        assert_eq!(s.bandwidth_limit_mbs, 7);
        assert!(!s.wifi_direct_enabled);
    }

    #[test]
    fn bluetooth_is_never_a_transfer_link() {
        let mut s = Settings::default();
        s.bluetooth_transfer_enabled = true;
        s.preferred_link = PreferredLink::Bluetooth;
        s.normalize();
        assert!(!s.bluetooth_transfer_enabled);
        assert_eq!(s.preferred_link, PreferredLink::Auto);
    }

    #[test]
    fn timed_mode_expires() {
        let mut s = Settings::default();
        s.receive_mode = ReceiveMode::EveryoneTimed;
        s.everyone_until = 1;
        assert_eq!(s.effective_receive_mode(), ReceiveMode::TrustedOnly);
        s.set_receive_mode(ReceiveMode::EveryoneTimed);
        assert_eq!(s.effective_receive_mode(), ReceiveMode::Everyone);
    }
}
