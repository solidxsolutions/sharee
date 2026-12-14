//! Outgoing transfers: offer → accept → N parallel data streams → AllSent → Complete.
//!
//! Pipeline: a read-ahead stage opens and reads up to [`READ_AHEAD_OPS`] chunks at
//! once (opening files is latency-bound on Windows: antivirus scans each file on first
//! open, so many must be in flight) within a memory budget, hashes them, and queues
//! them ready to send. Every data stream pulls the next ready chunk from that shared
//! queue, so disk reads, hashing, encryption and the network all overlap. The number
//! of streams grows while each extra stream still raises throughput.

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::fs::File;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

use crate::engine::{Dialer, End, Inner, LinkKind, SendRequest, TransferState};
use crate::identity::{DeviceId, Fingerprint};
use crate::protocol::*;
use crate::settings::Compression;
use crate::transfer::bitmap::Bitmap;
use crate::transfer::scan::SourceItem;
use crate::transfer::{chunk_count, chunk_len, fileio, kib_permits, memory_budget, BufPool, TransferCtl, PAUSED_REASON};

/// Chunk reads (each may open a file) in flight at once.
const READ_AHEAD_OPS: usize = 32;
/// Room reserved in front of each read buffer for the chunk's frame header, so the
/// header and payload go to TLS in one write (one record stream, no extra copy).
const HDR_ROOM: usize = 64;
/// Most data streams a transfer will use.
const MAX_STREAMS: usize = 8;

#[derive(Clone, Copy, Debug)]
struct ChunkRef {
    item: u32,
    index: u32,
}

/// A chunk read from disk, framed and ready for the wire: `buf[start..end]`.
struct ReadyChunk {
    raw_len: u32,
    buf: Vec<u8>,
    start: usize,
    end: usize,
    /// Memory-budget permit, released once the chunk is on the wire.
    _mem: Option<OwnedSemaphorePermit>,
}

struct SendCtx {
    inner: Arc<Inner>,
    ctl: Arc<TransferCtl>,
    sources: Arc<Vec<SourceItem>>,
    chunk_size: u32,
    compression: Compression,
    /// Per-item open handle; per-item locks so files open in parallel.
    files: Vec<Mutex<Option<Arc<File>>>>,
    reads_left: Vec<AtomicU32>,
    pool: BufPool,
    /// Chunks ready to send, shared by every data stream.
    ready: tokio::sync::Mutex<mpsc::Receiver<Result<ReadyChunk>>>,
    /// The receiver expects pings on idle streams (protocol 2+).
    keepalive: bool,
}

/// Ping an idle data stream this often (receivers drop streams silent for 45 s).
const KEEPALIVE: Duration = Duration::from_secs(10);

fn open_for_read(path: &std::path::Path) -> std::io::Result<File> {
    if let Some(h) = crate::transfer::handles::get(path) {
        return h.file.try_clone();
    }
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        o.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    }
    o.open(path)
}

impl SendCtx {
    fn file_for(&self, item: u32) -> std::io::Result<Arc<File>> {
        let mut slot = self.files[item as usize].lock();
        if let Some(f) = &*slot {
            return Ok(f.clone());
        }
        let f = Arc::new(open_for_read(&self.sources[item as usize].abs)?);
        *slot = Some(f.clone());
        Ok(f)
    }

    fn release(&self, item: u32) {
        if self.reads_left[item as usize].fetch_sub(1, Ordering::AcqRel) == 1 {
            self.files[item as usize].lock().take();
        }
    }

