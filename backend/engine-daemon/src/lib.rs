//! The Sharee engine as the UI sees it: the engine, the radios and the notifications,
//! behind the loopback JSON bridge of `docs/ENGINE_BRIDGE_PROTOCOL.md`.
//!
//! * On Windows `main.rs` runs it as the headless `sharee-engine.exe`.
//! * On Android `backend/mobile` runs it inside the app's foreground service.

pub mod app;
pub mod bridge;
pub mod dialogs;
pub mod state;
#[cfg(windows)]
pub mod tray;

#[cfg(test)]
mod tests;

/// What the operating system provides; both crates have the same interface.
#[cfg(target_os = "android")]
pub(crate) use sharee_platform_android as platform;
#[cfg(windows)]
pub(crate) use sharee_platform_win as platform;

use std::sync::OnceLock;

use sharee_core::AppPaths;

static SET_LEVEL: OnceLock<Box<dyn Fn(&str) + Send + Sync>> = OnceLock::new();

/// Changes the log level at runtime (Settings - Log detail).
pub fn set_log_level(level: &str) {
    if let Some(f) = SET_LEVEL.get() {
        f(level);
    }
}

/// Logs to `<root>/logs`; keep the guard for as long as logging is wanted.
pub fn init_logging(paths: &AppPaths, level: &str) -> tracing_appender::non_blocking::WorkerGuard {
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
