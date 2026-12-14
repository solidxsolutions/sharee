//! The engine: TCP listener, discovery, peer registry, transfers, events for the UI.

use anyhow::{anyhow, bail, Result};
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, Notify};
use tokio_util::sync::CancellationToken;

use crate::history::{History, HistoryEntry};
use crate::identity::{fingerprint_display, DeviceId, Fingerprint, Identity};
use crate::paths::AppPaths;
use crate::peers::{Peer, PeerRegistry};
use crate::protocol::{read_frame, Frame, Hello, Role, PROTOCOL_VERSION};
pub use crate::protocol::TransferId;
use crate::settings::Settings;
use crate::stream::BoxStream;
use crate::tls::Tls;
use crate::transfer::ratelimit::RateLimiter;
use crate::transfer::receiver::{self, Incoming};
use crate::transfer::scan::{describe, scan_sources};
use crate::transfer::{sender, TransferCtl};
use crate::trust::{TrustStore, TrustedDevice};
use crate::util::now_unix;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LinkKind {
    Lan,
    WifiDirect,
    Bluetooth,
    Loopback,
}

impl LinkKind {
    pub fn label(self) -> &'static str {
        match self {
            LinkKind::Lan => "Wi-Fi / LAN",
            LinkKind::WifiDirect => "Wi-Fi Direct",
            LinkKind::Bluetooth => "Bluetooth",
            LinkKind::Loopback => "This PC",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferState {
    Connecting,
    WaitingForAccept,
    Transferring,
    Finishing,
    Done,
    Failed,
    Cancelled,
    Declined,
}

impl TransferState {
    pub fn label(self) -> &'static str {
        match self {
            TransferState::Connecting => "Connecting…",
            TransferState::WaitingForAccept => "Waiting for the other device to accept…",
            TransferState::Transferring => "Transferring",
            TransferState::Finishing => "Finishing…",
            TransferState::Done => "Done",
            TransferState::Failed => "Failed",
            TransferState::Cancelled => "Cancelled",
            TransferState::Declined => "Declined",
        }
    }
    pub fn is_final(self) -> bool {
        matches!(
            self,
            TransferState::Done | TransferState::Failed | TransferState::Cancelled | TransferState::Declined
        )
    }
}

/// How a transfer ended (internal).
#[derive(Clone, Debug)]
pub(crate) enum End {
    Done,
    Declined(String),
    Cancelled(String),
    Failed(String),
}

/// Opens raw byte streams to a peer over a non-TCP link (Bluetooth RFCOMM).
pub trait StreamOpener: Send + Sync + 'static {
    fn open(&self) -> Pin<Box<dyn Future<Output = io::Result<BoxStream>> + Send + 'static>>;
    fn max_streams(&self) -> usize {
        1
    }
    fn link(&self) -> LinkKind;
}

#[derive(Clone)]
pub enum Route {
    /// TCP to the first address that answers (LAN, Wi-Fi Direct group, loopback).
    Tcp { addrs: Vec<SocketAddr>, link: LinkKind },
    Custom(Arc<dyn StreamOpener>),
}

impl Route {
    pub fn link(&self) -> LinkKind {
        match self {
            Route::Tcp { link, .. } => *link,
            Route::Custom(o) => o.link(),
        }
    }
    pub fn max_streams(&self) -> usize {
        match self {
            Route::Tcp { .. } => 8,
            Route::Custom(o) => o.max_streams(),
        }
    }
}

/// How to open further streams once the control connection works.
#[derive(Clone)]
pub(crate) enum Dialer {
    Tcp(SocketAddr),
    Custom(Arc<dyn StreamOpener>),
}

impl Dialer {
    async fn open_raw(&self) -> io::Result<BoxStream> {
        match self {
            Dialer::Tcp(a) => Ok(Box::new(tcp_connect(*a).await?)),
            Dialer::Custom(o) => o.open().await,
        }
    }

    pub(crate) async fn open_tls(&self, inner: &Inner) -> Result<(BoxStream, Fingerprint)> {
        let raw = self.open_raw().await?;
        let r = tokio::time::timeout(Duration::from_secs(20), inner.tls.connect(raw))
            .await
            .map_err(|_| anyhow!("secure handshake timed out"))??;
        Ok(r)
    }
}