    /// Reads, hashes and frames one chunk (blocking).
    fn read_chunk(&self, c: ChunkRef) -> Result<ReadyChunk> {
        let src = &self.sources[c.item as usize];
        let len = chunk_len(src.offer.size, self.chunk_size, c.index) as usize;
        let offset = c.index as u64 * self.chunk_size as u64;
        let mut buf = self.pool.get(HDR_ROOM + len);
        let res = self
            .file_for(c.item)
            .and_then(|f| fileio::read_exact_at(&f, &mut buf[HDR_ROOM..HDR_ROOM + len], offset));
        self.release(c.item);
        res.with_context(|| format!("reading {}", src.abs.display()))?;

        let data = &buf[HDR_ROOM..HDR_ROOM + len];
        let hash = *blake3::hash(data).as_bytes();
        let mut header = ChunkHeader {
            item: c.item,
            index: c.index,
            len: len as u32,
            raw_len: len as u32,
            compressed: false,
            hash,
        };
        if should_compress(self.compression, data) {
            let z = lz4_flex::block::compress(data);
            if z.len() < len - len / 10 {
                header.len = z.len() as u32;
                header.compressed = true;
                buf[HDR_ROOM..HDR_ROOM + z.len()].copy_from_slice(&z);
            }
        }
        let end = HDR_ROOM + header.len as usize;
        let frame = encode_frame(&Frame::Chunk(header))?;
        debug_assert!(frame.len() <= HDR_ROOM);
        let start = HDR_ROOM - frame.len();
        buf[start..HDR_ROOM].copy_from_slice(&frame);
        Ok(ReadyChunk { raw_len: len as u32, buf, start, end, _mem: None })
    }
}

/// Sample the middle of each large chunk, away from file headers. Mixed
/// folders and archives can switch strategy without a second pass over disk.
/// The final full-chunk check still rejects marginal or negative savings.
fn should_compress(mode: Compression, data: &[u8]) -> bool {
    const SAMPLE: usize = 4096;
    match mode {
        Compression::Off => false,
        Compression::On => data.len() >= 1024,
        Compression::Auto if data.len() < 16 * 1024 => false,
        Compression::Auto => {
            let start = (data.len() - SAMPLE) / 2;
            let sample = &data[start..start + SAMPLE];
            let mut scratch = [0u8; lz4_flex::block::get_maximum_output_size(SAMPLE)];
            lz4_flex::block::compress_into(sample, &mut scratch)
                .is_ok_and(|n| n <= SAMPLE * 4 / 5)
        }
    }
}

#[test]
fn probes_compressible_chunks_without_touching_tiny_files() {
    assert!(should_compress(Compression::Auto, &[42; 16384]));
    assert!(!should_compress(Compression::Auto, &[42; 1024]));
    assert!(!should_compress(Compression::Off, &[42; 16384]));
    let mut random = [0u8; 16384];
    blake3::Hasher::new().finalize_xof().fill(&mut random);
    assert!(!should_compress(Compression::Auto, &random));
}

/// Reads chunks in queue order with up to READ_AHEAD_OPS reads in flight and at most
/// `budget` bytes read-but-unsent, handing them to the data streams as they complete.
async fn read_ahead(ctx: Arc<SendCtx>, queue: Vec<ChunkRef>, tx: mpsc::Sender<Result<ReadyChunk>>, budget: usize) {
    let mem = Arc::new(Semaphore::new(kib_permits(budget) as usize));
    let ops = Arc::new(Semaphore::new(READ_AHEAD_OPS));
    let mut set = tokio::task::JoinSet::new();
    for c in queue {
        if ctx.ctl.cancel.is_cancelled() || tx.is_closed() {
            break;
        }
        let len = chunk_len(ctx.sources[c.item as usize].offer.size, ctx.chunk_size, c.index) as usize;
        let need = kib_permits(ctx.pool.class(len + HDR_ROOM)).min(kib_permits(budget));
        let Ok(mem_permit) = mem.clone().acquire_many_owned(need).await else { break };
        let Ok(op) = ops.clone().acquire_owned().await else { break };
        let (ctx2, tx2) = (ctx.clone(), tx.clone());
        set.spawn(async move {
            let r = tokio::task::spawn_blocking(move || ctx2.read_chunk(c))
                .await
                .unwrap_or_else(|e| Err(anyhow!("read task failed: {e}")));
            drop(op);
            let failed = r.is_err();
            let _ = tx2
                .send(r.map(|mut rc| {
                    rc._mem = Some(mem_permit);
                    rc
                }))
                .await;
            failed
        });
        while let Some(r) = set.try_join_next() {
            if matches!(r, Ok(true)) {
                return;
            }
        }
    }
    while set.join_next().await.is_some() {}
}

