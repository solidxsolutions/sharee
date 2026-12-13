//! Transfer engine: scanning sources, chunking, parallel streams, resume.

pub mod bitmap;
pub mod fileio;
pub mod handles;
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

/// Buffers for small files: one size, so they are reused rather than grown.
pub(crate) const SMALL_BUF: usize = 256 * 1024;

/// Reusable I/O buffers in two size classes (small files / full chunks), so a transfer
/// neither allocates and zeroes a buffer per chunk nor lets a tiny file pin a big one.
pub(crate) struct BufPool {
    small: Mutex<Vec<Vec<u8>>>,
    big: Mutex<Vec<Vec<u8>>>,
    big_len: usize,
    keep_big: usize,
}

impl BufPool {
    /// `big_len`: largest buffer needed (a chunk plus framing); `budget`: the transfer's
    /// memory budget, which bounds how many big buffers are worth keeping.
    pub fn new(big_len: usize, budget: usize) -> Self {
        Self {
            small: Mutex::new(Vec::new()),
            big: Mutex::new(Vec::new()),
            big_len,
            keep_big: budget / big_len.max(1) + 2,
        }
    }

    /// Size of the buffer [`get`](Self::get) returns for `len` bytes: charge this
    /// against the memory budget.
    pub fn class(&self, len: usize) -> usize {
        if len <= SMALL_BUF {
            SMALL_BUF
        } else {
            self.big_len.max(len)
        }
    }

    /// A buffer of `class(len)` bytes. Its contents are unspecified (old data).
    pub fn get(&self, len: usize) -> Vec<u8> {
        let c = self.class(len);
        let list = if c == SMALL_BUF { &self.small } else { &self.big };
        let mut v = list.lock().pop().unwrap_or_default();
        if v.len() < c {
            v.resize(c, 0);
        }
        v
    }

    pub fn put(&self, v: Vec<u8>) {
        if v.len() == SMALL_BUF {
            let mut f = self.small.lock();
            if f.len() < 64 {
                f.push(v);
            }
        } else if v.len() >= self.big_len {
            let mut f = self.big.lock();
            if f.len() < self.keep_big {
                f.push(v);
            }
        }
    }
}

/// Memory a transfer may hold in chunks that are read but not yet sent (sender), or
/// received but not yet written (receiver). Bounds RAM and provides backpressure.
pub(crate) fn memory_budget(chunk_size: u32) -> usize {
    (chunk_size as usize * 12).clamp(32 << 20, 96 << 20)
}

/// Semaphore permits are counted in KiB so a budget fits in a u32.
pub(crate) fn kib_permits(bytes: usize) -> u32 {
    (bytes.div_ceil(1024)).max(1) as u32
}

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
