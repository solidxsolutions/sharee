//! The loopback TCP bridge: newline-delimited JSON for the Flutter UI.
//!
//! Protocol: `docs/ENGINE_BRIDGE_PROTOCOL.md`.
//!
//! * one ephemeral listener on `127.0.0.1:0`, one client at a time (a new connection
//!   replaces the old one),
//! * `%APPDATA%\Sharee\bridge.json` holds `{port, token, pid, version}` and is removed on
//!   a clean exit,
//! * first line must be `{"id":0,"cmd":"auth","token":"..."}`,
//! * after auth the daemon pushes `{"event":"state","data":<snapshot>}` lines (debounced
//!   to ~80 ms) and `{"event":"toast","data":{"message":...,"error":...}}` lines,
//!   while the client sends `{"id":N,"cmd":"...","args":{...}}` requests.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use parking_lot::Mutex;
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use sharee_core::settings::Settings;
use crate::platform as win;

use crate::app::App;
use crate::dialogs;
use crate::state;

/// 32 random hex characters (16 random bytes) — the bridge auth token.
pub fn new_token() -> String {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

struct Client {
    generation: u64,
    tx: mpsc::UnboundedSender<String>,
    cancel: CancellationToken,
}

/// Shared bridge state; [`App`] pushes toasts/state through it.
pub struct BridgeHub {
    pub token: String,
    client: Mutex<Option<Client>>,
    dirty_tx: mpsc::UnboundedSender<()>,
    next_generation: AtomicU64,
}

impl BridgeHub {
    pub fn new(token: String) -> (Arc<Self>, mpsc::UnboundedReceiver<()>) {
        let (dirty_tx, dirty_rx) = mpsc::unbounded_channel();
        let hub = Arc::new(Self {
            token,
            client: Mutex::new(None),
            dirty_tx,
            next_generation: AtomicU64::new(0),
        });
        (hub, dirty_rx)
    }

    /// Schedules a full state snapshot push (debounced in [`debounce_loop`]).
    pub fn mark_dirty(&self) {
        let _ = self.dirty_tx.send(());
    }

    pub fn push_event(&self, event: Value) {
        self.push_line(event.to_string());
    }

    pub fn push_line(&self, line: String) {
        let client = self.client.lock();
        if let Some(c) = client.as_ref() {
            let _ = c.tx.send(line);
        }
    }

    /// Is a window connected?
    pub fn has_client(&self) -> bool {
        self.client.lock().is_some()
    }

    fn register(&self, tx: mpsc::UnboundedSender<String>, cancel: CancellationToken) -> u64 {
        let generation = self.next_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let old = self.client.lock().replace(Client {
            generation,
            tx,
            cancel,
        });
        if let Some(old) = old {
            // Only one client at a time: drop the previous UI connection.
            old.cancel.cancel();
        }
        generation
    }

    fn unregister(&self, generation: u64) {
        let mut client = self.client.lock();
        if client.as_ref().map(|c| c.generation) == Some(generation) {
            *client = None;
        }
    }
}

// --------------------------------------------------------------------- startup

/// Binds the bridge, writes `bridge.json` and starts serving. Must run inside the
/// tokio runtime.
pub async fn start(
    app: Arc<App>,
    hub: Arc<BridgeHub>,
    dirty_rx: mpsc::UnboundedReceiver<()>,
) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .context("binding the bridge TCP listener on 127.0.0.1")?;
    let port = listener.local_addr()?.port();
    let path = bridge_file_path(&app);
    write_bridge_file(&path, port, &hub.token)?;
    tracing::info!(
        "bridge listening on 127.0.0.1:{port} (bridge.json: {})",
        path.display()
    );

    tokio::spawn(debounce_loop(app.clone(), hub.clone(), dirty_rx));
    tokio::spawn(accept_loop(listener, app, hub));
    Ok(())
}

pub fn bridge_file_path(app: &App) -> PathBuf {
    app.engine.paths().root.join("bridge.json")
}

/// Writes `bridge.json` atomically (temp file + rename).
fn write_bridge_file(path: &Path, port: u16, token: &str) -> Result<()> {
    let value = json!({
        "port": port,
        "token": token,
        "pid": std::process::id(),
        "version": state::VERSION,
    });
    let text = serde_json::to_vec_pretty(&value)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming into {}", path.display()))?;
    Ok(())
}

