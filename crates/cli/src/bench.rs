//! Benchmarks: test data generator, engine benchmark (two engines in this process,
//! optionally through a simulated link), raw TCP network benchmark, process stats.

use anyhow::{bail, Context, Result};
use sharee_core::metrics::METRICS;
use sharee_core::settings::ReceiveMode;
use sharee_core::util::format_bytes;
use sharee_core::*;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

// ---------------------------------------------------------------- process stats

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

/// 1 ms timer resolution so the simulated link's pacing and delays are accurate.
pub fn fine_timers() {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
}

pub fn cpus() -> f64 {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64
}

const MB: f64 = 1_000_000.0;

// ---------------------------------------------------------------- data generator

struct XorShift(u64);
impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn fill(&mut self, buf: &mut [u8]) {
        for c in buf.chunks_mut(8) {
            let v = self.next().to_le_bytes();
            c.copy_from_slice(&v[..c.len()]);
        }
    }
}

/// Writes `files` files of random (incompressible) data totalling `total_mb` MB, with
/// sizes spread log-uniformly between `min_kb` and `max_kb` (then scaled to the total),
/// 100 files per sub-folder. One file when `files == 1`.
pub fn gen(dir: &Path, files: u32, total_mb: u64, min_kb: u64, max_kb: u64) -> Result<()> {
    if files == 0 {
        bail!("--files must be at least 1");
    }
    let total = total_mb * 1_000_000;
    let mut rng = XorShift(0x5eed_1234_abcd_9876);
    let sizes: Vec<u64> = if files == 1 {
        vec![total]
    } else {
        let (lo, hi) = ((min_kb.max(1) * 1024) as f64, (max_kb.max(min_kb.max(1)) * 1024) as f64);
        let raw: Vec<f64> = (0..files)
            .map(|_| {
                let u = (rng.next() >> 11) as f64 / (1u64 << 53) as f64;
                (lo.ln() + u * (hi.ln() - lo.ln())).exp()
            })
            .collect();
        let sum: f64 = raw.iter().sum();
        let mut v: Vec<u64> = raw.iter().map(|r| (r * total as f64 / sum) as u64).collect();
        let diff = total as i64 - v.iter().sum::<u64>() as i64;
        v[0] = (v[0] as i64 + diff).max(0) as u64;
        v
    };
    std::fs::create_dir_all(dir)?;
    let jobs: Vec<(PathBuf, u64, u64)> = sizes
        .iter()
        .enumerate()
        .map(|(i, &sz)| {
            let p = if files == 1 {
                dir.join("big.bin")
            } else {
                dir.join(format!("d{:03}", i / 100)).join(format!("file{:05}.bin", i))
            };
            (p, sz, 0x9E37_79B9_7F4A_7C15 ^ (i as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03))
        })
        .collect();
    let next = AtomicU64::new(0);
    let t = Instant::now();
    std::thread::scope(|sc| -> Result<()> {
        let mut hs = Vec::new();
        for _ in 0..4 {
            hs.push(sc.spawn(|| -> Result<()> {
                let mut buf = vec![0u8; 1 << 20];
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                    let Some((p, sz, seed)) = jobs.get(i) else { return Ok(()) };
                    if let Some(d) = p.parent() {
                        std::fs::create_dir_all(d)?;
                    }
                    let mut f = std::fs::File::create(p)?;
                    let mut rng = XorShift(*seed | 1);
                    let mut left = *sz;
                    while left > 0 {
                        let n = left.min(buf.len() as u64) as usize;
                        rng.fill(&mut buf[..n]);
                        f.write_all(&buf[..n])?;
                        left -= n as u64;
                    }
                }
            }));
        }
        for h in hs {
            h.join().map_err(|_| anyhow::anyhow!("generator thread panicked"))??;
        }
        Ok(())
    })?;
    let min = sizes.iter().min().copied().unwrap_or(0);
    let max = sizes.iter().max().copied().unwrap_or(0);
    println!(
        "Wrote {} files, {} (smallest {}, largest {}) to {} in {:.1}s",
        files,
        format_bytes(total),
        format_bytes(min),
        format_bytes(max),
        dir.display(),
        t.elapsed().as_secs_f64()
    );
    Ok(())
}

/// (files, bytes) under the given paths.
fn count(paths: &[PathBuf]) -> (u64, u64) {
    fn walk(p: &Path, acc: &mut (u64, u64)) {
        if let Ok(md) = std::fs::metadata(p) {
            if md.is_dir() {
                if let Ok(rd) = std::fs::read_dir(p) {
                    for e in rd.flatten() {
                        walk(&e.path(), acc);
                    }
                }
            } else {
                acc.0 += 1;
                acc.1 += md.len();
            }
        }
    }
    let mut acc = (0, 0);
    for p in paths {
        walk(p, &mut acc);
    }
    acc
}

