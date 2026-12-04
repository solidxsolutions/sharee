//! Glue between the engine/radios (tokio threads) and the Slint UI (main thread).

use anyhow::Result;
use parking_lot::Mutex;
use sharee_core::engine::TransferState;
use sharee_core::settings::{Compression, ConflictPolicy, PreferredLink, ReceiveMode, Theme as ThemeSetting};
use sharee_core::util::{format_bytes, format_eta, format_speed, initials};
use sharee_core::*;
use sharee_platform_win as win;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::{AppState, AppWindow, HistoryItem, PeerItem, Theme, TransferItem, TrustedItem};

const STREAMS: [u8; 7] = [0, 1, 2, 3, 4, 6, 8];
const CHUNKS: [u32; 5] = [1, 2, 4, 8, 16];
const HISTORY_DAYS: [u32; 5] = [7, 30, 90, 365, 0];
const LOG_LEVELS: [&str; 4] = ["error", "warn", "info", "debug"];

#[derive(Clone)]
struct Row {
    id: TransferId,
    incoming: bool,
    title: String,
    peer: String,
    peer_id: Option<DeviceId>,
    link: LinkKind,
    state: TransferState,
    done: u64,
    total: u64,
    speed: f64,
    message: String,
    paths: Vec<PathBuf>,
    sources: Vec<PathBuf>,
    code: Option<String>,
}

#[derive(Clone)]
struct ManualPeer {
    addr: SocketAddr,
}

#[derive(Default)]
struct UiState {
    rows: Vec<Row>,
    incoming: VecDeque<IncomingRequest>,
    current: Option<IncomingRequest>,
    staged: Vec<PathBuf>,
    busy: HashSet<String>,
    manual: Vec<ManualPeer>,
    invite: Option<(DeviceId, [u8; 6], String)>,
    radio_status: String,
    firewall: Option<win::firewall::FirewallStatus>,
}

pub struct App {
    pub ui: slint::Weak<AppWindow>,
    pub engine: Engine,
    pub rt: tokio::runtime::Handle,
    radios: Mutex<Option<Arc<win::radios::Radios>>>,
    toaster: Mutex<Option<win::toast::Toaster>>,
    st: Mutex<UiState>,
    exe: PathBuf,
    toast_gen: Arc<std::sync::atomic::AtomicU64>,
    /// A coalesced transfers-list refresh is scheduled (progress from several
    /// transfers within 100 ms becomes one UI update).
    progress_refresh: std::sync::atomic::AtomicBool,
}

// Models live on the UI thread.
struct Models {
    peers: Rc<VecModel<PeerItem>>,
    transfers: Rc<VecModel<TransferItem>>,
    history: Rc<VecModel<HistoryItem>>,
    trusted: Rc<VecModel<TrustedItem>>,
}

thread_local! {
    static MODELS: RefCell<Option<Models>> = const { RefCell::new(None) };
}

fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    if model.row_count() == new.len() {
        for (i, v) in new.into_iter().enumerate() {
            if model.row_data(i).as_ref() != Some(&v) {
                model.set_row_data(i, v);
            }
        }
    } else {
        model.set_vec(new);
    }
}

fn mode_index(m: ReceiveMode) -> i32 {
    match m {
        ReceiveMode::Off => 0,
        ReceiveMode::TrustedOnly => 1,
        ReceiveMode::EveryoneTimed => 2,
        ReceiveMode::Everyone => 3,
    }
}

fn mode_from(i: i32) -> ReceiveMode {
    match i {
        0 => ReceiveMode::Off,
        1 => ReceiveMode::TrustedOnly,
        2 => ReceiveMode::EveryoneTimed,
        _ => ReceiveMode::Everyone,
    }
}

fn when(ts: u64) -> String {
    use chrono::{Local, TimeZone};
    let Some(t) = Local.timestamp_opt(ts as i64, 0).single() else {
        return String::new();
    };
    let now = Local::now();
    let days = (now.date_naive() - t.date_naive()).num_days();
    match days {
        0 => t.format("%H:%M").to_string(),
        1 => format!("Yesterday {}", t.format("%H:%M")),
        2..=6 => t.format("%a %H:%M").to_string(),
        _ => t.format("%-d %b %Y").to_string(),
    }
}

