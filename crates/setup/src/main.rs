//! Sharee Setup: one .exe that installs Sharee for the current user.
//!
//! * copies sharee-engine.exe, sharee-cli.exe and the Flutter UI (sharee_ui.exe + DLLs
//!   + data/) to %LOCALAPPDATA%\Programs\Sharee
//! * Start menu shortcut, entry in Settings › Apps (with an uninstaller)
//! * allows Sharee through Windows Firewall for the local network (one UAC prompt)
//! * starts the engine daemon and the UI; the daemon registers "Send with Sharee",
//!   start-up and notifications
//!
//! `sharee-setup.exe /S` installs silently; `--uninstall` (or running the installed
//! "Uninstall Sharee.exe") removes everything.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod win;

mod payload;

fn main() {
    #[cfg(windows)]
    win::run();
    #[cfg(not(windows))]
    eprintln!("Sharee Setup runs on Windows only.");
}
