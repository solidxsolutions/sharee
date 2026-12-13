//! Finding devices over Bluetooth LE and linking to them over Wi-Fi Direct.
//!
//! The decisions match `sharee-platform-win`; the Kotlin service does the radio work:
//! * `ble` events say what to advertise and whether to scan; it reports every Sharee
//!   beacon it hears to [`beacon_seen`],
//! * `host` / `unhost` start and stop a Wi-Fi Direct group,
//! * `join` / `unjoin` join and leave the group of another device.

use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use sharee_core::ble_payload::{wifi_direct_credentials, Beacon, FLAG_RECEIVING, FLAG_WIFI_DIRECT};
use sharee_core::discovery::primary_ipv4;
use sharee_core::settings::{PreferredLink, ReceiveMode};
use sharee_core::{DeviceId, Engine, LinkKind, Peer, Route};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use crate::host;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BtCaps {
    pub present: bool,
    pub radio_on: bool,
}

/// What the phone can do right now, as reported by the service.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Caps {
    pub bt: BtCaps,
    /// The user allowed Bluetooth scanning and advertising.
    pub ble_allowed: bool,
    pub wifi_direct: bool,
}

static CAPS: Mutex<Option<Caps>> = Mutex::new(None);
static CURRENT: Mutex<Weak<Radios>> = Mutex::new(Weak::new());

fn caps() -> Caps {
    CAPS.lock().clone().unwrap_or_default()
}

/// The service reports what the phone can do (at start and when it changes).
pub fn set_caps(new: Caps) {
    *CAPS.lock() = Some(new);
    if let Some(r) = current() {
        r.refresh();
    }
}

fn current() -> Option<Arc<Radios>> {
    CURRENT.lock().upgrade()
}

/// The service heard a Sharee beacon.
pub fn beacon_seen(bytes: &[u8], rssi: i16) {
    if let (Some(b), Some(r)) = (Beacon::decode(bytes), current()) {
        r.on_beacon(b, rssi);
    }
}

/// The service moved to another network.
pub fn network_changed() {
    if let Some(r) = current() {
        r.engine.nudge_discovery();
        r.refresh();
    }
}

#[derive(Clone, Debug, Default)]
pub struct RadioStatus {
    pub bt: BtCaps,
    pub wifi_direct_supported: bool,
    pub hosting: Option<String>,
    pub joined: Option<String>,
}

#[derive(Clone, Debug)]
pub enum RadioEvent {
    Status(RadioStatus),
    /// A nearby device wants us to join its Wi-Fi Direct link.
    InviteReceived { from: DeviceId, name: String, token: [u8; 6] },
    Joined(String),
    Restored,
    Error(String),
}

pub type RadioHandler = Arc<dyn Fn(RadioEvent) + Send + Sync>;

#[derive(Default)]
struct State {
    hosting: Option<(String, Instant)>,
    invite: Option<(Beacon, Instant)>,
    joined: Option<(String, Instant)>,
    /// The last `ble` event, so it is only sent again when it changes.
    ble: Option<Value>,
    /// The last `status` event, likewise.
    status: Option<Value>,
}

pub struct Radios {
    engine: Engine,
    state: Mutex<State>,
    on_event: RadioHandler,
}

/// Transfers at least this big may switch from shared Wi-Fi to a direct Wi-Fi link.
const DIRECT_LINK_MIN_BYTES: u64 = 1 << 30;

