//! Pipeline counters for profiling transfers: time spent in each stage (nanoseconds,
//! summed over all threads) and item counts. Updating a counter is one relaxed atomic
//! add, so they stay on in release builds. `sharee-cli bench` prints them.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

macro_rules! counters {
    ($($name:ident: $desc:literal),* $(,)?) => {
        pub struct Metrics { $(pub $name: AtomicU64,)* }

        #[derive(Debug, Clone, Default)]
        pub struct Snapshot { $(pub $name: u64,)* }

        impl Metrics {
            pub const fn new() -> Self {
                Self { $($name: AtomicU64::new(0),)* }
            }
            pub fn snapshot(&self) -> Snapshot {
                Snapshot { $($name: self.$name.load(Relaxed),)* }
            }
            pub fn reset(&self) {
                $(self.$name.store(0, Relaxed);)*
            }
        }

        impl Snapshot {
            /// (name, description, value) for every counter.
            pub fn rows(&self) -> Vec<(&'static str, &'static str, u64)> {
                vec![$((stringify!($name), $desc, self.$name),)*]
            }
        }
    };
}

counters! {
    send_disk_read_ns: "sender: open + read files",
    send_hash_ns: "sender: BLAKE3 hashing",
    send_wait_disk_ns: "sender: network idle, waiting for disk",
    send_net_write_ns: "sender: encrypt + socket write (incl. backpressure)",
    send_chunks: "sender: chunks sent",
    send_files_batched: "sender: small files sent in batches",
    recv_net_read_ns: "receiver: socket read + decrypt (incl. waiting for data)",
    recv_hash_ns: "receiver: BLAKE3 verify",
    recv_disk_write_ns: "receiver: disk writes",
    recv_file_open_ns: "receiver: create/open part files",
    recv_file_close_ns: "receiver: set time + close files",
    recv_wait_write_ns: "receiver: network paused, waiting for disk writer",
    recv_chunks: "receiver: chunks received",
    recv_prepare_ns: "receiver: prepare before Accept",
    recv_finalize_ns: "receiver: finalize after last byte",
}

pub static METRICS: Metrics = Metrics::new();

/// Adds the time elapsed since `t` to counter `c`.
#[inline]
pub fn add_since(c: &AtomicU64, t: Instant) {
    c.fetch_add(t.elapsed().as_nanos() as u64, Relaxed);
}

#[inline]
pub fn inc(c: &AtomicU64, n: u64) {
    c.fetch_add(n, Relaxed);
}
