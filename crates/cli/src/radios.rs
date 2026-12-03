//! `sharee-cli radio …` — checks for the two-PC spike: BLE beacons, the Wi-Fi Direct
//! group, and Bluetooth RFCOMM, each usable on its own.

use anyhow::{anyhow, Result};
use clap::Subcommand;
use sharee_core::ble_payload::{wifi_direct_credentials, Beacon, FLAG_RECEIVING, FLAG_WIFI_DIRECT};
use sharee_core::{Engine, SendRequest, Route};
use sharee_platform_win as win;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Subcommand)]
pub enum RadioCmd {
    /// Show Bluetooth / Wi-Fi Direct capabilities and the current Wi-Fi network.
    Status,
    /// Listen for Sharee BLE beacons and print nearby devices.
    BleScan {
        #[arg(long, default_value_t = 20)]
        secs: u64,
    },
    /// Advertise this PC over BLE (presence + name).
    BleBeacon {
        #[arg(long, default_value_t = 60)]
        secs: u64,
    },
    /// Host a Wi-Fi Direct group and receive files over it. Prints the token to give to `wfd-join`.
    WfdHost {
        /// 12 hex characters; random if omitted.
        #[arg(long)]
        token: Option<String>,
    },
    /// Join a Wi-Fi Direct group hosted by `wfd-host`, then send files to the host.
    WfdJoin {
        token: String,
        /// Files to send once joined (optional).
        paths: Vec<PathBuf>,
    },
    /// Receive files over Bluetooth RFCOMM.
    BtServe,
    /// Send files over Bluetooth RFCOMM to the given address (AA:BB:CC:DD:EE:FF).
    BtSend { addr: String, paths: Vec<PathBuf> },
}

fn parse_token(s: &str) -> Result<[u8; 6]> {
    let v = hex::decode(s.trim()).map_err(|_| anyhow!("token must be 12 hex characters"))?;
    v.try_into().map_err(|_| anyhow!("token must be 12 hex characters"))
}

/// Background radios for `sharee-cli serve`: BLE beacons, scanning, RFCOMM server,
/// and automatic acceptance of Wi-Fi Direct invites.
pub async fn start_background(engine: &Engine) -> Arc<win::radios::Radios> {
    win::init_com();
    let cell: Arc<once::Cell> = Arc::new(once::Cell::default());
    let c2 = cell.clone();
    let radios = win::radios::Radios::start(
        engine.clone(),
        Arc::new(move |ev| match ev {
            win::radios::RadioEvent::InviteReceived { name, token, .. } => {
                println!("\nInvite from {name}: joining its Wi-Fi Direct link…");
                if let Some(r) = c2.get() {
                    tokio::spawn(async move {
                        match r.join(token).await {
                            Ok(()) => println!("Joined."),
                            Err(e) => println!("Join failed: {e:#}"),
                        }
                    });
                }
            }
            win::radios::RadioEvent::Restored => println!("\nBack on the normal Wi-Fi network."),
            win::radios::RadioEvent::Error(e) => println!("\nRadio error: {e}"),
            _ => {}
        }),
    )
    .await;
    cell.set(radios.clone());
    radios
}

/// Tiny once-cell so the radio callback can reach the Radios it belongs to.
mod once {
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    pub struct Cell(Mutex<Option<Arc<sharee_platform_win::radios::Radios>>>);
    impl Cell {
        pub fn set(&self, r: Arc<sharee_platform_win::radios::Radios>) {
            *self.0.lock().unwrap() = Some(r);
        }
        pub fn get(&self) -> Option<Arc<sharee_platform_win::radios::Radios>> {
            self.0.lock().unwrap().clone()
        }
    }
}

