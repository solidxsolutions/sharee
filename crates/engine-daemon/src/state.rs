//! The bridge state model: everything the Flutter UI renders.
//!
//! This is the JSON-state port of the old Slint app's controller: engine
//! events update [`StateModel`] exactly like they used to update the Slint globals, and
//! [`StateModel::snapshot`] renders the whole thing as one JSON object (the snapshot
//! schema of `docs/ENGINE_BRIDGE_PROTOCOL.md`). The UI replaces its state wholesale, so
//! there is no incremental patching.

use std::collections::{HashSet, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use sharee_core::engine::{IncomingRequest, LinkKind, TransferState};
use sharee_core::history::HistoryEntry;
use sharee_core::settings::{
    Compression, ConflictPolicy, PreferredLink, ReceiveMode, Theme as ThemeSetting,
};
use sharee_core::util::{format_bytes, format_eta, format_speed, initials};
use sharee_core::{DeviceId, Engine, Settings, TransferId};

use crate::platform::firewall::FirewallStatus;

/// The protocol's `version` fields: the daemon package version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// One transfer row (the old Slint `Row`).
#[derive(Clone)]
pub struct Row {
    pub id: TransferId,
    pub incoming: bool,
    pub title: String,
    pub peer: String,
    pub peer_id: Option<DeviceId>,
    pub link: LinkKind,
    pub state: TransferState,
    pub done: u64,
    pub total: u64,
    pub speed: f64,
    pub message: String,
    pub paths: Vec<PathBuf>,
    pub sources: Vec<PathBuf>,
    pub code: Option<String>,
}

/// A device the user added by IP address ("manual:" peer IDs, like the Slint app).
#[derive(Clone)]
pub struct ManualPeer {
    pub addr: SocketAddr,
}

/// All UI state that is not read straight from the engine.
pub struct StateModel {
    pub rows: Vec<Row>,
    pub incoming: VecDeque<IncomingRequest>,
    pub current: Option<IncomingRequest>,
    pub busy: HashSet<String>,
    pub manual: Vec<ManualPeer>,
    pub invite: Option<(DeviceId, [u8; 6], String)>,
    pub radio_status: String,
    pub firewall: Option<FirewallStatus>,
    pub text: Option<(String, String)>,
    /// Cached `receive_detail` text (it changes when the timed receive mode expires).
    pub receive_detail: String,
    /// Files waiting for the user to pick a device, and their total size.
    pub staged: Vec<PathBuf>,
    pub staged_bytes: u64,
}

impl StateModel {
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            incoming: VecDeque::new(),
            current: None,
            busy: HashSet::new(),
            manual: Vec::new(),
            invite: None,
            radio_status: String::new(),
            firewall: None,
            text: None,
            receive_detail: String::new(),
            staged: Vec::new(),
            staged_bytes: 0,
        }
    }

    /// Builds the full `state` snapshot (protocol §"Snapshot schema").
    pub fn snapshot(&self, engine: &Engine) -> Value {
        let settings = engine.settings();
        json!({
            "device": {
                "name": settings.device_name.clone(),
                "id": engine.device_id().to_hex(),
                "fingerprint": engine.fingerprint_display(),
                "port": engine.port(),
                "address": sharee_core::discovery::primary_ipv4()
                    .map(|ip| format!("{ip}:{}", engine.port()))
                    .unwrap_or_default(),
                "version": VERSION,
            },
            "peers": self.peers_json(engine),
            "scanning": settings.lan_enabled || settings.ble_enabled,
            "radio_status": self.radio_status.clone(),
            "banner": firewall_banner(&self.firewall).0,
            "banner_fix": firewall_banner(&self.firewall).1,
            "active_count": self.rows.iter().filter(|r| !r.state.is_final()).count(),
            "transfers": self.rows.iter().map(transfer_json).collect::<Vec<_>>(),
            "history": history_json(engine),
            "trusted": trusted_json(engine),
            "settings": settings_json(&settings, &self.firewall),
            "staged": staged_json(&self.staged, self.staged_bytes),
            "incoming": self
                .current
                .as_ref()
                .map(|r| incoming_json(r, &settings, self.incoming.len())),
            "text": self
                .text
                .as_ref()
                .map(|(from, body)| json!({ "from": from, "body": body })),
            "invite": self
                .invite
                .as_ref()
                .map(|(_, _, name)| json!({ "peer": name })),
        })
    }

    fn peers_json(&self, engine: &Engine) -> Vec<Value> {
        let peers = engine.peers();
        let trusted: HashSet<String> = engine.trusted().into_iter().map(|t| t.id).collect();
        let mut items: Vec<Value> = Vec::new();
        for p in &peers {
            let id = p.id.to_hex();
            let lan = p.has_lan();
            let ble = p.has_ble();
            let direct = !lan && p.has_wfd();
            let bt = p.has_bt();
            let status = if self.busy.contains(&id) {
                "Connecting…"
            } else if !p.receiving {
                "Not receiving"
            } else if lan {
                "On your network"
            } else if direct {
                "Nearby, direct Wi-Fi"
            } else if bt {
                "Nearby, via Bluetooth"
            } else {
                "Nearby"
            };
            let signal = p
                .rssi
                .map(|r| {
                    if r >= -55 {
                        4
                    } else if r >= -67 {
                        3
                    } else if r >= -78 {
                        2
                    } else {
                        1
                    }
                })
                .unwrap_or(-1);
            items.push(json!({
                "id": id,
                "name": p.name.clone(),
                "initials": initials(&p.name),
                "status": status,
                "lan": lan,
                "ble": ble,
                "direct": direct,
                "bt": bt,
                "receiving": p.receiving,
                "trusted": trusted.contains(&id),
                "busy": self.busy.contains(&id),
                "signal": signal,
            }));
        }
        for m in &self.manual {
            if peers.iter().any(|p| p.addrs().contains(&m.addr)) {
                continue;
            }
            let id = format!("manual:{}", m.addr);
            items.push(json!({
                "id": id,
                "name": m.addr.ip().to_string(),
                "initials": "IP",
                "status": if self.busy.contains(&id) { "Connecting…" } else { "Added by address" },
                "lan": true,
                "ble": false,
                "direct": false,
                "bt": false,
                "receiving": true,
                "trusted": false,
                "busy": self.busy.contains(&id),
                "signal": -1,
            }));
        }
        items
    }
}