/// Removes `bridge.json` on a clean shutdown.
pub fn remove_bridge_file(app: &App) {
    let path = bridge_file_path(app);
    if let Err(e) = std::fs::remove_file(&path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!("removing {}: {e}", path.display());
        }
    }
}

/// A dead daemon's stale `bridge.json` would otherwise block startup forever.
pub fn clear_stale_bridge_file(path: &Path) {
    let _ = std::fs::remove_file(path);
}

// --------------------------------------------------------------------- pushes

/// Coalesces state changes into one `state` event per ~80 ms.
async fn debounce_loop(
    app: Arc<App>,
    hub: Arc<BridgeHub>,
    mut dirty_rx: mpsc::UnboundedReceiver<()>,
) {
    while dirty_rx.recv().await.is_some() {
        tokio::time::sleep(Duration::from_millis(80)).await;
        while dirty_rx.try_recv().is_ok() {}
        hub.push_event(json!({ "event": "state", "data": app.snapshot() }));
    }
}

async fn accept_loop(listener: TcpListener, app: Arc<App>, hub: Arc<BridgeHub>) {
    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                let app = app.clone();
                let hub = hub.clone();
                tokio::spawn(async move {
                    if let Err(e) = handle_client(stream, app, hub).await {
                        tracing::debug!("bridge client: {e:#}");
                    }
                });
            }
            Err(e) => {
                tracing::warn!("bridge accept: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

// --------------------------------------------------------------------- client

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    id: i64,
    cmd: String,
    #[serde(default)]
    args: Value,
    /// Only used by the handshake (`cmd: "auth"`).
    #[serde(default)]
    token: Option<String>,
}

fn response_line(id: i64, result: Result<Value, String>) -> String {
    match result {
        Ok(data) => json!({ "id": id, "ok": true, "data": data }).to_string(),
        Err(error) => json!({ "id": id, "ok": false, "error": error }).to_string(),
    }
}

async fn handle_client(stream: TcpStream, app: Arc<App>, hub: Arc<BridgeHub>) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    // --- handshake: first line must be the auth request.
    let mut line = String::new();
    let n = match tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line)).await {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => {
            let msg = response_line(0, Err("auth timed out".to_string())) + "\n";
            let _ = write_half.write_all(msg.as_bytes()).await;
            return Ok(());
        }
    };
    if n == 0 {
        return Ok(());
    }
    let request: Request = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(e) => {
            let msg = response_line(0, Err(format!("bad json: {e}"))) + "\n";
            let _ = write_half.write_all(msg.as_bytes()).await;
            return Ok(());
        }
    };
    // One-shot launches ("Send with Sharee", starting Sharee twice) hand their files over
    // without taking the window's place as the connected client.
    if request.cmd == "forward" && request.token.as_deref() == Some(hub.token.as_str()) {
        let paths = paths_arg(&request.args).unwrap_or_default();
        let show = arg_bool_or(&request.args, "show", true) || !paths.is_empty();
        if !paths.is_empty() {
            app.stage(paths);
        }
        if show {
            app.show_ui();
        }
        let msg = response_line(request.id, Ok(Value::Null)) + "\n";
        write_half.write_all(msg.as_bytes()).await?;
        let _ = write_half.flush().await;
        return Ok(());
    }
    if request.cmd != "auth" {
        let msg = response_line(request.id, Err("auth required".to_string())) + "\n";
        let _ = write_half.write_all(msg.as_bytes()).await;
        return Ok(());
    }
    if request.token.clone().unwrap_or_default() != hub.token {
        tracing::warn!("bridge: rejected a client with a bad token");
        let msg = response_line(request.id, Err("bad token".to_string())) + "\n";
        let _ = write_half.write_all(msg.as_bytes()).await;
        let _ = write_half.flush().await;
        return Ok(());
    }

    // --- authenticated: reply with the full state snapshot, then stream events.
    let auth_reply = json!({
        "id": request.id,
        "ok": true,
        "data": { "version": state::VERSION, "state": app.snapshot() },
    });
    write_half
        .write_all(format!("{auth_reply}\n").as_bytes())
        .await?;
    write_half.flush().await?;

    let (tx, rx) = mpsc::unbounded_channel::<String>();
    let cancel = CancellationToken::new();
    let generation = hub.register(tx.clone(), cancel.clone());

    let mut writer = write_half;
    let writer_cancel = cancel.clone();
    let writer_task = tokio::spawn(async move {
        let mut rx = rx;
        loop {
            tokio::select! {
                _ = writer_cancel.cancelled() => break,
                line = rx.recv() => match line {
                    Some(line) => {
                        let mut bytes = line.into_bytes();
                        bytes.push(b'\n');
                        if writer.write_all(&bytes).await.is_err() || writer.flush().await.is_err() {
                            break;
                        }
                    }
                    None => break,
                },
            }
        }
    });

    loop {
        let mut line = String::new();
        let read = tokio::select! {
            _ = cancel.cancelled() => break,
            r = reader.read_line(&mut line) => r,
        };
        let n = match read {
            Ok(n) => n,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(response_line(0, Err(format!("bad json: {e}"))));
                continue;
            }
        };
        // Commands are multiplexed by id, so handle each one concurrently (native
        // dialogs and firewall fixes can take seconds).
        let app = app.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(response_line(
                request.id,
                handle_command(&app, &request).await,
            ));
        });
    }

    hub.unregister(generation);
    cancel.cancel();
    let _ = writer_task.await;
    tracing::info!("bridge: UI disconnected");
    Ok(())
}