fn tune(s: &TcpStream) {
    let r = socket2::SockRef::from(s);
    let _ = r.set_nodelay(true);
    let _ = r.set_send_buffer_size(4 << 20);
    let _ = r.set_recv_buffer_size(4 << 20);
    let _ = r.set_keepalive(true);
}

async fn tcp_connect(addr: SocketAddr) -> io::Result<TcpStream> {
    let s = tokio::time::timeout(Duration::from_secs(4), TcpStream::connect(addr))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, format!("{addr} did not answer")))??;
    tune(&s);
    Ok(s)
}

/// Happy-eyeballs style: try all addresses, staggered, first success wins.
async fn connect_any(addrs: &[SocketAddr]) -> io::Result<(TcpStream, SocketAddr)> {
    let mut set = tokio::task::JoinSet::new();
    for (i, a) in addrs.iter().copied().enumerate() {
        set.spawn(async move {
            tokio::time::sleep(Duration::from_millis(150 * i as u64)).await;
            tcp_connect(a).await.map(|s| (s, a))
        });
    }
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address to connect to");
    while let Some(r) = set.join_next().await {
        match r {
            Ok(Ok(v)) => {
                set.abort_all();
                return Ok(v);
            }
            Ok(Err(e)) => last = e,
            Err(_) => {}
        }
    }
    Err(last)
}

pub struct SendRequest {
    pub route: Route,
    /// Refuse to send unless the receiver's certificate matches this device ID.
    pub expect: Option<DeviceId>,
    pub peer_name: String,
    pub paths: Vec<PathBuf>,
    pub text: Option<String>,
    /// Wi-Fi Direct invite this transfer follows (see [`Engine::pre_approve`]).
    pub invite: Option<[u8; 6]>,
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub accept: bool,
    pub trust: bool,
    pub save_dir: Option<PathBuf>,
}

impl Decision {
    pub fn accept() -> Self {
        Self { accept: true, trust: false, save_dir: None }
    }
    pub fn decline() -> Self {
        Self { accept: false, trust: false, save_dir: None }
    }
}

#[derive(Clone, Debug)]
pub struct IncomingRequest {
    pub transfer: TransferId,
    pub peer_id: DeviceId,
    pub peer_name: String,
    pub trusted: bool,
    /// Six-digit code; the sender's screen shows the same one.
    pub code: String,
    pub title: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub names: Vec<String>,
    pub text: Option<String>,
    pub link: LinkKind,
    pub ask_save_location: bool,
}