/// The files waiting to be sent, or null.
pub fn staged_json(paths: &[PathBuf], bytes: u64) -> Value {
    let name = |p: &PathBuf| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.display().to_string())
    };
    match paths {
        [] => Value::Null,
        _ => json!({
            "count": paths.len(),
            "label": if paths.len() == 1 { name(&paths[0]) } else { format!("{} items", paths.len()) },
            "names": paths.iter().take(4).map(name).collect::<Vec<_>>().join(", "),
            "size": if bytes > 0 { format_bytes(bytes) } else { String::new() },
        }),
    }
}

pub fn transfer_json(r: &Row) -> Value {
    let progress: f64 = if r.total > 0 {
        r.done as f64 / r.total as f64
    } else if r.state == TransferState::Done {
        1.0
    } else {
        0.0
    };
    let paused = r.state == TransferState::Cancelled && r.message == "Paused";
    let detail = match r.state {
        TransferState::Transferring => {
            let eta = if r.speed > 0.0 {
                format_eta((r.total.saturating_sub(r.done)) as f64 / r.speed)
            } else {
                String::new()
            };
            format!(
                "{:.0}%  ·  {}  ·  {}",
                progress * 100.0,
                format_speed(r.speed),
                eta
            )
        }
        TransferState::Done => format!(
            "{}  ·  avg {}",
            format_bytes(r.total),
            format_speed(r.speed)
        ),
        _ if r.total > 0 => format!("{} of {}", format_bytes(r.done), format_bytes(r.total)),
        _ => String::new(),
    };
    let state = match r.state {
        TransferState::Failed | TransferState::Declined => {
            format!("{}: {}", r.state.label(), r.message)
        }
        TransferState::Cancelled if paused => "Paused".to_string(),
        TransferState::Cancelled => {
            if r.message.is_empty() {
                "Cancelled".to_string()
            } else {
                r.message.clone()
            }
        }
        s => s.label().to_string(),
    };
    json!({
        "id": r.id.to_string(),
        "incoming": r.incoming,
        "title": r.title.clone(),
        "peer": r.peer.clone(),
        "link": r.link.label(),
        "state": state,
        "detail": detail,
        "progress": progress,
        "indeterminate": matches!(
            r.state,
            TransferState::Connecting | TransferState::WaitingForAccept | TransferState::Finishing
        ),
        "active": !r.state.is_final(),
        "done": r.state == TransferState::Done,
        "failed": matches!(r.state, TransferState::Failed | TransferState::Declined),
        "paused": paused,
        "can_pause": !r.incoming && r.state == TransferState::Transferring,
        "code": if r.state == TransferState::WaitingForAccept {
            r.code.clone().unwrap_or_default()
        } else {
            String::new()
        },
    })
}