/// Sends ready chunks on one stream until the read-ahead queue is drained.
async fn pump<W: AsyncWrite + Unpin + ?Sized>(ctx: Arc<SendCtx>, w: &mut W) -> Result<()> {
    loop {
        // While waiting for the disk (e.g. antivirus scanning a big file), ping so the
        // receiver can tell an idle stream from a dead one.
        let next = loop {
            match timeout(KEEPALIVE, async { ctx.ready.lock().await.recv().await }).await {
                Ok(n) => break n,
                Err(_) if ctx.keepalive => send_frame(w, &Frame::Ping).await?,
                Err(_) => {}
            }
        };
        let Some(r) = next else { break };
        let c = r.map_err(|e| anyhow::Error::new(DiskError(format!("{e:#}"))))?;
        ctx.inner.limiter.acquire(c.end - c.start).await;
        w.write_all(&c.buf[c.start..c.end]).await?;
        ctx.ctl.add_progress(c.raw_len as u64);
        ctx.pool.put(c.buf);
    }
    send_frame(w, &Frame::StreamDone).await?;
    Ok(())
}

async fn data_worker(ctx: Arc<SendCtx>, dialer: Dialer, peer_fp: Fingerprint) -> Result<()> {
    let (mut s, fp) = dialer.open_tls(&ctx.inner).await.context("opening data stream")?;
    if fp != peer_fp {
        bail!("Security check failed: data stream reached a different device");
    }
    send_frame(
        &mut s,
        &Frame::Hello(ctx.inner.hello(Role::Data {
            transfer: ctx.ctl.id,
        })),
    )
    .await?;
    pump(ctx, &mut s).await?;
    s.flush().await?;
    let _ = s.shutdown().await;
    // Wait for the receiver to close its side: closing with unread bytes would make
    // Windows send RST, which can destroy data the receiver has not read yet.
    let mut buf = [0u8; 512];
    let _ = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match s.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
    .await;
    Ok(())
}

pub(crate) async fn run_send(
    inner: Arc<Inner>,
    ctl: Arc<TransferCtl>,
    req: SendRequest,
    sources: Vec<SourceItem>,
) -> End {
    match send_inner(&inner, &ctl, req, sources).await {
        Ok(end) => end,
        Err(e) => {
            if ctl.user_cancelled.load(Ordering::Acquire) {
                End::Cancelled(ctl.cancel_reason())
            } else if let Some(r) = ctl.remote_reason.lock().clone() {
                End::Cancelled(r)
            } else {
                End::Failed(format!("{e:#}"))
            }
        }
    }
}

/// Initial stream count before size, route and receiver caps.
fn initial_streams(link: LinkKind) -> usize {
    match link {
        // Extra streams cost almost nothing and measured best on LAN links; growing
        // one at a time was too easily fooled by throughput noise.
        LinkKind::Lan | LinkKind::Loopback => MAX_STREAMS,
        LinkKind::WifiDirect => 4,
        LinkKind::Bluetooth => 1,
    }
}

/// Adds a stream while the last one raised throughput by at least this factor.
const GROW_GAIN: f64 = 1.08;
const GROW_EVERY: Duration = Duration::from_millis(1000);

