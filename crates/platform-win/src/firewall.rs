//! Windows Firewall: check that Sharee may receive connections, and fix it (one UAC
//! prompt) when it may not.
//!
//! Inbound traffic is allowed for the Sharee executable from the local subnet only, on
//! every profile — Wi-Fi networks are often "Public", and so are Wi-Fi Direct links.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const RULE_TCP: &str = "Sharee (TCP-In)";
pub const RULE_UDP: &str = "Sharee (UDP-In)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirewallStatus {
    /// Our allow rules exist and nothing blocks the program.
    Ok,
    /// No rules yet (Windows will prompt on first use, or block silently).
    Missing,
    /// A block rule for the program exists (someone pressed Cancel on the prompt).
    Blocked,
    Unknown,
}

fn netsh(args: &[&str]) -> Option<String> {
    let out = Command::new("netsh")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn rule_text(name: &str) -> Option<String> {
    netsh(&["advfirewall", "firewall", "show", "rule", &format!("name={name}"), "verbose"])
}

fn mentions_block_for(text: &str, exe: &str) -> bool {
    // Rules are separated by blank lines; look for a block rule naming our program.
    let exe = exe.to_lowercase();
    text.replace("\r\n", "\n").split("\n\n").any(|r| {
        let lower = r.to_lowercase();
        let is_block = lower
            .lines()
            .any(|l| l.trim_start().starts_with("action") && l.trim_end().ends_with("block"));
        is_block && lower.contains(&exe)
    })
}

pub fn status(exe: &Path) -> FirewallStatus {
    let exe_s = exe.display().to_string();
    let Some(tcp) = rule_text(RULE_TCP) else {
        return FirewallStatus::Unknown;
    };
    // Windows names auto-created rules after the file description ("Sharee") or file name.
    let stem = exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    for name in [stem.as_str(), "Sharee", "sharee.exe"] {
        if let Some(t) = rule_text(name) {
            if mentions_block_for(&t, &exe_s) {
                return FirewallStatus::Blocked;
            }
        }
    }
    if tcp.to_lowercase().contains(&exe_s.to_lowercase()) {
        FirewallStatus::Ok
    } else {
        FirewallStatus::Missing
    }
}

/// The commands the elevated fix runs (also used by the installer).
pub fn fix_commands(exe: &Path) -> Vec<String> {
    let p = exe.display();
    vec![
        format!(r#"netsh advfirewall firewall delete rule name=all program="{p}""#),
        format!(r#"netsh advfirewall firewall add rule name="{RULE_TCP}" dir=in action=allow program="{p}" protocol=TCP remoteip=LocalSubnet profile=any"#),
        format!(r#"netsh advfirewall firewall add rule name="{RULE_UDP}" dir=in action=allow program="{p}" protocol=UDP remoteip=LocalSubnet profile=any"#),
    ]
}

/// Runs the fix elevated (shows a UAC prompt). Returns false if the user declined.
pub fn fix_elevated(exe: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let script = fix_commands(exe).join(" & ");
    let params = format!("/c {script}");
    let verb = crate::wide("runas");
    let file = crate::wide("cmd.exe");
    let params = crate::wide(&params);
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_HIDE,
        )
    };
    // ShellExecute returns a value > 32 on success.
    (r as isize) > 32
}