impl Radios {
    pub async fn start(engine: Engine, on_event: RadioHandler) -> Arc<Radios> {
        let radios = Arc::new(Radios {
            engine,
            state: Mutex::new(State::default()),
            on_event,
        });
        *CURRENT.lock() = Arc::downgrade(&radios);
        let weak = Arc::downgrade(&radios);
        tokio::spawn(async move {
            while let Some(r) = weak.upgrade() {
                r.refresh();
                drop(r);
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
        });
        radios
    }

    fn flags(&self) -> u8 {
        let s = self.engine.settings();
        let mut f = 0;
        if s.effective_receive_mode() != ReceiveMode::Off {
            f |= FLAG_RECEIVING;
        }
        if s.wifi_direct_enabled && caps().wifi_direct {
            f |= FLAG_WIFI_DIRECT;
        }
        f
    }

    /// Re-apply settings now (and every few seconds).
    pub fn refresh(self: &Arc<Self>) {
        let s = self.engine.settings();
        let caps = caps();
        let flags = self.flags();
        let me = self.engine.device_id();
        let receiving = s.effective_receive_mode() != ReceiveMode::Off;
        let ble = s.ble_enabled && caps.bt.radio_on && caps.ble_allowed;

        let mut st = self.state.lock();
        // Invites expire after 40 s.
        if st.invite.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(40)) {
            st.invite = None;
        }
        let (mut advertise, mut name) = (String::new(), String::new());
        if ble && (receiving || st.invite.is_some()) {
            let beacon = match &st.invite {
                Some((b, _)) => b.clone(),
                None => Beacon::Presence {
                    id: me,
                    flags,
                    ipv4: if s.lan_enabled { primary_ipv4() } else { None },
                    port: self.engine.port(),
                },
            };
            advertise = hex::encode(beacon.encode());
            name = hex::encode(
                Beacon::Name { id: me, flags, bt_addr: None, name: s.device_name.clone() }.encode(),
            );
        }
        let event = json!({ "event": "ble", "advertise": advertise, "name": name, "scan": ble });
        if st.ble.as_ref() != Some(&event) {
            st.ble = Some(event.clone());
            host::post(event);
        }

        // Tear down direct links once idle.
        let idle = self.engine.active_count() == 0;
        // The service keeps the phone awake while files move, and needs to know
        // whether to go on when the app is swiped away.
        let event = json!({ "event": "status", "active": !idle, "keep": s.close_to_tray });
        if st.status.as_ref() != Some(&event) {
            st.status = Some(event.clone());
            host::post(event);
        }
        let old = |t: &Instant, secs| idle && t.elapsed() > Duration::from_secs(secs);
        if st.hosting.as_ref().is_some_and(|(_, t)| old(t, 60)) {
            st.hosting = None;
            host::post(json!({ "event": "unhost" }));
        }
        let restored = st.joined.as_ref().is_some_and(|(_, t)| old(t, 45));
        if restored {
            st.joined = None;
            host::post(json!({ "event": "unjoin" }));
        }
        let status = RadioStatus {
            bt: caps.bt,
            wifi_direct_supported: caps.wifi_direct,
            hosting: st.hosting.as_ref().map(|(s, _)| s.clone()),
            joined: st.joined.as_ref().map(|(s, _)| s.clone()),
        };
        drop(st);
        if restored {
            self.engine.nudge_discovery();
            (self.on_event)(RadioEvent::Restored);
        }
        (self.on_event)(RadioEvent::Status(status));
    }

    fn on_beacon(self: &Arc<Self>, beacon: Beacon, rssi: i16) {
        let me = self.engine.device_id();
        if beacon.id() == me {
            return;
        }
        let registry = self.engine.registry();
        match beacon {
            Beacon::Presence { id, flags, ipv4, port } => {
                let hint = ipv4.map(|ip| SocketAddr::from((ip, port)));
                registry.upsert_ble(id, rssi, flags, hint, None, None);
            }
            Beacon::Name { id, flags, bt_addr, name } => {
                registry.upsert_ble(id, rssi, flags, None, Some(&name), bt_addr);
            }
            Beacon::Invite { id, flags, target_prefix, token } => {
                registry.upsert_ble(id, rssi, flags, None, None, None);
                if target_prefix == me.prefix4() {
                    let fresh = registry
                        .get(&id)
                        .and_then(|p| p.pending_invite())
                        .map(|t| t != token)
                        .unwrap_or(true);
                    registry.record_invite(id, token);
                    if fresh {
                        self.on_invite(id, token);
                    }
                }
            }
        }
    }

    fn on_invite(self: &Arc<Self>, from: DeviceId, token: [u8; 6]) {
        let s = self.engine.settings();
        if !s.wifi_direct_enabled || s.effective_receive_mode() == ReceiveMode::Off {
            return;
        }
        if self.state.lock().joined.is_some() {
            return;
        }
        let name = self
            .engine
            .registry()
            .get(&from)
            .map(|p| p.name)
            .unwrap_or_else(|| "A nearby device".into());
        (self.on_event)(RadioEvent::InviteReceived { from, name, token });
    }

    /// Joins the Wi-Fi Direct link a device invited us to.
    pub async fn join(self: &Arc<Self>, token: [u8; 6]) -> Result<()> {
        let (ssid, pass) = wifi_direct_credentials(&token);
        host::call(
            json!({ "event": "join", "ssid": ssid, "pass": pass }),
            Duration::from_secs(60),
        )
        .await
        .map_err(|e| anyhow!("could not join the direct link: {e}"))?;
        self.state.lock().joined = Some((ssid.clone(), Instant::now()));
        self.engine.nudge_discovery();
        (self.on_event)(RadioEvent::Joined(ssid));
        Ok(())
    }

    /// Leaves and stops direct links.
    pub fn restore_now(&self) {
        let mut st = self.state.lock();
        st.invite = None;
        if st.hosting.take().is_some() {
            host::post(json!({ "event": "unhost" }));
        }
        if st.joined.take().is_some() {
            host::post(json!({ "event": "unjoin" }));
        }
        host::post(json!({ "event": "ble", "advertise": "", "name": "", "scan": false }));
    }

