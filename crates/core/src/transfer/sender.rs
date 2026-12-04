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
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

use crate::engine::{Dialer, End, Inner, LinkKind, SendRequest, TransferState};
use crate::identity::{DeviceId, Fingerprint};
use crate::metrics::{add_since, inc, METRICS as M};
use crate::protocol::*;
use crate::settings::Compression;
use crate::transfer::bitmap::Bitmap;
use crate::transfer::scan::SourceItem;
use crate::transfer::{chunk_count, chunk_len, fileio, kib_permits, memory_budget, BufPool, TransferCtl};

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
    sources: Vec<SourceItem>,
    chunk_size: u32,
    compress: bool,
    /// Per-item open handle; per-item locks so files open in parallel.
    files: Vec<Mutex<Option<Arc<File>>>>,
    reads_left: Vec<AtomicU32>,
    pool: BufPool,
    /// Chunks ready to send, shared by every data stream.
    ready: tokio::sync::Mutex<mpsc::Receiver<Result<ReadyChunk>>>,
}

fn open_for_read(path: &std::path::Path) -> std::io::Result<File> {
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
        let t = Instant::now();
        let res = self
            .file_for(c.item)
            .and_then(|f| fileio::read_exact_at(&f, &mut buf[HDR_ROOM..HDR_ROOM + len], offset));
        self.release(c.item);
        add_since(&M.send_disk_read_ns, t);
        res.with_context(|| format!("reading {}", src.abs.display()))?;

        let t = Instant::now();
        let data = &buf[HDR_ROOM..HDR_ROOM + len];
        let hash = *blake3::hash(data).as_bytes();
        add_since(&M.send_hash_ns, t);
        let mut header = ChunkHeader {
            item: c.item,
            index: c.index,
            len: len as u32,
            raw_len: len as u32,
            compressed: false,
            hash,
        };
        if self.compress && len >= 1024 {
            let z = lz4_flex::block::compress(data);
            if z.len() < len - len / 10 {
                header.len = z.len() as u32;
                header.compressed = true;
                let mut wire = encode_frame(&Frame::Chunk(header))?;
                wire.extend_from_slice(&z);
                self.pool.put(buf);
                let end = wire.len();
                return Ok(ReadyChunk { raw_len: len as u32, buf: wire, start: 0, end, _mem: None });
            }
        }
        let frame = encode_frame(&Frame::Chunk(header))?;
        debug_assert!(frame.len() <= HDR_ROOM);
        let start = HDR_ROOM - frame.len();
        buf[start..HDR_ROOM].copy_from_slice(&frame);
        Ok(ReadyChunk { raw_len: len as u32, buf, start, end: HDR_ROOM + len, _mem: None })
    }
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
        let t = Instant::now();
        let next = { ctx.ready.lock().await.recv().await };
        add_since(&M.send_wait_disk_ns, t);
        let Some(r) = next else { break };
        let c = r?;
        ctx.inner.limiter.acquire(c.end - c.start).await;
        let t = Instant::now();
        w.write_all(&c.buf[c.start..c.end]).await?;
        add_since(&M.send_net_write_ns, t);
        inc(&M.send_chunks, 1);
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

