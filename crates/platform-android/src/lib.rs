//! Android-only pieces of Sharee, with the same interface as `sharee-platform-win`.
//!
//! Notifications, Bluetooth and Wi-Fi Direct are Java APIs, so this crate does not call
//! the system itself: it queues events ([`host`]) that the Kotlin service
//! (`apps/flutter/android`) carries out, and receives the results from it.
#![cfg(target_os = "android")]

pub mod autostart;
pub mod firewall;
pub mod host;
pub mod radios;
pub mod shell;
pub mod toast;

use serde_json::json;
use std::path::{Path, PathBuf};

/// Windows needs this; Android does not.
pub fn init_com() {}

/// Opens a file with whatever app handles it.
pub fn shell_open(target: &str) {
    host::post(json!({ "event": "open", "path": target }));
}

/// Android file managers can't select a file, so this opens the Downloads view.
pub fn show_in_folder(path: &Path) {
    host::post(json!({ "event": "show_folder", "path": path.display().to_string() }));
}

/// Brings the app to the front.
pub fn show_app() {
    host::post(json!({ "event": "show" }));
}

pub fn copy_text(text: &str) {
    host::post(json!({ "event": "copy", "text": text }));
}

/// Makes received files show up in Photos, Files and other apps.
pub fn files_received(paths: &[PathBuf]) {
    let paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    host::post(json!({ "event": "received", "paths": paths }));
}