#[derive(Clone, Debug)]
pub struct TransferInfo {
    pub id: TransferId,
    pub incoming: bool,
    pub peer_name: String,
    pub peer_id: Option<DeviceId>,
    pub title: String,
    pub link: LinkKind,
    /// Outgoing: what is being sent (used for Resume / Send again).
    pub sources: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct ProgressUpdate {
    pub id: TransferId,
    pub done: u64,
    pub total: u64,
    pub speed: f64,
    pub state: TransferState,
    pub peer_name: String,
    /// Code to compare with the receiver's screen (sender side).
    pub code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TransferResult {
    pub id: TransferId,
    pub incoming: bool,
    pub state: TransferState,
    pub message: String,
    pub peer_name: String,
    pub title: String,
    pub total_bytes: u64,
    pub moved_bytes: u64,
    pub duration_secs: f64,
    pub paths: Vec<PathBuf>,
    pub link: LinkKind,
}

#[derive(Clone, Debug)]
pub enum EngineEvent {
    PeersChanged,
    Incoming(IncomingRequest),
    IncomingWithdrawn(TransferId),
    Started(TransferInfo),
    Progress(ProgressUpdate),
    Finished(TransferResult),
    TextReceived { from: String, text: String },
    Warning(String),
}

#[derive(Clone, Debug)]
pub struct StartOptions {
    /// Override the TCP port (0 = any free port).
    pub port: Option<u16>,
    /// Run LAN discovery.
    pub discovery: bool,
    /// Speak an older protocol version (tests of mixed-version peers).
    #[doc(hidden)]
    pub protocol_version: Option<u16>,
}

impl Default for StartOptions {
    fn default() -> Self {
        Self { port: None, discovery: true, protocol_version: None }
    }
}

struct ResumeToken {
    fp: Fingerprint,
    sig: [u8; 32],
    root: PathBuf,
    at: Instant,
}

struct Active {
    ctl: Arc<TransferCtl>,
    peer_id: Option<DeviceId>,
    sources: Vec<PathBuf>,
}

pub(crate) struct Inner {
    pub paths: AppPaths,
    pub identity: Identity,
    pub tls: Tls,
    pub settings: RwLock<Settings>,
    pub registry: Arc<PeerRegistry>,
    pub trust: Mutex<TrustStore>,
    pub history: Mutex<History>,
    events: mpsc::UnboundedSender<EngineEvent>,
    pub port: u16,
    pub limiter: RateLimiter,
    active: Mutex<HashMap<TransferId, Active>>,
    pub pending: Mutex<HashMap<TransferId, oneshot::Sender<Decision>>>,
    pub incoming: Mutex<HashMap<TransferId, Arc<Incoming>>>,
    resume_tokens: Mutex<Vec<ResumeToken>>,
    /// Offers the user already agreed to (accepted Wi-Fi Direct invites).
    pub(crate) approvals: crate::approvals::Approvals,
    /// Protocol version this engine speaks (lower only to test older peers).
    pub(crate) protocol_version: u16,
    pub bt_addr: Mutex<Option<u64>>,
    pub shutdown: CancellationToken,
    pub disc_nudge: Notify,
}

impl Inner {
    pub fn emit(&self, e: EngineEvent) {
        let _ = self.events.send(e);
    }

    pub fn hello(&self, role: Role) -> Hello {
        Hello {
            version: self.protocol_version,
            device_id: self.identity.device_id,
            name: self.settings.read().device_name.clone(),
            role,
        }
    }

    pub(crate) async fn open_control(&self, route: &Route) -> Result<(BoxStream, Fingerprint, Dialer)> {
        let (raw, dialer): (BoxStream, Dialer) = match route {
            Route::Tcp { addrs, .. } => {
                if addrs.is_empty() {
                    bail!("No network address known for this device");
                }
                let (s, a) = connect_any(addrs)
                    .await
                    .map_err(|e| anyhow!("Could not reach the device ({e})"))?;
                (Box::new(s), Dialer::Tcp(a))
            }
            Route::Custom(o) => (o.open().await?, Dialer::Custom(o.clone())),
        };
        let (s, fp) = tokio::time::timeout(Duration::from_secs(20), self.tls.connect(raw))
            .await
            .map_err(|_| anyhow!("Secure handshake timed out"))??;
        Ok((s, fp, dialer))
    }

    /// Registers a running transfer, announces it and starts its progress ticker.
    pub(crate) fn register(self: &Arc<Self>, ctl: Arc<TransferCtl>, peer_id: Option<DeviceId>, sources: Vec<PathBuf>) {
        self.active.lock().insert(
            ctl.id,
            Active {
                ctl: ctl.clone(),
                peer_id,
                sources: sources.clone(),
            },
        );
        self.emit(EngineEvent::Started(TransferInfo {
            id: ctl.id,
            incoming: ctl.incoming,
            peer_name: ctl.peer_name.lock().clone(),
            peer_id,
            title: ctl.title.clone(),
            link: ctl.link,
            sources,
        }));
        let inner = self.clone();
        tokio::spawn(async move {
            let mut last_done = ctl.done.load(Ordering::Relaxed);
            let mut last_t = Instant::now();
            let mut speed = 0.0f64;
            let mut iv = tokio::time::interval(Duration::from_millis(250));
            while !ctl.finished.load(Ordering::Acquire) {
                iv.tick().await;
                let done = ctl.done.load(Ordering::Relaxed);
                let now = Instant::now();
                let dt = now.duration_since(last_t).as_secs_f64().max(1e-3);
                let inst = done.saturating_sub(last_done) as f64 / dt;
                speed = if speed == 0.0 { inst } else { speed * 0.75 + inst * 0.25 };
                last_done = done;
                last_t = now;
                if ctl.finished.load(Ordering::Acquire) {
                    break;
                }
                let code = if ctl.incoming {
                    None
                } else {
                    ctl.peer_fp
                        .lock()
                        .map(|fp| crate::identity::verification_code(&inner.identity.fingerprint, &fp))
                };
                inner.emit(EngineEvent::Progress(ProgressUpdate {
                    id: ctl.id,
                    done,
                    total: ctl.total.load(Ordering::Relaxed),
                    speed,
                    state: ctl.state(),
                    peer_name: ctl.peer_name.lock().clone(),
                    code,
                }));
            }
        });
    }

    pub(crate) async fn finish(self: &Arc<Self>, ctl: &Arc<TransferCtl>, end: End, paths: Vec<PathBuf>) {
        ctl.finished.store(true, Ordering::Release);
        let active = self.active.lock().remove(&ctl.id);
        let (state, message) = match end {
            End::Done => (TransferState::Done, String::new()),
            End::Declined(r) => (TransferState::Declined, r),
            End::Cancelled(r) => (TransferState::Cancelled, r),
            End::Failed(r) => (TransferState::Failed, r),
        };
        ctl.set_state(state);
        let result = TransferResult {
            id: ctl.id,
            incoming: ctl.incoming,
            state,
            message: message.clone(),
            peer_name: ctl.peer_name.lock().clone(),
            title: ctl.title.clone(),
            total_bytes: ctl.total.load(Ordering::Relaxed),
            moved_bytes: ctl.moved.load(Ordering::Relaxed),
            duration_secs: ctl.started.elapsed().as_secs_f64(),
            paths: paths.clone(),
            link: ctl.link,
        };
        let history_paths: Vec<String> = if ctl.incoming {
            paths.iter().map(|p| p.display().to_string()).collect()
        } else {
            active
                .as_ref()
                .map(|a| a.sources.iter().map(|p| p.display().to_string()).collect())
                .unwrap_or_default()
        };
        let peer_id = active
            .as_ref()
            .and_then(|a| a.peer_id)
            .or_else(|| ctl.peer_fp.lock().map(|fp| DeviceId::from_fingerprint(&fp)))
            .map(|i| i.to_hex())
            .unwrap_or_default();
        let keep = self.settings.read().history_days;
        self.history.lock().add(
            HistoryEntry {
                id: ctl.id,
                time: now_unix(),
                incoming: ctl.incoming,
                peer_name: result.peer_name.clone(),
                peer_id,
                title: ctl.title.clone(),
                bytes: result.total_bytes,
                ok: state == TransferState::Done,
                message,
                duration_secs: result.duration_secs,
                link: ctl.link.label().to_string(),
                paths: history_paths,
            },
            keep,
        );
        self.emit(EngineEvent::Finished(result));
    }

    pub(crate) fn take_resume_token(&self, fp: &Fingerprint, sig: &[u8; 32]) -> Option<PathBuf> {
        let mut v = self.resume_tokens.lock();
        v.retain(|t| t.at.elapsed() < Duration::from_secs(6 * 3600));
        let i = v.iter().position(|t| &t.fp == fp && &t.sig == sig)?;
        Some(v.remove(i).root)
    }

    pub(crate) fn add_resume_token(&self, fp: Fingerprint, sig: [u8; 32], root: PathBuf) {
        let mut v = self.resume_tokens.lock();
        v.retain(|t| !(t.fp == fp && t.sig == sig));
        v.push(ResumeToken { fp, sig, root, at: Instant::now() });
    }
}

async fn bind_listener(port: u16) -> io::Result<TcpListener> {
    use socket2::{Domain, Protocol, Socket, Type};
    let try_bind = |p: u16| -> io::Result<std::net::TcpListener> {
        let s = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        let _ = s.set_recv_buffer_size(4 << 20);
        s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, p)).into())?;
        s.listen(128)?;
        s.set_nonblocking(true)?;
        Ok(s.into())
    };
    if port != 0 {
        for p in port..port.saturating_add(10) {
            if let Ok(l) = try_bind(p) {
                return TcpListener::from_std(l);
            }
        }
    }
    TcpListener::from_std(try_bind(0)?)
}

