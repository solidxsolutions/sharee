//! Notifications, shown by the Kotlin service.

use anyhow::Result;
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;

pub type ActionHandler = Arc<dyn Fn(String) + Send + Sync>;

static HANDLER: Mutex<Option<ActionHandler>> = Mutex::new(None);

/// A notification button (or the notification itself) was tapped.
pub fn action(arg: &str) {
    let handler = HANDLER.lock().clone();
    if let Some(h) = handler {
        h(arg.to_string());
    }
}

pub fn register_aumid(_display_name: &str, _icon_png: Option<&std::path::Path>) -> Result<()> {
    Ok(())
}

pub struct Toaster;

impl Toaster {
    pub fn new(on_action: ActionHandler) -> Result<Self> {
        *HANDLER.lock() = Some(on_action);
        Ok(Self)
    }

    pub fn hide(&self, key: &str) {
        crate::host::post(json!({ "event": "unnotify", "key": key }));
    }

    pub fn simple(&self, key: &str, title: &str, body: &str, launch: &str, sound: bool) -> Result<()> {
        self.with_buttons(key, title, body, launch, &[], sound)
    }

    pub fn with_buttons(
        &self,
        key: &str,
        title: &str,
        body: &str,
        launch: &str,
        buttons: &[(&str, &str)],
        sound: bool,
    ) -> Result<()> {
        crate::host::post(json!({
            "event": "notify",
            "key": key,
            "title": title,
            "body": body,
            "launch": launch,
            "sound": sound,
            // Requests pop up over other apps; the rest just appear.
            "urgent": key == "invite" || key.starts_with("in-"),
            "buttons": buttons
                .iter()
                .map(|(label, arg)| json!({ "label": label, "arg": arg }))
                .collect::<Vec<_>>(),
        }));
        Ok(())
    }
}