// ---------------------------------------------------------------- simulated link

/// Paces bytes through a link of fixed rate shared by every connection (one direction).
struct Pacer {
    bytes_per_sec: f64,
    next: parking_lot::Mutex<Instant>,
}

impl Pacer {
    async fn take(&self, n: usize) {
        let until = {
            let mut nx = self.next.lock();
            let start = (*nx).max(Instant::now());
            *nx = start + Duration::from_secs_f64(n as f64 / self.bytes_per_sec);
            *nx
        };
        tokio::time::sleep_until(until.into()).await;
    }
}

async fn pipe(
    mut r: tokio::net::tcp::OwnedReadHalf,
    mut w: tokio::net::tcp::OwnedWriteHalf,
    pacer: Arc<Pacer>,
    delay: Duration,
) {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<(Instant, Vec<u8>)>(64);
    let writer = tokio::spawn(async move {
        while let Some((at, buf)) = rx.recv().await {
            tokio::time::sleep_until(at.into()).await;
            if w.write_all(&buf).await.is_err() {
                break;
            }
        }
        let _ = w.shutdown().await;
    });
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pacer.take(n).await;
        if tx.send((Instant::now() + delay, buf[..n].to_vec())).await.is_err() {
            break;
        }
    }
    drop(tx);
    let _ = writer.await;
}

/// Starts a TCP proxy to `target` that limits throughput to `mbit` Mbit/s per direction
/// (shared by all connections, like one Wi-Fi/Ethernet link) and adds `rtt_ms` round trip.
pub async fn start_link(target: SocketAddr, mbit: f64, rtt_ms: f64) -> Result<SocketAddr> {
    let l = TcpListener::bind("127.0.0.1:0").await?;
    let addr = l.local_addr()?;
    let rate = mbit * 1_000_000.0 / 8.0;
    let up = Arc::new(Pacer { bytes_per_sec: rate, next: parking_lot::Mutex::new(Instant::now()) });
    let down = Arc::new(Pacer { bytes_per_sec: rate, next: parking_lot::Mutex::new(Instant::now()) });
    let delay = Duration::from_secs_f64(rtt_ms / 2000.0);
    tokio::spawn(async move {
        while let Ok((c, _)) = l.accept().await {
            let (up, down) = (up.clone(), down.clone());
            tokio::spawn(async move {
                let Ok(s) = TcpStream::connect(target).await else { return };
                let _ = c.set_nodelay(true);
                let _ = s.set_nodelay(true);
                let (cr, cw) = c.into_split();
                let (sr, sw) = s.into_split();
                tokio::join!(pipe(cr, sw, up, delay), pipe(sr, cw, down, delay));
            });
        }
    });
    Ok(addr)
}

// ---------------------------------------------------------------- engine benchmark

pub struct BenchOpts {
    pub paths: Vec<PathBuf>,
    pub size_mb: u64,
    pub streams: u8,
    pub chunk_kb: u32,
    pub link_mbit: f64,
    pub rtt_ms: f64,
    pub runs: u32,
    pub label: String,
}

async fn send_quiet(e: &Engine, rx: &mut tokio::sync::mpsc::UnboundedReceiver<EngineEvent>, req: SendRequest) -> Result<TransferResult> {
    let id = e.send(req)?;
    while let Some(ev) = rx.recv().await {
        if let EngineEvent::Finished(r) = ev {
            if r.id == id {
                return Ok(r);
            }
        }
    }
    bail!("engine stopped")
}

