//! Android's share sheet is declared in the app's manifest: nothing to register.

use anyhow::Result;

pub fn register_context_menu() -> Result<()> {
    Ok(())
}

pub fn unregister_context_menu() {}
