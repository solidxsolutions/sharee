//! Per-device identity: a self-signed ECDSA P-256 certificate created on first run.
//! The SHA-256 of the certificate is the device fingerprint; its first 8 bytes are the
//! device ID that discovery advertises. The private key is protected with Windows DPAPI.

use anyhow::{Context, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::Path;

pub type Fingerprint = [u8; 32];

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub struct DeviceId(pub [u8; 8]);

impl DeviceId {
    pub fn from_fingerprint(fp: &Fingerprint) -> Self {
        let mut id = [0u8; 8];
        id.copy_from_slice(&fp[..8]);
        DeviceId(id)
    }
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
    pub fn from_hex(s: &str) -> Option<Self> {
        let v = hex::decode(s.trim()).ok()?;
        let arr: [u8; 8] = v.try_into().ok()?;
        Some(DeviceId(arr))
    }
    pub fn prefix4(&self) -> [u8; 4] {
        [self.0[0], self.0[1], self.0[2], self.0[3]]
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId({})", self.to_hex())
    }
}

pub fn fingerprint_of(cert_der: &[u8]) -> Fingerprint {
    Sha256::digest(cert_der).into()
}

/// Human-readable fingerprint: first 16 bytes as "AB12 CD34 ...".
pub fn fingerprint_display(fp: &Fingerprint) -> String {
    let h = hex::encode_upper(&fp[..16]);
    h.as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Six-digit code both devices can compare to rule out a man-in-the-middle.
/// Symmetric: both sides compute the same value.
pub fn verification_code(a: &Fingerprint, b: &Fingerprint) -> String {
    let (x, y) = if a <= b { (a, b) } else { (b, a) };
    let mut h = Sha256::new();
    h.update(b"sharee-verify-v1");
    h.update(x);
    h.update(y);
    let d = h.finalize();
    let n = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

pub struct Identity {
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
    pub fingerprint: Fingerprint,
    pub device_id: DeviceId,
}

#[derive(Serialize, Deserialize)]
struct StoredIdentity {
    version: u32,
    cert: String,
    key: String,
    protection: String,
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}
fn unb64(s: &str) -> Result<Vec<u8>> {
    Ok(base64::engine::general_purpose::STANDARD.decode(s)?)
}

impl Identity {
    pub fn load_or_create(path: &Path) -> Result<Identity> {
        if let Ok(text) = std::fs::read_to_string(path) {
            match Self::decode(&text) {
                Ok(id) => return Ok(id),
                Err(e) => tracing::warn!("identity file unreadable, creating a new one: {e:#}"),
            }
        }
        Self::create(path)
    }

    /// Creates (or replaces) the identity. Changes the device ID; trusted
    /// devices on other PCs will need to trust this one again.
    pub fn create(path: &Path) -> Result<Identity> {
        let key_pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .context("generate key")?;
        let mut params = rcgen::CertificateParams::new(vec!["sharee.local".to_string()])?;
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Sharee device");
        params.not_before = rcgen::date_time_ymd(2024, 1, 1);
        params.not_after = rcgen::date_time_ymd(2124, 1, 1);
        let cert = params.self_signed(&key_pair).context("self-sign")?;
        let cert_der = cert.der().to_vec();
        let key_der = key_pair.serialize_der();

        let (protected, protection) = protect(&key_der);
        let stored = StoredIdentity {
            version: 1,
            cert: b64(&cert_der),
            key: b64(&protected),
            protection: protection.to_string(),
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&stored)?)?;
        Ok(Self::from_parts(cert_der, key_der))
    }

    fn decode(text: &str) -> Result<Identity> {
        let s: StoredIdentity = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
        let cert_der = unb64(&s.cert)?;
        let key_raw = unb64(&s.key)?;
        let key_der = match s.protection.as_str() {
            "dpapi" => unprotect(&key_raw).context("DPAPI could not unlock the device key")?,
            _ => key_raw,
        };
        Ok(Self::from_parts(cert_der, key_der))
    }

    fn from_parts(cert_der: Vec<u8>, key_der: Vec<u8>) -> Identity {
        let fingerprint = fingerprint_of(&cert_der);
        Identity {
            device_id: DeviceId::from_fingerprint(&fingerprint),
            fingerprint,
            cert_der,
            key_der,
        }
    }
}

#[cfg(windows)]
fn protect(data: &[u8]) -> (Vec<u8>, &'static str) {
    match dpapi::protect(data) {
        Some(v) => (v, "dpapi"),
        None => (data.to_vec(), "none"),
    }
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi::unprotect(data)
}

#[cfg(not(windows))]
fn protect(data: &[u8]) -> (Vec<u8>, &'static str) {
    (data.to_vec(), "none")
}

#[cfg(not(windows))]
fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
    };

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    unsafe fn take(blob: &CRYPT_INTEGER_BLOB) -> Vec<u8> {
        let v = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        LocalFree(blob.pbData as _);
        v
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB {
                cbData: data.len() as u32,
                pbData: data.as_ptr() as *mut u8,
            };
            let mut out = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            );
            if ok == 0 {
                return None;
            }
            Some(take(&out))
        }
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB {
                cbData: data.len() as u32,
                pbData: data.as_ptr() as *mut u8,
            };
            let mut out = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            );
            if ok == 0 {
                return None;
            }
            Some(take(&out))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("identity.json");
        let a = Identity::load_or_create(&p).unwrap();
        let b = Identity::load_or_create(&p).unwrap();
        assert_eq!(a.fingerprint, b.fingerprint);
        assert_eq!(a.key_der, b.key_der);
        assert_eq!(a.device_id, DeviceId::from_fingerprint(&a.fingerprint));
        let text = std::fs::read_to_string(&p).unwrap();
        #[cfg(windows)]
        assert!(text.contains("\"dpapi\""));
        let _ = text;
    }

    #[test]
    fn code_is_symmetric() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        assert_eq!(verification_code(&a, &b), verification_code(&b, &a));
        assert_eq!(verification_code(&a, &b).len(), 7);
    }

    #[test]
    fn device_id_hex() {
        let id = DeviceId([0xde, 0xad, 0xbe, 0xef, 0, 1, 2, 3]);
        assert_eq!(DeviceId::from_hex(&id.to_hex()), Some(id));
        assert_eq!(DeviceId::from_hex("zz"), None);
    }
}