// --------------------------------------------------------------------- commands

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a Value, String> {
    args.get(key).ok_or_else(|| format!("missing arg: {key}"))
}

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    arg(args, key)?
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| format!("arg {key} must be a string"))
}

fn arg_bool(args: &Value, key: &str) -> Result<bool, String> {
    arg(args, key)?
        .as_bool()
        .ok_or_else(|| format!("arg {key} must be true or false"))
}

fn arg_bool_or(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn paths_arg(args: &Value) -> Result<Vec<PathBuf>, String> {
    let value = arg(args, "paths")?;
    let list = value
        .as_array()
        .ok_or_else(|| "arg paths must be a list of strings".to_string())?;
    let mut paths = Vec::with_capacity(list.len());
    for item in list {
        let s = item
            .as_str()
            .ok_or_else(|| "arg paths must be a list of strings".to_string())?;
        paths.push(PathBuf::from(s));
    }
    Ok(paths)
}

fn transfer_id(args: &Value) -> Result<u64, String> {
    state::parse_transfer_id(arg(args, "id")?)
}

fn display_paths(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.display().to_string()).collect()
}

async fn handle_command(app: &Arc<App>, request: &Request) -> Result<Value, String> {
    let args = &request.args;
    match request.cmd.as_str() {
        // Handshake command repeated after auth just returns the snapshot again.
        "auth" => Ok(json!({ "version": state::VERSION, "state": app.snapshot() })),
        "state.snapshot" => Ok(app.snapshot()),

        // ------------------------------------------------------------- peers
        "peers.add_manual" => {
            let address = arg_str(args, "address")?;
            app.add_manual(&address)?;
            Ok(json!(null))
        }
        "peers.send_files" => {
            let peer_id = arg_str(args, "peer_id")?;
            let folders = arg_bool_or(args, "folders", false);
            let paths = if args.get("paths").map(Value::is_array).unwrap_or(false) {
                paths_arg(args)?
            } else {
                let title = if folders {
                    "Choose a folder to send"
                } else {
                    "Choose files to send"
                };
                dialogs::pick_files(folders, true, title).await
            };
            if paths.is_empty() {
                return Ok(json!({ "sent": false, "paths": [] }));
            }
            let shown = display_paths(&paths);
            let app = app.clone();
            tokio::spawn(async move {
                app.start_send(peer_id, paths, None).await;
            });
            Ok(json!({ "sent": true, "paths": shown }))
        }
        "peers.send_paths" => {
            let peer_id = arg_str(args, "peer_id")?;
            let paths = paths_arg(args)?;
            if paths.is_empty() {
                return Err("no paths given".to_string());
            }
            let app = app.clone();
            tokio::spawn(async move {
                app.start_send(peer_id, paths, None).await;
            });
            Ok(json!({ "sent": true }))
        }
        "staged.add" => {
            app.stage(paths_arg(args)?);
            Ok(json!(null))
        }
        "staged.clear" => {
            app.clear_staged();
            Ok(json!(null))
        }
        "peers.send_staged" => {
            let peer_id = arg_str(args, "peer_id")?;
            let paths = app.take_staged();
            if paths.is_empty() {
                return Err("There is nothing waiting to be sent".to_string());
            }
            let app = app.clone();
            tokio::spawn(async move {
                app.start_send(peer_id, paths, None).await;
            });
            Ok(json!({ "sent": true }))
        }
        "peers.send_text" => {
            let peer_id = arg_str(args, "peer_id")?;
            let text = arg_str(args, "text")?;
            if text.is_empty() {
                return Err("no text given".to_string());
            }
            let app = app.clone();
            tokio::spawn(async move {
                app.start_send(peer_id, Vec::new(), Some(text)).await;
            });
            Ok(json!({ "sent": true }))
        }

        // ---------------------------------------------------------- transfers
        "transfers.pause" => {
            let id = transfer_id(args)?;
            app.engine.pause(id);
            app.mark_dirty();
            Ok(json!(null))
        }
        "transfers.cancel" => {
            let id = transfer_id(args)?;
            app.engine.cancel(id);
            app.mark_dirty();
            Ok(json!(null))
        }
        "transfers.resume" => {
            let id = transfer_id(args)?;
            match app.row(id) {
                Some(row) if !row.incoming && !row.sources.is_empty() => {
                    let Some(peer_id) = row.peer_id else {
                        return Err(
                            "This transfer has no known device; send the files again from Nearby"
                                .to_string(),
                        );
                    };
                    app.dismiss_row(id);
                    let app = app.clone();
                    tokio::spawn(async move {
                        app.start_send(peer_id.to_hex(), row.sources, None).await;
                    });
                    Ok(json!({ "resumed": true }))
                }
                Some(row) if row.incoming => {
                    Err("Waiting for the other device to resume this transfer".to_string())
                }
                Some(_) => Err("This transfer can't be resumed".to_string()),
                None => Err("unknown transfer".to_string()),
            }
        }
        "transfers.dismiss" => {
            let id = transfer_id(args)?;
            app.dismiss_row(id);
            Ok(json!(null))
        }
        "transfers.open" => {
            let id = transfer_id(args)?;
            if let Some(path) = app.row(id).and_then(|r| r.paths.first().cloned()) {
                #[cfg(target_os = "android")]
                win::shell_open(&path.display().to_string());
                #[cfg(windows)]
                win::show_in_folder(&path);
                Ok(json!({ "opened": path.display().to_string() }))
            } else {
                Ok(json!({ "opened": null }))
            }
        }
        "transfers.clear_finished" => {
            app.clear_finished();
            Ok(json!(null))
        }

        // ------------------------------------------------------------ history
        "history.open" => {
            let id = history_id(args)?;
            let path = app
                .history_path(id)
                .ok_or_else(|| "That file is no longer available".to_string())?;
            win::shell_open(&path.display().to_string());
            Ok(json!({ "opened": path.display().to_string() }))
        }
        "history.show" => {
            let id = history_id(args)?;
            let path = app
                .history_path(id)
                .ok_or_else(|| "That file is no longer available".to_string())?;
            win::show_in_folder(&path);
            Ok(json!({ "shown": path.display().to_string() }))
        }
        "history.resend" => {
            let id = history_id(args)?;
            let entry = app
                .engine
                .history_entry(id)
                .ok_or_else(|| "unknown history entry".to_string())?;
            let paths: Vec<String> = entry
                .paths
                .iter()
                .filter(|p| sharee_core::transfer::handles::exists(Path::new(p)))
                .cloned()
                .collect();
            if paths.is_empty() {
                return Err("Those files no longer exist".to_string());
            }
            app.clear_staged();
            app.stage(paths.iter().map(PathBuf::from).collect());
            Ok(json!({ "title": entry.title, "paths": paths }))
        }
        "history.clear" => {
            app.engine.clear_history();
            app.mark_dirty();
            Ok(json!(null))
        }

        // ------------------------------------------------------------ dialogs
        "incoming.respond" => {
            let accept = arg_bool(args, "accept")?;
            let trust = arg_bool_or(args, "trust", false);
            let responded = app.respond_incoming(accept, trust).await;
            Ok(json!({ "responded": responded }))
        }
        "invite.respond" => {
            let accept = arg_bool(args, "accept")?;
            app.respond_invite(accept);
            Ok(json!({ "accepted": accept }))
        }
        "text.close" => {
            app.close_text();
            Ok(json!(null))
        }
        "copy_text" => {
            let text = arg_str(args, "text")?;
            let result = tokio::task::spawn_blocking(move || dialogs::copy_text(&text))
                .await
                .unwrap_or_else(|e| Err(anyhow::anyhow!("clipboard task failed: {e}")));
            match result {
                Ok(()) => {
                    app.toast("Copied to the clipboard", false);
                    Ok(json!(null))
                }
                Err(e) => Err(format!("{e:#}")),
            }
        }

        // ----------------------------------------------------------- settings
        "settings.set" => {
            let key = arg_str(args, "key")?;
            let value = args.get("value").cloned().unwrap_or(Value::Null);
            let warning = app.set_setting(&key, &value)?;
            Ok(json!({
                "settings": state::settings_json(&app.engine.settings(), &app.firewall()),
                "warning": warning,
            }))
        }
        "settings.choose_save_dir" => {
            let start = app.engine.settings().save_dir;
            match dialogs::pick_folder("Save received files to", Some(start)).await {
                Some(dir) => {
                    let mut settings = app.engine.settings();
                    settings.save_dir = dir.clone();
                    app.engine
                        .update_settings(settings)
                        .map_err(|e| format!("could not save settings: {e:#}"))?;
                    app.mark_dirty();
                    Ok(json!({ "path": dir.display().to_string() }))
                }
                None => Ok(json!({ "path": null })),
            }
        }
        "settings.open_save_dir" => {
            let dir = app.engine.settings().save_dir;
            let _ = std::fs::create_dir_all(&dir);
            win::shell_open(&dir.display().to_string());
            Ok(json!(null))
        }
        "settings.open_logs" => {
            let dir = app.engine.paths().logs();
            let _ = std::fs::create_dir_all(&dir);
            win::shell_open(&dir.display().to_string());
            Ok(json!(null))
        }
        "settings.reset" => {
            app.engine
                .update_settings(Settings::default())
                .map_err(|e| format!("could not save settings: {e:#}"))?;
            app.apply_side_effects();
            app.mark_dirty();
            app.toast("Settings were reset", false);
            Ok(json!({
                "settings": state::settings_json(&app.engine.settings(), &app.firewall()),
            }))
        }

        // ------------------------------------------------------------- device
        "trusted.remove" => {
            let id = arg_str(args, "id")?;
            app.engine.remove_trusted(&id);
            app.mark_dirty();
            Ok(json!(null))
        }
        "identity.regenerate" => {
            app.engine
                .regenerate_identity()
                .map_err(|e| format!("could not reset the device identity: {e:#}"))?;
            let app = app.clone();
            tokio::spawn(async move {
                // Let the reply reach the window first.
                tokio::time::sleep(Duration::from_millis(200)).await;
                app.restart();
            });
            Ok(json!({ "restarting": true }))
        }
        "firewall.fix" => {
            let exe = std::env::current_exe().unwrap_or_default();
            let fixed = tokio::task::spawn_blocking(move || win::firewall::fix_elevated(&exe))
                .await
                .unwrap_or(false);
            if fixed {
                tokio::time::sleep(Duration::from_secs(3)).await;
                app.refresh_firewall().await;
                app.toast("Firewall updated", false);
            } else {
                app.toast("Firewall change was cancelled", true);
            }
            let (status, ok) = state::firewall_status(&app.firewall());
            Ok(json!({
                "fixed": fixed,
                "firewall_status": status,
                "firewall_ok": ok,
            }))
        }
        "radio.refresh" => {
            app.refresh_radios();
            Ok(json!(null))
        }

        // ------------------------------------------------- ui-picked file paths
        "dialog.pick_files" => {
            let folders = arg_bool_or(args, "folders", false);
            let multiple = arg_bool_or(args, "multiple", true);
            let title = if folders {
                "Choose a folder"
            } else {
                "Choose files"
            };
            let paths = dialogs::pick_files(folders, multiple, title).await;
            Ok(json!({ "paths": display_paths(&paths) }))
        }
        "dialog.pick_folder" => {
            let path = dialogs::pick_folder("Choose a folder", None).await;
            Ok(json!({ "path": path.map(|p| p.display().to_string()) }))
        }

        // Extension used by tests and by the installer to stop the daemon cleanly.
        "daemon.quit" => {
            let app = app.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                app.shutdown.cancel();
            });
            Ok(json!({ "stopping": true }))
        }

        other => Err(format!("unknown command: {other}")),
    }
}

fn history_id(args: &Value) -> Result<u64, String> {
    let id = arg_str(args, "id")?;
    id.trim()
        .parse::<u64>()
        .map_err(|_| format!("bad history id: {id}"))
}