async fn send_inner(
    inner: &Arc<Inner>,
    ctl: &Arc<TransferCtl>,
    req: SendRequest,
    sources: Vec<SourceItem>,
) -> Result<End> {
    let settings = inner.settings.read().clone();
    let chunk_size = settings.chunk_size();
    let total: u64 = sources.iter().map(|s| s.offer.size).sum();
    ctl.total.store(total, Ordering::Relaxed);
    let link = req.route.link();
    let route_max = req.route.max_streams();
    let fixed_streams = settings.parallel_streams > 0;
    let max_streams = if fixed_streams {
        settings.parallel_streams as usize
    } else {
        MAX_STREAMS
    }
    .min(route_max)
    .max(1);

    // 1. Control connection.
    ctl.set_state(TransferState::Connecting);
    let (stream, peer_fp, dialer) = tokio::select! {
        r = inner.open_control(&req.route) => r?,
        _ = ctl.cancel.cancelled() => return Ok(End::Cancelled(ctl.cancel_reason())),
    };
    if let Some(exp) = req.expect {
        if DeviceId::from_fingerprint(&peer_fp) != exp {
            bail!("Security check failed: the device that answered is not the one you picked");
        }
    }
    let (mut rd, mut wr) = tokio::io::split(stream);
    send_frame(&mut wr, &Frame::Hello(inner.hello(Role::Control))).await?;
    let peer_hello = match timeout(Duration::from_secs(15), read_frame(&mut rd))
        .await
        .map_err(|_| anyhow!("The other device did not respond"))??
    {
        Frame::Hello(h) => h,
        f => bail!("unexpected reply: {f:?}"),
    };
    *ctl.peer_name.lock() = peer_hello.name.clone();
    *ctl.peer_fp.lock() = Some(peer_fp);
    // Newer receivers can ask for lost pieces (`Need`) and match invites to offers.
    let peer_v2 = peer_hello.version >= V_RECOVERY && inner.protocol_version >= V_RECOVERY;
    if let (true, Some(token)) = (peer_v2, req.invite) {
        send_frame(&mut wr, &Frame::InviteRef(token)).await?;
    }

    let offer = Offer {
        transfer: ctl.id,
        items: sources.iter().map(|s| s.offer.clone()).collect(),
        total_bytes: total,
        chunk_size,
        text: req.text.clone(),
        max_streams: max_streams as u8,
    };
    send_frame(&mut wr, &Frame::Offer(offer)).await?;
    ctl.set_state(TransferState::WaitingForAccept);

    let reply = tokio::select! {
        r = timeout(Duration::from_secs(150), read_frame(&mut rd)) =>
            r.map_err(|_| anyhow!("No answer from {}", peer_hello.name))??,
        _ = ctl.cancel.cancelled() => {
            let _ = send_frame(&mut wr, &Frame::Cancel { reason: ctl.cancel_reason() }).await;
            return Ok(End::Cancelled(ctl.cancel_reason()));
        }
    };
    let accept = match reply {
        Frame::Accept(a) => a,
        Frame::Decline { reason } => return Ok(End::Declined(reason)),
        Frame::Cancel { reason } => return Ok(End::Cancelled(reason)),
        f => bail!("unexpected reply: {f:?}"),
    };

    // 2. Work out which chunks still need sending (resume / skip).
    let have: HashMap<u32, ItemHave> = accept.have.into_iter().map(|h| (h.item, h)).collect();
    let sources = Arc::new(sources);
    let (mut queue, missing_bytes) = missing_chunks(&sources, chunk_size, &have, true);
    ctl.done.store(total - missing_bytes, Ordering::Relaxed);
    let plan = StreamPlan {
        max: max_streams.min(accept.streams.max(1) as usize),
        fixed: fixed_streams,
        link,
        single: route_max <= 1,
        peer_v2,
        compression: settings.compression,
    };
    ctl.set_state(TransferState::Transferring);

    // 3. Watch the control stream (Complete / Need / Cancel) while data flows.
    let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<Ctrl>();
    let ctl2 = ctl.clone();
    let reader = tokio::spawn(async move {
        loop {
            match read_frame(&mut rd).await {
                Ok(Frame::Complete { ok, message }) => {
                    let _ = ctrl_tx.send(Ctrl::Complete(ok, message));
                    break;
                }
                Ok(Frame::Need(list)) => {
                    let _ = ctrl_tx.send(Ctrl::Need(list));
                }
                Ok(Frame::Cancel { reason }) => {
                    *ctl2.remote_reason.lock() = Some(reason.clone());
                    ctl2.cancel.cancel();
                    let _ = ctrl_tx.send(Ctrl::Lost(reason));
                    break;
                }
                Ok(_) => continue,
                Err(e) => {
                    if !ctl2.cancel.is_cancelled() {
                        ctl2.cancel.cancel();
                    }
                    let _ = ctrl_tx.send(Ctrl::Lost(format!("Connection lost: {e}")));
                    break;
                }
            }
        }
    });

    // 4. Send; if the receiver reports pieces lost with a broken stream, send those again.
    let mut round = 0;
    loop {
        if !queue.is_empty() {
            let r = send_round(inner, ctl, &sources, chunk_size, &plan, queue, &dialer, peer_fp, &mut wr).await;
            if let Err(e) = r {
                reader.abort();
                if e.downcast_ref::<PauseForResume>().is_some() {
                    tracing::info!("transfer {}: {e:#}; pausing so it can resume", ctl.id);
                    let _ = send_frame(&mut wr, &Frame::Cancel { reason: PAUSED_REASON.into() }).await;
                    return Ok(End::Cancelled(PAUSED_REASON.into()));
                }
                if ctl.user_cancelled.load(Ordering::Acquire) {
                    let _ = send_frame(&mut wr, &Frame::Cancel { reason: ctl.cancel_reason() }).await;
                    return Ok(End::Cancelled(ctl.cancel_reason()));
                }
                let remote = ctl.remote_reason.lock().clone();
                if let Some(r) = remote {
                    return Ok(End::Cancelled(r));
                }
                let _ = send_frame(&mut wr, &Frame::Cancel { reason: format!("Sender error: {e:#}") }).await;
                return Err(e);
            }
        }
        send_frame(&mut wr, &Frame::AllSent).await?;
        ctl.set_state(TransferState::Finishing);
        let msg = tokio::select! {
            m = timeout(Duration::from_secs(600), ctrl_rx.recv()) => m,
            _ = ctl.cancel.cancelled() => {
                if ctl.user_cancelled.load(Ordering::Acquire) {
                    let _ = send_frame(&mut wr, &Frame::Cancel { reason: ctl.cancel_reason() }).await;
                    return Ok(End::Cancelled(ctl.cancel_reason()));
                }
                let remote = ctl.remote_reason.lock().clone();
                return Ok(match remote {
                    Some(r) => End::Cancelled(r),
                    None => End::Failed("Connection lost while finishing".into()),
                });
            }
        };
        match msg {
            Ok(Some(Ctrl::Complete(true, _))) => {
                let _ = wr.shutdown().await;
                return Ok(End::Done);
            }
            Ok(Some(Ctrl::Complete(false, m))) => return Ok(End::Failed(m)),
            Ok(Some(Ctrl::Lost(m))) => {
                let remote = ctl.remote_reason.lock().clone();
                return Ok(match remote {
                    Some(r) => End::Cancelled(r),
                    None => End::Failed(m),
                });
            }
            Ok(Some(Ctrl::Need(list))) => {
                round += 1;
                if round > MAX_RESEND_ROUNDS {
                    let reason = "Parts of the transfer kept getting lost".to_string();
                    let _ = send_frame(&mut wr, &Frame::Cancel { reason: reason.clone() }).await;
                    return Ok(End::Failed(reason));
                }
                let need: HashMap<u32, ItemHave> = list.into_iter().map(|h| (h.item, h)).collect();
                let (q, missing) = missing_chunks(&sources, chunk_size, &need, false);
                tracing::info!("transfer {}: resending {} lost pieces", ctl.id, q.len());
                ctl.done.store(total - missing, Ordering::Relaxed);
                ctl.set_state(TransferState::Transferring);
                queue = q;
            }
            Ok(None) => return Ok(End::Failed("Connection lost while finishing".into())),
            Err(_) => return Ok(End::Failed("Timed out waiting for the other device to confirm".into())),
        }
    }
}