pub async fn bench(o: BenchOpts) -> Result<()> {
    fine_timers();
    let tmp = tempfile::tempdir()?;
    let paths = if o.paths.is_empty() {
        let dir = tmp.path().join("src");
        gen(&dir, 1, o.size_mb, 0, 0)?;
        vec![dir.join("big.bin")]
    } else {
        o.paths.clone()
    };
    let (files, bytes) = count(&paths);
    if bytes == 0 && files == 0 {
        bail!("nothing to send in {:?}", paths);
    }
    let out = tmp.path().join("out");
    let mk = |name: &str| -> Result<AppPaths> { Ok(AppPaths::new(tmp.path().join(name))?) };
    let (a, mut arx) = Engine::start(mk("a")?, StartOptions { port: Some(0), discovery: false }).await?;
    let (b, mut brx) = Engine::start(mk("b")?, StartOptions { port: Some(0), discovery: false }).await?;
    let mut sa = a.settings();
    sa.parallel_streams = o.streams;
    sa.chunk_size_kib = o.chunk_kb;
    a.update_settings(sa.clone())?;
    let mut sb = b.settings();
    sb.save_dir = out.clone();
    sb.receive_mode = ReceiveMode::Everyone;
    b.update_settings(sb)?;
    let b2 = b.clone();
    tokio::spawn(async move {
        while let Some(ev) = brx.recv().await {
            if let EngineEvent::Incoming(r) = ev {
                b2.respond(r.transfer, Decision::accept());
            }
        }
    });
    let mut target: SocketAddr = format!("127.0.0.1:{}", b.port()).parse()?;
    let link = if o.link_mbit > 0.0 {
        target = start_link(target, o.link_mbit, o.rtt_ms).await?;
        format!("simulated {} Mbit/s, {} ms RTT", o.link_mbit, o.rtt_ms)
    } else {
        "loopback".to_string()
    };
    println!(
        "Benchmark: {} files, {} | {} | streams {} | chunk {} KiB",
        files,
        format_bytes(bytes),
        link,
        if o.streams == 0 { "auto".to_string() } else { o.streams.to_string() },
        sa.chunk_size() / 1024
    );
    for run in 1..=o.runs.max(1) {
        let _ = std::fs::remove_dir_all(&out);
        METRICS.reset();
        let mem = MemSampler::start();
        let p0 = proc_stats();
        let t = Instant::now();
        let route = Route::Tcp { addrs: vec![target], link: if o.link_mbit > 0.0 { LinkKind::Lan } else { LinkKind::Loopback } };
        let r = send_quiet(&a, &mut arx, SendRequest { route, expect: Some(b.device_id()), peer_name: "bench".into(), paths: paths.clone(), text: None }).await?;
        let wall = t.elapsed().as_secs_f64();
        let p1 = proc_stats();
        let (peak_ws, peak_priv) = mem.finish();
        if r.state != TransferState::Done {
            bail!("transfer ended: {} {}", r.state.label(), r.message);
        }
        let (rf, rb) = count(&[out.clone()]);
        if rb != bytes || rf != files {
            bail!("received {rf} files / {rb} bytes, expected {files} / {bytes}");
        }
        let cpu = p1.cpu_secs - p0.cpu_secs;
        println!(
            "RESULT label={} run={} files={} bytes={} secs={:.2} MBps={:.1} files_per_s={:.0} cpu_s={:.2} cpu_pct_machine={:.1} cores_busy={:.2} peak_ws_mb={:.0} peak_priv_mb={:.0}",
            o.label,
            run,
            files,
            bytes,
            wall,
            bytes as f64 / MB / wall,
            files as f64 / wall,
            cpu,
            cpu / wall / cpus() * 100.0,
            cpu / wall,
            peak_ws as f64 / MB,
            peak_priv as f64 / MB
        );
        let snap = METRICS.snapshot();
        for (name, desc, v) in snap.rows() {
            if v == 0 {
                continue;
            }
            if name.ends_with("_ns") {
                println!("    {:<22} {:>9.2} s   {}", name.trim_end_matches("_ns"), v as f64 / 1e9, desc);
            } else {
                println!("    {:<22} {:>9}     {}", name, v, desc);
            }
        }
        let _ = std::io::stdout().flush();
    }
    let _ = std::fs::remove_dir_all(&out);
    a.shutdown();
    b.shutdown();
    Ok(())
}

/// Copies the paths with the OS file copy (4 threads): the disk-only ceiling.
pub fn disk_copy(paths: &[PathBuf]) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut list: Vec<(PathBuf, PathBuf)> = Vec::new();
    fn walk(p: &Path, rel: PathBuf, out: &mut Vec<(PathBuf, PathBuf)>) {
        if p.is_dir() {
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    walk(&e.path(), rel.join(e.file_name()), out);
                }
            }
        } else {
            out.push((p.to_path_buf(), rel));
        }
    }
    for p in paths {
        walk(p, PathBuf::from(p.file_name().unwrap_or_default()), &mut list);
    }
    let (_, bytes) = count(paths);
    let next = AtomicU64::new(0);
    let p0 = proc_stats();
    let t = Instant::now();
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                let Some((src, rel)) = list.get(i) else { return };
                let dst = tmp.path().join(rel);
                if let Some(d) = dst.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                std::fs::copy(src, &dst).expect("copy failed");
            });
        }
    });
    let wall = t.elapsed().as_secs_f64();
    let cpu = proc_stats().cpu_secs - p0.cpu_secs;
    println!(
        "RESULT label=disk-copy files={} bytes={} secs={:.2} MBps={:.1} cpu_s={:.2}",
        list.len(),
        bytes,
        wall,
        bytes as f64 / MB / wall,
        cpu
    );
    Ok(())
}

