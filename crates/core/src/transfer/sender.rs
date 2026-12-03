//! Outgoing transfers: offer → accept → N parallel data streams → AllSent → Complete.

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use crate::engine::{Dialer, End, Inner, LinkKind, SendRequest, TransferState};
use crate::identity::{DeviceId, Fingerprint};
use crate::protocol::*;
use crate::settings::Compression;
use crate::transfer::bitmap::Bitmap;
use crate::transfer::scan::SourceItem;
use crate::transfer::{chunk_count, chunk_len, fileio, TransferCtl};

#[derive(Clone, Copy, Debug)]
struct ChunkRef {
    item: u32,
    index: u32,
}

struct ReadyChunk {
    header: ChunkHeader,
    data: Vec<u8>,
}

struct SendCtx {
    inner: Arc<Inner>,
    ctl: Arc<TransferCtl>,
    sources: Vec<SourceItem>,
    chunk_size: u32,
    compress: bool,
    queue: Mutex<VecDeque<ChunkRef>>,
    files: Mutex<HashMap<u32, Arc<File>>>,
    reads_left: Vec<AtomicU32>,
}

impl SendCtx {
    fn pop(&self) -> Option<ChunkRef> {
        self.queue.lock().pop_front()
    }

    fn file_for(&self, item: u32) -> std::io::Result<Arc<File>> {
        let mut map = self.files.lock();
        if let Some(f) = map.get(&item) {
            return Ok(f.clone());
        }
        let f = Arc::new(File::open(&self.sources[item as usize].abs)?);
        map.insert(item, f.clone());
        Ok(f)
    }

    fn release(&self, item: u32) {
        if self.reads_left[item as usize].fetch_sub(1, Ordering::AcqRel) == 1 {
            self.files.lock().remove(&item);
        }
    }

    async fn read_chunk(self: &Arc<Self>, c: ChunkRef) -> Result<ReadyChunk> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || -> Result<ReadyChunk> {
            let src = &this.sources[c.item as usize];
            let len = chunk_len(src.offer.size, this.chunk_size, c.index) as usize;
            let offset = c.index as u64 * this.chunk_size as u64;
            let res = (|| -> std::io::Result<Vec<u8>> {
                let file = this.file_for(c.item)?;
                let mut buf = vec![0u8; len];
                fileio::read_exact_at(&file, &mut buf, offset)?;
                Ok(buf)
            })();
            this.release(c.item);
            let buf = res.with_context(|| format!("reading {}", src.abs.display()))?;
            let hash = *blake3::hash(&buf).as_bytes();
            let (data, compressed) = if this.compress && len >= 1024 {
                let z = lz4_flex::block::compress(&buf);
                if z.len() < len - len / 10 {
                    (z, true)
                } else {
                    (buf, false)
                }
            } else {
                (buf, false)
            };
            Ok(ReadyChunk {
                header: ChunkHeader {
                    item: c.item,
                    index: c.index,
                    len: data.len() as u32,
                    raw_len: len as u32,
                    compressed,
                    hash,
                },
                data,
            })
        })
        .await?
    }
}

/// Sends queued chunks on one stream, reading ahead from disk while the network is busy.
async fn pump<W: AsyncWrite + Unpin + ?Sized>(ctx: Arc<SendCtx>, w: &mut W) -> Result<()> {
    let (tx, mut rx) = mpsc::channel::<Result<ReadyChunk>>(2);
    let reader_ctx = ctx.clone();
    let reader = tokio::spawn(async move {
        while let Some(c) = reader_ctx.pop() {
            let r = reader_ctx.read_chunk(c).await;
            let failed = r.is_err();
            if tx.send(r).await.is_err() || failed {
                break;
            }
        }
    });
    let result: Result<()> = async {
        while let Some(r) = rx.recv().await {
            let c = r?;
            ctx.inner.limiter.acquire(c.data.len()).await;
            write_frame(w, &Frame::Chunk(c.header)).await?;
            w.write_all(&c.data).await?;
            ctx.ctl.add_progress(c.header.raw_len as u64);
        }
        send_frame(w, &Frame::StreamDone).await?;
        Ok(())
    }
    .await;
    reader.abort();
    result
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

fn auto_streams(link: LinkKind) -> usize {
    match link {
        LinkKind::Lan | LinkKind::Loopback => 4,
        LinkKind::WifiDirect => 3,
        LinkKind::Bluetooth => 1,
    }
}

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
    let want_streams = if settings.parallel_streams > 0 {
        settings.parallel_streams as usize
    } else {
        auto_streams(link)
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
        max_streams: want_streams as u8,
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
    let mut queue = VecDeque::new();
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
                queue.push_back(ChunkRef {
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
    let streams = want_streams
        .min(accept.streams.max(1) as usize)
        .min(pending_chunks.max(1));
    let compress = match settings.compression {
        Compression::On => true,
        Compression::Off => false,
        Compression::Auto => link == LinkKind::Bluetooth,
    };
    let ctx = Arc::new(SendCtx {
        inner: inner.clone(),
        ctl: ctl.clone(),
        sources,
        chunk_size,
        compress,
        queue: Mutex::new(queue),
        files: Mutex::new(HashMap::new()),
        reads_left,
    });
    ctl.set_state(TransferState::Transferring);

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
        for _ in 0..streams {
            set.spawn(data_worker(ctx.clone(), dialer.clone(), peer_fp));
        }
        let mut res = Ok(());
        loop {
            tokio::select! {
                j = set.join_next() => match j {
                    None => break,
                    Some(Ok(Ok(()))) => {}
                    Some(Ok(Err(e))) => { res = Err(e); break; }
                    Some(Err(e)) => { res = Err(anyhow!("stream task failed: {e}")); break; }
                },
                _ = ctl.cancel.cancelled() => { res = Err(anyhow!("cancelled")); break; }
            }
        }
        set.abort_all();
        res
    };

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