pub async fn run(cmd: RadioCmd, config: &Option<PathBuf>, port: Option<u16>) -> Result<()> {
    win::init_com();
    match cmd {
        RadioCmd::Status => {
            let caps = tokio::task::spawn_blocking(win::bt::query).await?;
            println!("Bluetooth:     {}", caps.summary());
            if let Some(a) = caps.address {
                println!("BT address:    {}", win::bt::format_addr(a));
            }
            println!("Wi-Fi Direct:  {}", if win::wifi_direct::supported() { "API available" } else { "not available" });
            match win::wlan::Wlan::open() {
                Ok(w) => println!(
                    "Wi-Fi:         {}",
                    w.current().map(|(p, s)| format!("connected to “{s}” (profile {p})")).unwrap_or("not connected".into())
                ),
                Err(e) => println!("Wi-Fi:         {e}"),
            }
            println!("LAN IPv4:      {:?}", sharee_core::discovery::primary_ipv4());
            println!("Firewall:      {:?}", win::firewall::status(&std::env::current_exe()?));
        }
        RadioCmd::BleScan { secs } => {
            let (e, _rx) = crate::start(config, port, false).await?;
            let _sc = win::ble::BleScanner::start(
                e.registry(),
                e.device_id(),
                Arc::new(|from, token| println!("Invite from {from} token {}", hex::encode(token))),
            )?;
            println!("Scanning for {secs}s… (the other PC must run `radio ble-beacon` or the app)");
            for _ in 0..secs {
                tokio::time::sleep(Duration::from_secs(1)).await;
                for p in e.peers() {
                    println!("  {} {:<24} {:>4} dBm  lan-hint {:?}  bt {:?}", p.id, p.name, p.rssi.unwrap_or(0), p.ble_lan_hint, p.bt_addr.map(win::bt::format_addr));
                }
            }
        }
        RadioCmd::BleBeacon { secs } => {
            let (e, _rx) = crate::start(config, port, false).await?;
            let caps = tokio::task::spawn_blocking(win::bt::query).await?;
            let mut p = win::ble::BlePublisher::new();
            let flags = FLAG_RECEIVING | FLAG_WIFI_DIRECT;
            p.update(
                &Beacon::Presence { id: e.device_id(), flags, ipv4: sharee_core::discovery::primary_ipv4(), port: e.port() },
                caps.extended_adv.then(|| Beacon::Name { id: e.device_id(), flags, bt_addr: caps.address, name: e.settings().device_name }).as_ref(),
            )?;
            println!("Advertising {} for {secs}s (status {})", e.device_id(), p.status());
            tokio::time::sleep(Duration::from_secs(secs)).await;
        }
        RadioCmd::WfdHost { token } => {
            let token = match token {
                Some(t) => parse_token(&t)?,
                None => rand_token(),
            };
            let (ssid, pass) = wifi_direct_credentials(&token);
            let ap = tokio::task::spawn_blocking(move || win::wifi_direct::SoftAp::start(&ssid, &pass)).await??;
            println!("Wi-Fi Direct group “{}” is up.", ap.ssid);
            println!("On the other PC run:  sharee-cli radio wfd-join {} <files…>", hex::encode(token));
            crate::serve(config, port, true, None).await?;
            drop(ap);
        }
        RadioCmd::WfdJoin { token, paths } => {
            let token = parse_token(&token)?;
            let (ssid, pass) = wifi_direct_credentials(&token);
            let wlan = win::wlan::Wlan::open()?;
            let previous = wlan.current().map(|(p, _)| p);
            println!("Joining “{ssid}”…");
            let s2 = ssid.clone();
            let wlan = tokio::task::spawn_blocking(move || wlan.join_psk(&s2, &pass, Duration::from_secs(40)).map(|_| wlan)).await??;
            println!("Joined. IPv4 interfaces now: {:?}", sharee_core::discovery::ipv4_interfaces());
            if !paths.is_empty() {
                let (e, mut rx) = crate::start(config, port, true).await?;
                println!("Looking for the host on the direct link…");
                let mut host = None;
                for _ in 0..60 {
                    if let Some(p) = e.peers().into_iter().find(|p| !p.addrs().is_empty()) {
                        host = Some(p);
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                match host {
                    Some(p) => {
                        let req = SendRequest {
                            route: Route::Tcp { addrs: p.addrs(), link: sharee_core::LinkKind::WifiDirect },
                            expect: Some(p.id),
                            peer_name: p.name.clone(),
                            paths,
                            text: None,
                        };
                        crate::run_send(&e, &mut rx, req).await?;
                    }
                    None => println!("Host not found on the direct link (firewall on the host?)"),
                }
            } else {
                println!("Press Ctrl+C to leave the group.");
                let _ = tokio::signal::ctrl_c().await;
            }
            if let Some(p) = previous {
                println!("Reconnecting to {p}…");
                let _ = wlan.connect_profile(&p);
            }
            wlan.delete_profile(&ssid);
        }
        RadioCmd::BtServe => {
            let caps = tokio::task::spawn_blocking(win::bt::query).await?;
            println!(
                "Bluetooth {} — on the other PC run: sharee-cli radio bt-send {} <files…>",
                caps.summary(),
                caps.address.map(win::bt::format_addr).unwrap_or("??".into())
            );
            // `serve` starts the radios, including the RFCOMM server.
            crate::serve(config, port, true, None).await?;
        }
        RadioCmd::BtSend { addr, paths } => {
            let a = win::bt::parse_addr(&addr).ok_or_else(|| anyhow!("address must look like AA:BB:CC:DD:EE:FF"))?;
            let (e, mut rx) = crate::start(config, port, false).await?;
            let req = SendRequest {
                route: Route::Custom(Arc::new(win::rfcomm::RfcommOpener { addr: a })),
                expect: None,
                peer_name: addr.clone(),
                paths,
                text: None,
            };
            crate::run_send(&e, &mut rx, req).await?;
        }
    }
    Ok(())
}

fn rand_token() -> [u8; 6] {
    let mut t = [0u8; 6];
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    for (i, b) in t.iter_mut().enumerate() {
        *b = (now >> (i * 8)) as u8 ^ (std::process::id() >> (i % 4 * 8)) as u8;
    }
    t
}
