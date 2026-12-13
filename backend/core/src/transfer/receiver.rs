//! Incoming transfers: policy check → user prompt → prepare files → receive chunks on
//! any number of streams → verify → rename into place.

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, Notify, Semaphore};
use tokio::time::timeout;

use crate::engine::{Decision, End, EngineEvent, IncomingRequest, Inner, LinkKind, TransferState};
use crate::identity::{verification_code, DeviceId, Fingerprint};
use crate::protocol::*;
use crate::settings::{ConflictPolicy, ReceiveMode};
use crate::stream::BoxStream;
use crate::transfer::bitmap::Bitmap;
use crate::transfer::sanitize::{sanitize_rel_path, unique_path_with};
use crate::transfer::{
    chunk_count, chunk_len, fileio, kib_permits, memory_budget, BufPool, TransferCtl, PAUSED_REASON,
};
use crate::util::format_bytes;

const PART_EXT: &str = "sharee-part";

/// Disk-writer jobs in flight per incoming transfer. Creating and closing files is
/// latency-bound on Windows (antivirus scans, NTFS metadata), so many run at once.
const WRITE_OPS: u32 = 16;

pub(crate) struct RecvItem {
    offer: OfferItem,
    rel: PathBuf,
    part: PathBuf,
    /// Opened on the first chunk; closed as soon as the last chunk is written.
    file: Mutex<Option<Arc<File>>>,
    /// The part file exists on disk (created by this attempt or an earlier one).
    on_disk: AtomicBool,
    has_sidecar: AtomicBool,
    resumed: bool,
    bitmap: Mutex<Bitmap>,
    n_chunks: u32,
    skip: bool,
    unsaved: AtomicU32,
    /// Where the finished file was saved (renamed into place as soon as complete).
    saved_as: Mutex<Option<PathBuf>>,
    /// Orders sidecar writes against saving the file, so no sidecar outlives its part.
    sidecar_lock: Mutex<()>,
}

impl RecvItem {
    fn new(offer: &OfferItem, rel: PathBuf, part: PathBuf, bitmap: Bitmap, n_chunks: u32, skip: bool, resumed: bool) -> Self {
        Self {
            offer: offer.clone(),
            rel,
            part,
            file: Mutex::new(None),
            on_disk: AtomicBool::new(resumed),
            has_sidecar: AtomicBool::new(resumed),
            resumed,
            bitmap: Mutex::new(bitmap),
            n_chunks,
            skip,
            unsaved: AtomicU32::new(0),
            saved_as: Mutex::new(None),
            sidecar_lock: Mutex::new(()),
        }
    }

    /// The open part file, created on first use (blocking).
    fn open(&self) -> std::io::Result<Arc<File>> {
        let mut slot = self.file.lock();
        if let Some(f) = &*slot {
            return Ok(f.clone());
        }
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(!self.resumed)
            .open(&self.part)?;
        self.on_disk.store(true, Ordering::Release);
        if !self.resumed && self.n_chunks > 1 {
            // Chunks of one file arrive out of order on parallel streams: reserve the
            // whole file so it stays contiguous and a full disk fails early.
            f.set_len(self.offer.size)?;
        }
        let f = Arc::new(f);
        *slot = Some(f.clone());
        Ok(f)
    }

    /// Stamps the modification time and closes the file (blocking).
    fn close(&self) {
        let f = self.file.lock().take();
        if let Some(f) = f {
            if self.offer.mtime > 0 {
                let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs(self.offer.mtime));
            }
            drop(f);
        }
    }
}

pub(crate) struct Incoming {
    pub ctl: Arc<TransferCtl>,
    peer_fp: Fingerprint,
    peer_hex: String,
    root: PathBuf,
    chunk_size: u32,
    items: Vec<RecvItem>,
    remaining: AtomicU64,
    active_streams: AtomicUsize,
    notify: Notify,
    error: Mutex<Option<String>>,
    pool: BufPool,
    /// Bytes received but not yet on disk (KiB permits): bounds RAM, and when it runs
    /// out the streams stop reading, which slows the sender down (TCP backpressure).
    write_mem: Arc<Semaphore>,
    budget_kib: u32,
    write_ops: Arc<Semaphore>,
    /// Set when the transfer stops: no new disk jobs start after this.
    closed: AtomicBool,
    policy: ConflictPolicy,
    /// Names claimed by this transfer, so two files saved at once never pick one name.
    claimed: Mutex<HashSet<PathBuf>>,
    /// Records files already saved, so a paused transfer does not resend them.
    journal: PathBuf,
    /// The sender understands `Need` (protocol 2+); otherwise lost pieces end the
    /// transfer as "Paused" so it can be resumed.
    peer_v2: bool,
    /// A stream that delivers no bytes for this long is considered dead.
    idle: Duration,
}

