//! CPU and memory used by this process, reported after each transfer.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default)]
pub struct ProcStats {
    /// User + kernel CPU time of this process, seconds.
    pub cpu_secs: f64,
    pub working_set: u64,
    pub private_bytes: u64,
}

#[cfg(windows)]
pub fn proc_stats() -> ProcStats {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let secs = |f: FILETIME| (((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) as f64 / 1e7;
    unsafe {
        let h = GetCurrentProcess();
        let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut c, mut e, mut k, mut u) = (z, z, z, z);
        GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u);
        let mut m: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        m.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        K32GetProcessMemoryInfo(h, &mut m as *mut _ as *mut _, m.cb);
        ProcStats {
            cpu_secs: secs(k) + secs(u),
            working_set: m.WorkingSetSize as u64,
            private_bytes: m.PrivateUsage as u64,
        }
    }
}

#[cfg(not(windows))]
pub fn proc_stats() -> ProcStats {
    ProcStats::default()
}

/// Samples memory every 50 ms to find the peak during one measured run.
pub struct MemSampler {
    stop: Arc<AtomicBool>,
    peak_ws: Arc<AtomicU64>,
    peak_priv: Arc<AtomicU64>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MemSampler {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let peak_ws = Arc::new(AtomicU64::new(0));
        let peak_priv = Arc::new(AtomicU64::new(0));
        let (s, w, p) = (stop.clone(), peak_ws.clone(), peak_priv.clone());
        let handle = std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                let st = proc_stats();
                w.fetch_max(st.working_set, Ordering::Relaxed);
                p.fetch_max(st.private_bytes, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        Self { stop, peak_ws, peak_priv, handle: Some(handle) }
    }
    /// (peak working set, peak private bytes)
    pub fn finish(mut self) -> (u64, u64) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let st = proc_stats();
        (
            self.peak_ws.load(Ordering::Relaxed).max(st.working_set),
            self.peak_priv.load(Ordering::Relaxed).max(st.private_bytes),
        )
    }
}

pub fn cpus() -> f64 {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64
}
