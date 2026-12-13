//! Windows toast notifications (with Accept/Decline buttons) for an unpackaged app.
//!
//! The AppUserModelID is registered under HKCU so no Start-menu shortcut is required.
//! Button clicks reach us through the in-process `Activated` event while the app runs.

use anyhow::Result;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use windows::core::{IInspectable, Interface, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier};

pub const AUMID: &str = "Sharee.Desktop";

/// Registers the app identity used by toasts. Safe to call on every start.
pub fn register_aumid(display_name: &str, icon_png: Option<&std::path::Path>) -> Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(format!(r"Software\Classes\AppUserModelId\{AUMID}"))?;
    key.set_value("DisplayName", &display_name)?;
    if let Some(p) = icon_png {
        key.set_value("IconUri", &p.display().to_string())?;
    }
    key.set_value("IconBackgroundColor", &"FF3B82F6")?;
    Ok(())
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub type ActionHandler = Arc<dyn Fn(String) + Send + Sync>;

pub struct Toaster {
    notifier: ToastNotifier,
    on_action: ActionHandler,
    live: Mutex<HashMap<String, ToastNotification>>,
}

impl Toaster {
    pub fn new(on_action: ActionHandler) -> Result<Self> {
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
        Ok(Self {
            notifier,
            on_action,
            live: Mutex::new(HashMap::new()),
        })
    }

    /// Shows a toast. `key` lets you hide it later; `launch` is the argument sent
    /// when the body is clicked.
    pub fn show(&self, key: &str, xml: &str) -> Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let cb = self.on_action.clone();
        toast.Activated(&TypedEventHandler::new(
            move |_t: &Option<ToastNotification>, args: &Option<IInspectable>| {
                if let Some(a) = args {
                    if let Ok(ta) = a.cast::<ToastActivatedEventArgs>() {
                        if let Ok(s) = ta.Arguments() {
                            cb(s.to_string());
                        }
                    }
                }
                Ok(())
            },
        ))?;
        self.notifier.Show(&toast)?;
        let mut live = self.live.lock();
        if live.len() > 30 {
            live.clear();
        }
        live.insert(key.to_string(), toast);
        Ok(())
    }

    pub fn hide(&self, key: &str) {
        if let Some(t) = self.live.lock().remove(key) {
            let _ = self.notifier.Hide(&t);
        }
    }

    /// Simple two-line notification. Clicking it sends `launch`.
    pub fn simple(&self, key: &str, title: &str, body: &str, launch: &str, sound: bool) -> Result<()> {
        let audio = if sound { "" } else { r#"<audio silent="true"/>"# };
        let xml = format!(
            r#"<toast launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{audio}</toast>"#,
            xml_escape(launch),
            xml_escape(title),
            xml_escape(body)
        );
        self.show(key, &xml)
    }

    /// Notification with buttons: `buttons` = [(label, argument)].
    pub fn with_buttons(
        &self,
        key: &str,
        title: &str,
        body: &str,
        launch: &str,
        buttons: &[(&str, &str)],
        sound: bool,
    ) -> Result<()> {
        let audio = if sound { "" } else { r#"<audio silent="true"/>"# };
        let actions: String = buttons
            .iter()
            .map(|(l, a)| {
                format!(
                    r#"<action content="{}" arguments="{}" activationType="foreground"/>"#,
                    xml_escape(l),
                    xml_escape(a)
                )
            })
            .collect();
        let xml = format!(
            r#"<toast launch="{}" scenario="reminder"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions>{actions}</actions>{audio}</toast>"#,
            xml_escape(launch),
            xml_escape(title),
            xml_escape(body)
        );
        self.show(key, &xml)
    }
}