/// Newer senders ping idle data streams every few seconds, so silence this long means
/// the stream is dead. Older senders don't ping: allow them long pauses.
const IDLE_V2: Duration = Duration::from_secs(45);
const IDLE_V1: Duration = Duration::from_secs(600);

/// Files an interrupted transfer already saved (pause/resume across restarts).
#[derive(Serialize, Deserialize)]
struct Journal {
    sender: String,
    /// (item index, saved path relative to the save folder)
    placed: Vec<(u32, String)>,
}

fn journal_path(root: &Path, sig: &[u8; 32]) -> PathBuf {
    root.join(format!(".sharee-resume-{}.json", hex::encode(&sig[..8])))
}

#[derive(Serialize, Deserialize)]
struct Sidecar {
    sender: String,
    size: u64,
    mtime: u64,
    chunk_size: u32,
    done: String,
}

fn part_path(full: &Path) -> PathBuf {
    let mut s = full.as_os_str().to_owned();
    s.push(".");
    s.push(PART_EXT);
    PathBuf::from(s)
}

fn sidecar_path(part: &Path) -> PathBuf {
    let mut s = part.as_os_str().to_owned();
    s.push(".json");
    PathBuf::from(s)
}

fn load_sidecar(part: &Path, sender: &str, it: &OfferItem, chunk_size: u32) -> Option<Bitmap> {
    let text = std::fs::read_to_string(sidecar_path(part)).ok()?;
    let sc: Sidecar = serde_json::from_str(&text).ok()?;
    if sc.sender != sender || sc.size != it.size || sc.mtime != it.mtime || sc.chunk_size != chunk_size {
        return None;
    }
    let len = std::fs::metadata(part).ok()?.len();
    if len != it.size {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(sc.done).ok()?;
    Bitmap::from_bytes(bytes, chunk_count(it.size, chunk_size))
}

impl Incoming {
    fn save_sidecar(&self, item: &RecvItem) {
        let _g = item.sidecar_lock.lock();
        if item.saved_as.lock().is_some() {
            return; // already saved under its real name
        }
        let bm = item.bitmap.lock().clone();
        let sc = Sidecar {
            sender: self.peer_hex.clone(),
            size: item.offer.size,
            mtime: item.offer.mtime,
            chunk_size: self.chunk_size,
            done: base64::engine::general_purpose::STANDARD.encode(bm.as_bytes()),
        };
        if let Ok(t) = serde_json::to_string(&sc) {
            if std::fs::write(sidecar_path(&item.part), t).is_ok() {
                item.has_sidecar.store(true, Ordering::Release);
            }
        }
    }

    fn fail(&self, msg: String) {
        let mut e = self.error.lock();
        if e.is_none() {
            *e = Some(msg);
        }
        drop(e);
        self.notify.notify_one();
    }

    /// Takes one chunk off the network and hands it to a disk-writer job, so the stream
    /// can read the next chunk while this one is verified and written.
    async fn receive_chunk<R: AsyncRead + Unpin + ?Sized>(
        self: &Arc<Self>,
        h: ChunkHeader,
        r: &mut R,
    ) -> Result<()> {
        let item = self
            .items
            .get(h.item as usize)
            .ok_or_else(|| anyhow!("chunk for unknown item"))?;
        if item.offer.kind != ItemKind::File || h.index >= item.n_chunks {
            bail!("chunk out of range");
        }
        let expect = chunk_len(item.offer.size, self.chunk_size, h.index);
        if h.raw_len as u64 != expect || h.len > self.chunk_size + 4096 {
            bail!("chunk has the wrong size");
        }
        let len = h.len as usize;
        let mem = self
            .write_mem
            .clone()
            .acquire_many_owned(kib_permits(self.pool.class(len)).min(self.budget_kib))
            .await
            .map_err(|_| anyhow!("transfer stopped"))?;
        let mut buf = self.pool.get(len);
        read_exact_watch(r, &mut buf[..len], &self.ctl.cancel, self.idle).await?;
        if item.skip {
            bail!("received data for a skipped file");
        }
        if item.bitmap.lock().get(h.index) {
            self.pool.put(buf);
            return Ok(()); // duplicate (harmless)
        }
        let op = self
            .write_ops
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| anyhow!("transfer stopped"))?;
        if self.closed.load(Ordering::Acquire) {
            bail!("transfer stopped");
        }
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            let r = this.write_chunk(h, &buf[..len]);
            this.pool.put(buf);
            drop(mem);
            if let Err(e) = r {
                this.fail(format!("{e:#}"));
            }
            drop(op);
        });
        Ok(())
    }

    /// Verifies and writes one chunk, then records it (blocking).
    fn write_chunk(&self, h: ChunkHeader, data: &[u8]) -> Result<()> {
        let item = &self.items[h.item as usize];
        let decompressed;
        let raw: &[u8] = if h.compressed {
            decompressed = lz4_flex::block::decompress(data, h.raw_len as usize)
                .map_err(|e| anyhow!("corrupt compressed chunk: {e}"))?;
            &decompressed
        } else {
            data
        };
        if raw.len() != h.raw_len as usize || blake3::hash(raw).as_bytes() != &h.hash {
            bail!("chunk failed the integrity check");
        }
        let file = item
            .open()
            .with_context(|| format!("creating {}", item.part.display()))?;
        fileio::write_all_at(&file, raw, h.index as u64 * self.chunk_size as u64).context("writing to disk")?;
        drop(file);
        let (newly, complete) = {
            let mut b = item.bitmap.lock();
            let was = b.get(h.index);
            b.set(h.index);
            (!was, b.is_complete())
        };
        if newly {
            if complete {
                item.close();
                self.place(item)?;
            } else if item.unsaved.fetch_add(1, Ordering::AcqRel) + 1 >= 32 {
                item.unsaved.store(0, Ordering::Release);
                self.save_sidecar(item);
            }
            self.ctl.add_progress(h.raw_len as u64);
            if self.remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                self.notify.notify_one();
            }
        }
        Ok(())
    }

    /// Renames a finished part file to its final name (blocking).
    fn place(&self, it: &RecvItem) -> Result<()> {
        let dest = self.root.join(&it.rel);
        let target = {
            // Only choosing the name is serialised; the renames run in parallel.
            let mut claimed = self.claimed.lock();
            let t = match self.policy {
                ConflictPolicy::Overwrite if !dest.is_dir() && !claimed.contains(&dest) => dest,
                _ => unique_path_with(&dest, |c| claimed.contains(c) || c.exists()),
            };
            claimed.insert(t.clone());
            t
        };
        rename_retry(&it.part, &target).with_context(|| format!("saving {}", target.display()))?;
        let _g = it.sidecar_lock.lock();
        *it.saved_as.lock() = Some(target);
        if it.has_sidecar.swap(false, Ordering::AcqRel) {
            let _ = std::fs::remove_file(sidecar_path(&it.part));
        }
        Ok(())
    }

    /// Stops new disk jobs and waits for running ones to finish.
    async fn drain_writes(&self) {
        self.closed.store(true, Ordering::Release);
        let _all = self.write_ops.acquire_many(WRITE_OPS).await;
    }

    /// Closes files and keeps partial data for a later resume.
    fn keep_partials(&self) {
        let mut placed = Vec::new();
        for (i, it) in self.items.iter().enumerate() {
            if it.offer.kind != ItemKind::File {
                continue;
            }
            if let Some(p) = it.saved_as.lock().clone() {
                if let Ok(rel) = p.strip_prefix(&self.root) {
                    placed.push((i as u32, rel.to_string_lossy().into_owned()));
                }
                continue;
            }
            if !it.skip {
                it.file.lock().take();
                if it.on_disk.load(Ordering::Acquire) {
                    self.save_sidecar(it);
                }
            }
        }
        if !placed.is_empty() {
            let j = Journal { sender: self.peer_hex.clone(), placed };
            if let Ok(t) = serde_json::to_string(&j) {
                let _ = std::fs::write(&self.journal, t);
            }
        }
    }

    /// Closes files and deletes partial data (receiver cancelled), including files this
    /// attempt already saved, so a cancelled transfer leaves nothing behind.
    fn discard_partials(&self) {
        for it in &self.items {
            if it.offer.kind == ItemKind::File && !it.skip {
                if let Some(p) = it.saved_as.lock().take() {
                    let _ = std::fs::remove_file(p);
                }
            }
            if it.offer.kind == ItemKind::File && !it.skip && it.on_disk.load(Ordering::Acquire) {
                it.file.lock().take();
                let _ = std::fs::remove_file(&it.part);
                if it.has_sidecar.load(Ordering::Acquire) {
                    let _ = std::fs::remove_file(sidecar_path(&it.part));
                }
            }
        }
        let _ = std::fs::remove_file(&self.journal);
    }

    /// Creates folders and saves anything not yet in place (empty files). Returns the
    /// top-level saved paths.
    fn finalize(&self) -> Result<Vec<PathBuf>> {
        let mut tops: Vec<PathBuf> = Vec::new();
        let mut push_top = |p: PathBuf| {
            if !tops.contains(&p) {
                tops.push(p);
            }
        };
        for it in &self.items {
            let dest = self.root.join(&it.rel);
            let single = it.rel.components().count() == 1;
            match it.offer.kind {
                ItemKind::Dir => {
                    std::fs::create_dir_all(&dest)?;
                    if single {
                        push_top(dest);
                    }
                }
                ItemKind::File if it.skip => {
                    if single {
                        push_top(it.saved_as.lock().clone().unwrap_or(dest));
                    }
                }
                ItemKind::File => {
                    if !it.bitmap.lock().is_complete() {
                        bail!("{} is incomplete", it.offer.path);
                    }
                    if it.saved_as.lock().is_none() {
                        if it.n_chunks == 0 && !it.on_disk.load(Ordering::Acquire) {
                            // Empty file: no chunk ever created it.
                            let f = File::create(&it.part).with_context(|| format!("creating {}", it.part.display()))?;
                            *it.file.lock() = Some(Arc::new(f));
                        }
                        it.close();
                        self.place(it)?;
                    }
                    let target = it.saved_as.lock().clone().unwrap_or(dest);
                    if single {
                        push_top(target);
                    } else if let Some(first) = it.rel.components().next() {
                        push_top(self.root.join(first.as_os_str()));
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&self.journal);
        Ok(tops)
    }
}

fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = None;
    for i in 0..10 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                // Antivirus scanners briefly lock new files on Windows.
                std::thread::sleep(Duration::from_millis(50 * (i + 1)));
            }
        }
    }
    Err(last.unwrap())
}