/// Streams to start with when the user left "parallel streams" on Auto.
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
    let mut have: HashMap<u32, ItemHave> = accept.have.into_iter().map(|h| (h.item, h)).collect();
    let mut queue = Vec::new();
    let mut already = 0u64;
    let mut reads_left = Vec::with_capacity(sources.len());
    for (i, s) in sources.iter().enumerate() {
        let n = if s.offer.kind == ItemKind::File {
            chunk_count(s.offer.size, chunk_size)
        } else {
            0
        };
        let bm = have.remove(&(i as u32)).and_then(|h| {
            if h.skip {
                Some(Bitmap::full(n))
            } else {
                Bitmap::from_bytes(h.done, n)
            }
        });
        let mut cnt = 0;
        for c in 0..n {
            if bm.as_ref().map(|b| b.get(c)).unwrap_or(false) {
                already += chunk_len(s.offer.size, chunk_size, c);
            } else {
                queue.push(ChunkRef {
                    item: i as u32,
                    index: c,
                });
                cnt += 1;
            }
        }
        reads_left.push(AtomicU32::new(cnt));
    }
    ctl.done.store(already, Ordering::Relaxed);
    let pending_chunks = queue.len();
    let max_streams = max_streams
        .min(accept.streams.max(1) as usize)
        .min(pending_chunks.max(1));
    let start_streams = if fixed_streams {
        max_streams
    } else {
        initial_streams(link).min(max_streams)
    };
    let compress = match settings.compression {
        Compression::On => true,
        Compression::Off => false,
        Compression::Auto => link == LinkKind::Bluetooth,
    };
    let budget = memory_budget(chunk_size);
    let (ready_tx, ready_rx) = mpsc::channel(READ_AHEAD_OPS);
    let files = (0..sources.len()).map(|_| Mutex::new(None)).collect();
    let ctx = Arc::new(SendCtx {
        inner: inner.clone(),
        ctl: ctl.clone(),
        sources,
        chunk_size,
        compress,
        files,
        reads_left,
        pool: BufPool::new(chunk_size as usize + HDR_ROOM, budget),
        ready: tokio::sync::Mutex::new(ready_rx),
    });
    ctl.set_state(TransferState::Transferring);
    let reader_task = tokio::spawn(read_ahead(ctx.clone(), queue, ready_tx, budget));

    // 3. Watch the control stream for Cancel/Complete while data flows.
    let (done_tx, done_rx) = oneshot::channel::<std::result::Result<(bool, String), String>>();
    let ctl2 = ctl.clone();
    let reader = tokio::spawn(async move {
        let r = loop {
            match read_frame(&mut rd).await {
                Ok(Frame::Complete { ok, message }) => break Ok((ok, message)),
                Ok(Frame::Cancel { reason }) => {
                    *ctl2.remote_reason.lock() = Some(reason.clone());
                    ctl2.cancel.cancel();
                    break Err(reason);
                }
                Ok(_) => continue,
                Err(e) => {
                    if !ctl2.cancel.is_cancelled() {
                        ctl2.cancel.cancel();
                    }
                    break Err(format!("Connection lost: {e}"));
                }
            }
        };
        let _ = done_tx.send(r);
    });

    let data_result: Result<()> = if pending_chunks == 0 {
        Ok(())
    } else if route_max <= 1 {
        // Single-stream links (Bluetooth): chunks share the control connection.
        tokio::select! {
            r = pump(ctx.clone(), &mut wr) => r,
            _ = ctl.cancel.cancelled() => Err(anyhow!("cancelled")),
        }
    } else {
        let mut set = tokio::task::JoinSet::new();
        for _ in 0..start_streams {
            set.spawn(data_worker(ctx.clone(), dialer.clone(), peer_fp));
        }
        // Adaptive streams: add one at a time while each addition still raises the
        // measured throughput (more streams help on lossy Wi-Fi and when every file
        // open waits on an antivirus scan; they cost nothing once the link is full).
        let mut streams = start_streams;
        let mut grow = !fixed_streams && streams < max_streams;
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + GROW_EVERY * 2, GROW_EVERY);
        let mut last_moved = ctl.moved.load(Ordering::Relaxed);
        let mut last_t = Instant::now();
        let mut best = 0.0f64;
        let mut misses = 0;
        let mut res = Ok(());
        loop {
            tokio::select! {
                j = set.join_next() => match j {
                    None => break,
                    Some(Ok(Ok(()))) => { grow = false; }
                    Some(Ok(Err(e))) => { res = Err(e); break; }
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
                        tracing::debug!("transfer {}: {:.0} MB/s, now {streams} streams", ctl.id, rate / 1e6);
                    } else {
                        misses += 1;
                        best = best.max(rate);
                        if misses >= 2 {
                            grow = false;
                        }
                    }
                    if streams >= max_streams {
                        grow = false;
                    }
                }
                _ = ctl.cancel.cancelled() => { res = Err(anyhow!("cancelled")); break; }
            }
        }
        set.abort_all();
        res
    };
    reader_task.abort();

    if let Err(e) = data_result {
        if ctl.user_cancelled.load(Ordering::Acquire) {
            let _ = send_frame(&mut wr, &Frame::Cancel { reason: ctl.cancel_reason() }).await;
            reader.abort();
            return Ok(End::Cancelled(ctl.cancel_reason()));
        }
        let remote = ctl.remote_reason.lock().clone();
        if let Some(r) = remote {
            return Ok(End::Cancelled(r));
        }
        let _ = send_frame(&mut wr, &Frame::Cancel { reason: format!("Sender error: {e:#}") }).await;
        reader.abort();
        return Err(e);
    }

    send_frame(&mut wr, &Frame::AllSent).await?;
    ctl.set_state(TransferState::Finishing);
    let fin = tokio::select! {
        r = timeout(Duration::from_secs(600), done_rx) => r,
        _ = ctl.cancel.cancelled() => {
            if ctl.user_cancelled.load(Ordering::Acquire) {
                let _ = send_frame(&mut wr, &Frame::Cancel { reason: ctl.cancel_reason() }).await;
                return Ok(End::Cancelled(ctl.cancel_reason()));
            }
            // The reader cancelled: fall through to read its verdict.
            let remote = ctl.remote_reason.lock().clone();
            return Ok(match remote {
                Some(r) => End::Cancelled(r),
                None => End::Failed("Connection lost while finishing".into()),
            });
        }
    };
    let _ = wr.shutdown().await;
    match fin {
        Ok(Ok(Ok((true, _)))) => Ok(End::Done),
        Ok(Ok(Ok((false, msg)))) => Ok(End::Failed(msg)),
        Ok(Ok(Err(msg))) => Ok(End::Failed(msg)),
        Ok(Err(_)) => Ok(End::Failed("Connection lost while finishing".into())),
        Err(_) => Ok(End::Failed("Timed out waiting for the other device to confirm".into())),
    }
}
