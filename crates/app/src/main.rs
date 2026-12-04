//! Sharee desktop app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod controller;
mod ipc;
mod tray;

use anyhow::Result;
use sharee_core::{AppPaths, Engine, Settings, StartOptions};
use sharee_platform_win as win;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use controller::App;

#[derive(Default, Debug)]
struct Args {
    send: Vec<PathBuf>,
    minimized: bool,
    restart_after: Option<u32>,
}

fn parse_args() -> Args {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--minimized" => a.minimized = true,
            "--restart-after" => a.restart_after = it.next().and_then(|p| p.parse().ok()),
            "--send" => {}
            other => {
                let p = PathBuf::from(other);
                if p.exists() {
                    a.send.push(p);
                }
            }
        }
    }
    a
}

static SET_LEVEL: OnceLock<Box<dyn Fn(&str) + Send + Sync>> = OnceLock::new();

/// Changes the log level at runtime (Settings › Log detail).
pub fn set_log_level(level: &str) {
    if let Some(f) = SET_LEVEL.get() {
        f(level);
    }
}

fn init_logging(paths: &AppPaths, level: &str) -> tracing_appender::non_blocking::WorkerGuard {
    use tracing_subscriber::prelude::*;
    use tracing_subscriber::{fmt, reload, EnvFilter};
    let _ = std::fs::create_dir_all(paths.logs());
    let file = tracing_appender::rolling::daily(paths.logs(), "sharee.log");
    let (writer, guard) = tracing_appender::non_blocking(file);
    let make_filter = |l: &str| EnvFilter::new(format!("{l},winit=warn,i_slint=warn,tray_icon=warn"));
    let (filter, handle) = reload::Layer::new(make_filter(level));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(writer).with_ansi(false).with_target(false))
        .with(fmt::layer().with_target(false))
        .init();
    let _ = SET_LEVEL.set(Box::new(move |l| {
        let _ = handle.modify(|f| *f = make_filter(l));
    }));
    guard
}

fn main() {
    if let Err(e) = run() {
        let msg = format!("Sharee could not start:\n\n{e:#}");
        tracing::error!("{msg}");
        rfd::MessageDialog::new()
            .set_title("Sharee")
            .set_description(msg)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}

fn run() -> Result<()> {
    let args = parse_args();
    if let Some(pid) = args.restart_after {
        win::wait_for_process_exit(pid);
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("sharee-rt").build()?;

    // Single instance: forward to the running Sharee and exit.
    let server = {
        let _g = rt.enter();
        ipc::claim()
    };
    let Some(server) = server else {
        let msg = ipc::Message { send: args.send, show: true };
        let _ = rt.block_on(ipc::forward(&msg));
        return Ok(());
    };

    let paths = AppPaths::new(AppPaths::default_root())?;
    let level = Settings::load(&paths.settings()).log_level;
    let _log_guard = init_logging(&paths, &level);
    tracing::info!("Sharee {} starting", env!("CARGO_PKG_VERSION"));
    win::init_com();

    let (engine, events) = rt.block_on(Engine::start(paths, StartOptions::default()))?;
    let settings = engine.settings();
    // Apply the Explorer menu and start-at-sign-in settings on every start, pointing at
    // this copy of sharee.exe: an install, update or move (or an uninstall of another
    // copy) never leaves them missing or stale.
    if settings.explorer_menu {
        let _ = win::shell::register_context_menu();
    } else {
        win::shell::unregister_context_menu();
    }
    let _ = win::autostart::set(settings.launch_at_startup);

    let ui = AppWindow::new()?;
    let app = App::new(&ui, engine.clone(), rt.handle().clone());
    app.wire_callbacks(&ui);
    app.start(events);

    // Forwarded launches ("Send with Sharee" from Explorer, double launch).
    {
        let app = app.clone();
        rt.spawn(ipc::serve(server, move |m| {
            let app = app.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if !m.send.is_empty() {
                    batch_stage(&app, m.send);
                } else if m.show {
                    app.show_window();
                }
            });
        }));
    }

    // Tray icon.
    {
        let app = app.clone();
        let mode = match settings.receive_mode {
            sharee_core::settings::ReceiveMode::Off => 0,
            sharee_core::settings::ReceiveMode::TrustedOnly => 1,
            sharee_core::settings::ReceiveMode::EveryoneTimed => 2,
            sharee_core::settings::ReceiveMode::Everyone => 3,
        };
        if let Err(e) = tray::create(mode, move |action| match action {
            tray::TrayAction::Show => app.show_window(),
            tray::TrayAction::SendFiles => {
                if let Some(files) = rfd::FileDialog::new().set_title("Choose files to send").pick_files() {
                    app.stage(files);
                }
            }
            tray::TrayAction::Mode(i) => app.set_receive_mode(i),
            tray::TrayAction::Quit => {
                let _ = slint::quit_event_loop();
            }
        }) {
            tracing::warn!("tray icon unavailable: {e}");
        }
    }

    // Closing the window hides it (keeps receiving) unless the user turned that off.
    {
        let engine = engine.clone();
        ui.window().on_close_requested(move || {
            if !engine.settings().close_to_tray {
                let _ = slint::quit_event_loop();
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    // Files dropped from Explorer onto the window.
    {
        use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
        let pending: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
        let app = app.clone();
        ui.window().on_winit_window_event(move |_w, ev| {
            if let winit::event::WindowEvent::DroppedFile(p) = ev {
                let first = pending.borrow().is_empty();
                pending.borrow_mut().push(p.clone());
                if first {
                    let pending = pending.clone();
                    let app = app.clone();
                    slint::Timer::single_shot(Duration::from_millis(150), move || {
                        let files: Vec<PathBuf> = pending.borrow_mut().drain(..).collect();
                        if !files.is_empty() {
                            app.stage(files);
                        }
                    });
                }
            }
            EventResult::Propagate
        });
    }

    if !args.send.is_empty() {
        app.stage(args.send.clone());
    }
    // Debug builds: open on a given page / theme (used for UI screenshots).
    #[cfg(debug_assertions)]
    {
        if let Ok(p) = std::env::var("SHAREE_START_PAGE") {
            ui.global::<AppState>().set_page(p.parse().unwrap_or(0));
        }
    }
    let hidden = args.minimized && settings.start_minimized;
    if !hidden {
        ui.show()?;
    }
    slint::run_event_loop_until_quit()?;
    tracing::info!("Sharee quitting");
    app.shutdown();
    // Give in-flight cancellations a moment to reach peers.
    rt.block_on(tokio::time::sleep(Duration::from_millis(200)));
    rt.shutdown_timeout(Duration::from_secs(1));
    let _ = engine;
    Ok(())
}

/// Explorer starts one process per selected file; collect them for a moment.
fn batch_stage(app: &std::sync::Arc<App>, paths: Vec<PathBuf>) {
    thread_local! {
        static PENDING: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    }
    let first = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        let was_empty = p.is_empty();
        p.extend(paths);
        was_empty
    });
    if first {
        let app = app.clone();
        slint::Timer::single_shot(Duration::from_millis(400), move || {
            let files: Vec<PathBuf> = PENDING.with(|p| p.borrow_mut().drain(..).collect());
            app.stage(files);
        });
    }
}
