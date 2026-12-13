//! The daemon's controller: owns the engine, the Windows radios and the toast
//! notifications, turns [`EngineEvent`]s into the state model, and performs the platform
//! actions the bridge commands ask for.
//!
//! This is the headless counterpart of the old Slint app's controller.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_util::sync::CancellationToken;

use sharee_core::engine::{Decision, EngineEvent, IncomingRequest, SendRequest, TransferResult};
use sharee_core::settings::ReceiveMode;
use sharee_core::util::{format_bytes, format_speed, total_size_up_to};
use sharee_core::{DeviceId, Engine, LinkKind, Route, TransferId, TransferState};

use crate::platform as win;

use crate::bridge::BridgeHub;
use crate::dialogs;
use crate::state::{self, ManualPeer, Row, StateModel};

pub struct App {
    pub engine: Engine,
    pub rt: tokio::runtime::Handle,
    pub hub: Arc<BridgeHub>,
    pub shutdown: CancellationToken,
    st: Mutex<StateModel>,
    pub radios: Mutex<Option<Arc<win::radios::Radios>>>,
    toaster: Mutex<Option<win::toast::Toaster>>,
    exe: PathBuf,
    restarting: std::sync::atomic::AtomicBool,
}

impl App {
    pub fn new(
        engine: Engine,
        rt: tokio::runtime::Handle,
        hub: Arc<BridgeHub>,
        shutdown: CancellationToken,
    ) -> Arc<Self> {
        let mut st = StateModel::new();
        st.receive_detail = state::receive_detail(&engine.settings());
        let exe = std::env::current_exe().unwrap_or_default();
        Arc::new(Self {
            engine,
            rt,
            hub,
            shutdown,
            st: Mutex::new(st),
            radios: Mutex::new(None),
            toaster: Mutex::new(None),
            exe,
            restarting: std::sync::atomic::AtomicBool::new(false),
        })
    }

    // ------------------------------------------------------------------ startup

