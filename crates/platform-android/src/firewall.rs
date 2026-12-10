//! Android has no firewall to configure.

use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirewallStatus {
    Ok,
    Missing,
    Blocked,
    Unknown,
}

pub fn status(_exe: &Path) -> FirewallStatus {
    FirewallStatus::Ok
}

pub fn fix_elevated(_exe: &Path) -> bool {
    true
}
