//! Keeps the radios in line with the settings and picks the best link to a peer:
//! LAN → Wi-Fi Direct (no-router mode). Bluetooth only finds devices and carries the
//! Wi-Fi Direct invite; file data never goes over Bluetooth.

use anyhow::{bail, Result};
use parking_lot::Mutex;
use sharee_core::ble_payload::{wifi_direct_credentials, Beacon, FLAG_RECEIVING, FLAG_WIFI_DIRECT};
use sharee_core::discovery::primary_ipv4;
use sharee_core::identity::DeviceId;
use sharee_core::settings::{PreferredLink, ReceiveMode};
use sharee_core::{Engine, LinkKind, Peer, Route};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::ble::{BlePublisher, BleScanner};
use crate::bt::{self, BtCaps};
use crate::wifi_direct::SoftAp;
use crate::wlan::Wlan;

#[derive(Clone, Debug, Default)]
pub struct RadioStatus {
    pub bt: BtCaps,
    pub wifi_direct_supported: bool,
    pub ble_advertising: bool,
    pub ble_scanning: bool,
    pub hosting: Option<String>,
    pub joined: Option<String>,
}

impl RadioStatus {
    pub fn summary(&self) -> String {
        let mut v = vec![format!("Bluetooth: {}", self.bt.summary())];
        v.push(format!(
            "Wi-Fi Direct: {}",
            if self.wifi_direct_supported { "supported" } else { "not supported" }
        ));
        if self.ble_advertising || self.ble_scanning {
            v.push(format!(
                "BLE: {}{}",
                if self.ble_advertising { "advertising" } else { "" },
                if self.ble_scanning {
                    if self.ble_advertising { " + scanning" } else { "scanning" }
                } else {
                    ""
                }
            ));
        }
        if let Some(s) = &self.hosting {
            v.push(format!("Hosting direct link {s}"));
        }
        if let Some(s) = &self.joined {
            v.push(format!("Joined direct link {s}"));
        }
        v.join("  ·  ")
    }
}

#[derive(Clone, Debug)]
pub enum RadioEvent {
    Status(RadioStatus),
    /// A nearby PC wants us to join its Wi-Fi Direct link.
    InviteReceived { from: DeviceId, name: String, token: [u8; 6] },
    Joined(String),
    Restored,
    Error(String),
}

pub type RadioHandler = Arc<dyn Fn(RadioEvent) + Send + Sync>;

struct Joined {
    previous: Option<String>,
    ssid: String,
    at: Instant,
}

struct State {
    caps: BtCaps,
    caps_at: Instant,
    wfd_supported: bool,
    publisher: BlePublisher,
    scanner: Option<BleScanner>,
    softap: Option<SoftAp>,
    invite: Option<(Beacon, Instant)>,
    joined: Option<Joined>,
}

// WinRT objects held here are agile; access is serialised by the mutex.
unsafe impl Send for State {}

pub struct Radios {
    engine: Engine,
    state: Mutex<State>,
    on_event: RadioHandler,
    /// Mirrors `state.joined.is_some()` for the BLE callback thread (which must never
    /// wait on `state`: stopping the watcher waits for in-flight callbacks).
    joined_flag: AtomicBool,
}

/// Transfers at least this big may switch from shared Wi-Fi to a direct Wi-Fi link.
const DIRECT_LINK_MIN_BYTES: u64 = 1 << 30;

