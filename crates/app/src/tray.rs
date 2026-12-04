//! System tray icon: open the window, switch who can send, quit.

use std::cell::RefCell;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

include!("icon_render.rs");

pub enum TrayAction {
    Show,
    SendFiles,
    Mode(usize),
    Quit,
}

struct Items {
    _tray: TrayIcon,
    modes: Vec<CheckMenuItem>,
}

thread_local! {
    static ITEMS: RefCell<Option<Items>> = const { RefCell::new(None) };
}

const MODE_IDS: [&str; 4] = ["mode-0", "mode-1", "mode-2", "mode-3"];
const MODE_LABELS: [&str; 4] = ["Receiving off", "Trusted devices only", "Everyone for 10 minutes", "Everyone"];

/// Creates the tray icon on the UI thread. `on_action` is called on the UI thread.
pub fn create(current_mode: usize, on_action: impl Fn(TrayAction) + Send + Sync + Clone + 'static) -> anyhow::Result<()> {
    let menu = Menu::new();
    let open = MenuItem::with_id("open", "Open Sharee", true, None);
    let send = MenuItem::with_id("send", "Send files…", true, None);
    let quit = MenuItem::with_id("quit", "Quit Sharee", true, None);
    let modes: Vec<CheckMenuItem> = (0..4)
        .rev()
        .map(|i| CheckMenuItem::with_id(MODE_IDS[i], MODE_LABELS[i], true, i == current_mode, None))
        .collect();
    menu.append(&open)?;
    menu.append(&send)?;
    menu.append(&PredefinedMenuItem::separator())?;
    for m in &modes {
        menu.append(m)?;
    }
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&quit)?;

    let icon = tray_icon::Icon::from_rgba(render_icon(32), 32, 32)?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Sharee — nearby sharing")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let a1 = on_action.clone();
    let menu_handler: std::sync::Arc<dyn Fn(MenuEvent) + Send + Sync> = std::sync::Arc::new(move |e: MenuEvent| {
        let action = match e.id.0.as_str() {
            "open" => TrayAction::Show,
            "send" => TrayAction::SendFiles,
            "quit" => TrayAction::Quit,
            id => match MODE_IDS.iter().position(|m| *m == id) {
                Some(i) => TrayAction::Mode(i),
                None => return,
            },
        };
        let a = a1.clone();
        let _ = slint::invoke_from_event_loop(move || a(action));
    });
    MenuEvent::set_event_handler(Some(menu_handler));
    let a2 = on_action;
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let show = matches!(
            e,
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
        );
        if show {
            let a = a2.clone();
            let _ = slint::invoke_from_event_loop(move || a(TrayAction::Show));
        }
    }));

    // Modes were appended in reverse order (Everyone first); store them by index.
    let mut by_index: Vec<CheckMenuItem> = modes;
    by_index.reverse();
    ITEMS.with(|it| *it.borrow_mut() = Some(Items { _tray: tray, modes: by_index }));
    Ok(())
}

/// Updates the check marks (UI thread only).
pub fn set_mode(mode: usize) {
    ITEMS.with(|it| {
        if let Some(items) = it.borrow().as_ref() {
            for (i, m) in items.modes.iter().enumerate() {
                m.set_checked(i == mode);
            }
        }
    });
}