fn classify_link(local: Option<SocketAddr>) -> LinkKind {
    match local {
        Some(SocketAddr::V4(a)) if a.ip().is_loopback() => LinkKind::Loopback,
        // Windows hosts Wi-Fi Direct groups on 192.168.137.0/24, Android on 192.168.49.0/24.
        Some(SocketAddr::V4(a)) if a.ip().octets()[..3] == [192, 168, 137] || a.ip().octets()[..3] == [192, 168, 49] => {
            LinkKind::WifiDirect
        }
        _ => LinkKind::Lan,
    }
}

async fn handle_conn(inner: Arc<Inner>, io: BoxStream, link: LinkKind) -> Result<()> {
    let (mut s, fp) = tokio::time::timeout(Duration::from_secs(15), inner.tls.accept(io))
        .await
        .map_err(|_| anyhow!("handshake timeout"))??;
    let hello = match tokio::time::timeout(Duration::from_secs(15), read_frame(&mut s)).await?? {
        Frame::Hello(h) => h,
        f => bail!("expected hello, got {f:?}"),
    };
    if DeviceId::from_fingerprint(&fp) != hello.device_id {
        bail!("device ID does not match its certificate");
    }
    if hello.version != PROTOCOL_VERSION {
        tracing::warn!("peer speaks protocol v{} (we speak v{PROTOCOL_VERSION})", hello.version);
    }
    match hello.role {
        Role::Control => receiver::handle_control(inner, s, fp, hello, link).await,
        Role::Data { transfer } => receiver::handle_data(inner, s, fp, transfer).await,
    }
}