/// Checks paths and resume state and creates folders. Files themselves are created
/// lazily by the writer jobs, so a large folder starts transferring immediately.
fn prepare(
    root: &Path,
    offer: &Offer,
    peer_hex: &str,
    policy: ConflictPolicy,
    journal: &Path,
) -> Result<Vec<RecvItem>> {
    let mut items = Vec::with_capacity(offer.items.len());
    if !offer.items.is_empty() {
        std::fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
    }
    // Files an earlier, interrupted attempt of this same offer already saved.
    let placed: std::collections::HashMap<u32, PathBuf> = std::fs::read_to_string(journal)
        .ok()
        .and_then(|t| serde_json::from_str::<Journal>(&t).ok())
        .filter(|j| j.sender == peer_hex)
        .map(|j| j.placed.into_iter().map(|(i, p)| (i, root.join(p))).filter(|(_, p)| p.is_file()).collect())
        .unwrap_or_default();
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    let mut need = 0u64;
    for (idx, it) in offer.items.iter().enumerate() {
        let rel = sanitize_rel_path(&it.path)
            .ok_or_else(|| anyhow!("refused unsafe path in offer: {:?}", it.path))?;
        let full = root.join(&rel);
        if !full.starts_with(root) {
            bail!("refused path outside the save folder");
        }
        match it.kind {
            ItemKind::Dir => items.push(RecvItem::new(it, rel, full, Bitmap::new(0), 0, false, false)),
            ItemKind::File => {
                let n = chunk_count(it.size, offer.chunk_size);
                if let Some(p) = full.parent() {
                    if dirs.insert(p.to_path_buf()) {
                        std::fs::create_dir_all(p)?;
                    }
                }
                let part = part_path(&full);
                if let Some(saved) = placed.get(&(idx as u32)) {
                    let item = RecvItem::new(it, rel, part, Bitmap::full(n), n, true, false);
                    *item.saved_as.lock() = Some(saved.clone());
                    items.push(item);
                    continue;
                }
                if policy == ConflictPolicy::Skip && full.exists() {
                    items.push(RecvItem::new(it, rel, part, Bitmap::full(n), n, true, false));
                    continue;
                }
                let resumed = load_sidecar(&part, peer_hex, it, offer.chunk_size);
                if resumed.is_none() {
                    need += it.size;
                }
                let is_resumed = resumed.is_some();
                let bm = resumed.unwrap_or_else(|| Bitmap::new(n));
                items.push(RecvItem::new(it, rel, part, bm, n, false, is_resumed));
            }
        }
    }
    if let Some(free) = crate::util::free_space(root) {
        if free < need.saturating_add(64 << 20) {
            bail!("Not enough disk space ({} needed, {} free)", format_bytes(need), format_bytes(free));
        }
    }
    Ok(items)
}

