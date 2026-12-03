use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Token bucket shared by all outgoing streams (Settings → bandwidth limit).
pub struct RateLimiter {
    bytes_per_sec: AtomicU64,
    state: tokio::sync::Mutex<(Instant, f64)>,
}

impl RateLimiter {
    pub fn new(bytes_per_sec: u64) -> Self {
        Self {
            bytes_per_sec: AtomicU64::new(bytes_per_sec),
            state: tokio::sync::Mutex::new((Instant::now(), 0.0)),
        }
    }

    pub fn set(&self, bytes_per_sec: u64) {
        self.bytes_per_sec.store(bytes_per_sec, Ordering::Relaxed);
    }

    pub async fn acquire(&self, n: usize) {
        let bps = self.bytes_per_sec.load(Ordering::Relaxed);
        if bps == 0 {
            return;
        }
        let wait = {
            let mut st = self.state.lock().await;
            let now = Instant::now();
            let refill = now.duration_since(st.0).as_secs_f64() * bps as f64;
            let tokens = (st.1 + refill).min(bps as f64 / 4.0) - n as f64;
            *st = (now, tokens);
            if tokens < 0.0 {
                Duration::from_secs_f64(-tokens / bps as f64)
            } else {
                Duration::ZERO
            }
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn limits_rate() {
        let r = RateLimiter::new(1_000_000);
        let t = Instant::now();
        for _ in 0..5 {
            r.acquire(100_000).await;
        }
        // 500 KB at 1 MB/s with a 250 KB burst ≈ 0.25 s minimum.
        assert!(t.elapsed() >= Duration::from_millis(200), "{:?}", t.elapsed());
        let u = RateLimiter::new(0);
        let t = Instant::now();
        u.acquire(10_000_000).await;
        assert!(t.elapsed() < Duration::from_millis(50));
    }
}