/// Messages from the control-stream reader.
enum Ctrl {
    Complete(bool, String),
    Need(Vec<ItemHave>),
    Lost(String),
}

/// Rounds of "send the pieces that got lost" before giving up.
const MAX_RESEND_ROUNDS: u32 = 3;
/// Broken data streams replaced per round before giving up.
const MAX_STREAM_FAILURES: u32 = 6;
/// Transfers up to this size go over the control connection (no extra handshakes).
const SMALL_TRANSFER: u64 = 4 << 20;
/// Roughly one data stream per this many bytes still to send, up to the maximum.
const BYTES_PER_STREAM: u64 = 8 << 20;

struct StreamPlan {
    peer_v2: bool,
    max: usize,
    fixed: bool,
    link: LinkKind,
    single: bool,
    compression: Compression,
}

/// A disk (not network) problem: stops the whole transfer instead of one stream.
#[derive(Debug)]
struct DiskError(String);
impl std::fmt::Display for DiskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for DiskError {}

/// A stream broke and the receiver is too old to recover in place: pause for resume.
#[derive(Debug)]
struct PauseForResume(String);
impl std::fmt::Display for PauseForResume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "connection dropped: {}", self.0)
    }
}
impl std::error::Error for PauseForResume {}

/// Chunks still to send and their total size. With `default_all`, items missing from
/// `have` need every chunk (resume info); otherwise items missing are complete (Need).
fn missing_chunks(sources: &[SourceItem], chunk_size: u32, have: &HashMap<u32, ItemHave>, default_all: bool) -> (Vec<ChunkRef>, u64) {
    let mut queue = Vec::new();
    let mut bytes = 0u64;
    for (i, s) in sources.iter().enumerate() {
        if s.offer.kind != ItemKind::File {
            continue;
        }
        let n = chunk_count(s.offer.size, chunk_size);
        let bm = match have.get(&(i as u32)) {
            Some(h) if h.skip => continue,
            Some(h) => Bitmap::from_bytes(h.done.clone(), n),
            None if default_all => None,
            None => continue,
        };
        for c in 0..n {
            if !bm.as_ref().map(|b| b.get(c)).unwrap_or(false) {
                queue.push(ChunkRef { item: i as u32, index: c });
                bytes += chunk_len(s.offer.size, chunk_size, c);
            }
        }
    }
    (queue, bytes)
}

