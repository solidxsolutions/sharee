//! Native Wifi API: join a WPA2 network by SSID/passphrase and go back afterwards.

use anyhow::{bail, Result};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WiFi::*;

use crate::wide;

pub struct Wlan {
    handle: HANDLE,
    iface: GUID,
}

unsafe impl Send for Wlan {}

fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

impl Wlan {
    pub fn open() -> Result<Wlan> {
        unsafe {
            let mut ver = 0u32;
            let mut h: HANDLE = null_mut();
            let r = WlanOpenHandle(2, null(), &mut ver, &mut h);
            if r != 0 {
                bail!("Wi-Fi service unavailable (error {r})");
            }
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = null_mut();
            let r = WlanEnumInterfaces(h, null(), &mut list);
            if r != 0 || list.is_null() {
                WlanCloseHandle(h, null());
                bail!("cannot list Wi-Fi adapters (error {r})");
            }
            let n = (*list).dwNumberOfItems;
            if n == 0 {
                WlanFreeMemory(list as *const c_void);
                WlanCloseHandle(h, null());
                bail!("No Wi-Fi adapter found");
            }
            let first = *(*list).InterfaceInfo.as_ptr();
            WlanFreeMemory(list as *const c_void);
            Ok(Wlan {
                handle: h,
                iface: first.InterfaceGuid,
            })
        }
    }

    /// (profile name, SSID) of the network we're connected to, if any.
    pub fn current(&self) -> Option<(String, String)> {
        unsafe {
            let mut size = 0u32;
            let mut data: *mut c_void = null_mut();
            let r = WlanQueryInterface(
                self.handle,
                &self.iface,
                wlan_intf_opcode_current_connection,
                null(),
                &mut size,
                &mut data,
                null_mut(),
            );
            if r != 0 || data.is_null() {
                return None;
            }
            let attrs = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
            let connected = attrs.isState == wlan_interface_state_connected;
            let profile = from_wide(&attrs.strProfileName);
            let ssid_raw = &attrs.wlanAssociationAttributes.dot11Ssid;
            let ssid = String::from_utf8_lossy(&ssid_raw.ucSSID[..ssid_raw.uSSIDLength.min(32) as usize]).into_owned();
            WlanFreeMemory(data);
            connected.then_some((profile, ssid))
        }
    }

    fn set_profile(&self, xml: &str) -> Result<()> {
        unsafe {
            let x = wide(xml);
            let mut reason = 0u32;
            let r = WlanSetProfile(self.handle, &self.iface, 0, x.as_ptr(), null(), 1, null(), &mut reason);
            if r != 0 {
                bail!("could not save Wi-Fi profile (error {r}, reason {reason})");
            }
        }
        Ok(())
    }

    pub fn connect_profile(&self, profile: &str) -> Result<()> {
        unsafe {
            let name = wide(profile);
            let params = WLAN_CONNECTION_PARAMETERS {
                wlanConnectionMode: wlan_connection_mode_profile,
                strProfile: name.as_ptr(),
                pDot11Ssid: null_mut(),
                pDesiredBssidList: null_mut(),
                dot11BssType: dot11_BSS_type_infrastructure,
                dwFlags: 0,
            };
            let r = WlanConnect(self.handle, &self.iface, &params, null());
            if r != 0 {
                // 5 = ERROR_ACCESS_DENIED: Windows 11 24H2+ location privacy.
                if r == 5 {
                    bail!("Windows blocked Wi-Fi access. Turn on Settings › Privacy & security › Location › “Let desktop apps access your location”.");
                }
                bail!("could not connect to Wi-Fi “{profile}” (error {r})");
            }
        }
        Ok(())
    }

    pub fn delete_profile(&self, profile: &str) {
        unsafe {
            let name = wide(profile);
            WlanDeleteProfile(self.handle, &self.iface, name.as_ptr(), null());
        }
    }

    /// Joins a WPA2-PSK network and waits until connected.
    pub fn join_psk(&self, ssid: &str, passphrase: &str, timeout: Duration) -> Result<()> {
        let s = xml_escape(ssid);
        let p = xml_escape(passphrase);
        let xml = format!(
            r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{s}</name>
  <SSIDConfig><SSID><name>{s}</name></SSID></SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>manual</connectionMode>
  <MSM><security>
    <authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption>
    <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{p}</keyMaterial></sharedKey>
  </security></MSM>
</WLANProfile>"#
        );
        self.set_profile(&xml)?;
        let t = Instant::now();
        let mut last_try = Instant::now() - Duration::from_secs(10);
        loop {
            if let Some((_, cur)) = self.current() {
                if cur == ssid {
                    return Ok(());
                }
            }
            if t.elapsed() > timeout {
                bail!("Could not join the other PC's Wi-Fi Direct network “{ssid}”");
            }
            // The group may need a moment to appear in scans; retry every few seconds.
            if last_try.elapsed() > Duration::from_secs(5) {
                self.scan();
                if let Err(e) = self.connect_profile(ssid) {
                    if e.to_string().contains("Location") {
                        return Err(e);
                    }
                    tracing::debug!("{e}");
                }
                last_try = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    pub fn disconnect(&self) {
        unsafe {
            WlanDisconnect(self.handle, &self.iface, null());
        }
    }

    pub fn scan(&self) {
        unsafe {
            WlanScan(self.handle, &self.iface, null(), null(), null());
        }
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.handle, null());
        }
    }
}