pub fn incoming_json(req: &IncomingRequest, settings: &Settings, queued: usize) -> Value {
    let detail = if req.file_count == 0 {
        format!("Text  ·  via {}", req.link.label())
    } else {
        format!(
            "{}  ·  {} file{}  ·  via {}",
            format_bytes(req.total_bytes),
            req.file_count,
            if req.file_count == 1 { "" } else { "s" },
            req.link.label()
        )
    };
    json!({
        "peer": req.peer_name.clone(),
        "initials": initials(&req.peer_name),
        "title": req.title.clone(),
        "detail": detail,
        "names": if req.names.len() > 1 { req.names.join(", ") } else { String::new() },
        "text": req.text.clone().unwrap_or_default(),
        "code": req.code.clone(),
        "trusted": req.trusted,
        "need_code": settings.require_code_for_new,
        "queue": if queued > 0 { format!("+{queued} more waiting") } else { String::new() },
    })
}

pub fn history_json(engine: &Engine) -> Vec<Value> {
    engine
        .history()
        .into_iter()
        .map(|e: HistoryEntry| {
            let exists = e
                .paths
                .first()
                .map(|p| sharee_core::transfer::handles::exists(Path::new(p)))
                .unwrap_or(false);
            let status = if e.ok {
                format!("via {}", e.link)
            } else if e.message.is_empty() {
                "Not completed".to_string()
            } else {
                e.message.clone()
            };
            json!({
                "id": e.id.to_string(),
                "incoming": e.incoming,
                "title": e.title,
                "peer": e.peer_name,
                "when": when(e.time),
                "size": format_bytes(e.bytes),
                "ok": e.ok,
                "status": status,
                "can_open": e.incoming && e.ok && exists,
                "can_resend": !e.incoming && exists,
            })
        })
        .collect()
}

pub fn trusted_json(engine: &Engine) -> Vec<Value> {
    engine
        .trusted()
        .into_iter()
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "fingerprint": t.fingerprint.chars().take(16).collect::<String>(),
                "added": when(t.added),
            })
        })
        .collect()
}

pub fn settings_json(s: &Settings, fw: &Option<FirewallStatus>) -> Value {
    let (fw_text, fw_ok) = firewall_status(fw);
    json!({
        "device_name": s.device_name,
        "receive_mode": mode_index(s.receive_mode),
        "receive_detail": receive_detail(s),
        "save_dir": s.save_dir.display().to_string(),
        "auto_accept_trusted": s.auto_accept_trusted,
        "ask_save_location": s.ask_save_location,
        "open_folder_when_done": s.open_folder_when_done,
        "conflict_policy": match s.conflict_policy {
            ConflictPolicy::Rename => 0,
            ConflictPolicy::Overwrite => 1,
            ConflictPolicy::Skip => 2,
        },
        "copy_text_to_clipboard": s.copy_text_to_clipboard,
        "lan_enabled": s.lan_enabled,
        "ble_enabled": s.ble_enabled,
        "wifi_direct_enabled": s.wifi_direct_enabled,
        "bluetooth_transfer_enabled": s.bluetooth_transfer_enabled,
        "preferred_link": match s.preferred_link {
            PreferredLink::Auto | PreferredLink::Bluetooth => 0,
            PreferredLink::Lan => 1,
            PreferredLink::WifiDirect => 2,
        },
        "tcp_port": s.tcp_port,
        "parallel_streams": s.parallel_streams,
        "chunk_size_mib": s.chunk_size_mib,
        "compression": match s.compression {
            Compression::Auto => "auto",
            Compression::Off => "off",
            Compression::On => "on",
        },
        "bandwidth_limit_mbs": s.bandwidth_limit_mbs,
        "require_code_for_new": s.require_code_for_new,
        "notifications": s.notifications,
        "notification_sound": s.notification_sound,
        "launch_at_startup": s.launch_at_startup,
        "start_minimized": s.start_minimized,
        "close_to_tray": s.close_to_tray,
        "theme": match s.theme {
            ThemeSetting::System => 0,
            ThemeSetting::Light => 1,
            ThemeSetting::Dark => 2,
        },
        "explorer_menu": s.explorer_menu,
        "log_level": s.log_level,
        "history_days": s.history_days,
        "firewall_status": fw_text,
        "firewall_ok": fw_ok,
    })
}

// --------------------------------------------------------------- small helpers

pub fn mode_index(m: ReceiveMode) -> i64 {
    match m {
        ReceiveMode::Off => 0,
        ReceiveMode::TrustedOnly => 1,
        ReceiveMode::EveryoneTimed => 2,
        ReceiveMode::Everyone => 3,
    }
}

