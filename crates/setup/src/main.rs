//! Sharee Setup: one .exe that installs Sharee for the current user.
//!
//! * copies sharee.exe and sharee-cli.exe to %LOCALAPPDATA%\Programs\Sharee
//! * Start menu shortcut, entry in Settings › Apps (with an uninstaller)
//! * allows Sharee through Windows Firewall for the local network (one UAC prompt)
//! * starts Sharee, which registers "Send with Sharee", start-up and notifications
//!
//! `sharee-setup.exe /S` installs silently; `--uninstall` (or running the installed
//! "Uninstall Sharee.exe") removes everything.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    win::run();
    #[cfg(not(windows))]
    eprintln!("Sharee Setup runs on Windows only.");
}