impl Radios {
    pub async fn start(engine: Engine, on_event: RadioHandler) -> Arc<Radios> {
        let (caps, wfd) = tokio::task::spawn_blocking(|| (bt::query(), crate::wifi_direct::supported()))
            .await
            .unwrap_or_default();
        let radios = Arc::new(Radios {
            engine,
            state: Mutex::new(State {
                caps,
                caps_at: Instant::now(),
                wfd_supported: wfd,
                publisher: BlePublisher::new(),
                scanner: None,
                softap: None,
                invite: None,
                joined: None,
            }),
            on_event,
            joined_flag: AtomicBool::new(false),
        });
        let r = radios.clone();
        tokio::spawn(async move {
            loop {
                let r2 = r.clone();
                let status = tokio::task::spawn_blocking(move || r2.refresh_blocking()).await;
                if let Ok(s) = status {
                    (r.on_event)(RadioEvent::Status(s));
                }
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
        });
        radios
    }

    /// Re-apply settings now (call after the user changes them).
    pub fn refresh(self: &Arc<Self>) {
        let r = self.clone();
        let run = move || {
            let s = r.refresh_blocking();
            (r.on_event)(RadioEvent::Status(s));
        };
        // Called from async code and from the UI thread; `spawn_blocking` needs a
        // runtime context, so fall back to a plain thread when there is none.
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                let _ = handle.spawn_blocking(run);
            }
            Err(_) => {
                std::thread::spawn(run);
            }
        }
    }

    fn flags(&self) -> u8 {
        let s = self.engine.settings();
        let st = self.state.lock();
        let mut f = 0;
        if s.effective_receive_mode() != ReceiveMode::Off {
            f |= FLAG_RECEIVING;
        }
        if s.wifi_direct_enabled && st.wfd_supported {
            f |= FLAG_WIFI_DIRECT;
        }
        f
    }

    fn refresh_blocking(self: &Arc<Self>) -> RadioStatus {
        let s = self.engine.settings();
        let flags = self.flags();
        let me = self.engine.device_id();
        let mut st = self.state.lock();

        if st.caps_at.elapsed() > Duration::from_secs(30) {
            st.caps = bt::query();
            st.caps_at = Instant::now();
            if st.caps.classic {
                self.engine.set_bt_addr(st.caps.address);
            }
        }
        let bt_ok = st.caps.present && st.caps.radio_on;
        let receiving = s.effective_receive_mode() != ReceiveMode::Off;

        // Invites expire after 40 s.
        if st.invite.as_ref().map(|(_, t)| t.elapsed() > Duration::from_secs(40)).unwrap_or(false) {
            st.invite = None;
        }

        // BLE advertising.
        if s.ble_enabled && bt_ok && st.caps.peripheral && (receiving || st.invite.is_some()) {
            let legacy = match &st.invite {
                Some((b, _)) => b.clone(),
                None => Beacon::Presence {
                    id: me,
                    flags,
                    ipv4: if s.lan_enabled { primary_ipv4() } else { None },
                    port: self.engine.port(),
                },
            };
            let name = st.caps.extended_adv.then(|| Beacon::Name {
                id: me,
                flags,
                bt_addr: if s.bluetooth_transfer_enabled { st.caps.address } else { None },
                name: s.device_name.clone(),
            });
            if let Err(e) = st.publisher.update(&legacy, name.as_ref()) {
                tracing::debug!("BLE advertising: {e}");
            }
        } else {
            st.publisher.stop();
        }
        let advertising = !st.publisher.status().starts_with("Not");

        // BLE scanning.
        if s.ble_enabled && bt_ok && st.caps.le {
            if st.scanner.as_ref().map(|sc| !sc.is_running()).unwrap_or(true) {
                st.scanner = None;
                let me2 = self.clone();
                let handler: crate::ble::InviteHandler = Arc::new(move |from, token| me2.on_invite(from, token));
                match BleScanner::start(self.engine.registry(), me, handler) {
                    Ok(sc) => st.scanner = Some(sc),
                    Err(e) => tracing::debug!("BLE scan: {e}"),
                }
            }
        } else {
            st.scanner = None;
        }

        // Tear down direct links once idle.
        let idle = self.engine.active_count() == 0;
        if idle
            && st
                .softap
                .as_ref()
                .map(|a| a.started.elapsed() > Duration::from_secs(60))
                .unwrap_or(false)
        {
            st.softap = None;
        }
        let restore = idle
            && st
                .joined
                .as_ref()
                .map(|j| j.at.elapsed() > Duration::from_secs(45))
                .unwrap_or(false);
        let joined_take = if restore { st.joined.take() } else { None };

        let status = RadioStatus {
            bt: st.caps.clone(),
            wifi_direct_supported: st.wfd_supported,
            ble_advertising: advertising,
            ble_scanning: st.scanner.is_some(),
            hosting: st.softap.as_ref().map(|a| a.ssid.clone()),
            joined: st.joined.as_ref().map(|j| j.ssid.clone()),
        };
        drop(st);
        if let Some(j) = joined_take {
            self.joined_flag.store(false, Ordering::Release);
            restore_wifi(j);
            self.engine.nudge_discovery();
            (self.on_event)(RadioEvent::Restored);
        }
        status
    }

    fn on_invite(self: &Arc<Self>, from: DeviceId, token: [u8; 6]) {
        let s = self.engine.settings();
        if !s.wifi_direct_enabled || s.effective_receive_mode() == ReceiveMode::Off {
            return;
        }
        if self.joined_flag.load(Ordering::Acquire) {
            return;
        }
        let name = self
            .engine
            .registry()
            .get(&from)
            .map(|p| p.name)
            .unwrap_or_else(|| "A nearby PC".into());
        (self.on_event)(RadioEvent::InviteReceived { from, name, token });
    }

    /// Joins the Wi-Fi Direct link a peer invited us to.
    pub async fn join(self: &Arc<Self>, token: [u8; 6]) -> Result<()> {
        let (ssid, pass) = wifi_direct_credentials(&token);
        let me = self.clone();
        let ssid2 = ssid.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let wlan = Wlan::open()?;
            let current = wlan.current();
            if current.as_ref().map(|(_, s)| s == &ssid2).unwrap_or(false) {
                return Ok(());
            }
            let previous = current.map(|(p, _)| p);
            wlan.join_psk(&ssid2, &pass, Duration::from_secs(30))?;
            me.state.lock().joined = Some(Joined {
                previous,
                ssid: ssid2,
                at: Instant::now(),
            });
            me.joined_flag.store(true, Ordering::Release);
            Ok(())
        })
        .await??;
        self.engine.nudge_discovery();
        (self.on_event)(RadioEvent::Joined(ssid));
        Ok(())
    }

    /// Reconnects to the normal Wi-Fi network and stops hosting.
    pub fn restore_now(&self) {
        let mut st = self.state.lock();
        st.softap = None;
        st.invite = None;
        if let Some(j) = st.joined.take() {
            drop(st);
            self.joined_flag.store(false, Ordering::Release);
            restore_wifi(j);
        }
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
            && self.state.lock().wfd_supported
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
                    errors.push("not reachable over the network (firewall?)".into());
                }
                LinkKind::WifiDirect if s.wifi_direct_enabled => {
                    if !peer.has_ble() || !peer.wifi_direct_capable {
                        continue;
                    }
                    if direct_first {
                        progress(format!("Both PCs are on Wi-Fi — using a faster direct link to {}…", peer.name));
                    }
                    if !self.state.lock().wfd_supported {
                        errors.push("this PC's Wi-Fi does not support Wi-Fi Direct".into());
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
                "{} can't be reached over Wi-Fi right now. Put both PCs on the same network, or turn on Wi-Fi and Bluetooth for a direct Wi-Fi link.",
                peer.name
            );
        }
        bail!("Could not reach {}: {}", peer.name, errors.join("; "))
    }

    /// Hosts a Wi-Fi Direct group, invites `peer` over BLE and waits for it to join.
    async fn host_for(self: &Arc<Self>, peer: &Peer) -> Result<(SocketAddr, [u8; 6])> {
        let token: [u8; 6] = rand::random();
        let (ssid, pass) = wifi_direct_credentials(&token);
        let me = self.clone();
        let target = peer.id;
        let flags = self.flags();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let ap = SoftAp::start(&ssid, &pass)?;
            let mut st = me.state.lock();
            st.softap = Some(ap);
            st.invite = Some((
                Beacon::Invite {
                    id: me.engine.device_id(),
                    flags,
                    target_prefix: target.prefix4(),
                    token,
                },
                Instant::now(),
            ));
            Ok(())
        })
        .await??;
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
                st.softap = None;
                bail!("{} did not join the direct link (is Sharee open there?)", peer.name);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

fn restore_wifi(j: Joined) {
    if let Ok(w) = Wlan::open() {
        if let Some(p) = &j.previous {
            if let Err(e) = w.connect_profile(p) {
                tracing::warn!("reconnecting to {p}: {e}");
            }
        } else {
            w.disconnect();
        }
        w.delete_profile(&j.ssid);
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

impl Drop for Radios {
    fn drop(&mut self) {
        self.restore_now();
    }
}