pub fn mode_from(i: i32) -> ReceiveMode {
    match i {
        0 => ReceiveMode::Off,
        1 => ReceiveMode::TrustedOnly,
        2 => ReceiveMode::EveryoneTimed,
        _ => ReceiveMode::Everyone,
    }
}

/// The settings page's explanation under "Who can send to you".
pub fn receive_detail(s: &Settings) -> String {
    match s.receive_mode {
        ReceiveMode::Off => "You're invisible; nobody can send to you.".to_string(),
        ReceiveMode::TrustedOnly => "Only devices you trust can send to you.".to_string(),
        ReceiveMode::Everyone => "Anyone nearby can ask to send you files.".to_string(),
        ReceiveMode::EveryoneTimed => {
            if s.effective_receive_mode() == ReceiveMode::Everyone {
                use chrono::{Local, TimeZone};
                let until = Local
                    .timestamp_opt(s.everyone_until as i64, 0)
                    .single()
                    .map(|t| t.format("%H:%M").to_string())
                    .unwrap_or_default();
                format!("Everyone until {until}, then trusted devices only.")
            } else {
                "The 10 minutes are over: trusted devices only.".to_string()
            }
        }
    }
}

/// Human relative/absolute time, like the Slint controller's `when()`.
pub fn when(ts: u64) -> String {
    use chrono::{Local, TimeZone};
    let Some(t) = Local.timestamp_opt(ts as i64, 0).single() else {
        return String::new();
    };
    let now = Local::now();
    let days = (now.date_naive() - t.date_naive()).num_days();
    match days {
        0 => t.format("%H:%M").to_string(),
        1 => format!("Yesterday {}", t.format("%H:%M")),
        2..=6 => t.format("%a %H:%M").to_string(),
        _ => t.format("%-d %b %Y").to_string(),
    }
}

/// (banner text, banner has a "Fix" button) for the Nearby page.
pub fn firewall_banner(fw: &Option<FirewallStatus>) -> (String, bool) {
    match fw {
        Some(FirewallStatus::Blocked) => (
            "Windows Firewall is blocking Sharee, so other PCs can't send to you.".to_string(),
            true,
        ),
        Some(FirewallStatus::Missing) => (
            "Allow Sharee through Windows Firewall so other PCs can send to you (one admin prompt)."
                .to_string(),
            true,
        ),
        _ => (String::new(), false),
    }
}

/// (status line, ok) for the settings page.
pub fn firewall_status(fw: &Option<FirewallStatus>) -> (String, bool) {
    match fw {
        Some(FirewallStatus::Blocked) => (
            "Blocked: other PCs can't connect to this one".to_string(),
            false,
        ),
        Some(FirewallStatus::Missing) => (
            "Not set up: Windows may block incoming transfers".to_string(),
            false,
        ),
        Some(FirewallStatus::Ok) => ("Sharee is allowed on your local network".to_string(), true),
        _ => ("Unknown".to_string(), true),
    }
}

// --------------------------------------------------------------- settings.set

fn bool_value(v: &Value) -> Result<bool, String> {
    v.as_bool()
        .ok_or_else(|| "expected true or false".to_string())
}

fn int_value(v: &Value) -> Result<i64, String> {
    if let Some(i) = v.as_i64() {
        return Ok(i);
    }
    if let Some(u) = v.as_u64() {
        return Ok(u as i64);
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() {
            return Ok(f as i64);
        }
    }
    Err("expected a number".to_string())
}

fn str_value(v: &Value) -> Result<String, String> {
    v.as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "expected a string".to_string())
}

fn compression_value(v: &Value) -> Result<Compression, String> {
    if let Some(s) = v.as_str() {
        return match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(Compression::Auto),
            "off" | "none" => Ok(Compression::Off),
            "on" | "always" => Ok(Compression::On),
            other => Err(format!("unknown compression: {other}")),
        };
    }
    match int_value(v)? {
        0 => Ok(Compression::Auto),
        1 => Ok(Compression::Off),
        2 => Ok(Compression::On),
        i => Err(format!("unknown compression: {i}")),
    }
}

fn theme_value(v: &Value) -> Result<ThemeSetting, String> {
    if let Some(s) = v.as_str() {
        return match s.to_ascii_lowercase().as_str() {
            "system" | "auto" => Ok(ThemeSetting::System),
            "light" => Ok(ThemeSetting::Light),
            "dark" => Ok(ThemeSetting::Dark),
            other => Err(format!("unknown theme: {other}")),
        };
    }
    match int_value(v)? {
        0 => Ok(ThemeSetting::System),
        1 => Ok(ThemeSetting::Light),
        2 => Ok(ThemeSetting::Dark),
        i => Err(format!("unknown theme: {i}")),
    }
}

