//! One-time approvals given before an offer arrives: when the user accepts a Wi-Fi
//! Direct invite ("<PC> wants to send you files"), the offer that follows over that
//! link is accepted without a second prompt. An approval names the device and the
//! invite token, applies to the one offer that carries that token, and expires.

use parking_lot::Mutex;
use std::time::{Duration, Instant};

use crate::identity::DeviceId;

pub const APPROVAL_TTL: Duration = Duration::from_secs(180);

#[derive(Default)]
pub struct Approvals {
    list: Mutex<Vec<(DeviceId, [u8; 6], Instant)>>,
}

impl Approvals {
    pub fn add(&self, id: DeviceId, token: [u8; 6]) {
        let mut v = self.list.lock();
        v.retain(|(d, t, _)| !(*d == id && *t == token));
        v.push((id, token, Instant::now()));
    }

    /// Withdraws an approval (e.g. joining the direct link failed).
    pub fn revoke(&self, id: DeviceId, token: [u8; 6]) {
        self.list.lock().retain(|(d, t, _)| !(*d == id && *t == token));
    }

    /// Consumes the approval for this device and invite, if one is still valid.
    pub fn take(&self, id: &DeviceId, token: Option<[u8; 6]>) -> bool {
        let Some(token) = token else { return false };
        let mut v = self.list.lock();
        v.retain(|(_, _, at)| at.elapsed() < APPROVAL_TTL);
        match v.iter().position(|(d, t, _)| d == id && *t == token) {
            Some(i) => {
                v.remove(i);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_to_device_and_invite_and_used_once() {
        let a = Approvals::default();
        let dev = DeviceId([1; 8]);
        a.add(dev, [9; 6]);
        assert!(!a.take(&dev, None), "an offer without the invite is not covered");
        assert!(!a.take(&dev, Some([8; 6])), "another invite is not covered");
        assert!(!a.take(&DeviceId([2; 8]), Some([9; 6])), "another device is not covered");
        assert!(a.take(&dev, Some([9; 6])));
        assert!(!a.take(&dev, Some([9; 6])), "used once");
    }

    #[test]
    fn failed_join_revokes() {
        let a = Approvals::default();
        let dev = DeviceId([1; 8]);
        a.add(dev, [9; 6]);
        a.add(dev, [7; 6]);
        a.revoke(dev, [9; 6]);
        assert!(!a.take(&dev, Some([9; 6])));
        assert!(a.take(&dev, Some([7; 6])), "other approvals stay");
    }
}