impl App {
    pub fn new(ui: &AppWindow, engine: Engine, rt: tokio::runtime::Handle) -> Arc<App> {
        let models = Models {
            peers: Rc::new(VecModel::default()),
            transfers: Rc::new(VecModel::default()),
            history: Rc::new(VecModel::default()),
            trusted: Rc::new(VecModel::default()),
        };
        let st = ui.global::<AppState>();
        st.set_peers(ModelRc::from(models.peers.clone()));
        st.set_transfers(ModelRc::from(models.transfers.clone()));
        st.set_history(ModelRc::from(models.history.clone()));
        st.set_trusted(ModelRc::from(models.trusted.clone()));
        MODELS.with(|m| *m.borrow_mut() = Some(models));
        Arc::new(App {
            ui: ui.as_weak(),
            engine,
            rt,
            radios: Mutex::new(None),
            toaster: Mutex::new(None),
            st: Mutex::new(UiState::default()),
            exe: std::env::current_exe().unwrap_or_default(),
            toast_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            progress_refresh: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// Runs `f` with the window on the UI thread.
    fn ui<F: FnOnce(&AppWindow) + Send + 'static>(&self, f: F) {
        let _ = self.ui.upgrade_in_event_loop(move |ui| f(&ui));
    }

    // ---------------------------------------------------------------- start-up

    pub fn start(self: &Arc<Self>, mut events: tokio::sync::mpsc::UnboundedReceiver<EngineEvent>) {
        // Toasts.
        let icon = self.engine.paths().root.join("sharee.png");
        let _ = std::fs::write(&icon, include_bytes!("../../../assets/sharee-256.png"));
        if let Err(e) = win::toast::register_aumid("Sharee", Some(&icon)) {
            tracing::warn!("toast registration: {e}");
        }
        let me = self.clone();
        match win::toast::Toaster::new(Arc::new(move |arg| {
            let me2 = me.clone();
            let _ = slint::invoke_from_event_loop(move || me2.on_toast_action(&arg));
        })) {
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

        // Periodic: firewall check, timed receive mode, system theme.
        let me = self.clone();
        self.rt.spawn(async move {
            let mut tick = 0u64;
            loop {
                if tick % 20 == 0 {
                    let exe = me.exe.clone();
                    if let Ok(fw) = tokio::task::spawn_blocking(move || win::firewall::status(&exe)).await {
                        me.st.lock().firewall = Some(fw);
                        me.refresh_banner();
                    }
                }
                me.refresh_settings_detail();
                if me.engine.settings().theme == ThemeSetting::System {
                    me.apply_theme();
                }
                tick += 1;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });

        self.push_settings();
        self.refresh_history();
        self.refresh_trusted();
        self.refresh_peers();
        self.apply_theme();
        let id = self.engine.device_id().to_hex();
        let fp = self.engine.fingerprint_display();
        let name = self.engine.settings().device_name;
        self.ui(move |ui| {
            let s = ui.global::<AppState>();
            s.set_my_id(id.into());
            s.set_my_fingerprint(fp.into());
            s.set_my_name(name.into());
            s.set_version(env!("CARGO_PKG_VERSION").into());
        });
    }

    pub fn wire_callbacks(self: &Arc<Self>, ui: &AppWindow) {
        let s = ui.global::<AppState>();
        macro_rules! cb {
            ($method:ident, |$me:ident $(, $arg:ident : $t:ty)*| $body:expr) => {{
                let $me = self.clone();
                s.$method(move |$($arg: $t),*| $body);
            }};
        }

        cb!(on_send_files, |me, id: SharedString| me.pick_and_send(id.to_string(), false));
        cb!(on_send_folder, |me, id: SharedString| me.pick_and_send(id.to_string(), true));
        cb!(on_send_staged, |me, id: SharedString| {
            let paths = std::mem::take(&mut me.st.lock().staged);
            me.set_staged_ui();
            if !paths.is_empty() {
                me.start_send(id.to_string(), paths, None);
            }
        });
        cb!(on_open_compose, |me, id: SharedString, name: SharedString| me.ui(move |ui| {
            let s = ui.global::<AppState>();
            s.set_compose_peer_id(id);
            s.set_compose_peer_name(name);
            s.set_compose_text(SharedString::new());
            s.set_compose_visible(true);
        }));
        cb!(on_send_text, |me, id: SharedString, text: SharedString| {
            me.start_send(id.to_string(), Vec::new(), Some(text.to_string()))
        });
        cb!(on_pick_files_to_stage, |me| {
            if let Some(files) = rfd::FileDialog::new().set_title("Choose files to send").pick_files() {
                me.stage(files);
            }
        });
        cb!(on_clear_staged, |me| {
            me.st.lock().staged.clear();
            me.set_staged_ui();
        });
        cb!(on_add_manual, |me, addr: SharedString| me.add_manual(addr.to_string()));
        cb!(on_fix_banner, |me| me.fix_firewall());

        cb!(on_cancel_transfer, |me, id: SharedString| {
            if let Ok(id) = id.parse() {
                me.engine.cancel(id);
            }
        });
        cb!(on_pause_transfer, |me, id: SharedString| {
            if let Ok(id) = id.parse() {
                me.engine.pause(id);
            }
        });
        cb!(on_resume_transfer, |me, id: SharedString| me.resume(id.parse().unwrap_or(0)));
        cb!(on_open_transfer, |me, id: SharedString| {
            let id: TransferId = id.parse().unwrap_or(0);
            let p = me.st.lock().rows.iter().find(|r| r.id == id).and_then(|r| r.paths.first().cloned());
            if let Some(p) = p {
                win::show_in_folder(&p);
            }
        });
        cb!(on_dismiss_transfer, |me, id: SharedString| {
            let id: TransferId = id.parse().unwrap_or(0);
            me.st.lock().rows.retain(|r| r.id != id);
            me.refresh_transfers();
        });
        cb!(on_clear_finished, |me| {
            me.st.lock().rows.retain(|r| !r.state.is_final());
            me.refresh_transfers();
        });

        cb!(on_history_open, |me, id: SharedString| {
            if let Some(p) = me.history_path(&id) {
                win::shell_open(&p.display().to_string());
            }
        });
        cb!(on_history_show, |me, id: SharedString| {
            if let Some(p) = me.history_path(&id) {
                win::show_in_folder(&p);
            }
        });
        cb!(on_history_resend, |me, id: SharedString| {
            if let Some(e) = id.parse().ok().and_then(|id| me.engine.history_entry(id)) {
                let paths: Vec<PathBuf> = e.paths.iter().map(PathBuf::from).filter(|p| p.exists()).collect();
                if paths.is_empty() {
                    me.toast("Those files no longer exist", true);
                } else {
                    me.stage(paths);
                }
            }
        });
        cb!(on_clear_history, |me| {
            me.engine.clear_history();
            me.refresh_history();
        });

        cb!(on_incoming_respond, |me, accept: bool, trust: bool| me.respond_incoming(accept, trust));
        cb!(on_copy_text, |me, text: SharedString| {
            me.copy(&text);
            me.ui(|ui| ui.global::<AppState>().set_text_visible(false));
        });
        cb!(on_close_text, |me| me.ui(|ui| ui.global::<AppState>().set_text_visible(false)));
        cb!(on_invite_respond, |me, accept: bool| me.respond_invite(accept));

        cb!(on_settings_changed, |me| me.settings_from_ui());
        cb!(on_choose_save_dir, |me| {
            let cur = me.engine.settings().save_dir;
            if let Some(dir) = rfd::FileDialog::new().set_title("Save received files to").set_directory(&cur).pick_folder() {
                let mut s = me.engine.settings();
                s.save_dir = dir;
                let _ = me.engine.update_settings(s);
                me.push_settings();
            }
        });
        cb!(on_open_save_dir, |me| {
            let d = me.engine.settings().save_dir;
            let _ = std::fs::create_dir_all(&d);
            win::shell_open(&d.display().to_string());
        });
        cb!(on_remove_trusted, |me, id: SharedString| {
            me.engine.remove_trusted(&id);
            me.refresh_trusted();
            me.refresh_peers();
        });
        cb!(on_regenerate_identity, |me| {
            let yes = rfd::MessageDialog::new()
                .set_title("Reset device identity?")
                .set_description("Sharee will create a new key and restart. Other PCs will see this PC as a new device and will need to trust it again.")
                .set_buttons(rfd::MessageButtons::YesNo)
                .set_level(rfd::MessageLevel::Warning)
                .show();
            if yes == rfd::MessageDialogResult::Yes {
                match me.engine.regenerate_identity() {
                    Ok(()) => me.restart(),
                    Err(e) => me.toast(&format!("Could not reset: {e}"), true),
                }
            }
        });
        cb!(on_open_logs, |me| {
            let d = me.engine.paths().logs();
            let _ = std::fs::create_dir_all(&d);
            win::shell_open(&d.display().to_string());
        });
        cb!(on_fix_firewall, |me| me.fix_firewall());
        cb!(on_reset_settings, |me| {
            let yes = rfd::MessageDialog::new()
                .set_title("Reset settings?")
                .set_description("All settings go back to their defaults. Your identity, trusted devices and history are kept.")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if yes == rfd::MessageDialogResult::Yes {
                let _ = me.engine.update_settings(Settings::default());
                me.apply_side_effects();
                me.push_settings();
                me.toast("Settings were reset", false);
            }
        });
        cb!(on_copy_to_clipboard, |me, text: SharedString| me.copy(&text));
    }

    // ---------------------------------------------------------------- engine events

    fn on_engine_event(self: &Arc<Self>, ev: EngineEvent) {
        match ev {
            EngineEvent::PeersChanged => self.refresh_peers(),
            EngineEvent::Incoming(req) => {
                {
                    let mut st = self.st.lock();
                    if st.current.is_none() {
                        st.current = Some(req.clone());
                    } else {
                        st.incoming.push_back(req.clone());
                    }
                }
                self.show_incoming();
                self.notify_incoming(&req);
            }
            EngineEvent::IncomingWithdrawn(id) => {
                {
                    let mut st = self.st.lock();
                    st.incoming.retain(|r| r.transfer != id);
                    if st.current.as_ref().map(|c| c.transfer == id).unwrap_or(false) {
                        st.current = st.incoming.pop_front();
                    }
                }
                if let Some(t) = self.toaster.lock().as_ref() {
                    t.hide(&format!("in-{id}"));
                }
                self.show_incoming();
            }
            EngineEvent::Started(info) => {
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
                drop(st);
                self.refresh_transfers();
            }
            EngineEvent::Progress(p) => {
                let mut st = self.st.lock();
                if let Some(r) = st.rows.iter_mut().find(|r| r.id == p.id) {
                    r.done = p.done;
                    r.total = p.total;
                    r.speed = p.speed;
                    r.state = p.state;
                    r.peer = p.peer_name;
                    r.code = p.code;
                }
                drop(st);
                if !self.progress_refresh.swap(true, std::sync::atomic::Ordering::AcqRel) {
                    let me = self.clone();
                    self.rt.spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        me.progress_refresh.store(false, std::sync::atomic::Ordering::Release);
                        me.refresh_transfers();
                    });
                }
            }
            EngineEvent::Finished(res) => self.on_finished(res),
            EngineEvent::TextReceived { from, text } => {
                let copy = self.engine.settings().copy_text_to_clipboard;
                if copy {
                    self.copy(&text);
                }
                let body = text.clone();
                let from2 = from.clone();
                self.ui(move |ui| {
                    let s = ui.global::<AppState>();
                    s.set_text_from(from2.into());
                    s.set_text_body(body.into());
                    s.set_text_visible(true);
                    ui.show().ok();
                });
                self.notify(
                    "text",
                    &format!("Text from {from}"),
                    &format!("{}{}", text.chars().take(120).collect::<String>(), if copy { "  (copied)" } else { "" }),
                );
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
                r.done = if res.state == TransferState::Done { res.total_bytes } else { r.done };
                r.total = res.total_bytes;
                r.peer = res.peer_name.clone();
                r.speed = if res.duration_secs > 0.0 { res.moved_bytes as f64 / res.duration_secs } else { 0.0 };
            }
        }
        self.refresh_transfers();
        self.refresh_history();
        let avg = format_speed(res.moved_bytes as f64 / res.duration_secs.max(0.001));
        match (res.incoming, res.state) {
            (true, TransferState::Done) => {
                if !res.paths.is_empty() {
                    self.notify_with_action(
                        &format!("fin-{}", res.id),
                        &format!("Received {}", res.title),
                        &format!("From {} · {} · {avg}", res.peer_name, format_bytes(res.total_bytes)),
                        &format!("show:{}", res.id),
                    );
                    if settings.open_folder_when_done {
                        win::show_in_folder(&res.paths[0]);
                    }
                }
            }
            (false, TransferState::Done) => {
                self.toast(&format!("Sent {} to {} ({avg})", res.title, res.peer_name), false);
                self.notify("sent", &format!("Sent {}", res.title), &format!("To {} · {avg}", res.peer_name));
            }
            (false, TransferState::Declined) => self.toast(&format!("{} declined: {}", res.peer_name, res.message), true),
            (_, TransferState::Failed) => {
                self.toast(&format!("Transfer failed: {}", res.message), true);
                self.notify("failed", &format!("{} failed", res.title), &res.message);
            }
            (_, TransferState::Cancelled) if res.message != "Paused" => self.toast(&res.message, false),
            _ => {}
        }
    }

    fn on_radio_event(self: &Arc<Self>, ev: win::radios::RadioEvent) {
        use win::radios::RadioEvent::*;
        match ev {
            Status(s) => {
                let text = s.summary();
                let changed = {
                    let mut st = self.st.lock();
                    let c = st.radio_status != text;
                    st.radio_status = text.clone();
                    c
                };
                if changed {
                    self.ui(move |ui| ui.global::<AppState>().set_radio_status(text.into()));
                }
            }
            InviteReceived { from, name, token } => {
                let s = self.engine.settings();
                let trusted = self.engine.trusted().iter().any(|t| t.id == from.to_hex());
                let mode = s.effective_receive_mode();
                if mode == ReceiveMode::Off || (mode == ReceiveMode::TrustedOnly && !trusted) {
                    // The offer would be declined anyway: don't drop our Wi-Fi for it.
                    tracing::info!("ignoring direct-link invite from {name} (receiving is limited)");
                } else if trusted && s.auto_accept_trusted {
                    // Files from this device are accepted without asking anyway.
                    self.join_invite(from, token, name, false);
                } else {
                    self.st.lock().invite = Some((from, token, name.clone()));
                    let n = name.clone();
                    self.ui(move |ui| {
                        let s = ui.global::<AppState>();
                        s.set_invite_peer(n.into());
                        s.set_invite_visible(true);
                    });
                    if let Some(t) = self.toaster.lock().as_ref() {
                        let s = self.engine.settings();
                        if s.notifications {
                            let _ = t.with_buttons(
                                "invite",
                                &format!("{name} wants to send you files"),
                                "No shared network — receive over a direct Wi-Fi link?",
                                "show",
                                &[("Accept", "invite:yes"), ("Not now", "invite:no")],
                                s.notification_sound,
                            );
                        }
                    }
                }
            }
            Joined(ssid) => self.toast(&format!("Connected over a direct Wi-Fi link ({ssid})"), false),
            Restored => self.toast("Reconnected to your normal Wi-Fi", false),
            Error(e) => self.toast(&e, true),
        }
    }

    /// Joins the inviter's direct Wi-Fi link. When the user accepted the invite
    /// (`approve`), that also accepts the one offer sent for this invite, so the
    /// receiver answers one prompt, not two. A failed join withdraws the approval.
    fn join_invite(self: &Arc<Self>, from: DeviceId, token: [u8; 6], name: String, approve: bool) {
        if approve {
            self.engine.pre_approve(from, token);
        }
        let radios = self.radios.lock().clone();
        let me = self.clone();
        self.toast(&format!("Connecting directly to {name}…"), false);
        self.rt.spawn(async move {
            let r = match radios {
                Some(r) => r.join(token).await,
                None => Err(anyhow::anyhow!("radios are not running")),
            };
            if let Err(e) = r {
                if approve {
                    me.engine.revoke_approval(from, token);
                }
                me.toast(&format!("Direct link failed: {e:#}"), true);
            }
        });
    }

    fn respond_invite(self: &Arc<Self>, accept: bool) {
        let inv = self.st.lock().invite.take();
        self.ui(|ui| ui.global::<AppState>().set_invite_visible(false));
        if let Some(t) = self.toaster.lock().as_ref() {
            t.hide("invite");
        }
        if let (true, Some((from, token, name))) = (accept, inv) {
            self.join_invite(from, token, name, true);
        }
    }

    fn on_toast_action(self: &Arc<Self>, arg: &str) {
        let (verb, rest) = arg.split_once(':').unwrap_or((arg, ""));
        match verb {
            "accept" | "decline" => {
                let id: TransferId = rest.parse().unwrap_or(0);
                let is_current = self.st.lock().current.as_ref().map(|c| c.transfer == id).unwrap_or(false);
                if is_current {
                    self.respond_incoming(verb == "accept", false);
                } else {
                    self.engine.respond(id, if verb == "accept" { Decision::accept() } else { Decision::decline() });
                }
            }
            "invite" => self.respond_invite(rest == "yes"),
            "show" => {
                let id: TransferId = rest.parse().unwrap_or(0);
                let p = self.st.lock().rows.iter().find(|r| r.id == id).and_then(|r| r.paths.first().cloned());
                match p {
                    Some(p) => win::show_in_folder(&p),
                    None => self.show_window(),
                }
            }
            _ => self.show_window(),
        }
    }

    pub fn show_window(&self) {
        self.ui(|ui| {
            let _ = ui.show();
            bring_to_front(ui);
        });
    }

    // ---------------------------------------------------------------- incoming

    fn show_incoming(self: &Arc<Self>) {
        let (cur, queued, need_code) = {
            let st = self.st.lock();
            (st.current.clone(), st.incoming.len(), self.engine.settings().require_code_for_new)
        };
        self.ui(move |ui| {
            let s = ui.global::<AppState>();
            match cur {
                None => s.set_incoming_visible(false),
                Some(r) => {
                    s.set_incoming_peer(r.peer_name.clone().into());
                    s.set_incoming_initials(initials(&r.peer_name).into());
                    s.set_incoming_title(r.title.clone().into());
                    let detail = if r.file_count == 0 {
                        format!("Text · via {}", r.link.label())
                    } else {
                        format!(
                            "{} · {} file{} · via {}",
                            format_bytes(r.total_bytes),
                            r.file_count,
                            if r.file_count == 1 { "" } else { "s" },
                            r.link.label()
                        )
                    };
                    s.set_incoming_detail(detail.into());
                    let names = if r.names.len() > 1 { r.names.join(", ") } else { String::new() };
                    s.set_incoming_names(names.into());
                    s.set_incoming_text(r.text.clone().unwrap_or_default().into());
                    s.set_incoming_code(r.code.clone().into());
                    s.set_incoming_trusted(r.trusted);
                    s.set_incoming_need_code(need_code);
                    s.set_incoming_queue(if queued > 0 { format!("+{queued} more waiting").into() } else { SharedString::new() });
                    s.set_incoming_visible(true);
                    let _ = ui.show();
                    bring_to_front(ui);
                }
            }
        });
    }

    fn notify_incoming(&self, r: &IncomingRequest) {
        let s = self.engine.settings();
        if !s.notifications {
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
                &format!("{body} · code {}", r.code),
                "show",
                &[("Accept", &format!("accept:{}", r.transfer)), ("Decline", &format!("decline:{}", r.transfer))],
                s.notification_sound,
            );
        }
    }

    fn respond_incoming(self: &Arc<Self>, accept: bool, trust: bool) {
        let cur = self.st.lock().current.clone();
        let Some(req) = cur else { return };
        let mut decision = Decision { accept, trust, save_dir: None };
        if accept && req.ask_save_location && req.file_count > 0 {
            let start = self.engine.settings().save_dir;
            match rfd::FileDialog::new().set_title("Save the files to…").set_directory(&start).pick_folder() {
                Some(d) => decision.save_dir = Some(d),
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
        self.show_incoming();
        if trust {
            self.refresh_trusted();
        }
    }

    // ---------------------------------------------------------------- sending

    fn pick_and_send(self: &Arc<Self>, peer_id: String, folder: bool) {
        let staged = std::mem::take(&mut self.st.lock().staged);
        if !staged.is_empty() && !folder {
            self.set_staged_ui();
            self.start_send(peer_id, staged, None);
            return;
        }
        self.st.lock().staged = staged;
        let picked = if folder {
            rfd::FileDialog::new().set_title("Choose a folder to send").pick_folder().map(|f| vec![f])
        } else {
            rfd::FileDialog::new().set_title("Choose files to send").pick_files()
        };
        if let Some(paths) = picked {
            self.start_send(peer_id, paths, None);
        }
    }

    pub fn stage(self: &Arc<Self>, paths: Vec<PathBuf>) {
        {
            let mut st = self.st.lock();
            for p in paths {
                if !st.staged.contains(&p) {
                    st.staged.push(p);
                }
            }
        }
        self.set_staged_ui();
        self.ui(|ui| {
            ui.global::<AppState>().set_page(0);
            let _ = ui.show();
            bring_to_front(ui);
        });
    }

    fn set_staged_ui(&self) {
        let staged = self.st.lock().staged.clone();
        let summary = match staged.len() {
            0 => String::new(),
            1 => staged[0]
                .file_name()
                .map(|n| format!("“{}”", n.to_string_lossy()))
                .unwrap_or_else(|| "1 item".into()),
            n => format!("{n} items"),
        };
        self.ui(move |ui| ui.global::<AppState>().set_staged_summary(summary.into()));
    }

    fn add_manual(self: &Arc<Self>, text: String) {
        let t = text.trim();
        let addr: Option<SocketAddr> = t
            .parse::<SocketAddr>()
            .ok()
            .or_else(|| t.parse::<std::net::IpAddr>().ok().map(|ip| SocketAddr::new(ip, 47800)));
        let Some(addr) = addr else {
            self.toast("That doesn't look like an IP address", true);
            return;
        };
        {
            let mut st = self.st.lock();
            if !st.manual.iter().any(|m| m.addr == addr) {
                st.manual.push(ManualPeer { addr });
            }
        }
        self.refresh_peers();
        self.toast(&format!("Added {addr}"), false);
    }

    fn start_send(self: &Arc<Self>, peer_id: String, paths: Vec<PathBuf>, text: Option<String>) {
        let me = self.clone();
        self.rt.spawn(async move {
            me.st.lock().busy.insert(peer_id.clone());
            me.refresh_peers();
            let list = paths.clone();
            let bytes = tokio::task::spawn_blocking(move || sharee_core::util::total_size_up_to(&list, 1 << 30))
                .await
                .unwrap_or(0);
            let result = me.route_for(&peer_id, bytes).await;
            me.st.lock().busy.remove(&peer_id);
            me.refresh_peers();
            match result {
                Ok((route, invite, expect, name)) => {
                    match me.engine.send(SendRequest { route, expect, peer_name: name.clone(), paths, text, invite }) {
                        Ok(_) => me.toast(&format!("Sending to {name}…"), false),
                        Err(e) => me.toast(&format!("{e:#}"), true),
                    }
                }
                Err(e) => me.toast(&format!("{e:#}"), true),
            }
        });
    }

    async fn route_for(self: &Arc<Self>, peer_id: &str, bytes: u64) -> Result<(Route, Option<[u8; 6]>, Option<DeviceId>, String)> {
        if let Some(addr) = peer_id.strip_prefix("manual:") {
            let addr: SocketAddr = addr.parse()?;
            return Ok((Route::Tcp { addrs: vec![addr], link: LinkKind::Lan }, None, None, addr.to_string()));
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
                r.route_to(&peer, bytes, &move |msg| me.toast(&msg, false)).await?
            }
            None => (Route::Tcp { addrs: peer.addrs(), link: LinkKind::Lan }, None),
        };
        Ok((route, invite, Some(peer.id), peer.name))
    }

    fn resume(self: &Arc<Self>, id: TransferId) {
        let row = self.st.lock().rows.iter().find(|r| r.id == id).cloned();
        let Some(r) = row else { return };
        if r.incoming || r.sources.is_empty() {
            return;
        }
        let Some(pid) = r.peer_id else {
            self.toast("Send the files again from the Nearby page", false);
            return;
        };
        self.st.lock().rows.retain(|x| x.id != id);
        self.refresh_transfers();
        self.start_send(pid.to_hex(), r.sources, None);
    }

    fn history_path(&self, id: &str) -> Option<PathBuf> {
        let e = self.engine.history_entry(id.parse().ok()?)?;
        e.paths.first().map(PathBuf::from).filter(|p| p.exists())
    }

    // ---------------------------------------------------------------- refreshers

    pub fn refresh_peers(&self) {
        let peers = self.engine.peers();
        let trusted: HashSet<String> = self.engine.trusted().into_iter().map(|t| t.id).collect();
        let (busy, manual) = {
            let st = self.st.lock();
            (st.busy.clone(), st.manual.clone())
        };
        let mut items: Vec<PeerItem> = peers
            .iter()
            .map(|p| {
                let id = p.id.to_hex();
                let lan = p.has_lan();
                let ble = p.has_ble();
                let direct = !lan && p.has_wfd();
                let bt = p.has_bt();
                let status = if busy.contains(&id) {
                    "Connecting…".to_string()
                } else if !p.receiving {
                    "Not receiving".to_string()
                } else if lan {
                    "On your network".to_string()
                } else if direct {
                    "Nearby · direct Wi-Fi".to_string()
                } else if bt {
                    "Nearby · Bluetooth".to_string()
                } else {
                    "Nearby".to_string()
                };
                let signal = p.rssi.map(|r| if r >= -55 { 4 } else if r >= -67 { 3 } else if r >= -78 { 2 } else { 1 }).unwrap_or(-1);
                PeerItem {
                    initials: initials(&p.name).into(),
                    name: p.name.clone().into(),
                    status: status.into(),
                    lan,
                    ble,
                    direct,
                    bt,
                    receiving: p.receiving,
                    trusted: trusted.contains(&id),
                    busy: busy.contains(&id),
                    signal,
                    id: id.into(),
                }
            })
            .collect();
        for m in manual {
            if peers.iter().any(|p| p.addrs().contains(&m.addr)) {
                continue;
            }
            let id = format!("manual:{}", m.addr);
            items.push(PeerItem {
                initials: "IP".into(),
                name: m.addr.ip().to_string().into(),
                status: (if busy.contains(&id) { "Connecting…" } else { "Added by address" }).into(),
                lan: true,
                ble: false,
                direct: false,
                bt: false,
                receiving: true,
                trusted: false,
                busy: busy.contains(&id),
                signal: -1,
                id: id.into(),
            });
        }
        self.ui(move |_| MODELS.with(|m| {
            if let Some(m) = m.borrow().as_ref() {
                sync(&m.peers, items);
            }
        }));
    }

    fn refresh_transfers(&self) {
        let rows = self.st.lock().rows.clone();
        let active = rows.iter().filter(|r| !r.state.is_final()).count() as i32;
        let items: Vec<TransferItem> = rows
            .iter()
            .map(|r| {
                let progress = if r.total > 0 { (r.done as f64 / r.total as f64) as f32 } else if r.state == TransferState::Done { 1.0 } else { 0.0 };
                let paused = r.state == TransferState::Cancelled && r.message == "Paused";
                let detail = match r.state {
                    TransferState::Transferring => {
                        let eta = if r.speed > 0.0 { format_eta((r.total.saturating_sub(r.done)) as f64 / r.speed) } else { String::new() };
                        format!("{:.0}%  ·  {}  ·  {}", progress * 100.0, format_speed(r.speed), eta)
                    }
                    TransferState::Done => format!("{}  ·  avg {}", format_bytes(r.total), format_speed(r.speed)),
                    _ if r.total > 0 => format!("{} of {}", format_bytes(r.done), format_bytes(r.total)),
                    _ => String::new(),
                };
                let state = match r.state {
                    TransferState::Failed | TransferState::Declined => format!("{}: {}", r.state.label(), r.message),
                    TransferState::Cancelled if paused => "Paused — press ▶ to continue".into(),
                    TransferState::Cancelled => if r.message.is_empty() { "Cancelled".into() } else { r.message.clone() },
                    s => s.label().to_string(),
                };
                TransferItem {
                    id: r.id.to_string().into(),
                    incoming: r.incoming,
                    title: r.title.clone().into(),
                    peer: r.peer.clone().into(),
                    link: r.link.label().into(),
                    state: state.into(),
                    detail: detail.into(),
                    progress,
                    indeterminate: matches!(r.state, TransferState::Connecting | TransferState::WaitingForAccept | TransferState::Finishing),
                    active: !r.state.is_final(),
                    done: r.state == TransferState::Done,
                    failed: matches!(r.state, TransferState::Failed | TransferState::Declined),
                    paused,
                    can_pause: !r.incoming && r.state == TransferState::Transferring,
                    code: (if r.state == TransferState::WaitingForAccept { r.code.clone().unwrap_or_default() } else { String::new() }).into(),
                }
            })
            .collect();
        self.ui(move |ui| {
            ui.global::<AppState>().set_active_count(active);
            MODELS.with(|m| {
                if let Some(m) = m.borrow().as_ref() {
                    sync(&m.transfers, items);
                }
            });
        });
    }

    fn refresh_history(&self) {
        let items: Vec<HistoryItem> = self
            .engine
            .history()
            .into_iter()
            .map(|e| {
                let exists = e.paths.first().map(|p| std::path::Path::new(p).exists()).unwrap_or(false);
                HistoryItem {
                    id: e.id.to_string().into(),
                    incoming: e.incoming,
                    title: e.title.into(),
                    peer: e.peer_name.into(),
                    when: when(e.time).into(),
                    size: format_bytes(e.bytes).into(),
                    ok: e.ok,
                    status: (if e.ok { format!("via {}", e.link) } else if e.message.is_empty() { "Not completed".into() } else { e.message }).into(),
                    can_open: e.incoming && e.ok && exists,
                    can_resend: !e.incoming && exists,
                }
            })
            .collect();
        self.ui(move |_| MODELS.with(|m| {
            if let Some(m) = m.borrow().as_ref() {
                sync(&m.history, items);
            }
        }));
    }

    fn refresh_trusted(&self) {
        let items: Vec<TrustedItem> = self
            .engine
            .trusted()
            .into_iter()
            .map(|t| TrustedItem {
                id: t.id.into(),
                name: t.name.into(),
                fingerprint: t.fingerprint.chars().take(16).collect::<String>().into(),
                added: when(t.added).into(),
            })
            .collect();
        self.ui(move |_| MODELS.with(|m| {
            if let Some(m) = m.borrow().as_ref() {
                sync(&m.trusted, items);
            }
        }));
    }

    fn refresh_banner(&self) {
        let fw = self.st.lock().firewall.clone();
        use win::firewall::FirewallStatus::*;
        let (text, fix, fw_text, ok) = match fw {
            Some(Blocked) => (
                "Windows Firewall is blocking Sharee, so other PCs can't send to you.",
                true,
                "Blocked — other PCs cannot connect to this one",
                false,
            ),
            Some(Missing) => (
                "Allow Sharee through Windows Firewall so other PCs can send to you (one admin prompt).",
                true,
                "Not configured — Windows may block incoming transfers",
                false,
            ),
            Some(Ok) => ("", false, "Sharee is allowed on your local network", true),
            _ => ("", false, "Unknown", true),
        };
        self.ui(move |ui| {
            let s = ui.global::<AppState>();
            s.set_banner(text.into());
            s.set_banner_fix(fix);
            s.set_firewall_status(fw_text.into());
            s.set_firewall_ok(ok);
        });
    }

    fn fix_firewall(self: &Arc<Self>) {
        let exe = self.exe.clone();
        let me = self.clone();
        self.rt.spawn(async move {
            let e2 = exe.clone();
            let ok = tokio::task::spawn_blocking(move || win::firewall::fix_elevated(&e2)).await.unwrap_or(false);
            if !ok {
                me.toast("Firewall change was cancelled", true);
                return;
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
            if let Ok(fw) = tokio::task::spawn_blocking(move || win::firewall::status(&exe)).await {
                me.st.lock().firewall = Some(fw);
                me.refresh_banner();
                me.toast("Firewall updated", false);
            }
        });
    }

    // ---------------------------------------------------------------- settings

    pub fn push_settings(&self) {
        let s = self.engine.settings();
        let autostart = win::autostart::is_enabled();
        let ctx = win::shell::context_menu_registered();
        self.ui(move |ui| {
            let a = ui.global::<AppState>();
            a.set_s_device_name(s.device_name.clone().into());
            a.set_s_receive_mode(mode_index(s.receive_mode));
            a.set_s_save_dir(s.save_dir.display().to_string().into());
            a.set_s_auto_accept_trusted(s.auto_accept_trusted);
            a.set_s_ask_save_location(s.ask_save_location);
            a.set_s_open_folder(s.open_folder_when_done);
            a.set_s_conflict(match s.conflict_policy { ConflictPolicy::Rename => 0, ConflictPolicy::Overwrite => 1, ConflictPolicy::Skip => 2 });
            a.set_s_copy_text(s.copy_text_to_clipboard);
            a.set_s_lan(s.lan_enabled);
            a.set_s_ble(s.ble_enabled);
            a.set_s_wifi_direct(s.wifi_direct_enabled);
            a.set_s_p2p(s.wifi_direct_p2p_experimental);
            a.set_s_bt_transfer(s.bluetooth_transfer_enabled);
            a.set_s_preferred_link(match s.preferred_link { PreferredLink::Auto | PreferredLink::Bluetooth => 0, PreferredLink::Lan => 1, PreferredLink::WifiDirect => 2 });
            a.set_s_port(s.tcp_port as i32);
            a.set_s_streams(STREAMS.iter().position(|v| *v == s.parallel_streams).unwrap_or(0) as i32);
            a.set_s_chunk(CHUNKS.iter().position(|v| *v == s.chunk_size_mib).unwrap_or(0) as i32);
            a.set_s_compression(match s.compression { Compression::Auto => 0, Compression::Off => 1, Compression::On => 2 });
            a.set_s_bandwidth(s.bandwidth_limit_mbs as i32);
            a.set_s_require_code(s.require_code_for_new);
            a.set_s_notifications(s.notifications);
            a.set_s_sound(s.notification_sound);
            a.set_s_autostart(autostart);
            a.set_s_start_minimized(s.start_minimized);
            a.set_s_close_to_tray(s.close_to_tray);
            a.set_s_theme(match s.theme { ThemeSetting::System => 0, ThemeSetting::Light => 1, ThemeSetting::Dark => 2 });
            a.set_s_history_days(HISTORY_DAYS.iter().position(|v| *v == s.history_days).unwrap_or(2) as i32);
            a.set_s_log_level(LOG_LEVELS.iter().position(|v| *v == s.log_level).unwrap_or(2) as i32);
            a.set_s_context_menu(ctx);
            a.set_my_name(s.device_name.clone().into());
            crate::tray::set_mode(mode_index(s.receive_mode) as usize);
        });
        self.refresh_settings_detail();
    }

    fn refresh_settings_detail(&self) {
        let s = self.engine.settings();
        let detail = match s.receive_mode {
            ReceiveMode::Off => "You're invisible; nobody can send to you.".to_string(),
            ReceiveMode::TrustedOnly => "Only devices you trust can send to you.".to_string(),
            ReceiveMode::Everyone => "Anyone nearby can ask to send you files.".to_string(),
            ReceiveMode::EveryoneTimed => {
                if s.effective_receive_mode() == ReceiveMode::Everyone {
                    use chrono::{Local, TimeZone};
                    let until = Local
                        .timestamp_opt(s.everyone_until as i64, 0)
                        .single()
                        .map(|t| t.format("%H:%M").to_string())
                        .unwrap_or_default();
                    format!("Everyone until {until}, then trusted devices only.")
                } else {
                    "The 10 minutes are over: trusted devices only.".to_string()
                }
            }
        };
        self.ui(move |ui| ui.global::<AppState>().set_s_receive_detail(detail.into()));
    }

    /// Reads every setting from the UI and applies it (UI thread).
    fn settings_from_ui(self: &Arc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let a = ui.global::<AppState>();
        let mut s = self.engine.settings();
        let old = s.clone();
        s.device_name = a.get_s_device_name().to_string();
        let mode = mode_from(a.get_s_receive_mode());
        if mode != s.receive_mode {
            s.set_receive_mode(mode);
        }
        s.auto_accept_trusted = a.get_s_auto_accept_trusted();
        s.ask_save_location = a.get_s_ask_save_location();
        s.open_folder_when_done = a.get_s_open_folder();
        s.conflict_policy = match a.get_s_conflict() { 1 => ConflictPolicy::Overwrite, 2 => ConflictPolicy::Skip, _ => ConflictPolicy::Rename };
        s.copy_text_to_clipboard = a.get_s_copy_text();
        s.lan_enabled = a.get_s_lan();
        s.ble_enabled = a.get_s_ble();
        s.wifi_direct_enabled = a.get_s_wifi_direct();
        s.wifi_direct_p2p_experimental = a.get_s_p2p();
        s.bluetooth_transfer_enabled = a.get_s_bt_transfer();
        s.preferred_link = match a.get_s_preferred_link() { 1 => PreferredLink::Lan, 2 => PreferredLink::WifiDirect, _ => PreferredLink::Auto };
        s.tcp_port = a.get_s_port().clamp(1024, 65000) as u16;
        s.discovery_port = s.tcp_port.saturating_add(1);
        s.parallel_streams = STREAMS[a.get_s_streams().clamp(0, 6) as usize];
        s.chunk_size_mib = CHUNKS[a.get_s_chunk().clamp(0, 4) as usize];
        s.compression = match a.get_s_compression() { 1 => Compression::Off, 2 => Compression::On, _ => Compression::Auto };
        s.bandwidth_limit_mbs = a.get_s_bandwidth().max(0) as u32;
        s.require_code_for_new = a.get_s_require_code();
        s.notifications = a.get_s_notifications();
        s.notification_sound = a.get_s_sound();
        s.launch_at_startup = a.get_s_autostart();
        s.start_minimized = a.get_s_start_minimized();
        s.close_to_tray = a.get_s_close_to_tray();
        s.theme = match a.get_s_theme() { 1 => ThemeSetting::Light, 2 => ThemeSetting::Dark, _ => ThemeSetting::System };
        s.history_days = HISTORY_DAYS[a.get_s_history_days().clamp(0, 4) as usize];
        s.log_level = LOG_LEVELS[a.get_s_log_level().clamp(0, 3) as usize].to_string();
        let ctx_menu = a.get_s_context_menu();
        if s == old && ctx_menu == win::shell::context_menu_registered() {
            return;
        }
        if let Err(e) = self.engine.update_settings(s.clone()) {
            self.toast(&format!("Could not save settings: {e}"), true);
            return;
        }
        if ctx_menu {
            let _ = win::shell::register_context_menu();
        } else {
            win::shell::unregister_context_menu();
        }
        if s.tcp_port != old.tcp_port {
            self.toast("The new port is used after Sharee restarts", false);
        }
        a.set_my_name(s.device_name.clone().into());
        crate::tray::set_mode(mode_index(s.receive_mode) as usize);
        self.apply_side_effects();
        self.refresh_settings_detail();
        self.refresh_peers();
    }

    fn apply_side_effects(&self) {
        let s = self.engine.settings();
        if let Err(e) = win::autostart::set(s.launch_at_startup) {
            tracing::warn!("autostart: {e}");
        }
        self.apply_theme();
        if let Some(r) = self.radios.lock().as_ref() {
            r.refresh();
        }
        crate::set_log_level(&s.log_level);
    }

    pub fn set_receive_mode(self: &Arc<Self>, index: usize) {
        let mut s = self.engine.settings();
        s.set_receive_mode(mode_from(index as i32));
        let _ = self.engine.update_settings(s);
        self.push_settings();
        if let Some(r) = self.radios.lock().as_ref() {
            r.refresh();
        }
    }

    pub fn apply_theme(&self) {
        let dark = match self.engine.settings().theme {
            ThemeSetting::System => win::system_dark_mode(),
            ThemeSetting::Light => false,
            ThemeSetting::Dark => true,
        };
        self.ui(move |ui| {
            if ui.global::<Theme>().get_dark() != dark {
                ui.global::<Theme>().set_dark(dark);
            }
            ui.global::<crate::Palette>().set_color_scheme(if dark {
                slint::language::ColorScheme::Dark
            } else {
                slint::language::ColorScheme::Light
            });
        });
    }

    // ---------------------------------------------------------------- misc

    fn copy(&self, text: &str) {
        match arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_string())) {
            Ok(()) => self.toast("Copied to the clipboard", false),
            Err(e) => self.toast(&format!("Could not copy: {e}"), true),
        }
    }

    /// In-app snackbar; disappears after a few seconds unless replaced.
    pub fn toast(&self, msg: &str, error: bool) {
        use std::sync::atomic::Ordering;
        let gen = self.toast_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let m = msg.to_string();
        self.ui(move |ui| {
            let s = ui.global::<AppState>();
            s.set_toast(m.into());
            s.set_toast_error(error);
        });
        let ui = self.ui.clone();
        let cell = self.toast_gen.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(if error { 6000 } else { 3500 })).await;
            if cell.load(Ordering::Acquire) == gen {
                let _ = ui.upgrade_in_event_loop(|ui| ui.global::<AppState>().set_toast(SharedString::new()));
            }
        });
    }

    fn notify(&self, key: &str, title: &str, body: &str) {
        let s = self.engine.settings();
        if !s.notifications {
            return;
        }
        if let Some(t) = self.toaster.lock().as_ref() {
            let _ = t.simple(key, title, body, "show", s.notification_sound);
        }
    }

    fn notify_with_action(&self, key: &str, title: &str, body: &str, launch: &str) {
        let s = self.engine.settings();
        if !s.notifications {
            return;
        }
        if let Some(t) = self.toaster.lock().as_ref() {
            let _ = t.with_buttons(key, title, body, launch, &[("Show in folder", launch)], s.notification_sound);
        }
    }

    pub fn restart(&self) {
        let pid = std::process::id();
        let _ = std::process::Command::new(&self.exe).arg("--restart-after").arg(pid.to_string()).spawn();
        self.shutdown();
        let _ = slint::quit_event_loop();
    }

    pub fn shutdown(&self) {
        if let Some(r) = self.radios.lock().take() {
            r.restore_now();
        }
        self.engine.shutdown();
    }
}

/// Brings the window to the foreground (Windows only lets us do this sometimes).
fn bring_to_front(ui: &AppWindow) {
    use slint::winit_030::WinitWindowAccessor;
    ui.window().with_winit_window(|w| {
        w.set_minimized(false);
        w.focus_window();
    });
}
