//! Transfer engine: scanning sources, chunking, parallel streams, resume.

pub mod bitmap;
pub mod fileio;
pub mod ratelimit;
pub(crate) mod receiver;
pub mod sanitize;
pub mod scan;
pub(crate) mod sender;

use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::engine::{LinkKind, TransferState};
use crate::identity::Fingerprint;
use crate::protocol::TransferId;

/// Number of chunks a file of `size` bytes is split into.
pub fn chunk_count(size: u64, chunk_size: u32) -> u32 {
    if size == 0 {
        0
    } else {
        size.div_ceil(chunk_size as u64) as u32
    }
}

/// Byte length of chunk `index`.
pub fn chunk_len(size: u64, chunk_size: u32, index: u32) -> u64 {
    let start = index as u64 * chunk_size as u64;
    (size.saturating_sub(start)).min(chunk_size as u64)
}

/// Live state of one running transfer, shared with the progress ticker and UI commands.
pub(crate) struct TransferCtl {
    pub id: TransferId,
    pub incoming: bool,
    pub peer_name: Mutex<String>,
    pub title: String,
    pub link: LinkKind,
    pub cancel: CancellationToken,
    /// Set when the user (not the peer or an error) cancelled.
    pub user_cancelled: AtomicBool,
    pub total: AtomicU64,
    pub done: AtomicU64,
    /// Bytes actually moved over the wire in this session (excludes resumed bytes).
    pub moved: AtomicU64,
    pub started: Instant,
    pub state: Mutex<TransferState>,
    pub finished: AtomicBool,
    /// User pressed Pause (a cancel that keeps partial files for resume).
    pub paused: AtomicBool,
    /// Reason the other side gave when it cancelled.
    pub remote_reason: Mutex<Option<String>>,
    pub peer_fp: Mutex<Option<Fingerprint>>,
}

impl TransferCtl {
    pub fn new(id: TransferId, incoming: bool, peer_name: String, title: String, link: LinkKind) -> Self {
        Self {
            id,
            incoming,
            peer_name: Mutex::new(peer_name),
            title,
            link,
            cancel: CancellationToken::new(),
            user_cancelled: AtomicBool::new(false),
            total: AtomicU64::new(0),
            done: AtomicU64::new(0),
            moved: AtomicU64::new(0),
            started: Instant::now(),
            state: Mutex::new(TransferState::Connecting),
            finished: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            remote_reason: Mutex::new(None),
            peer_fp: Mutex::new(None),
        }
    }

    pub fn add_progress(&self, n: u64) {
        self.done.fetch_add(n, Ordering::Relaxed);
        self.moved.fetch_add(n, Ordering::Relaxed);
    }

    pub fn set_state(&self, s: TransferState) {
        *self.state.lock() = s;
    }

    pub fn state(&self) -> TransferState {
        *self.state.lock()
    }

    /// What we tell the other side (and show locally) when this side stops.
    pub fn cancel_reason(&self) -> String {
        if self.paused.load(Ordering::Acquire) {
            PAUSED_REASON.into()
        } else if self.incoming {
            "Cancelled by receiver".into()
        } else {
            "Cancelled by sender".into()
        }
    }
}

/// Cancel reason that means "keep partial files, the sender will resume".
pub const PAUSED_REASON: &str = "Paused";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_math() {
        let cs = 4;
        assert_eq!(chunk_count(0, cs), 0);
        assert_eq!(chunk_count(1, cs), 1);
        assert_eq!(chunk_count(4, cs), 1);
        assert_eq!(chunk_count(5, cs), 2);
        assert_eq!(chunk_len(5, cs, 0), 4);
        assert_eq!(chunk_len(5, cs, 1), 1);
        assert_eq!(chunk_len(8, cs, 1), 4);
    }
}
