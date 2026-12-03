//! "Launch at startup" via HKCU\...\Run.

use anyhow::Result;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Sharee";

pub fn set(enabled: bool) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu.open_subkey_with_flags(RUN, KEY_READ | KEY_WRITE)?;
    if enabled {
        let exe = std::env::current_exe()?;
        key.set_value(NAME, &format!("\"{}\" --minimized", exe.display()))?;
    } else {
        let _ = key.delete_value(NAME);
    }
    Ok(())
}

pub fn is_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|k| k.get_value::<String, _>(NAME))
        .is_ok()
}