    /// Picks the fastest working route to `peer` for a transfer of about `bytes`,
    /// following the user's preference. Also returns the Wi-Fi Direct invite token when
    /// the route is a direct link (pass it in `SendRequest::invite`).
    pub async fn route_to(
        self: &Arc<Self>,
        peer: &Peer,
        bytes: u64,
        progress: &(dyn Fn(String) + Send + Sync),
    ) -> Result<(Route, Option<[u8; 6]>)> {
        let s = self.engine.settings();
        // A shared network is reachable, but when both PCs are on Wi-Fi every byte
        // crosses the air twice (through the access point). For a big transfer a direct
        // Wi-Fi link is faster, worth its ~10 s setup and the receiver briefly leaving
        // its network. Wired paths, small transfers and unknown links stay on the LAN.
        let direct_first = s.wifi_direct_enabled
            && bytes >= DIRECT_LINK_MIN_BYTES
            && peer.has_ble()
            && peer.wifi_direct_capable
            && caps().wifi_direct
            && s.lan_enabled
            && peer.lan_path().map(|p| p.wifi_both_ends()).unwrap_or(false);
        let order = match s.preferred_link {
            PreferredLink::Auto | PreferredLink::Bluetooth if direct_first => vec![LinkKind::WifiDirect, LinkKind::Lan],
            PreferredLink::Auto | PreferredLink::Bluetooth => vec![LinkKind::Lan, LinkKind::WifiDirect],
            PreferredLink::Lan => vec![LinkKind::Lan],
            PreferredLink::WifiDirect => vec![LinkKind::WifiDirect],
        };
        let mut errors: Vec<String> = Vec::new();
        for link in order {
            match link {
                LinkKind::Lan if s.lan_enabled => {
                    let addrs = peer.addrs();
                    if addrs.is_empty() {
                        continue;
                    }
                    if probe_any(&addrs).await.is_some() {
                        return Ok((Route::Tcp { addrs, link: LinkKind::Lan }, None));
                    }
                    errors.push("not reachable over the network".into());
                }
                LinkKind::WifiDirect if s.wifi_direct_enabled => {
                    if !peer.has_ble() || !peer.wifi_direct_capable {
                        continue;
                    }
                    if direct_first {
                        progress(format!("Both devices are on Wi-Fi — using a faster direct link to {}…", peer.name));
                    }
                    if !caps().wifi_direct {
                        errors.push("this phone does not support Wi-Fi Direct".into());
                        continue;
                    }
                    progress(format!("Setting up a direct Wi-Fi link to {}…", peer.name));
                    match self.host_for(peer).await {
                        Ok((addr, token)) => {
                            return Ok((
                                Route::Tcp {
                                    addrs: vec![addr],
                                    link: LinkKind::WifiDirect,
                                },
                                Some(token),
                            ))
                        }
                        Err(e) => errors.push(format!("Wi-Fi Direct: {e}")),
                    }
                }
                _ => {}
            }
        }
        if errors.is_empty() {
            bail!(
                "{} can't be reached over Wi-Fi right now. Put both devices on the same network, or turn on Wi-Fi and Bluetooth for a direct Wi-Fi link.",
                peer.name
            );
        }
        bail!("Could not reach {}: {}", peer.name, errors.join("; "))
    }

    /// Hosts a Wi-Fi Direct group, invites `peer` over BLE and waits for it to join.
    async fn host_for(self: &Arc<Self>, peer: &Peer) -> Result<(SocketAddr, [u8; 6])> {
        let token: [u8; 6] = rand::random();
        let (ssid, pass) = wifi_direct_credentials(&token);
        host::call(
            json!({ "event": "host", "ssid": ssid, "pass": pass }),
            Duration::from_secs(30),
        )
        .await
        .map_err(|e| anyhow!("could not start a direct link: {e}"))?;
        {
            let mut st = self.state.lock();
            st.hosting = Some((ssid, Instant::now()));
            st.invite = Some((
                Beacon::Invite {
                    id: self.engine.device_id(),
                    flags: self.flags(),
                    target_prefix: peer.id.prefix4(),
                    token,
                },
                Instant::now(),
            ));
        }
        self.refresh();

        let before: Vec<SocketAddr> = peer.addrs();
        let registry = self.engine.registry();
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(p) = registry.get(&peer.id) {
                for a in p.addrs() {
                    if !before.contains(&a) && probe(a).await {
                        self.state.lock().invite = None;
                        self.refresh();
                        return Ok((a, token));
                    }
                }
            }
            if Instant::now() > deadline {
                let mut st = self.state.lock();
                st.invite = None;
                st.hosting = None;
                host::post(json!({ "event": "unhost" }));
                bail!("{} did not join the direct link (is Sharee open there?)", peer.name);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

async fn probe(a: SocketAddr) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_millis(1500), tokio::net::TcpStream::connect(a)).await,
        Ok(Ok(_))
    )
}

async fn probe_any(addrs: &[SocketAddr]) -> Option<SocketAddr> {
    let mut set = tokio::task::JoinSet::new();
    for a in addrs.iter().copied() {
        set.spawn(async move { probe(a).await.then_some(a) });
    }
    while let Some(r) = set.join_next().await {
        if let Ok(Some(a)) = r {
            set.abort_all();
            return Some(a);
        }
    }
    None
}