/// Sends `queue` once: small sets over the control connection, larger ones over
/// parallel data streams. A broken stream is replaced; its lost pieces are requested
/// again by the receiver after `AllSent`.
#[allow(clippy::too_many_arguments)]
async fn send_round<W: AsyncWrite + Unpin>(
    inner: &Arc<Inner>,
    ctl: &Arc<TransferCtl>,
    sources: &Arc<Vec<SourceItem>>,
    chunk_size: u32,
    plan: &StreamPlan,
    queue: Vec<ChunkRef>,
    dialer: &Dialer,
    peer_fp: Fingerprint,
    wr: &mut W,
) -> Result<()> {
    let pending_bytes: u64 = queue
        .iter()
        .map(|c| chunk_len(sources[c.item as usize].offer.size, chunk_size, c.index))
        .sum();
    let mut left = vec![0u32; sources.len()];
    for c in &queue {
        left[c.item as usize] += 1;
    }
    let budget = memory_budget(chunk_size);
    let (ready_tx, ready_rx) = mpsc::channel(READ_AHEAD_OPS);
    let ctx = Arc::new(SendCtx {
        inner: inner.clone(),
        ctl: ctl.clone(),
        sources: sources.clone(),
        chunk_size,
        compression: plan.compression,
        files: (0..sources.len()).map(|_| Mutex::new(None)).collect(),
        reads_left: left.into_iter().map(AtomicU32::new).collect(),
        pool: BufPool::new(chunk_size as usize + HDR_ROOM, budget),
        ready: tokio::sync::Mutex::new(ready_rx),
        keepalive: plan.peer_v2,
    });
    let reader_task = tokio::spawn(read_ahead(ctx.clone(), queue, ready_tx, budget));
    let result = if plan.single || pending_bytes <= SMALL_TRANSFER {
        tokio::select! {
            r = pump(ctx.clone(), wr) => r,
            _ = ctl.cancel.cancelled() => Err(anyhow!("cancelled")),
        }
    } else {
        run_streams(&ctx, plan, pending_bytes, dialer, peer_fp).await
    };
    reader_task.abort();
    result
}

