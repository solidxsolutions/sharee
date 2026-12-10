//! JNI entry points for the Kotlin class `dev.sharee.app.Native`.
#![cfg(target_os = "android")]

use std::os::fd::FromRawFd;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;
use parking_lot::Mutex;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use sharee_core::{AppPaths, Engine, Settings, StartOptions};
use sharee_engine::app::App;
use sharee_engine::bridge::{self, BridgeHub};
use sharee_platform_android::{host, radios, toast};

struct Running {
    app: Arc<App>,
    rt: tokio::runtime::Runtime,
    shutdown: CancellationToken,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
/// Logging is set up once per process, however often the engine restarts.
static LOGGING: Mutex<Option<tracing_appender::non_blocking::WorkerGuard>> = Mutex::new(None);

fn start(config: PathBuf) -> Result<()> {
    let mut running = RUNNING.lock();
    if running.is_some() {
        return Ok(());
    }
    host::clear();
    let paths = AppPaths::new(config)?;
    let settings = Settings::load(&paths.settings());
    {
        let mut logging = LOGGING.lock();
        if logging.is_none() {
            *logging = Some(sharee_engine::init_logging(&paths, &settings.log_level));
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("sharee-engine")
        .build()?;
    let (engine, events) = rt.block_on(Engine::start(paths, StartOptions::default()))?;
    let autostart = engine.settings().launch_at_startup;
    let shutdown = CancellationToken::new();
    let (hub, dirty) = BridgeHub::new(bridge::new_token());
    let app = App::new(engine, rt.handle().clone(), hub.clone(), shutdown.clone());
    app.start(events);
    rt.block_on(bridge::start(app.clone(), hub, dirty))?;
    let _ = sharee_platform_android::autostart::set(autostart);

    // "Stop Sharee" and "Reset identity" end up here: the service finishes the job.
    let (app2, token) = (app.clone(), shutdown.clone());
    rt.spawn(async move {
        token.cancelled().await;
        let event = if app2.is_restarting() { "restart" } else { "stop" };
        host::post(json!({ "event": event }));
    });
    *running = Some(Running { app, rt, shutdown });
    Ok(())
}

fn stop() {
    let Some(r) = RUNNING.lock().take() else { return };
    bridge::remove_bridge_file(&r.app);
    r.app.shutdown();
    r.shutdown.cancel();
    r.rt.shutdown_timeout(std::time::Duration::from_secs(1));
}

fn text(env: &mut JNIEnv, s: &JString) -> String {
    if s.is_null() {
        return String::new();
    }
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn out(env: &JNIEnv, s: &str) -> jstring {
    env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Starts the engine. Returns "" or what went wrong.
#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_start(
    mut env: JNIEnv,
    _: JClass,
    config: JString,
    downloads: JString,
    name: JString,
) -> jstring {
    let (config, downloads, name) = (
        text(&mut env, &config),
        text(&mut env, &downloads),
        text(&mut env, &name),
    );
    sharee_core::paths::set_default_download_dir(PathBuf::from(downloads));
    sharee_core::util::set_default_device_name(name);
    let result = std::panic::catch_unwind(|| start(PathBuf::from(config)));
    let message = match result {
        Ok(Ok(())) => String::new(),
        Ok(Err(e)) => format!("{e:#}"),
        Err(_) => "the engine crashed while starting".into(),
    };
    out(&env, &message)
}

#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_stop(_: JNIEnv, _: JClass) {
    stop();
}

/// The next event for the service, or null after a second without one.
#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_nextEvent(env: JNIEnv, _: JClass) -> jstring {
    match host::next() {
        Some(e) => out(&env, &e),
        None => std::ptr::null_mut(),
    }
}

/// Answers an event that carried an id; `error` is empty when it worked.
#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_reply(
    mut env: JNIEnv,
    _: JClass,
    id: jlong,
    error: JString,
) {
    let error = text(&mut env, &error);
    host::reply(id, (!error.is_empty()).then_some(error));
}

/// A notification or one of its buttons was tapped.
#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_action(mut env: JNIEnv, _: JClass, arg: JString) {
    let arg = text(&mut env, &arg);
    toast::action(&arg);
}

#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_caps(
    _: JNIEnv,
    _: JClass,
    bluetooth: jboolean,
    bluetooth_on: jboolean,
    ble_allowed: jboolean,
    wifi_direct: jboolean,
) {
    radios::set_caps(radios::Caps {
        bt: radios::BtCaps { present: bluetooth != 0, radio_on: bluetooth_on != 0 },
        ble_allowed: ble_allowed != 0,
        wifi_direct: wifi_direct != 0,
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_beacon(
    env: JNIEnv,
    _: JClass,
    data: JByteArray,
    rssi: jint,
) {
    if let Ok(bytes) = env.convert_byte_array(&data) {
        radios::beacon_seen(&bytes, rssi as i16);
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_networkChanged(_: JNIEnv, _: JClass) {
    radios::network_changed();
}

/// Takes over an open file descriptor (a picked or shared document) and returns the
/// path that stands for it.
#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_registerFd(
    mut env: JNIEnv,
    _: JClass,
    fd: jint,
    name: JString,
    size: jlong,
    mtime: jlong,
) -> jstring {
    let name = text(&mut env, &name);
    // SAFETY: the caller detached `fd`, so this is its only owner.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let path = sharee_core::transfer::handles::register(
        &name,
        file,
        size.max(0) as u64,
        mtime.max(0) as u64,
    );
    out(&env, &path.display().to_string())
}

/// Starts a folder that [`Java_dev_sharee_app_Native_addToFolder`] fills.
#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_registerFolder(
    mut env: JNIEnv,
    _: JClass,
    name: JString,
) -> jstring {
    let name = text(&mut env, &name);
    let path = sharee_core::transfer::handles::register_folder(&name);
    out(&env, &path.display().to_string())
}

#[no_mangle]
pub extern "system" fn Java_dev_sharee_app_Native_addToFolder(
    mut env: JNIEnv,
    _: JClass,
    folder: JString,
    rel: JString,
    fd: jint,
    size: jlong,
    mtime: jlong,
) {
    let (folder, rel) = (text(&mut env, &folder), text(&mut env, &rel));
    // SAFETY: the caller detached `fd`, so this is its only owner.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    sharee_core::transfer::handles::add_to_folder(
        std::path::Path::new(&folder),
        &rel,
        file,
        size.max(0) as u64,
        mtime.max(0) as u64,
    );
}
