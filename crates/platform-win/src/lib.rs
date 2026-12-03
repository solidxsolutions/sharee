//! Windows-only pieces of Sharee:
//!
//! * [`ble`] — Bluetooth LE presence/invite beacons and scanning (WinRT).
//! * [`wifi_direct`] + [`wlan`] — "no-router mode": a Wi-Fi Direct legacy group that the
//!   other PC joins as an ordinary Wi-Fi network.
//! * [`rfcomm`] — Bluetooth Classic sockets (Winsock `AF_BTH`) as a slow fallback.
//! * [`radios`] — ties them to the engine and picks the best link for a peer.
//! * [`toast`], [`autostart`], [`shell`], [`firewall`] — desktop integration.
#![cfg(windows)]

pub mod autostart;
pub mod ble;
pub mod bt;
pub mod firewall;
pub mod radios;
pub mod rfcomm;
pub mod shell;
pub mod toast;
pub mod wifi_direct;
pub mod wlan;

/// Lets every thread use WinRT/COM without its own initialisation (implicit MTA).
pub fn init_com() {
    unsafe {
        let mut cookie = std::ptr::null_mut();
        let _ = windows_sys::Win32::System::Com::CoIncrementMTAUsage(&mut cookie);
    }
}

/// Opens a URL, folder or file with the shell (`ms-settings:` links included).
pub fn shell_open(target: &str) {
    let _ = std::process::Command::new("explorer.exe").arg(target).spawn();
}

/// Opens Explorer with `path` selected.
pub fn show_in_folder(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", path.display()))
        .spawn();
}

/// True when Windows apps are set to dark mode.
pub fn system_dark_mode() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|v| v == 0)
        .unwrap_or(false)
}

/// Waits (≤ 15 s) for another process to exit — used when Sharee restarts itself.
pub fn wait_for_process_exit(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 15_000);
            CloseHandle(h);
        }
    }
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