async fn accept_loop(inner: Arc<Inner>, listener: TcpListener) {
    loop {
        tokio::select! {
            _ = inner.shutdown.cancelled() => break,
            r = listener.accept() => match r {
                Ok((s, addr)) => {
                    tune(&s);
                    let link = classify_link(s.local_addr().ok());
                    let inner = inner.clone();
                    tokio::spawn(async move {
                        if let Err(e) = handle_conn(inner, Box::new(s), link).await {
                            tracing::debug!("connection from {addr}: {e:#}");
                        }
                    });
                }
                Err(e) => {
                    tracing::warn!("accept: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }
}

/// Handle to the running engine. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

impl Engine {
    /// Loads settings/identity from `paths` and starts listening.
    pub async fn start(paths: AppPaths, opts: StartOptions) -> Result<(Engine, mpsc::UnboundedReceiver<EngineEvent>)> {
        Self::start_with_settings(paths, opts, false).await
    }

    /// App frontends use automatic tuning, including after upgrading from
    /// versions that exposed manual performance overrides.
    pub async fn start_app(paths: AppPaths) -> Result<(Engine, mpsc::UnboundedReceiver<EngineEvent>)> {
        Self::start_with_settings(paths, StartOptions::default(), true).await
    }

    async fn start_with_settings(paths: AppPaths, opts: StartOptions, auto: bool) -> Result<(Engine, mpsc::UnboundedReceiver<EngineEvent>)> {
        let mut settings = Settings::load(&paths.settings());
        if auto {
            settings.use_auto_transfer();
        }
        if !paths.settings().exists() {
            let _ = settings.save(&paths.settings());
        }
        let identity = Identity::load_or_create(&paths.identity())?;
        let tls = Tls::new(&identity)?;
        let listener = bind_listener(opts.port.unwrap_or(settings.tcp_port)).await?;
        let port = listener.local_addr()?.port();
        let (tx, rx) = mpsc::unbounded_channel();
        let limiter = RateLimiter::new(settings.bandwidth_limit_mbs as u64 * 1_000_000);
        let inner = Arc::new(Inner {
            trust: Mutex::new(TrustStore::load(paths.trusted())),
            history: Mutex::new(History::load(paths.history())),
            paths,
            identity,
            tls,
            settings: RwLock::new(settings),
            registry: Arc::new(PeerRegistry::new()),
            events: tx,
            port,
            limiter,
            active: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            incoming: Mutex::new(HashMap::new()),
            resume_tokens: Mutex::new(Vec::new()),
            approvals: Default::default(),
            protocol_version: opts.protocol_version.unwrap_or(PROTOCOL_VERSION).min(PROTOCOL_VERSION),
            bt_addr: Mutex::new(None),
            shutdown: CancellationToken::new(),
            disc_nudge: Notify::new(),
        });
        tracing::info!(
            "engine started: id {} port {} fingerprint {}",
            inner.identity.device_id,
            port,
            fingerprint_display(&inner.identity.fingerprint)
        );
        tokio::spawn(accept_loop(inner.clone(), listener));
        if opts.discovery {
            tokio::spawn(crate::discovery::run(inner.clone()));
        }
        // Prune stale peers and coalesce change notifications for the UI.
        let i2 = inner.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_millis(400));
            loop {
                tokio::select! {
                    _ = i2.shutdown.cancelled() => break,
                    _ = iv.tick() => {
                        i2.registry.prune();
                        if i2.registry.take_changed() {
                            i2.emit(EngineEvent::PeersChanged);
                        }
                    }
                }
            }
        });
        Ok((Engine { inner }, rx))
    }

    pub fn device_id(&self) -> DeviceId {
        self.inner.identity.device_id
    }
    pub fn fingerprint(&self) -> Fingerprint {
        self.inner.identity.fingerprint
    }
    pub fn fingerprint_display(&self) -> String {
        fingerprint_display(&self.inner.identity.fingerprint)
    }
    pub fn port(&self) -> u16 {
        self.inner.port
    }
    pub fn paths(&self) -> &AppPaths {
        &self.inner.paths
    }
    pub fn registry(&self) -> Arc<PeerRegistry> {
        self.inner.registry.clone()
    }
    pub fn peers(&self) -> Vec<Peer> {
        self.inner.registry.list()
    }

    pub fn settings(&self) -> Settings {
        self.inner.settings.read().clone()
    }

    /// Applies and saves new settings.
    pub fn update_settings(&self, mut s: Settings) -> Result<()> {
        s.normalize();
        self.inner.limiter.set(s.bandwidth_limit_mbs as u64 * 1_000_000);
        s.save(&self.inner.paths.settings())?;
        let lan_was = self.inner.settings.read().lan_enabled;
        *self.inner.settings.write() = s.clone();
        if lan_was && !s.lan_enabled {
            self.inner.registry.clear();
        }
        self.inner.disc_nudge.notify_one();
        Ok(())
    }

    /// Re-announce on the LAN now (e.g. after joining a Wi-Fi Direct group).
    pub fn nudge_discovery(&self) {
        self.inner.disc_nudge.notify_one();
    }

    pub fn set_bt_addr(&self, addr: Option<u64>) {
        *self.inner.bt_addr.lock() = addr;
    }
    pub fn bt_addr(&self) -> Option<u64> {
        *self.inner.bt_addr.lock()
    }

    /// Accept, without asking, the offer that `id` sends for Wi-Fi Direct invite
    /// `token` (within 3 minutes, once). Used when the user accepted that invite, which
    /// already asked "receive files from X?". The offer must come from the certificate
    /// behind that device ID and name the same invite.
    pub fn pre_approve(&self, id: DeviceId, token: [u8; 6]) {
        self.inner.approvals.add(id, token);
    }

    /// Withdraws a [`pre_approve`](Self::pre_approve) (joining the direct link failed).
    pub fn revoke_approval(&self, id: DeviceId, token: [u8; 6]) {
        self.inner.approvals.revoke(id, token);
    }

    pub fn trusted(&self) -> Vec<TrustedDevice> {
        self.inner.trust.lock().list()
    }
    pub fn remove_trusted(&self, id: &str) {
        self.inner.trust.lock().remove(id);
    }
    pub fn rename_trusted(&self, id: &str, name: &str) {
        self.inner.trust.lock().rename(id, name);
    }
    pub fn trust_peer(&self, fp: &Fingerprint, name: &str) {
        self.inner.trust.lock().add(fp, name);
    }

    pub fn history(&self) -> Vec<HistoryEntry> {
        self.inner.history.lock().list()
    }
    pub fn history_entry(&self, id: u64) -> Option<HistoryEntry> {
        self.inner.history.lock().get(id)
    }
    pub fn clear_history(&self) {
        self.inner.history.lock().clear();
    }

    /// Starts sending in the background. Progress arrives as events.
    pub fn send(&self, req: SendRequest) -> Result<TransferId> {
        if req.paths.is_empty() && req.text.as_deref().map(str::is_empty).unwrap_or(true) {
            bail!("Nothing to send");
        }
        // Bluetooth only finds devices and sets up Wi-Fi Direct; data always goes over a
        // fast Wi-Fi/Ethernet link.
        if req.route.link() == LinkKind::Bluetooth {
            bail!("Files are never sent over Bluetooth; connect both PCs to Wi-Fi or use Wi-Fi Direct");
        }
        let id: TransferId = rand::random();
        let provisional = match (req.paths.len(), &req.text) {
            (0, Some(_)) => "Text".to_string(),
            (1, _) => req.paths[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "1 item".into()),
            (n, _) => format!("{n} items"),
        };
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let paths = req.paths.clone();
            let scanned = tokio::task::spawn_blocking(move || scan_sources(&paths)).await;
            let (title, sources, err) = match scanned {
                Ok(Ok(s)) => (describe(&s, req.text.as_deref()), s, None),
                Ok(Err(e)) => (provisional, Vec::new(), Some(format!("Could not read files: {e}"))),
                Err(e) => (provisional, Vec::new(), Some(format!("{e}"))),
            };
            let ctl = Arc::new(TransferCtl::new(id, false, req.peer_name.clone(), title, req.route.link()));
            inner.register(ctl.clone(), req.expect, req.paths.clone());
            let end = match err {
                Some(e) => End::Failed(e),
                None => sender::run_send(inner.clone(), ctl.clone(), req, sources).await,
            };
            inner.finish(&ctl, end, Vec::new()).await;
        });
        Ok(id)
    }

    /// Answer an incoming request.
    pub fn respond(&self, id: TransferId, decision: Decision) {
        if let Some(tx) = self.inner.pending.lock().remove(&id) {
            let _ = tx.send(decision);
        }
    }

    /// Cancel a running transfer (either direction) or decline a pending request.
    pub fn cancel(&self, id: TransferId) {
        if let Some(tx) = self.inner.pending.lock().remove(&id) {
            let _ = tx.send(Decision::decline());
        }
        if let Some(a) = self.inner.active.lock().get(&id) {
            a.ctl.user_cancelled.store(true, Ordering::Release);
            a.ctl.cancel.cancel();
        }
    }

    /// Pause an outgoing transfer: it stops, and the receiver keeps what it has so
    /// sending the same files again continues where it left off.
    pub fn pause(&self, id: TransferId) {
        if let Some(a) = self.inner.active.lock().get(&id) {
            a.ctl.paused.store(true, Ordering::Release);
            a.ctl.user_cancelled.store(true, Ordering::Release);
            a.ctl.cancel.cancel();
        }
    }

    /// Number of transfers currently running (either direction).
    pub fn active_count(&self) -> usize {
        self.inner.active.lock().len()
    }

    /// Source paths and peer of a running/finished outgoing transfer (for Resume).
    pub fn active_sources(&self, id: TransferId) -> Option<(Vec<PathBuf>, Option<DeviceId>)> {
        self.inner
            .active
            .lock()
            .get(&id)
            .map(|a| (a.sources.clone(), a.peer_id))
    }


    /// Replaces this device's identity. Takes effect after restart.
    pub fn regenerate_identity(&self) -> Result<()> {
        Identity::create(&self.inner.paths.identity())?;
        Ok(())
    }

    pub fn shutdown(&self) {
        let ids: Vec<TransferId> = self.inner.active.lock().keys().copied().collect();
        for id in ids {
            self.cancel(id);
        }
        self.inner.shutdown.cancel();
    }
}
