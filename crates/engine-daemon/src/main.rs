//! Headless Sharee engine daemon.
//!
//! Owns everything the Slint app used to own except the window: the engine (TCP
//! listener, discovery, peers, transfers), the Windows radios, firewall/autostart/
//! Explorer/toast integration. The Flutter UI connects to the loopback JSON bridge
//! described in `docs/ENGINE_BRIDGE_PROTOCOL.md`.
//!
//! Exit codes:
//! * 0 — clean shutdown, or another daemon is already running,
//! * 1 — unexpected startup error,
//! * 2 — the engine TCP port range is taken (the old Slint app is probably running).

// No console window: the engine starts at sign-in and from the UI.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bridge;
mod dialogs;
mod state;
#[cfg(windows)]
mod tray;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::Result;
use serde::Deserialize;

use sharee_core::{AppPaths, Engine, Settings, StartOptions};
use sharee_platform_win as win;

use app::App;
use bridge::BridgeHub;

static SET_LEVEL: OnceLock<Box<dyn Fn(&str) + Send + Sync>> = OnceLock::new();

/// Changes the log level at runtime (Settings - Log detail).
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
    let make_filter = |l: &str| EnvFilter::new(format!("{l},rustls=warn,tokio=warn"));
    let (filter, handle) = reload::Layer::new(make_filter(level));
    tracing_subscriber::registry()
        .with(filter)
        .with(
            fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .with_target(false),
        )
        .with(fmt::layer().with_target(false))
        .init();
    let _ = SET_LEVEL.set(Box::new(move |l| {
        let _ = handle.modify(|f| *f = make_filter(l));
    }));
    guard
}

#[derive(Default, Debug)]
struct Args {
    /// Files/folders to offer for sending (Explorer's "Send with Sharee").
    send: Vec<PathBuf>,
    /// Started at sign-in: the window opens unless "Start minimized" is on.
    minimized: bool,
    /// Started by the UI itself: never open a window.
    background: bool,
    /// Settings/identity folder instead of %APPDATA%\Sharee (tests).
    config: Option<PathBuf>,
    /// Wait for this process to exit before starting (self-restart).
    restart_after: Option<u32>,
    /// Skip HKCU Run / Explorer-menu registration at startup (used by tests).
    no_shell_integration: bool,
    /// Show the tray icon even without shell integration (tests).
    tray: bool,
}

fn parse_args() -> Args {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--restart-after" => args.restart_after = it.next().and_then(|p| p.parse().ok()),
            "--no-shell-integration" => args.no_shell_integration = true,
            "--tray" => args.tray = true,
            "--minimized" => args.minimized = true,
            "--background" => args.background = true,
            "--config" => args.config = it.next().map(PathBuf::from),
            "--send" => args.send.extend(it.next().map(PathBuf::from)),
            other if !other.starts_with("--") && Path::new(other).exists() => {
                args.send.push(PathBuf::from(other));
            }
            other => tracing::debug!("ignoring argument {other:?}"),
        }
    }
    args
}

#[derive(Deserialize)]
struct BridgeInfo {
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    token: String,
}

fn read_bridge_info(path: &Path) -> Option<BridgeInfo> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// Is `pid` a live process? `OpenProcess` + a zero-timeout wait: a exited handle signals
/// immediately, a running one times out.
#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let result = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        result == WAIT_TIMEOUT
    }
}

#[cfg(not(windows))]
fn pid_alive(_pid: u32) -> bool {
    false
}

/// Holds the "one engine per user" mutex for the life of the process. `None`: another
/// engine has it. Explorer starts one process per selected file, all at once, so the
/// bridge file alone cannot decide which one is first.
#[cfg(windows)]
fn claim_instance(root: &Path) -> bool {
    use std::hash::{Hash, Hasher};
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.to_string_lossy().to_lowercase().hash(&mut h);
    let name: Vec<u16> = format!("Local\\ShareeEngine-{:016x}", h.finish())
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        // The handle is deliberately kept open until the process exits.
        handle.is_null() || GetLastError() != ERROR_ALREADY_EXISTS
    }
}

#[cfg(not(windows))]
fn claim_instance(_root: &Path) -> bool {
    true
}