fn validate(o: &Offer) -> Result<()> {
    if o.items.len() > 2_000_000 {
        bail!("offer has too many items");
    }
    if !(64 * 1024..=64 * 1024 * 1024).contains(&o.chunk_size) {
        bail!("unsupported chunk size");
    }
    let sum: u64 = o
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::File)
        .map(|i| i.size)
        .sum();
    if sum != o.total_bytes {
        bail!("offer sizes do not add up");
    }
    if o.text.as_ref().map(|t| t.len() > 1_000_000).unwrap_or(false) {
        bail!("text too long");
    }
    Ok(())
}

/// Signature of an offer's content, used to auto-accept a resumed (paused) transfer.
fn offer_signature(o: &Offer) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    for i in &o.items {
        h.update(i.path.as_bytes());
        h.update(&i.size.to_le_bytes());
        h.update(&i.mtime.to_le_bytes());
    }
    *h.finalize().as_bytes()
}

pub(crate) async fn handle_control(
    inner: Arc<Inner>,
    stream: BoxStream,
    peer_fp: Fingerprint,
    hello: Hello,
    link: LinkKind,
) -> Result<()> {
    let (mut rd, mut wr) = tokio::io::split(stream);
    send_frame(&mut wr, &Frame::Hello(inner.hello(Role::Control))).await?;
    let peer_v2 = hello.version >= V_RECOVERY && inner.protocol_version >= V_RECOVERY;
    // Nothing races these reads, so reading them directly is safe.
    let mut invite = None;
    let offer = loop {
        match timeout(Duration::from_secs(30), read_frame(&mut rd)).await?? {
            Frame::InviteRef(t) if peer_v2 && invite.is_none() => invite = Some(t),
            Frame::Offer(o) => break o,
            f => bail!("expected an offer, got {f:?}"),
        }
    };
    if let Err(e) = validate(&offer) {
        let _ = send_frame(&mut wr, &Frame::Decline { reason: format!("{e}") }).await;
        return Err(e);
    }
    let peer_id = DeviceId::from_fingerprint(&peer_fp);
    let settings = inner.settings.read().clone();
    let trusted = inner.trust.lock().is_trusted(&peer_fp);
    let mode = settings.effective_receive_mode();
    let decline = |reason: &str| Frame::Decline {
        reason: reason.to_string(),
    };
    if mode == ReceiveMode::Off {
        send_frame(&mut wr, &decline("Receiving is turned off on this device")).await?;
        return Ok(());
    }
    if mode == ReceiveMode::TrustedOnly && !trusted {
        send_frame(&mut wr, &decline("This device only accepts files from trusted devices")).await?;
        return Ok(());
    }

    let file_items: Vec<&OfferItem> = offer
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::File)
        .collect();
    let names: Vec<String> = {
        let mut tops: Vec<String> = Vec::new();
        for i in &offer.items {
            let t = i.path.split('/').next().unwrap_or("").to_string();
            if !tops.contains(&t) {
                tops.push(t);
            }
            if tops.len() >= 6 {
                break;
            }
        }
        tops
    };
    let title = if offer.items.is_empty() {
        "Text".to_string()
    } else if names.len() == 1 && file_items.len() <= 1 {
        names[0].clone()
    } else if names.len() == 1 {
        format!("{} ({} files)", names[0], file_items.len())
    } else {
        format!("{} files", file_items.len())
    };

    // From here on one task owns the read side and hands over whole frames, so waiting
    // on anything else (a decision, a notification) can never cut a frame in half.
    let slot: Arc<std::sync::OnceLock<Arc<Incoming>>> = Arc::new(std::sync::OnceLock::new());
    let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel();
    let reader = AbortOnDrop(tokio::spawn(control_reader(rd, slot.clone(), ctrl_tx)));

    let sig = offer_signature(&offer);
    let resume_root = inner.take_resume_token(&peer_fp, &sig);
    // Accepting the Wi-Fi Direct invite for exactly this offer counts as accepting it.
    let pre_approved = inner.approvals.take(&peer_id, invite);
    let decision = if (trusted && settings.auto_accept_trusted) || resume_root.is_some() || pre_approved {
        Decision {
            accept: true,
            trust: trusted,
            save_dir: resume_root,
        }
    } else {
        let (tx, rx) = oneshot::channel();
        inner.pending.lock().insert(offer.transfer, tx);
        inner.emit(EngineEvent::Incoming(IncomingRequest {
            transfer: offer.transfer,
            peer_id,
            peer_name: hello.name.clone(),
            trusted,
            code: verification_code(&inner.identity.fingerprint, &peer_fp),
            title: title.clone(),
            file_count: file_items.len(),
            total_bytes: offer.total_bytes,
            names: names.clone(),
            text: offer.text.clone(),
            link,
            ask_save_location: settings.ask_save_location,
        }));
        let d = tokio::select! {
            d = rx => d.unwrap_or_else(|_| Decision::decline()),
            _ = ctrl_rx.recv() => {
                // Sender cancelled or disconnected while we were asking.
                inner.pending.lock().remove(&offer.transfer);
                inner.emit(EngineEvent::IncomingWithdrawn(offer.transfer));
                return Ok(());
            }
            _ = tokio::time::sleep(Duration::from_secs(120)) => {
                inner.pending.lock().remove(&offer.transfer);
                inner.emit(EngineEvent::IncomingWithdrawn(offer.transfer));
                Decision::decline()
            }
        };
        d
    };
    if !decision.accept {
        send_frame(&mut wr, &decline("Declined")).await?;
        return Ok(());
    }
    if decision.trust && !trusted {
        inner.trust.lock().add(&peer_fp, &hello.name);
    }

    let root = decision.save_dir.unwrap_or_else(|| settings.save_dir.clone());
    let ctl = Arc::new(TransferCtl::new(
        offer.transfer,
        true,
        hello.name.clone(),
        title,
        link,
    ));
    *ctl.peer_fp.lock() = Some(peer_fp);
    ctl.total.store(offer.total_bytes, Ordering::Relaxed);
    inner.register(ctl.clone(), Some(peer_id), Vec::new());

    let peer_hex = hex::encode(peer_fp);
    let journal = journal_path(&root, &sig);
    let prep = {
        let root = root.clone();
        let offer = offer.clone();
        let peer_hex = peer_hex.clone();
        let policy = settings.conflict_policy;
        let journal = journal.clone();
        tokio::task::spawn_blocking(move || prepare(&root, &offer, &peer_hex, policy, &journal)).await?
    };
    let items = match prep {
        Ok(i) => i,
        Err(e) => {
            let _ = send_frame(&mut wr, &Frame::Decline { reason: format!("Receiver error: {e:#}") }).await;
            inner.finish(&ctl, End::Failed(format!("{e:#}")), Vec::new()).await;
            return Ok(());
        }
    };

    let mut have = Vec::new();
    let mut remaining = 0u64;
    let mut already = 0u64;
    for (i, it) in items.iter().enumerate() {
        if it.offer.kind != ItemKind::File {
            continue;
        }
        let bm = it.bitmap.lock();
        for c in 0..it.n_chunks {
            if bm.get(c) {
                already += chunk_len(it.offer.size, offer.chunk_size, c);
            } else {
                remaining += 1;
            }
        }
        if it.skip || bm.count() > 0 {
            have.push(ItemHave {
                item: i as u32,
                skip: it.skip,
                done: if it.skip { Vec::new() } else { bm.as_bytes().to_vec() },
            });
        }
    }
    ctl.done.store(already, Ordering::Relaxed);

    let budget = memory_budget(offer.chunk_size);
    let inc = Arc::new(Incoming {
        ctl: ctl.clone(),
        peer_fp,
        peer_hex,
        root: root.clone(),
        chunk_size: offer.chunk_size,
        items,
        remaining: AtomicU64::new(remaining),
        active_streams: AtomicUsize::new(0),
        notify: Notify::new(),
        error: Mutex::new(None),
        pool: BufPool::new(offer.chunk_size as usize, budget),
        write_mem: Arc::new(Semaphore::new(kib_permits(budget) as usize)),
        budget_kib: kib_permits(budget),
        write_ops: Arc::new(Semaphore::new(WRITE_OPS as usize)),
        closed: AtomicBool::new(false),
        policy: settings.conflict_policy,
        claimed: Mutex::new(HashSet::new()),
        journal,
        peer_v2,
        idle: if peer_v2 { IDLE_V2 } else { IDLE_V1 },
    });
    let _ = slot.set(inc.clone());
    inner.incoming.lock().insert(offer.transfer, inc.clone());

    let streams = if settings.parallel_streams > 0 {
        settings.parallel_streams
    } else {
        8
    };
    send_frame(&mut wr, &Frame::Accept(Accept { have, streams })).await?;
    if let Some(text) = &offer.text {
        inner.emit(EngineEvent::TextReceived {
            from: hello.name.clone(),
            text: text.clone(),
        });
    }
    ctl.set_state(TransferState::Transferring);

    let end = receive_until_done(&inc, &mut ctrl_rx, &mut wr).await;
    drop(reader);
    inner.incoming.lock().remove(&offer.transfer);
    // Let in-flight disk writes finish before closing or renaming anything.
    inc.drain_writes().await;

    let (end, paths) = match end {
        Ok(()) => {
            ctl.set_state(TransferState::Finishing);
            let inc2 = inc.clone();
            match tokio::task::spawn_blocking(move || inc2.finalize()).await? {
                Ok(paths) => {
                    let _ = send_frame(&mut wr, &Frame::Complete { ok: true, message: String::new() }).await;
                    (End::Done, paths)
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    let _ = send_frame(&mut wr, &Frame::Complete { ok: false, message: msg.clone() }).await;
                    (End::Failed(msg), Vec::new())
                }
            }
        }
        Err(end) => {
            let inc2 = inc.clone();
            let discard = ctl.user_cancelled.load(Ordering::Acquire);
            let paused = matches!(&end, End::Cancelled(r) if r == PAUSED_REASON);
            let _ = tokio::task::spawn_blocking(move || {
                if discard {
                    inc2.discard_partials()
                } else {
                    inc2.keep_partials()
                }
            })
            .await;
            if paused {
                inner.add_resume_token(peer_fp, sig, root);
            }
            (end, Vec::new())
        }
    };
    let _ = wr.shutdown().await;
    inner.finish(&ctl, end, paths).await;
    Ok(())
}