    /// Starts Windows notifications, the engine-event loop, the radios and the periodic
    /// firewall/timed-receive-mode refresh.
    pub fn start(self: &Arc<Self>, mut events: UnboundedReceiver<EngineEvent>) {
        // Toast registration + icon (same as the Slint app).
        let icon = self.engine.paths().root.join("sharee.png");
        let _ = std::fs::write(&icon, include_bytes!("../../../assets/sharee-256.png"));
        if let Err(e) = win::toast::register_aumid("Sharee", Some(&icon)) {
            tracing::warn!("toast registration: {e}");
        }
        let me = self.clone();
        let handler: win::toast::ActionHandler = Arc::new(move |arg| me.on_toast_action(&arg));
        match win::toast::Toaster::new(handler) {
            Ok(t) => *self.toaster.lock() = Some(t),
            Err(e) => tracing::warn!("notifications unavailable: {e}"),
        }

        // Engine events.
        let me = self.clone();
        self.rt.spawn(async move {
            while let Some(ev) = events.recv().await {
                me.on_engine_event(ev);
            }
        });

        // Radios (BLE, Wi-Fi Direct, Bluetooth).
        let me = self.clone();
        self.rt.spawn(async move {
            win::init_com();
            let me2 = me.clone();
            let radios = win::radios::Radios::start(
                me.engine.clone(),
                Arc::new(move |ev| me2.on_radio_event(ev)),
            )
            .await;
            *me.radios.lock() = Some(radios);
        });

        // Periodic: firewall check, timed receive mode expiry.
        let me = self.clone();
        self.rt.spawn(async move {
            let mut tick: u64 = 0;
            loop {
                if me.shutdown.is_cancelled() {
                    break;
                }
                if tick % 20 == 0 {
                    me.refresh_firewall().await;
                }
                let detail = state::receive_detail(&me.engine.settings());
                let changed = {
                    let mut st = me.st.lock();
                    if st.receive_detail != detail {
                        st.receive_detail = detail;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    me.mark_dirty();
                }
                tick += 1;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
    }

    // ------------------------------------------------------------- bridge access

    /// The full `state` snapshot object.
    pub fn snapshot(&self) -> Value {
        self.st.lock().snapshot(&self.engine)
    }

    pub fn mark_dirty(&self) {
        self.hub.mark_dirty();
    }

    pub fn firewall(&self) -> Option<win::firewall::FirewallStatus> {
        self.st.lock().firewall.clone()
    }

    /// Re-reads the Windows Firewall state and pushes a snapshot if it changed.
    pub async fn refresh_firewall(&self) {
        let exe = self.exe.clone();
        if let Ok(fw) = tokio::task::spawn_blocking(move || win::firewall::status(&exe)).await {
            let changed = {
                let mut st = self.st.lock();
                let changed = st.firewall != Some(fw.clone());
                st.firewall = Some(fw);
                changed
            };
            if changed {
                self.mark_dirty();
            }
        }
    }

    /// In-app toast; forwarded to the connected UI as a `toast` event.
    pub fn toast(&self, message: &str, error: bool) {
        self.hub.push_event(
            json!({ "event": "toast", "data": { "message": message, "error": error } }),
        );
    }

    // ------------------------------------------------------------- window + staging

    /// Brings the Sharee window to the front, starting it when it is closed.
    pub fn show_ui(&self) {
        if self.hub.has_client() {
            self.hub.push_event(json!({ "event": "show", "data": {} }));
            return;
        }
        #[cfg(target_os = "android")]
        win::show_app();
        #[cfg(windows)]
        self.launch_window();
    }

    #[cfg(windows)]
    fn launch_window(&self) {
        let Some(ui) = ui_exe(&self.exe) else {
            tracing::warn!("sharee_ui.exe was not found next to {}", self.exe.display());
            return;
        };
        let mut cmd = std::process::Command::new(&ui);
        if let Some(dir) = ui.parent() {
            cmd.current_dir(dir);
        }
        cmd.env("SHAREE_CONFIG_DIR", &self.engine.paths().root);
        if let Err(e) = cmd.spawn() {
            tracing::warn!("could not start {}: {e}", ui.display());
        }
    }

    /// Queues files to send; the user then picks a device in the window.
    pub fn stage(self: &Arc<Self>, paths: Vec<PathBuf>) {
        {
            let mut st = self.st.lock();
            for p in paths {
                if sharee_core::transfer::handles::exists(&p) && !st.staged.contains(&p) {
                    st.staged.push(p);
                }
            }
        }
        self.mark_dirty();
        // Folder sizes can take a while to add up, so they follow in a later snapshot.
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            let list = me.st.lock().staged.clone();
            let bytes = total_size_up_to(&list, u64::MAX);
            let mut st = me.st.lock();
            if st.staged == list {
                st.staged_bytes = bytes;
                drop(st);
                me.mark_dirty();
            }
        });
    }

    pub fn clear_staged(&self) {
        {
            let mut st = self.st.lock();
            st.staged.clear();
            st.staged_bytes = 0;
        }
        self.mark_dirty();
    }

    /// Takes the staged files to send them to a device.
    pub fn take_staged(&self) -> Vec<PathBuf> {
        let mut st = self.st.lock();
        st.staged_bytes = 0;
        std::mem::take(&mut st.staged)
    }

    /// A tray menu click (called on the tray thread).
    #[cfg(windows)]
    pub fn on_tray(self: &Arc<Self>, action: crate::tray::TrayAction) {
        use crate::tray::TrayAction;
        match action {
            TrayAction::Show => self.show_ui(),
            TrayAction::SendFiles => {
                let me = self.clone();
                self.rt.spawn(async move {
                    let paths = dialogs::pick_files(false, true, "Choose files to send").await;
                    if !paths.is_empty() {
                        me.stage(paths);
                        me.show_ui();
                    }
                });
            }
            TrayAction::Mode(mode) => {
                let me = self.clone();
                self.rt.spawn(async move {
                    if let Err(e) = me.set_setting("receive_mode", &json!(mode)) {
                        tracing::warn!("tray: {e}");
                    }
                });
            }
            TrayAction::Quit => self.shutdown.cancel(),
        }
    }

    /// Asks the service to start a fresh engine (new identity, new port).
    #[cfg(target_os = "android")]
    pub fn restart(&self) {
        self.restarting.store(true, std::sync::atomic::Ordering::SeqCst);
        self.shutdown.cancel();
    }

    /// Starts a fresh engine process and quits this one (new identity, new port).
    #[cfg(windows)]
    pub fn restart(&self) {
        let root = self.engine.paths().root.clone();
        let spawned = std::process::Command::new(&self.exe)
            .arg("--restart-after")
            .arg(std::process::id().to_string())
            .arg("--background")
            .arg("--config")
            .arg(root)
            .spawn();
        match spawned {
            Ok(_) => self.restarting.store(true, std::sync::atomic::Ordering::SeqCst),
            Err(e) => {
                self.toast(&format!("Could not restart Sharee: {e}"), true);
                return;
            }
        }
        self.shutdown.cancel();
    }

    pub fn is_restarting(&self) -> bool {
        self.restarting.load(std::sync::atomic::Ordering::SeqCst)
    }

    // --------------------------------------------------------------- engine events

    fn on_engine_event(self: &Arc<Self>, ev: EngineEvent) {
        match ev {
            EngineEvent::PeersChanged => self.mark_dirty(),
            EngineEvent::Incoming(req) => {
                {
                    let mut st = self.st.lock();
                    if st.current.is_none() {
                        st.current = Some(req.clone());
                    } else {
                        st.incoming.push_back(req.clone());
                    }
                }
                self.notify_incoming(&req);
                self.mark_dirty();
            }
            EngineEvent::IncomingWithdrawn(id) => {
                {
                    let mut st = self.st.lock();
                    st.incoming.retain(|r| r.transfer != id);
                    if st
                        .current
                        .as_ref()
                        .map(|c| c.transfer == id)
                        .unwrap_or(false)
                    {
                        st.current = st.incoming.pop_front();
                    }
                }
                if let Some(t) = self.toaster.lock().as_ref() {
                    t.hide(&format!("in-{id}"));
                }
                self.mark_dirty();
            }
            EngineEvent::Started(info) => {
                {
                    let mut st = self.st.lock();
                    st.rows.retain(|r| r.id != info.id);
                    st.rows.insert(
                        0,
                        Row {
                            id: info.id,
                            incoming: info.incoming,
                            title: info.title,
                            peer: info.peer_name,
                            peer_id: info.peer_id,
                            link: info.link,
                            state: TransferState::Connecting,
                            done: 0,
                            total: 0,
                            speed: 0.0,
                            message: String::new(),
                            paths: Vec::new(),
                            sources: info.sources,
                            code: None,
                        },
                    );
                }
                self.mark_dirty();
            }
            EngineEvent::Progress(p) => {
                {
                    let mut st = self.st.lock();
                    if let Some(r) = st.rows.iter_mut().find(|r| r.id == p.id) {
                        r.done = p.done;
                        r.total = p.total;
                        r.speed = p.speed;
                        r.state = p.state;
                        r.peer = p.peer_name;
                        r.code = p.code;
                    }
                }
                // Coalesced by the bridge's 80 ms snapshot debounce.
                self.mark_dirty();
            }
            EngineEvent::Finished(res) => self.on_finished(res),
            EngineEvent::TextReceived { from, text } => {
                let copy = self.engine.settings().copy_text_to_clipboard;
                if copy {
                    self.copy_to_clipboard(&text);
                }
                {
                    let mut st = self.st.lock();
                    st.text = Some((from.clone(), text.clone()));
                }
                self.mark_dirty();
                let body = format!(
                    "{}{}",
                    text.chars().take(120).collect::<String>(),
                    if copy { "  (copied)" } else { "" }
                );
                self.notify("text", &format!("Text from {from}"), &body);
            }
            EngineEvent::Warning(w) => self.toast(&w, true),
        }
    }

    fn on_finished(self: &Arc<Self>, res: TransferResult) {
        let settings = self.engine.settings();
        {
            let mut st = self.st.lock();
            if let Some(r) = st.rows.iter_mut().find(|r| r.id == res.id) {
                r.state = res.state;
                r.message = res.message.clone();
                r.paths = res.paths.clone();
                r.done = if res.state == TransferState::Done {
                    res.total_bytes
                } else {
                    r.done
                };
                r.total = res.total_bytes;
                r.peer = res.peer_name.clone();
                r.speed = if res.duration_secs > 0.0 {
                    res.moved_bytes as f64 / res.duration_secs
                } else {
                    0.0
                };
            }
        }
        self.mark_dirty();
        let avg = format_speed(res.moved_bytes as f64 / res.duration_secs.max(0.001));
        match (res.incoming, res.state) {
            (true, TransferState::Done) => {
                #[cfg(target_os = "android")]
                win::files_received(&res.paths);
                if !res.paths.is_empty() {
                    self.notify_with_action(
                        &format!("fin-{}", res.id),
                        &format!("Received {}", res.title),
                        &format!(
                            "From {} · {} · {avg}",
                            res.peer_name,
                            format_bytes(res.total_bytes)
                        ),
                        &format!("show:{}", res.id),
                    );
                    if settings.open_folder_when_done {
                        win::show_in_folder(&res.paths[0]);
                    }
                }
            }
            (false, TransferState::Done) => {
                self.toast(
                    &format!("Sent {} to {} ({avg})", res.title, res.peer_name),
                    false,
                );
                self.notify(
                    "sent",
                    &format!("Sent {}", res.title),
                    &format!("To {} · {avg}", res.peer_name),
                );
            }
            (false, TransferState::Declined) => self.toast(
                &format!("{} declined: {}", res.peer_name, res.message),
                true,
            ),
            (_, TransferState::Failed) => {
                self.toast(&format!("Transfer failed: {}", res.message), true);
                self.notify("failed", &format!("{} failed", res.title), &res.message);
            }
            (_, TransferState::Cancelled) if res.message != "Paused" => {
                self.toast(&res.message, false)
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------- radios

    fn on_radio_event(self: &Arc<Self>, ev: win::radios::RadioEvent) {
        use win::radios::RadioEvent::*;
        match ev {
            Status(s) => {
                let text = radio_line(&s, &self.engine.settings());
                let changed = {
                    let mut st = self.st.lock();
                    let changed = st.radio_status != text;
                    st.radio_status = text;
                    changed
                };
                if changed {
                    self.mark_dirty();
                }
            }
            InviteReceived { from, name, token } => {
                let settings = self.engine.settings();
                let trusted = self.engine.trusted().iter().any(|t| t.id == from.to_hex());
                let mode = settings.effective_receive_mode();
                if mode == ReceiveMode::Off || (mode == ReceiveMode::TrustedOnly && !trusted) {
                    // The offer would be declined anyway: don't drop our Wi-Fi for it.
                    tracing::info!(
                        "ignoring direct-link invite from {name} (receiving is limited)"
                    );
                } else if trusted && settings.auto_accept_trusted {
                    // Files from this device are accepted without asking anyway.
                    self.join_invite(from, token, name, false);
                } else {
                    self.st.lock().invite = Some((from, token, name.clone()));
                    self.mark_dirty();
                    if settings.notifications {
                        if let Some(t) = self.toaster.lock().as_ref() {
                            let _ = t.with_buttons(
                                "invite",
                                &format!("{name} wants to send you files"),
                                "No shared network. Receive over a direct Wi-Fi link?",
                                "show",
                                &[("Accept", "invite:yes"), ("Not now", "invite:no")],
                                settings.notification_sound,
                            );
                        }
                    }
                }
            }
            Joined(ssid) => self.toast(
                &format!("Connected over a direct Wi-Fi link ({ssid})"),
                false,
            ),
            Restored => self.toast("Reconnected to your normal Wi-Fi", false),
            Error(e) => self.toast(&e, true),
        }
    }

    /// Joins the inviter's direct Wi-Fi link. When the user accepted the invite
    /// (`approve`), that also accepts the one offer sent for this invite.
    pub fn join_invite(
        self: &Arc<Self>,
        from: DeviceId,
        token: [u8; 6],
        name: String,
        approve: bool,
    ) {
        if approve {
            self.engine.pre_approve(from, token);
        }
        let radios = self.radios.lock().clone();
        let me = self.clone();
        self.toast(&format!("Connecting directly to {name}…"), false);
        self.rt.spawn(async move {
            let result = match radios {
                Some(r) => r.join(token).await,
                None => Err(anyhow::anyhow!("radios are not running")),
            };
            if let Err(e) = result {
                if approve {
                    me.engine.revoke_approval(from, token);
                }
                me.toast(&format!("Direct link failed: {e:#}"), true);
            }
        });
    }

    pub fn respond_invite(self: &Arc<Self>, accept: bool) {
        let invite = self.st.lock().invite.take();
        self.mark_dirty();
        if let Some(t) = self.toaster.lock().as_ref() {
            t.hide("invite");
        }
        if accept {
            if let Some((from, token, name)) = invite {
                self.join_invite(from, token, name, true);
            }
        }
    }

    /// Handles a click on a Windows toast (accept/decline/invite/show).
    pub fn on_toast_action(self: &Arc<Self>, arg: &str) {
        let (verb, rest) = arg.split_once(':').unwrap_or((arg, ""));
        match verb {
            "accept" | "decline" => {
                let id: TransferId = rest.parse().unwrap_or(0);
                let is_current = self
                    .st
                    .lock()
                    .current
                    .as_ref()
                    .map(|c| c.transfer == id)
                    .unwrap_or(false);
                if is_current {
                    let accept = verb == "accept";
                    let me = self.clone();
                    self.rt.spawn(async move {
                        me.respond_incoming(accept, false).await;
                    });
                } else {
                    self.engine.respond(
                        id,
                        if verb == "accept" {
                            Decision::accept()
                        } else {
                            Decision::decline()
                        },
                    );
                }
            }
            "invite" => self.respond_invite(rest == "yes"),
            "quit" => self.shutdown.cancel(),
            "show" => {
                if rest.is_empty() {
                    self.show_ui();
                } else if let Ok(id) = rest.parse::<TransferId>() {
                    let path = self
                        .st
                        .lock()
                        .rows
                        .iter()
                        .find(|r| r.id == id)
                        .and_then(|r| r.paths.first().cloned());
                    if let Some(p) = path {
                        // A phone has no useful "show in folder": open the file.
                        #[cfg(target_os = "android")]
                        win::shell_open(&p.display().to_string());
                        #[cfg(windows)]
                        win::show_in_folder(&p);
                    }
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------- incoming

    fn notify_incoming(&self, r: &IncomingRequest) {
        let settings = self.engine.settings();
        if !settings.notifications {
            return;
        }
        if let Some(t) = self.toaster.lock().as_ref() {
            let body = if r.file_count == 0 {
                "a text message".to_string()
            } else {
                format!("{} ({})", r.title, format_bytes(r.total_bytes))
            };
            let _ = t.with_buttons(
                &format!("in-{}", r.transfer),
                &format!("{} wants to send you", r.peer_name),
                &format!("{body}  ·  code {}", r.code),
                "show",
                &[
                    ("Accept", &format!("accept:{}", r.transfer)),
                    ("Decline", &format!("decline:{}", r.transfer)),
                ],
                settings.notification_sound,
            );
        }
    }

    /// Answers the pending incoming request, asking for a save folder first when the
    /// user configured `ask_save_location`. Returns false when nothing was pending.
    pub async fn respond_incoming(self: &Arc<Self>, accept: bool, trust: bool) -> bool {
        let current = self.st.lock().current.clone();
        let Some(req) = current else {
            return false;
        };
        let mut decision = Decision {
            accept,
            trust,
            save_dir: None,
        };
        if cfg!(windows) && accept && req.ask_save_location && req.file_count > 0 {
            let start = self.engine.settings().save_dir;
            match dialogs::pick_folder("Save the files to", Some(start)).await {
                Some(dir) => decision.save_dir = Some(dir),
                None => decision.accept = false,
            }
        }
        self.engine.respond(req.transfer, decision);
        if let Some(t) = self.toaster.lock().as_ref() {
            t.hide(&format!("in-{}", req.transfer));
        }
        {
            let mut st = self.st.lock();
            st.current = st.incoming.pop_front();
        }
        self.mark_dirty();
        true
    }

    pub fn close_text(&self) {
        self.st.lock().text = None;
        self.mark_dirty();
    }

    // ------------------------------------------------------------------ sending

    /// Parses a "manual:" address or a discovered device ID, picks the best route
    /// (LAN / Wi-Fi Direct) and hands the transfer to the engine.
    pub async fn start_send(
        self: &Arc<Self>,
        peer_id: String,
        paths: Vec<PathBuf>,
        text: Option<String>,
    ) {
        {
            let mut st = self.st.lock();
            st.busy.insert(peer_id.clone());
        }
        self.mark_dirty();
        let list = paths.clone();
        let bytes = tokio::task::spawn_blocking(move || total_size_up_to(&list, 1 << 30))
            .await
            .unwrap_or(0);
        let result = self.route_for(&peer_id, bytes).await;
        self.st.lock().busy.remove(&peer_id);
        self.mark_dirty();
        match result {
            Ok((route, invite, expect, name)) => {
                let request = SendRequest {
                    route,
                    expect,
                    peer_name: name.clone(),
                    paths,
                    text,
                    invite,
                };
                match self.engine.send(request) {
                    Ok(_) => self.toast(&format!("Sending to {name}…"), false),
                    Err(e) => self.toast(&format!("{e:#}"), true),
                }
            }
            Err(e) => self.toast(&format!("{e:#}"), true),
        }
    }

    async fn route_for(
        self: &Arc<Self>,
        peer_id: &str,
        bytes: u64,
    ) -> Result<(Route, Option<[u8; 6]>, Option<DeviceId>, String)> {
        if let Some(addr) = peer_id.strip_prefix("manual:") {
            let addr: SocketAddr = addr.parse().context("bad address")?;
            return Ok((
                Route::Tcp {
                    addrs: vec![addr],
                    link: LinkKind::Lan,
                },
                None,
                None,
                addr.to_string(),
            ));
        }
        let id = DeviceId::from_hex(peer_id).ok_or_else(|| anyhow::anyhow!("unknown device"))?;
        let peer = self
            .engine
            .registry()
            .get(&id)
            .ok_or_else(|| anyhow::anyhow!("That device is no longer nearby"))?;
        let radios = self.radios.lock().clone();
        let (route, invite) = match radios {
            Some(r) => {
                let me = self.clone();
                r.route_to(&peer, bytes, &move |msg| me.toast(&msg, false))
                    .await?
            }
            None => (
                Route::Tcp {
                    addrs: peer.addrs(),
                    link: LinkKind::Lan,
                },
                None,
            ),
        };
        Ok((route, invite, Some(peer.id), peer.name))
    }

    // -------------------------------------------------------------- manual peers

    pub fn add_manual(&self, text: &str) -> Result<(), String> {
        let t = text.trim();
        let addr: Option<SocketAddr> = t.parse::<SocketAddr>().ok().or_else(|| {
            t.parse::<IpAddr>()
                .ok()
                .map(|ip| SocketAddr::new(ip, 47800))
        });
        let Some(addr) = addr else {
            return Err("That doesn't look like an IP address".to_string());
        };
        {
            let mut st = self.st.lock();
            if !st.manual.iter().any(|m| m.addr == addr) {
                st.manual.push(ManualPeer { addr });
            }
        }
        self.mark_dirty();
        self.toast(&format!("Added {addr}"), false);
        Ok(())
    }

    // -------------------------------------------------------------- row helpers

    pub fn row(&self, id: TransferId) -> Option<Row> {
        self.st.lock().rows.iter().find(|r| r.id == id).cloned()
    }

    pub fn dismiss_row(&self, id: TransferId) {
        self.st.lock().rows.retain(|r| r.id != id);
        self.mark_dirty();
    }

    pub fn clear_finished(&self) {
        self.st.lock().rows.retain(|r| !r.state.is_final());
        self.mark_dirty();
    }

    pub fn history_path(&self, id: u64) -> Option<PathBuf> {
        let entry = self.engine.history_entry(id)?;
        entry
            .paths
            .first()
            .map(PathBuf::from)
            .filter(|p| sharee_core::transfer::handles::exists(p))
    }

    // ---------------------------------------------------------------- settings

    /// Applies one `settings.set` key: validates + saves it, then runs the platform side
    /// effects (autostart, Explorer menu, radios, log level). Appearance is a no-op: the
    /// Flutter UI owns the theme.
    pub fn set_setting(
        self: &Arc<Self>,
        key: &str,
        value: &Value,
    ) -> Result<Option<String>, String> {
        let mut settings = self.engine.settings();
        let old = settings.clone();
        let warning = state::apply_setting(&mut settings, key, value)?;
        if settings == old {
            return Ok(warning);
        }
        self.engine
            .update_settings(settings)
            .map_err(|e| format!("could not save settings: {e:#}"))?;
        self.apply_side_effects();
        self.mark_dirty();
        Ok(warning)
    }

    /// Re-applies the settings that have side effects outside the engine.
    pub fn apply_side_effects(&self) {
        let settings = self.engine.settings();
        if let Err(e) = win::autostart::set(settings.launch_at_startup) {
            tracing::warn!("autostart: {e}");
        }
        if settings.explorer_menu {
            let _ = win::shell::register_context_menu();
        } else {
            win::shell::unregister_context_menu();
        }
        // Appearance/theme is the Flutter UI's job now (the Slint app applied it here).
        if let Some(r) = self.radios.lock().clone() {
            r.refresh();
        }
        crate::set_log_level(&settings.log_level);
        #[cfg(windows)]
        crate::tray::set_mode(state::mode_index(settings.receive_mode) as usize);
    }

    /// Re-applies radio settings now (`radio.refresh`).
    pub fn refresh_radios(&self) {
        if let Some(r) = self.radios.lock().clone() {
            r.refresh();
        }
    }

    // ------------------------------------------------------------------- misc

    fn copy_to_clipboard(self: &Arc<Self>, text: &str) {
        let text = text.to_string();
        let me = self.clone();
        self.rt.spawn(async move {
            let copied = text.clone();
            match tokio::task::spawn_blocking(move || dialogs::copy_text(&copied)).await {
                Ok(Ok(())) => me.toast("Copied to the clipboard", false),
                Ok(Err(e)) => me.toast(&format!("Could not copy: {e:#}"), true),
                Err(e) => me.toast(&format!("Could not copy: {e}"), true),
            }
        });
    }

    fn notify(&self, key: &str, title: &str, body: &str) {
        let settings = self.engine.settings();
        if !settings.notifications {
            return;
        }
        if let Some(t) = self.toaster.lock().as_ref() {
            let _ = t.simple(key, title, body, "show", settings.notification_sound);
        }
    }

    fn notify_with_action(&self, key: &str, title: &str, body: &str, launch: &str) {
        let settings = self.engine.settings();
        if !settings.notifications {
            return;
        }
        if let Some(t) = self.toaster.lock().as_ref() {
            let _ = t.with_buttons(
                key,
                title,
                body,
                launch,
                &[(if cfg!(windows) { "Show in folder" } else { "Open" }, launch)],
                settings.notification_sound,
            );
        }
    }

    /// Clean shutdown: stop transfers, restore normal Wi-Fi, stop the engine.
    pub fn shutdown(&self) {
        if let Some(r) = self.radios.lock().take() {
            r.restore_now();
        }
        self.engine.shutdown();
    }
}

#[cfg(windows)]
/// The window program: next to the engine when installed, in the Flutter build folder
/// when running from the source tree.
fn ui_exe(engine: &std::path::Path) -> Option<PathBuf> {
    let dir = engine.parent()?;
    let installed = dir.join("sharee_ui.exe");
    if installed.is_file() {
        return Some(installed);
    }
    let runner = dir
        .parent()?
        .parent()?
        .join(r"apps\flutter\build\windows\x64\runner");
    ["Release", "Debug"]
        .iter()
        .map(|b| runner.join(b).join("sharee_ui.exe"))
        .find(|p| p.is_file())
}

/// One plain line about the radios for the Nearby page.
fn radio_line(s: &win::radios::RadioStatus, settings: &sharee_core::Settings) -> String {
    let bluetooth = if !s.bt.present {
        "not available"
    } else if !s.bt.radio_on {
        "off in Windows"
    } else if settings.ble_enabled {
        "on"
    } else {
        "off in Sharee"
    };
    let direct = if !s.wifi_direct_supported {
        "not available"
    } else if settings.wifi_direct_enabled {
        "ready"
    } else {
        "off in Sharee"
    };
    let mut line = format!("Bluetooth {bluetooth}  ·  Wi-Fi Direct {direct}");
    if let Some(ssid) = s.hosting.as_ref().or(s.joined.as_ref()) {
        line.push_str(&format!("  ·  Direct link: {ssid}"));
    }
    line
}
