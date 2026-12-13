//! Explorer integration: right-click → "Send with Sharee" for files and folders.
//! (Windows 11 shows classic verbs under "Show more options".)

use anyhow::Result;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const TARGETS: [&str; 2] = [r"Software\Classes\*\shell\Sharee", r"Software\Classes\Directory\shell\Sharee"];

pub fn register_context_menu() -> Result<()> {
    let exe = std::env::current_exe()?;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for t in TARGETS {
        let (k, _) = hkcu.create_subkey(t)?;
        k.set_value("", &"Send with Sharee")?;
        k.set_value("Icon", &format!("\"{}\",0", exe.display()))?;
        k.set_value("MultiSelectModel", &"Player")?;
        let (c, _) = hkcu.create_subkey(format!(r"{t}\command"))?;
        c.set_value("", &format!("\"{}\" --send \"%1\"", exe.display()))?;
    }
    Ok(())
}

pub fn unregister_context_menu() {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for t in TARGETS {
        let _ = hkcu.delete_subkey_all(t);
    }
}

pub fn context_menu_registered() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(TARGETS[0]).is_ok()
}