/// Aborts a task when dropped (any early return from the control handler).
struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Owns the control stream's read side: delivers whole frames, and on single-stream
/// transfers reads chunk payloads itself (straight into the transfer).
async fn control_reader<R: AsyncRead + Unpin>(
    mut rd: R,
    slot: Arc<std::sync::OnceLock<Arc<Incoming>>>,
    tx: mpsc::UnboundedSender<Result<Frame>>,
) {
    loop {
        let r = match read_frame(&mut rd).await {
            Ok(Frame::Chunk(h)) => match slot.get() {
                Some(inc) => match inc.receive_chunk(h, &mut rd).await {
                    Ok(()) => continue,
                    Err(e) => Err(e),
                },
                None => Err(anyhow!("data arrived before the transfer was accepted")),
            },
            Ok(f) => Ok(f),
            Err(e) => Err(anyhow::Error::new(e)),
        };
        let stop = r.is_err();
        if tx.send(r).is_err() || stop {
            break;
        }
    }
}

/// A connection problem (as opposed to bad data or a disk error).
fn is_network_error(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() != std::io::ErrorKind::InvalidData))
}

/// Requests for lost pieces before the receiver gives up.
const MAX_NEED_ROUNDS: u32 = 3;

impl Incoming {
    /// Every file still missing pieces, with the pieces it has.
    fn missing(&self) -> Vec<ItemHave> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.offer.kind == ItemKind::File && !it.skip)
            .filter_map(|(i, it)| {
                let bm = it.bitmap.lock();
                (!bm.is_complete()).then(|| ItemHave { item: i as u32, skip: false, done: bm.as_bytes().to_vec() })
            })
            .collect()
    }

    /// No data stream is open and no disk write is pending.
    fn quiet(&self) -> bool {
        self.active_streams.load(Ordering::Acquire) == 0 && self.write_ops.available_permits() == WRITE_OPS as usize
    }
}

