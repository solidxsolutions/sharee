//! Unit tests for the pure bridge-state mapping (no engine/network involved).

use serde_json::json;

use sharee_core::engine::{IncomingRequest, LinkKind, TransferState};
use sharee_core::settings::{
    Compression, ConflictPolicy, PreferredLink, ReceiveMode, Theme as ThemeSetting,
};
use sharee_core::{DeviceId, Settings};
use sharee_platform_win::firewall::FirewallStatus;

use crate::state::{
    apply_setting, firewall_banner, firewall_status, incoming_json, mode_from, mode_index,
    parse_transfer_id, receive_detail, settings_json, transfer_json, when, Row,
};

fn row(state: TransferState, message: &str) -> Row {
    Row {
        id: 42,
        incoming: false,
        title: "photos.zip".into(),
        peer: "Laptop".into(),
        peer_id: None,
        link: LinkKind::Lan,
        state,
        done: 50,
        total: 100,
        speed: 0.0,
        message: message.into(),
        paths: Vec::new(),
        sources: Vec::new(),
        code: None,
    }
}

#[test]
fn mode_index_round_trips() {
    for mode in ReceiveMode::ALL {
        assert_eq!(mode_from(mode_index(mode) as i32), mode);
    }
}

#[test]
fn transfer_json_fields() {
    let transferring = transfer_json(&row(TransferState::Transferring, ""));
    assert_eq!(transferring["id"], "42");
    assert!((transferring["progress"].as_f64().unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(transferring["active"], true);
    assert_eq!(transferring["can_pause"], true);
    assert_eq!(transferring["indeterminate"], false);

    let paused = transfer_json(&row(TransferState::Cancelled, "Paused"));
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["active"], false);
    assert!(paused["state"].as_str().unwrap().contains("Paused"));

    let mut done_row = row(TransferState::Done, "");
    done_row.done = 100;
    let done = transfer_json(&done_row);
    assert_eq!(done["done"], true);
    assert_eq!(done["progress"], 1.0);

    let failed = transfer_json(&row(TransferState::Failed, "disk full"));
    assert_eq!(failed["failed"], true);
    assert!(failed["state"].as_str().unwrap().contains("disk full"));
}

#[test]
fn settings_set_maps_keys() {
    let mut settings = Settings::default();
    apply_setting(&mut settings, "theme", &json!(2)).unwrap();
    assert_eq!(settings.theme, ThemeSetting::Dark);
    apply_setting(&mut settings, "theme", &json!("light")).unwrap();
    assert_eq!(settings.theme, ThemeSetting::Light);
    apply_setting(&mut settings, "receive_mode", &json!(1)).unwrap();
    assert_eq!(settings.receive_mode, ReceiveMode::TrustedOnly);
    apply_setting(&mut settings, "compression", &json!("on")).unwrap();
    assert_eq!(settings.compression, Compression::On);
    apply_setting(&mut settings, "conflict_policy", &json!(1)).unwrap();
    assert_eq!(settings.conflict_policy, ConflictPolicy::Overwrite);
    apply_setting(&mut settings, "preferred_link", &json!(2)).unwrap();
    assert_eq!(settings.preferred_link, PreferredLink::WifiDirect);
    apply_setting(&mut settings, "bluetooth_transfer_enabled", &json!(true)).unwrap();
    let warning = apply_setting(&mut settings, "tcp_port", &json!(50000)).unwrap();
    assert_eq!(settings.tcp_port, 50000);
    // Every PC keeps listening for the others on the same discovery port.
    assert_eq!(settings.discovery_port, Settings::default().discovery_port);
    assert!(warning.is_some());
    assert!(apply_setting(&mut settings, "nope", &json!(1)).is_err());
    assert!(apply_setting(&mut settings, "theme", &json!(9)).is_err());
    assert!(apply_setting(&mut settings, "auto_accept_trusted", &json!("yes")).is_err());
}

#[test]
fn timed_receive_mode_expires_in_the_detail() {
    let mut settings = Settings::default();
    settings.receive_mode = ReceiveMode::EveryoneTimed;
    settings.everyone_until = 1;
    assert!(receive_detail(&settings).contains("10 minutes are over"));
    settings.set_receive_mode(ReceiveMode::EveryoneTimed);
    assert!(receive_detail(&settings).contains("Everyone until"));
}

#[test]
fn firewall_mapping() {
    assert!(firewall_banner(&Some(FirewallStatus::Blocked)).1);
    assert!(!firewall_banner(&Some(FirewallStatus::Ok))
        .0
        .contains("Firewall"));
    assert!(firewall_banner(&None).0.is_empty());
    let (text, ok) = firewall_status(&None);
    assert_eq!(text, "Unknown");
    assert!(ok);
    let (text, ok) = firewall_status(&Some(FirewallStatus::Missing));
    assert!(text.contains("Not set up"));
    assert!(!ok);
}

#[test]
fn settings_json_has_every_protocol_key() {
    let value = settings_json(&Settings::default(), &Some(FirewallStatus::Ok));
    for key in [
        "device_name",
        "receive_mode",
        "receive_detail",
        "save_dir",
        "auto_accept_trusted",
        "ask_save_location",
        "open_folder_when_done",
        "conflict_policy",
        "copy_text_to_clipboard",
        "lan_enabled",
        "ble_enabled",
        "wifi_direct_enabled",
        "bluetooth_transfer_enabled",
        "preferred_link",
        "tcp_port",
        "parallel_streams",
        "chunk_size_mib",
        "compression",
        "bandwidth_limit_mbs",
        "require_code_for_new",
        "notifications",
        "notification_sound",
        "launch_at_startup",
        "start_minimized",
        "close_to_tray",
        "theme",
        "explorer_menu",
        "log_level",
        "history_days",
        "firewall_status",
        "firewall_ok",
    ] {
        assert!(
            value.get(key).is_some(),
            "settings snapshot is missing {key}"
        );
    }
    assert_eq!(value["compression"], "auto");
    assert_eq!(value["theme"], 0);
    assert_eq!(value["firewall_ok"], true);
}

#[test]
fn incoming_json_matches_dialog_schema() {
    let request = IncomingRequest {
        transfer: 7,
        peer_id: DeviceId([9; 8]),
        peer_name: "Office Laptop".into(),
        trusted: false,
        code: "123 456".into(),
        title: "photos.zip".into(),
        file_count: 3,
        total_bytes: 1_500_000,
        names: vec!["a.zip".into(), "b.txt".into()],
        text: None,
        link: LinkKind::Lan,
        ask_save_location: false,
    };
    let mut settings = Settings::default();
    settings.require_code_for_new = true;
    let value = incoming_json(&request, &settings, 2);
    assert_eq!(value["peer"], "Office Laptop");
    assert_eq!(value["initials"], "OL");
    assert_eq!(value["need_code"], true);
    assert_eq!(value["queue"], "+2 more waiting");
    assert_eq!(value["code"], "123 456");
    assert!(value["detail"].as_str().unwrap().contains("3 files"));
    assert!(value["names"].as_str().unwrap().contains("a.zip"));
}

#[test]
fn parse_transfer_id_accepts_strings_and_numbers() {
    assert_eq!(parse_transfer_id(&json!("123")).unwrap(), 123);
    assert_eq!(parse_transfer_id(&json!(456)).unwrap(), 456);
    assert!(parse_transfer_id(&json!("abc")).is_err());
}

#[test]
fn when_formats_today_as_time() {
    let now = sharee_core::util::now_unix();
    let text = when(now);
    assert_eq!(text.len(), 5, "expected HH:MM, got {text}");
    assert_eq!(text.chars().nth(2), Some(':'));
}

#[test]
fn staged_files_summary() {
    use crate::state::staged_json;
    assert!(staged_json(&[], 0).is_null());
    let one = staged_json(&["C:/a/photo.jpg".into()], 2_000_000);
    assert_eq!(one["count"], 1);
    assert_eq!(one["label"], "photo.jpg");
    let two = staged_json(&["C:/a.txt".into(), "C:/b.txt".into()], 0);
    assert_eq!(two["label"], "2 items");
    assert_eq!(two["names"], "a.txt, b.txt");
    assert_eq!(two["size"], "");
}
