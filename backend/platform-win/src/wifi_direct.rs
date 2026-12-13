//! Wi-Fi Direct "no-router mode".
//!
//! The sending PC becomes a Wi-Fi Direct group owner in *legacy* mode: an ordinary
//! WPA2 access point (SSID/passphrase derived from a random invite token). The other
//! PC joins it like any Wi-Fi network (see [`crate::wlan`]); after that the normal
//! TCP + TLS transfer runs over the direct link. No pairing prompts are involved.

use anyhow::{bail, Result};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Devices::WiFiDirect::*;
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Security::Credentials::PasswordCredential;

pub struct SoftAp {
    publisher: WiFiDirectAdvertisementPublisher,
    listener: WiFiDirectConnectionListener,
    token: EventRegistrationToken,
    clients: Arc<Mutex<Vec<WiFiDirectDevice>>>,
    pub ssid: String,
    pub started: Instant,
}

impl SoftAp {
    /// Starts the group and waits (≤ 5 s) until Windows reports it running.
    pub fn start(ssid: &str, passphrase: &str) -> Result<SoftAp> {
        let publisher = WiFiDirectAdvertisementPublisher::new()?;
        let adv = publisher.Advertisement()?;
        adv.SetIsAutonomousGroupOwnerEnabled(true)?;
        adv.SetListenStateDiscoverability(WiFiDirectAdvertisementListenStateDiscoverability::Normal)?;
        let legacy = adv.LegacySettings()?;
        legacy.SetIsEnabled(true)?;
        legacy.SetSsid(&HSTRING::from(ssid))?;
        let cred = PasswordCredential::new()?;
        cred.SetPassword(&HSTRING::from(passphrase))?;
        legacy.SetPassphrase(&cred)?;

        // Legacy clients still raise ConnectionRequested; they must be accepted by
        // opening a WiFiDirectDevice for them or Windows drops them.
        let listener = WiFiDirectConnectionListener::new()?;
        let clients: Arc<Mutex<Vec<WiFiDirectDevice>>> = Arc::new(Mutex::new(Vec::new()));
        let c2 = clients.clone();
        let token = listener.ConnectionRequested(&TypedEventHandler::new(
            move |_l: &Option<WiFiDirectConnectionListener>,
                  args: &Option<WiFiDirectConnectionRequestedEventArgs>| {
                let Some(args) = args else { return Ok(()) };
                let req = args.GetConnectionRequest()?;
                let id = req.DeviceInformation()?.Id()?;
                let c3 = c2.clone();
                std::thread::spawn(move || match WiFiDirectDevice::FromIdAsync(&id).and_then(|op| op.get()) {
                    Ok(dev) => {
                        tracing::info!("Wi-Fi Direct client connected");
                        c3.lock().push(dev);
                    }
                    Err(e) => tracing::warn!("accepting Wi-Fi Direct client failed: {e}"),
                });
                Ok(())
            },
        ))?;

        publisher.Start()?;
        let t = Instant::now();
        loop {
            match publisher.Status()? {
                WiFiDirectAdvertisementPublisherStatus::Started => break,
                WiFiDirectAdvertisementPublisherStatus::Aborted => {
                    let _ = listener.RemoveConnectionRequested(token);
                    bail!(
                        "Windows could not start Wi-Fi Direct (is Wi-Fi on, and Mobile Hotspot off?)"
                    );
                }
                _ if t.elapsed() > Duration::from_secs(5) => {
                    let _ = publisher.Stop();
                    let _ = listener.RemoveConnectionRequested(token);
                    bail!("Wi-Fi Direct did not start in time");
                }
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        tracing::info!("Wi-Fi Direct group “{ssid}” is up");
        Ok(SoftAp {
            publisher,
            listener,
            token,
            clients,
            ssid: ssid.to_string(),
            started: Instant::now(),
        })
    }

    pub fn client_count(&self) -> usize {
        self.clients.lock().len()
    }

    pub fn is_running(&self) -> bool {
        matches!(self.publisher.Status(), Ok(WiFiDirectAdvertisementPublisherStatus::Started))
    }
}

impl Drop for SoftAp {
    fn drop(&mut self) {
        for d in self.clients.lock().drain(..) {
            let _ = d.Close();
        }
        let _ = self.publisher.Stop();
        let _ = self.listener.RemoveConnectionRequested(self.token);
        tracing::info!("Wi-Fi Direct group “{}” stopped", self.ssid);
    }
}

/// Whether this PC's Wi-Fi driver can host Wi-Fi Direct (quick check: the API loads).
pub fn supported() -> bool {
    WiFiDirectAdvertisementPublisher::new().is_ok()
}