/// Reads the control stream until the sender says AllSent and every chunk has arrived.
type CtrlRx = mpsc::UnboundedReceiver<Result<Frame>>;

async fn receive_until_done<W>(inc: &Arc<Incoming>, rd: &mut CtrlRx, wr: &mut W) -> std::result::Result<(), End>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut rounds = 0;
    receive_until_done_rounds(inc, rd, wr, &mut rounds).await
}

async fn receive_until_done_rounds<W>(
    inc: &Arc<Incoming>,
    rd: &mut CtrlRx,
    wr: &mut W,
    rounds: &mut u32,
) -> std::result::Result<(), End>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let ctl = &inc.ctl;
    let fail = |e: anyhow::Error| -> End {
        let remote = ctl.remote_reason.lock().clone();
        if let Some(r) = remote {
            End::Cancelled(r)
        } else {
            End::Failed(format!("{e:#}"))
        }
    };
    loop {
        tokio::select! {
            // Whole frames from the reader task: receiving from a channel is cancel-safe.
            f = rd.recv() => match f {
                Some(Ok(Frame::StreamDone)) | Some(Ok(Frame::Ping)) => {}
                Some(Ok(Frame::AllSent)) => break,
                Some(Ok(Frame::Cancel { reason })) => {
                    *ctl.remote_reason.lock() = Some(reason.clone());
                    ctl.cancel.cancel();
                    return Err(End::Cancelled(reason));
                }
                Some(Ok(other)) => return Err(End::Failed(format!("Protocol error: unexpected {other:?}"))),
                Some(Err(e)) if is_network_error(&e) => {
                    let remote = ctl.remote_reason.lock().clone();
                    return Err(match remote {
                        Some(r) => End::Cancelled(r),
                        None => End::Failed(format!("Connection lost: {e:#}")),
                    });
                }
                Some(Err(e)) => {
                    let _ = send_frame(wr, &Frame::Cancel { reason: format!("Receiver error: {e:#}") }).await;
                    return Err(fail(e));
                }
                None => return Err(End::Failed("Connection lost".into())),
            },
            _ = ctl.cancel.cancelled() => {
                let reason = ctl.cancel_reason();
                let _ = send_frame(wr, &Frame::Cancel { reason: reason.clone() }).await;
                return Err(End::Cancelled(reason));
            }
            // A data stream failed (it sets `error` and notifies).
            _ = inc.notify.notified() => {}
        }
        let err = inc.error.lock().clone();
        if let Some(e) = err {
            let _ = send_frame(wr, &Frame::Cancel { reason: format!("Receiver error: {e}") }).await;
            return Err(End::Failed(e));
        }
    }

    // All sent: wait for the data streams to drain. If pieces are still missing once
    // everything is quiet (a stream broke), ask for them and keep receiving.
    let mut last_left = u64::MAX;
    let mut last_change = Instant::now();
    let mut quiet_since: Option<Instant> = None;
    loop {
        let left = inc.remaining.load(Ordering::Acquire);
        if left == 0 {
            return Ok(());
        }
        let err = inc.error.lock().clone();
        if let Some(e) = err {
            let _ = send_frame(wr, &Frame::Cancel { reason: format!("Receiver error: {e}") }).await;
            return Err(End::Failed(e));
        }
        if left != last_left {
            last_left = left;
            last_change = Instant::now();
            quiet_since = None;
        }
        if inc.quiet() {
            if quiet_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(1) {
                *rounds += 1;
                if *rounds > MAX_NEED_ROUNDS {
                    let msg = format!("{left} pieces never arrived");
                    let _ = send_frame(wr, &Frame::Complete { ok: false, message: msg.clone() }).await;
                    return Err(End::Failed(msg));
                }
                if !inc.peer_v2 {
                    // An older sender can't resend single pieces: end as "Paused" so
                    // pressing ▶ (or sending again) resumes with only what's missing.
                    tracing::info!("transfer {}: {left} pieces lost; pausing for resume", ctl.id);
                    let _ = send_frame(wr, &Frame::Cancel { reason: PAUSED_REASON.into() }).await;
                    return Err(End::Cancelled(PAUSED_REASON.into()));
                }
                tracing::info!("transfer {}: asking again for {left} lost pieces", ctl.id);
                if send_frame(wr, &Frame::Need(inc.missing())).await.is_err() {
                    return Err(End::Failed("Connection lost".into()));
                }
                return Box::pin(receive_until_done_rounds(inc, rd, wr, rounds)).await;
            }
        } else {
            quiet_since = None;
            if last_change.elapsed() > Duration::from_secs(30) {
                let msg = format!("{left} pieces never arrived");
                let _ = send_frame(wr, &Frame::Complete { ok: false, message: msg.clone() }).await;
                return Err(End::Failed(msg));
            }
        }
        tokio::select! {
            _ = inc.notify.notified() => {}
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            _ = ctl.cancel.cancelled() => {
                let reason = ctl.cancel_reason();
                let _ = send_frame(wr, &Frame::Cancel { reason: reason.clone() }).await;
                return Err(End::Cancelled(reason));
            }
        }
    }
}

