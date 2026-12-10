//! "Start when the phone starts": the boot receiver asks the saved settings.

use anyhow::Result;
use serde_json::json;

pub fn set(enabled: bool) -> Result<()> {
    crate::host::post(json!({ "event": "autostart", "on": enabled }));
    Ok(())
}