async fn run_streams(ctx: &Arc<SendCtx>, plan: &StreamPlan, pending_bytes: u64, dialer: &Dialer, peer_fp: Fingerprint) -> Result<()> {
    let ctl = &ctx.ctl;
    let by_size = pending_bytes.div_ceil(BYTES_PER_STREAM).max(1) as usize;
    let max = plan.max.min(by_size).max(1);
    let start = if plan.fixed { max } else { initial_streams(plan.link).min(max) };
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..start {
        set.spawn(data_worker(ctx.clone(), dialer.clone(), peer_fp));
    }
    // Wi-Fi Direct starts with fewer streams and adds one while each addition still
    // raises throughput; LAN starts at the maximum.
    let mut streams = start;
    let mut grow = !plan.fixed && streams < max;
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + GROW_EVERY * 2, GROW_EVERY);
    let mut last_moved = ctl.moved.load(Ordering::Relaxed);
    let mut last_t = Instant::now();
    let mut best = 0.0f64;
    let mut misses = 0;
    let mut failures = 0;
    let mut res = Ok(());
    loop {
        tokio::select! {
            j = set.join_next() => match j {
                None => break,
                Some(Ok(Ok(()))) => { grow = false; }
                Some(Ok(Err(e))) => {
                    if e.downcast_ref::<DiskError>().is_some() || ctl.cancel.is_cancelled() {
                        res = Err(e);
                        break;
                    }
                    if !plan.peer_v2 {
                        // An older receiver can't ask for the lost pieces: stop as
                        // "Paused" so the transfer resumes with only what's missing.
                        res = Err(anyhow::Error::new(PauseForResume(format!("{e:#}"))));
                        break;
                    }
                    failures += 1;
                    tracing::warn!("transfer {}: data stream failed ({failures}): {e:#}", ctl.id);
                    if failures > MAX_STREAM_FAILURES {
                        res = Err(e.context("the connection keeps dropping"));
                        break;
                    }
                    // Keep going with a fresh stream; the other streams carry on meanwhile.
                    set.spawn(data_worker(ctx.clone(), dialer.clone(), peer_fp));
                }
                Some(Err(e)) => { res = Err(anyhow!("stream task failed: {e}")); break; }
            },
            _ = tick.tick(), if grow => {
                let moved = ctl.moved.load(Ordering::Relaxed);
                let rate = (moved - last_moved) as f64 / last_t.elapsed().as_secs_f64().max(1e-3);
                last_moved = moved;
                last_t = Instant::now();
                if rate > best * GROW_GAIN {
                    best = rate;
                    misses = 0;
                    streams += 1;
                    set.spawn(data_worker(ctx.clone(), dialer.clone(), peer_fp));
                } else {
                    misses += 1;
                    best = best.max(rate);
                    if misses >= 2 {
                        grow = false;
                    }
                }
                if streams >= max {
                    grow = false;
                }
            }
            _ = ctl.cancel.cancelled() => { res = Err(anyhow!("cancelled")); break; }
        }
    }
    set.abort_all();
    res
}