pub(crate) async fn handle_data(
    inner: Arc<Inner>,
    mut stream: BoxStream,
    peer_fp: Fingerprint,
    transfer: TransferId,
) -> Result<()> {
    // The control handler registers the transfer just before sending Accept; a data
    // stream can race it by a few milliseconds.
    let mut inc = None;
    for _ in 0..50 {
        if let Some(i) = inner.incoming.lock().get(&transfer).cloned() {
            inc = Some(i);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let inc = inc.ok_or_else(|| anyhow!("data stream for unknown transfer {transfer}"))?;
    if inc.peer_fp != peer_fp {
        bail!("data stream from a different device was rejected");
    }
    inc.active_streams.fetch_add(1, Ordering::AcqRel);
    let r: Result<()> = async {
        loop {
            let f = match read_frame_watch(&mut stream, &inc.ctl.cancel, inc.idle).await {
                Ok(f) => f,
                Err(_) if inc.ctl.cancel.is_cancelled() => break,
                Err(e) => return Err(e.into()),
            };
            match f {
                Frame::Chunk(h) => inc.receive_chunk(h, &mut stream).await?,
                Frame::StreamDone | Frame::Cancel { .. } => break,
                Frame::Ping => {}
                other => bail!("unexpected frame on data stream: {other:?}"),
            }
        }
        Ok(())
    }
    .await;
    inc.active_streams.fetch_sub(1, Ordering::AcqRel);
    if let Err(e) = &r {
        if is_network_error(e) {
            // A broken stream only loses the pieces it carried; the control handler
            // asks the sender for them again after `AllSent`.
            tracing::info!("data stream for transfer {transfer} ended: {e:#}");
        } else if !inc.ctl.cancel.is_cancelled() {
            inc.fail(format!("{e:#}"));
        }
    }
    inc.notify.notify_one();
    let _ = stream.shutdown().await;
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    /// Frames that arrive in pieces, while notifications keep waking the control loop,
    /// still come out whole and in order (the reader task owns the stream).
    #[tokio::test]
    async fn partial_frames_survive_wakeups() {
        let (mut tx_side, rx_side) = tokio::io::duplex(64);
        let slot = Arc::new(std::sync::OnceLock::new());
        let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel();
        let _reader = AbortOnDrop(tokio::spawn(control_reader(rx_side, slot, ctrl_tx)));

        let frames = vec![
            Frame::Ping,
            Frame::Need(vec![ItemHave { item: 3, skip: false, done: vec![0xAA; 300] }]),
            Frame::Cancel { reason: "x".repeat(500) },
            Frame::AllSent,
        ];
        let bytes: Vec<u8> = frames.iter().flat_map(|f| encode_frame(f).unwrap()).collect();
        let writer = tokio::spawn(async move {
            for piece in bytes.chunks(7) {
                tx_side.write_all(piece).await.unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            tx_side
        });
        let notify = Arc::new(Notify::new());
        let n2 = notify.clone();
        let spammer = tokio::spawn(async move {
            loop {
                n2.notify_one();
                tokio::time::sleep(Duration::from_micros(300)).await;
            }
        });
        let mut got = Vec::new();
        while got.len() < frames.len() {
            tokio::select! {
                f = ctrl_rx.recv() => got.push(f.expect("reader ended").expect("bad frame")),
                _ = notify.notified() => {}
            }
        }
        spammer.abort();
        let _ = writer.await;
        assert_eq!(got, frames);
    }
}