fn preferred_link_value(v: &Value) -> Result<PreferredLink, String> {
    if let Some(s) = v.as_str() {
        return match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(PreferredLink::Auto),
            "lan" | "wifi" => Ok(PreferredLink::Lan),
            "wifi-direct" | "wifi_direct" | "direct" => Ok(PreferredLink::WifiDirect),
            "bluetooth" | "bt" => Ok(PreferredLink::Bluetooth),
            other => Err(format!("unknown preferred_link: {other}")),
        };
    }
    match int_value(v)? {
        0 => Ok(PreferredLink::Auto),
        1 => Ok(PreferredLink::Lan),
        2 => Ok(PreferredLink::WifiDirect),
        3 => Ok(PreferredLink::Bluetooth),
        i => Err(format!("unknown preferred_link: {i}")),
    }
}

/// Applies one `settings.set` key to `s` (mirrors `sharee_core::settings`, protocol
/// §"settings.set keys"). Returns an optional warning to send back to the UI.
pub fn apply_setting(s: &mut Settings, key: &str, value: &Value) -> Result<Option<String>, String> {
    match key {
        "device_name" => s.device_name = str_value(value)?,
        "receive_mode" => {
            let mode = mode_from(int_value(value)? as i32);
            if s.receive_mode != mode {
                s.set_receive_mode(mode);
            }
        }
        "save_dir" => {
            let p = PathBuf::from(str_value(value)?);
            if !p.as_os_str().is_empty() {
                s.save_dir = p;
            }
        }
        "auto_accept_trusted" => s.auto_accept_trusted = bool_value(value)?,
        "ask_save_location" => s.ask_save_location = bool_value(value)?,
        "open_folder_when_done" => s.open_folder_when_done = bool_value(value)?,
        "conflict_policy" => {
            s.conflict_policy = match int_value(value)? {
                0 => ConflictPolicy::Rename,
                1 => ConflictPolicy::Overwrite,
                2 => ConflictPolicy::Skip,
                i => return Err(format!("unknown conflict_policy: {i}")),
            }
        }
        "copy_text_to_clipboard" => s.copy_text_to_clipboard = bool_value(value)?,
        "lan_enabled" => s.lan_enabled = bool_value(value)?,
        "ble_enabled" => s.ble_enabled = bool_value(value)?,
        "wifi_direct_enabled" => s.wifi_direct_enabled = bool_value(value)?,
        "bluetooth_transfer_enabled" => s.bluetooth_transfer_enabled = bool_value(value)?,
        "preferred_link" => s.preferred_link = preferred_link_value(value)?,
        "tcp_port" => {
            s.tcp_port = (int_value(value)? as i64).clamp(1024, 65000) as u16;
            // The discovery port stays the same on every PC, or they would never meet.
            return Ok(Some(
                "The new port is used after Sharee restarts".to_string(),
            ));
        }
        "parallel_streams" => {
            s.parallel_streams = (int_value(value)? as i64).clamp(0, 8) as u8;
        }
        "chunk_size_mib" => {
            s.chunk_size_mib = (int_value(value)? as i64).clamp(1, 32) as u32;
        }
        "compression" => s.compression = compression_value(value)?,
        "bandwidth_limit_mbs" => {
            s.bandwidth_limit_mbs = int_value(value)?.max(0) as u32;
        }
        "require_code_for_new" => s.require_code_for_new = bool_value(value)?,
        "notifications" => s.notifications = bool_value(value)?,
        "notification_sound" => s.notification_sound = bool_value(value)?,
        "launch_at_startup" => s.launch_at_startup = bool_value(value)?,
        "start_minimized" => s.start_minimized = bool_value(value)?,
        "close_to_tray" => s.close_to_tray = bool_value(value)?,
        "theme" => s.theme = theme_value(value)?,
        "explorer_menu" => s.explorer_menu = bool_value(value)?,
        "log_level" => {
            let l = str_value(value)?.to_ascii_lowercase();
            if !["error", "warn", "info", "debug"].contains(&l.as_str()) {
                return Err(format!("unknown log_level: {l}"));
            }
            s.log_level = l;
        }
        "history_days" => s.history_days = (int_value(value)? as i64).clamp(0, 3650) as u32,
        other => return Err(format!("unknown setting: {other}")),
    }
    Ok(None)
}

/// A transfer's id is a decimal `u64` string in the JSON protocol.
pub fn parse_transfer_id(v: &Value) -> Result<TransferId, String> {
    if let Some(s) = v.as_str() {
        return s
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("bad transfer id: {s}"));
    }
    int_value(v)
        .map(|i| i as u64)
        .map_err(|_| "bad transfer id".to_string())
}