/// Hands this launch over to the engine that is already running.
fn forward_to_running(bridge_path: &Path, send: &[PathBuf], show: bool) -> bool {
    use std::io::{BufRead, BufReader, Write};
    #[cfg(windows)]
    unsafe {
        // We were started by the user, so we may pass on the right to come to the front.
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
    // The other engine may still be starting up.
    for _ in 0..60 {
        if let Some(info) = read_bridge_info(bridge_path).filter(|i| pid_alive(i.pid)) {
            let addr = (std::net::Ipv4Addr::LOCALHOST, info.port);
            if let Ok(mut s) = std::net::TcpStream::connect(addr) {
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let line = serde_json::json!({
                    "id": 0, "cmd": "forward", "token": info.token,
                    "args": { "paths": send, "show": show },
                });
                let mut reply = String::new();
                if writeln!(s, "{line}").is_ok()
                    && BufReader::new(&s).read_line(&mut reply).is_ok()
                    && reply.contains("\"ok\":true")
                {
                    return true;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    false
}

/// True when the engine could bind at least one port of its configured range
/// (`bind_listener` tries `tcp_port..tcp_port+10`). All taken means the old Slint app
/// (or another engine) owns them - never silently steal an ephemeral port.
fn engine_port_range_free(port: u16) -> bool {
    let mut free = 0;
    for p in port..port.saturating_add(10) {
        if std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, p)).is_ok() {
            free += 1;
        }
    }
    free > 0
}

fn main() {
    let code = match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("sharee-engine: fatal: {e:#}");
            1
        }
    };
    std::process::exit(code);
}

fn run() -> Result<i32> {
    let args = parse_args();
    if let Some(pid) = args.restart_after {
        win::wait_for_process_exit(pid);
    }

    let paths = AppPaths::new(args.config.clone().unwrap_or_else(AppPaths::default_root))?;
    let bridge_path = paths.root.join("bridge.json");
    let wants_window = !args.background && !args.minimized;

    // Single instance: later launches hand their files over to the first and exit.
    if !claim_instance(&paths.root) {
        if !args.background {
            forward_to_running(&bridge_path, &args.send, wants_window);
        }
        return Ok(0);
    }
    bridge::clear_stale_bridge_file(&bridge_path);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("sharee-engine-rt")
        .build()?;

    let settings = Settings::load(&paths.settings());
    let level = settings.log_level.clone();
    let _log_guard = init_logging(&paths, &level);
    tracing::info!("sharee-engine {} starting", env!("CARGO_PKG_VERSION"));
    win::init_com();

    // Never fight the old Slint app for the engine's TCP ports.
    if !engine_port_range_free(settings.tcp_port) {
        let msg = format!(
            "engine TCP ports {}-{} are all in use - is the old Sharee app still running? Refusing to start a second engine.",
            settings.tcp_port,
            settings.tcp_port.saturating_add(9)
        );
        tracing::error!("{msg}");
        eprintln!("sharee-engine: {msg}");
        return Ok(2);
    }

    let (engine, events) = match rt.block_on(Engine::start(paths.clone(), StartOptions::default()))
    {
        Ok(pair) => pair,
        Err(e) => {
            let msg = format!("could not start the engine (is the transfer port taken?): {e:#}");
            tracing::error!("{msg}");
            eprintln!("sharee-engine: {msg}");
            return Ok(2);
        }
    };
    tracing::info!(
        "engine started: id {} port {}",
        engine.device_id().to_hex(),
        engine.port()
    );

    // Shell integration on every start, exactly like the Slint app did (applies the
    // saved settings; a moved/reinstalled exe never leaves stale registry entries).
    let settings = engine.settings();
    if !args.no_shell_integration {
        if settings.explorer_menu {
            let _ = win::shell::register_context_menu();
        } else {
            win::shell::unregister_context_menu();
        }
        if let Err(e) = win::autostart::set(settings.launch_at_startup) {
            tracing::warn!("autostart: {e}");
        }
    }

    let shutdown = tokio_util::sync::CancellationToken::new();
    let token = bridge::new_token();
    let (hub, dirty_rx) = BridgeHub::new(token);
    let app = App::new(engine, rt.handle().clone(), hub.clone(), shutdown.clone());
    app.start(events);
    #[cfg(windows)]
    if !args.no_shell_integration || args.tray {
        tray::set_mode(state::mode_index(settings.receive_mode) as usize);
        let me = app.clone();
        tray::start(move |action| me.on_tray(action));
    }
    rt.block_on(bridge::start(app.clone(), hub, dirty_rx))?;
    // Removes bridge.json on every exit path, including a panic during shutdown.
    let _bridge_guard = BridgeFileGuard::new(bridge_path.clone());

    if !args.send.is_empty() {
        app.stage(args.send.clone());
    }
    if wants_window || !args.send.is_empty() || (args.minimized && !settings.start_minimized) {
        app.show_ui();
    }

    // Headless forever: stop on Ctrl+C or on the bridge's `daemon.quit`.
    rt.block_on(async {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => tracing::info!("Ctrl+C received"),
            _ = shutdown.cancelled() => tracing::info!("shutdown requested by the UI"),
        }
    });

    tracing::info!("sharee-engine quitting");
    if !app.is_restarting() {
        // The window closes with the engine, unless the engine is coming right back.
        app.hub.push_event(serde_json::json!({ "event": "quit", "data": {} }));
    }
    app.shutdown();
    // Give in-flight cancellations a moment to reach peers, then drop the bridge file.
    rt.block_on(async {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    });
    bridge::remove_bridge_file(&app);
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    tracing::info!("sharee-engine stopped");
    Ok(0)
}

/// Removes `bridge.json` when the daemon exits (cleanly or through a panic unwind).
struct BridgeFileGuard {
    path: std::path::PathBuf,
}

impl BridgeFileGuard {
    fn new(path: std::path::PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for BridgeFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
