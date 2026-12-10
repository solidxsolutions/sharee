//! System tray icon: open the window, choose who can send, quit.
//!
//! The icon lives on its own thread with a Win32 message loop (the engine itself is
//! headless and has none).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

include!("icon_render.rs");

pub enum TrayAction {
    Show,
    SendFiles,
    Mode(usize),
    Quit,
}

const MODE_IDS: [&str; 4] = ["mode-0", "mode-1", "mode-2", "mode-3"];
const MODE_LABELS: [&str; 4] = [
    "Receiving off",
    "Trusted devices only",
    "Everyone for 10 minutes",
    "Everyone",
];

/// The receive mode the menu should show as checked.
static MODE: AtomicUsize = AtomicUsize::new(3);

pub fn set_mode(mode: usize) {
    MODE.store(mode, Ordering::Relaxed);
}

/// Starts the tray thread. `on_action` is called from that thread and must not block.
pub fn start(on_action: impl Fn(TrayAction) + Send + Sync + 'static) {
    let on_action: Arc<dyn Fn(TrayAction) + Send + Sync> = Arc::new(on_action);
    let spawned = std::thread::Builder::new()
        .name("sharee-tray".into())
        .spawn(move || {
            if let Err(e) = run(on_action) {
                tracing::warn!("tray icon unavailable: {e:#}");
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("tray thread: {e}");
    }
}

fn run(on_action: Arc<dyn Fn(TrayAction) + Send + Sync>) -> anyhow::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, SetTimer, TranslateMessage, MSG,
    };

    let menu = Menu::new();
    menu.append(&MenuItem::with_id("open", "Open Sharee", true, None))?;
    menu.append(&MenuItem::with_id("send", "Send files…", true, None))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&MenuItem::new("Who can send to this PC", false, None))?;
    let modes: Vec<CheckMenuItem> = (0..MODE_IDS.len())
        .map(|i| CheckMenuItem::with_id(MODE_IDS[i], MODE_LABELS[i], true, false, None))
        .collect();
    for m in modes.iter().rev() {
        menu.append(m)?;
    }
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&MenuItem::with_id("quit", "Quit Sharee", true, None))?;

    let _tray = TrayIconBuilder::new()
        .with_tooltip("Sharee - nearby sharing")
        .with_icon(tray_icon::Icon::from_rgba(render_icon(32), 32, 32)?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let act = on_action.clone();
    let menu_handler: Arc<dyn Fn(MenuEvent) + Send + Sync> = Arc::new(move |e: MenuEvent| {
        let action = match e.id.0.as_str() {
            "open" => TrayAction::Show,
            "send" => TrayAction::SendFiles,
            "quit" => TrayAction::Quit,
            id => match MODE_IDS.iter().position(|m| *m == id) {
                Some(i) => {
                    set_mode(i);
                    TrayAction::Mode(i)
                }
                None => return,
            },
        };
        act(action);
    });
    MenuEvent::set_event_handler(Some(menu_handler));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if matches!(
            e,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            on_action(TrayAction::Show);
        }
    }));

    // Check marks follow the setting wherever it is changed. Menu items belong to this
    // thread, so a slow timer re-applies them from here.
    let sync = || {
        let mode = MODE.load(Ordering::Relaxed);
        // Re-apply every time: clicking a check item toggles it behind our back.
        for (i, m) in modes.iter().enumerate() {
            if m.is_checked() != (i == mode) {
                m.set_checked(i == mode);
            }
        }
    };
    sync();
    unsafe {
        SetTimer(std::ptr::null_mut(), 0, 700, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            sync();
        }
    }
    Ok(())
}