// ---------------------------------------------------------------- raw TCP benchmark

fn tune(s: &TcpStream, os_buffers: bool) {
    let r = socket2::SockRef::from(s);
    let _ = r.set_nodelay(true);
    if !os_buffers {
        let _ = r.set_send_buffer_size(4 << 20);
        let _ = r.set_recv_buffer_size(4 << 20);
    }
}

/// Accepts netbench clients: counts bytes until EOF, then replies with the count.
pub async fn netbench_server(l: TcpListener, os_buffers: bool) {
    while let Ok((mut s, _)) = l.accept().await {
        tune(&s, os_buffers);
        tokio::spawn(async move {
            let mut buf = vec![0u8; 1 << 20];
            let mut n = 0u64;
            loop {
                match s.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(k) => n += k as u64,
                }
            }
            let _ = s.write_all(&n.to_le_bytes()).await;
            let _ = s.shutdown().await;
        });
    }
}

/// Sends as fast as possible on `streams` connections for `secs` seconds; returns MB/s
/// counted by the receiver.
pub async fn netbench_client(addr: SocketAddr, streams: usize, secs: f64, os_buffers: bool) -> Result<f64> {
    let t = Instant::now();
    let deadline = t + Duration::from_secs_f64(secs);
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..streams.max(1) {
        set.spawn(async move {
            let mut s = TcpStream::connect(addr).await.with_context(|| format!("connecting to {addr}"))?;
            tune(&s, os_buffers);
            let buf = vec![0xA5u8; 1 << 20];
            while Instant::now() < deadline {
                s.write_all(&buf).await?;
            }
            s.shutdown().await?;
            let mut n = [0u8; 8];
            s.read_exact(&mut n).await?;
            anyhow::Ok(u64::from_le_bytes(n))
        });
    }
    let mut total = 0u64;
    while let Some(r) = set.join_next().await {
        total += r??;
    }
    Ok(total as f64 / MB / t.elapsed().as_secs_f64())
}

pub async fn netbench(target: Option<String>, port: u16, streams: usize, secs: f64, link_mbit: f64, rtt_ms: f64, os_buffers: bool) -> Result<()> {
    fine_timers();
    match target.as_deref() {
        Some("serve") => {
            let l = TcpListener::bind(("0.0.0.0", port)).await?;
            println!("netbench server listening on port {} (Ctrl+C to stop)", l.local_addr()?.port());
            netbench_server(l, os_buffers).await;
            Ok(())
        }
        Some(addr) => {
            let addr: SocketAddr = if addr.contains(':') { addr.parse()? } else { format!("{addr}:{port}").parse()? };
            for n in streams_list(streams) {
                let p0 = proc_stats();
                let mbps = netbench_client(addr, n, secs, os_buffers).await?;
                let cpu = proc_stats().cpu_secs - p0.cpu_secs;
                println!("RESULT label=netbench target={addr} streams={n} MBps={mbps:.1} Mbit={:.0} sender_cpu_s={cpu:.2}", mbps * 8.0);
            }
            Ok(())
        }
        None => {
            // In-process: loopback, or through the simulated link.
            let l = TcpListener::bind("127.0.0.1:0").await?;
            let mut addr = l.local_addr()?;
            tokio::spawn(netbench_server(l, os_buffers));
            let what = if link_mbit > 0.0 {
                addr = start_link(addr, link_mbit, rtt_ms).await?;
                format!("simulated {link_mbit} Mbit/s, {rtt_ms} ms RTT")
            } else {
                "loopback".into()
            };
            for n in streams_list(streams) {
                let p0 = proc_stats();
                let mbps = netbench_client(addr, n, secs, os_buffers).await?;
                let cpu = proc_stats().cpu_secs - p0.cpu_secs;
                println!("RESULT label=netbench link=\"{what}\" streams={n} MBps={mbps:.1} cpu_s={cpu:.2}");
            }
            Ok(())
        }
    }
}

fn streams_list(n: usize) -> Vec<usize> {
    if n == 0 {
        vec![1, 2, 4, 8]
    } else {
        vec![n]
    }
}
