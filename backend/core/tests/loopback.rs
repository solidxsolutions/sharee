//! End-to-end transfers between two engines on 127.0.0.1.

use sharee_core::settings::{ConflictPolicy, ReceiveMode};
use sharee_core::*;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

struct Node {
    engine: Engine,
    events: UnboundedReceiver<EngineEvent>,
    _dir: tempfile::TempDir,
    save: PathBuf,
}

async fn node(configure: impl FnOnce(&mut Settings)) -> Node {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path().join("cfg")).unwrap();
    let (engine, events) = Engine::start(
        paths,
        StartOptions {
            port: Some(0),
            discovery: false,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let save = dir.path().join("recv");
    let mut s = engine.settings();
    s.save_dir = save.clone();
    s.receive_mode = ReceiveMode::Everyone;
    configure(&mut s);
    engine.update_settings(s).unwrap();
    Node {
        engine,
        events,
        _dir: dir,
        save,
    }
}

fn route_to(n: &Node) -> Route {
    Route::Tcp {
        addrs: vec![format!("127.0.0.1:{}", n.engine.port()).parse().unwrap()],
        link: LinkKind::Loopback,
    }
}

/// Auto-answers incoming requests on `n` and returns its finished results.
fn auto_answer(mut n: Node, accept: bool) -> (Engine, PathBuf, tokio::task::JoinHandle<Vec<TransferResult>>, tempfile::TempDir) {
    let engine = n.engine.clone();
    let save = n.save.clone();
    let dir = n._dir;
    let h = tokio::spawn(async move {
        let mut done = Vec::new();
        while let Some(ev) = n.events.recv().await {
            match ev {
                EngineEvent::Incoming(req) => n.engine.respond(
                    req.transfer,
                    if accept { Decision::accept() } else { Decision::decline() },
                ),
                EngineEvent::Finished(r) => {
                    done.push(r);
                    return done;
                }
                _ => {}
            }
        }
        done
    });
    (engine, save, h, dir)
}

async fn wait_finished(events: &mut UnboundedReceiver<EngineEvent>, id: TransferId) -> TransferResult {
    tokio::time::timeout(Duration::from_secs(120), async {
        while let Some(ev) = events.recv().await {
            if let EngineEvent::Finished(r) = ev {
                if r.id == id {
                    return r;
                }
            }
        }
        panic!("event channel closed");
    })
    .await
    .expect("transfer timed out")
}

/// Accepts every incoming request on `engine` and forwards each finished result. The
/// engine reports a receive as finished only after its partial files and resume state
/// are saved, so waiting for it is the safe point to resume or restart.
fn accept_all(engine: Engine, mut events: UnboundedReceiver<EngineEvent>) -> UnboundedReceiver<TransferResult> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(ev) = events.recv().await {
            match ev {
                EngineEvent::Incoming(r) => engine.respond(r.transfer, Decision::accept()),
                EngineEvent::Finished(r) => {
                    let _ = tx.send(r);
                }
                _ => {}
            }
        }
    });
    rx
}

async fn next_finished(rx: &mut UnboundedReceiver<TransferResult>) -> TransferResult {
    tokio::time::timeout(Duration::from_secs(120), rx.recv())
        .await
        .expect("receiver did not finish")
        .expect("receiver stopped")
}

fn write_random(path: &Path, len: usize, seed: u64) {
    let mut x = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    let mut v = Vec::with_capacity(len);
    while v.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(len);
    std::fs::write(path, v).unwrap();
}

fn same(a: &Path, b: &Path) -> bool {
    std::fs::read(a).unwrap() == std::fs::read(b).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sends_files_and_folders() {
    let src = tempfile::tempdir().unwrap();
    let big = src.path().join("big.bin");
    write_random(&big, 21 * 1024 * 1024 + 123, 1);
    let folder = src.path().join("Photos");
    std::fs::create_dir_all(folder.join("nested/empty")).unwrap();
    for i in 0..300 {
        std::fs::write(folder.join(format!("small-{i}.txt")), format!("file number {i}")).unwrap();
    }
    // Exercise compressed and plain chunks in a single file, including a short tail.
    let mut mixed = vec![0x41; (1 << 20) + 123];
    mixed.extend_from_slice(&std::fs::read(&big).unwrap()[..1 << 20]);
    std::fs::write(folder.join("mixed.bin"), mixed).unwrap();
    write_random(&folder.join("nested/mid.bin"), 5 * 1024 * 1024, 2);
    std::fs::write(src.path().join("empty.txt"), b"").unwrap();

    let mut a = node(|_| {}).await;
    let b = node(|_| {}).await;
    let route = route_to(&b);
    let expect = b.engine.device_id();
    let (_eb, save, recv, _d) = auto_answer(b, true);

    let id = a
        .engine
        .send(SendRequest {
            route,
            expect: Some(expect),
            peer_name: "B".into(),
            paths: vec![big.clone(), folder.clone(), src.path().join("empty.txt")],
            text: None,
            invite: None,
        })
        .unwrap();
    let r = wait_finished(&mut a.events, id).await;
    assert_eq!(r.state, TransferState::Done, "{}", r.message);
    let rr = recv.await.unwrap();
    assert_eq!(rr[0].state, TransferState::Done, "{}", rr[0].message);

    assert!(same(&folder.join("mixed.bin"), &save.join("Photos/mixed.bin")));
    assert!(same(&big, &save.join("big.bin")));
    assert!(same(&folder.join("nested/mid.bin"), &save.join("Photos/nested/mid.bin")));
    assert!(same(&folder.join("small-299.txt"), &save.join("Photos/small-299.txt")));
    assert!(save.join("Photos/nested/empty").is_dir());
    assert_eq!(std::fs::metadata(save.join("empty.txt")).unwrap().len(), 0);
    // No leftovers.
    let leftovers = walk(&save)
        .into_iter()
        .filter(|p| p.to_string_lossy().contains("sharee-part"))
        .count();
    assert_eq!(leftovers, 0);
}

/// Run explicitly with --ignored --nocapture. The limiter charges framed
/// bytes before TLS, so these timings model a constrained sender, not Wi-Fi.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual throughput comparison"]
async fn compare_auto_compression() {
    use sharee_core::settings::Compression;
    let src = tempfile::tempdir().unwrap();
    let path = src.path().join("input.bin");
    const SIZE: usize = 32 << 20;
    for kind in ["random", "repeated"] {
        if kind == "random" {
            write_random(&path, SIZE, 42);
        } else {
            std::fs::write(&path, b"Sharee transfer test data 12345\n".repeat(SIZE / 32)).unwrap();
        }
        for mode in [Compression::Off, Compression::Auto] {
            let mut a = node(|s| {
                s.bandwidth_limit_mbs = 16;
                s.compression = mode;
            }).await;
            let b = node(|_| {}).await;
            let route = route_to(&b);
            let expect = b.engine.device_id();
            let (_engine, save, recv, _dir) = auto_answer(b, true);
            let start = std::time::Instant::now();
            let id = a.engine.send(SendRequest {
                route,
                expect: Some(expect),
                peer_name: "B".into(),
                paths: vec![path.clone()],
                text: None,
                invite: None,
            }).unwrap();
            let result = wait_finished(&mut a.events, id).await;
            assert_eq!(result.state, TransferState::Done, "{}", result.message);
            assert_eq!(recv.await.unwrap()[0].state, TransferState::Done);
            let elapsed = start.elapsed().as_secs_f64();
            assert!(same(&path, &save.join("input.bin")));
            println!("{kind} {mode:?}: {} bytes in {elapsed:.3}s", result.total_bytes);
        }
    }
}

fn walk(p: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                v.extend(walk(&path));
            }
            v.push(path);
        }
    }
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decline_and_receiving_off() {
    let src = tempfile::tempdir().unwrap();
    let f = src.path().join("a.txt");
    std::fs::write(&f, "hello").unwrap();

    let mut a = node(|_| {}).await;
    let b = node(|_| {}).await;
    let route = route_to(&b);
    let (_e, _s, _h, _d) = auto_answer(b, false);
    let id = a
        .engine
        .send(SendRequest { route, expect: None, peer_name: "B".into(), paths: vec![f.clone()], text: None, invite: None })
        .unwrap();
    assert_eq!(wait_finished(&mut a.events, id).await.state, TransferState::Declined);

    let c = node(|s| s.receive_mode = ReceiveMode::Off).await;
    let route = route_to(&c);
    let id = a
        .engine
        .send(SendRequest { route, expect: None, peer_name: "C".into(), paths: vec![f], text: None, invite: None })
        .unwrap();
    let r = wait_finished(&mut a.events, id).await;
    assert_eq!(r.state, TransferState::Declined);
    assert!(r.message.contains("off"), "{}", r.message);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refuses_wrong_identity() {
    let src = tempfile::tempdir().unwrap();
    let f = src.path().join("a.txt");
    std::fs::write(&f, "hello").unwrap();
    let mut a = node(|_| {}).await;
    let b = node(|_| {}).await;
    let route = route_to(&b);
    let (_e, _s, _h, _d) = auto_answer(b, true);
    let id = a
        .engine
        .send(SendRequest {
            route,
            expect: Some(DeviceId([0xAA; 8])),
            peer_name: "B".into(),
            paths: vec![f],
            text: None,
            invite: None,
        })
        .unwrap();
    let r = wait_finished(&mut a.events, id).await;
    assert_eq!(r.state, TransferState::Failed);
    assert!(r.message.contains("Security check"), "{}", r.message);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn text_and_conflict_rename() {
    let src = tempfile::tempdir().unwrap();
    let f = src.path().join("note.txt");
    std::fs::write(&f, "v2").unwrap();

    let mut a = node(|_| {}).await;
    let mut b = node(|s| s.conflict_policy = ConflictPolicy::Rename).await;
    std::fs::create_dir_all(&b.save).unwrap();
    std::fs::write(b.save.join("note.txt"), "v1").unwrap();
    let route = route_to(&b);
    let eb = b.engine.clone();
    let save = b.save.clone();
    let id = a
        .engine
        .send(SendRequest {
            route,
            expect: None,
            peer_name: "B".into(),
            paths: vec![f],
            text: Some("hello there".into()),
            invite: None,
        })
        .unwrap();
    let mut got_text = None;
    loop {
        match b.events.recv().await.unwrap() {
            EngineEvent::Incoming(r) => {
                assert_eq!(r.text.as_deref(), Some("hello there"));
                eb.respond(r.transfer, Decision::accept());
            }
            EngineEvent::TextReceived { text, .. } => got_text = Some(text),
            EngineEvent::Finished(r) => {
                assert_eq!(r.state, TransferState::Done, "{}", r.message);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(got_text.as_deref(), Some("hello there"));
    assert_eq!(wait_finished(&mut a.events, id).await.state, TransferState::Done);
    assert_eq!(std::fs::read_to_string(save.join("note.txt")).unwrap(), "v1");
    assert_eq!(std::fs::read_to_string(save.join("note (1).txt")).unwrap(), "v2");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_then_resume_sends_only_the_rest() {
    let src = tempfile::tempdir().unwrap();
    let big = src.path().join("movie.bin");
    write_random(&big, 24 * 1024 * 1024, 3);

    // Slow the sender down so we can pause mid-way.
    let mut a = node(|s| s.bandwidth_limit_mbs = 8).await;
    let b = node(|_| {}).await;
    let route = route_to(&b);
    let save = b.save.clone();
    let expect = b.engine.device_id();
    let mut b_done = accept_all(b.engine.clone(), b.events);

    let id = a
        .engine
        .send(SendRequest { route: route.clone(), expect: Some(expect), peer_name: "B".into(), paths: vec![big.clone()], text: None, invite: None })
        .unwrap();
    // Wait until some data moved, then pause.
    loop {
        match a.events.recv().await.unwrap() {
            EngineEvent::Progress(p) if p.id == id && p.done > 8 * 1024 * 1024 => {
                a.engine.pause(id);
                break;
            }
            EngineEvent::Finished(r) if r.id == id => panic!("finished before pause: {:?}", r),
            _ => {}
        }
    }
    let r = wait_finished(&mut a.events, id).await;
    assert_eq!(r.state, TransferState::Cancelled);
    assert_eq!(r.message, "Paused");
    let first_moved = r.moved_bytes;
    assert!(first_moved > 0);
    // The receiver has kept its partial file and resume state once it reports.
    let rb = next_finished(&mut b_done).await;
    assert_eq!((rb.state, rb.message.as_str()), (TransferState::Cancelled, "Paused"));

    // Resume at full speed.
    let mut s = a.engine.settings();
    s.bandwidth_limit_mbs = 0;
    a.engine.update_settings(s).unwrap();
    let id2 = a
        .engine
        .send(SendRequest { route, expect: Some(expect), peer_name: "B".into(), paths: vec![big.clone()], text: None, invite: None })
        .unwrap();
    let r2 = wait_finished(&mut a.events, id2).await;
    assert_eq!(r2.state, TransferState::Done, "{}", r2.message);
    assert!(
        r2.moved_bytes < 24 * 1024 * 1024,
        "resume re-sent everything ({} bytes)",
        r2.moved_bytes
    );
    assert_eq!(next_finished(&mut b_done).await.state, TransferState::Done);
    assert!(same(&big, &save.join("movie.bin")));
}

fn files_under(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = walk(p).into_iter().filter(|x| x.is_file()).collect();
    v.sort();
    v
}

fn make_folder(root: &Path, files: usize, size: usize) -> PathBuf {
    let folder = root.join("Album");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    for i in 0..files {
        let dir = if i % 2 == 0 { folder.clone() } else { folder.join("sub") };
        write_random(&dir.join(format!("photo-{i:03}.jpg")), size + i * 7, 100 + i as u64);
    }
    std::fs::write(folder.join("empty.txt"), b"").unwrap();
    folder
}

fn assert_same_tree(src: &Path, dst: &Path) {
    let a = files_under(src);
    let b = files_under(dst);
    let rel = |base: &Path, v: &[PathBuf]| v.iter().map(|p| p.strip_prefix(base).unwrap().to_path_buf()).collect::<Vec<_>>();
    assert_eq!(rel(src, &a), rel(dst, &b), "file lists differ (duplicates or leftovers?)");
    for (x, y) in a.iter().zip(&b) {
        assert!(same(x, y), "{} differs", y.display());
    }
}

/// Files finished before a pause are saved under their real names right away; after
/// the receiving app restarts, resuming must neither resend nor duplicate them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_restart_resume_folder() {
    let src = tempfile::tempdir().unwrap();
    let folder = make_folder(src.path(), 24, 1024 * 1024);
    let total: u64 = files_under(&folder).iter().map(|p| std::fs::metadata(p).unwrap().len()).sum();

    let mut a = node(|s| {
        s.bandwidth_limit_mbs = 6;
        s.chunk_size_kib = 256;
    })
    .await;
    // Receiver config lives in a folder we keep, so it can be "restarted".
    let bdir = tempfile::tempdir().unwrap();
    let save = bdir.path().join("recv");
    let start_b = || async {
        let (e, ev) = Engine::start(AppPaths::new(bdir.path().join("cfg")).unwrap(), StartOptions { port: Some(0), discovery: false, ..Default::default() })
            .await
            .unwrap();
        let mut s = e.settings();
        s.save_dir = save.clone();
        s.receive_mode = ReceiveMode::Everyone;
        e.update_settings(s).unwrap();
        (e, ev)
    };
    let (b1, b1ev) = start_b().await;
    let route1 = Route::Tcp { addrs: vec![format!("127.0.0.1:{}", b1.port()).parse().unwrap()], link: LinkKind::Loopback };
    let mut b1_done = accept_all(b1.clone(), b1ev);
    let id = a
        .engine
        .send(SendRequest { route: route1, expect: Some(b1.device_id()), peer_name: "B".into(), paths: vec![folder.clone()], text: None, invite: None })
        .unwrap();
    loop {
        match a.events.recv().await.unwrap() {
            EngineEvent::Progress(p) if p.id == id && p.done > total / 2 => {
                a.engine.pause(id);
                break;
            }
            EngineEvent::Finished(r) if r.id == id => panic!("finished before pause: {:?}", r),
            _ => {}
        }
    }
    let r = wait_finished(&mut a.events, id).await;
    assert_eq!(r.state, TransferState::Cancelled);
    // Wait until the receiver has saved its journal and part files before "restarting".
    assert_eq!(next_finished(&mut b1_done).await.state, TransferState::Cancelled);
    let saved_before_restart = files_under(&save.join("Album"))
        .into_iter()
        .filter(|p| !p.to_string_lossy().contains("sharee-part"))
        .count();
    assert!(saved_before_restart > 0, "no file was saved before the pause");
    b1.shutdown();

    // "Restart" the receiver: same identity and save folder, no in-memory state.
    let (b2, mut b2ev) = start_b().await;
    let route2 = Route::Tcp { addrs: vec![format!("127.0.0.1:{}", b2.port()).parse().unwrap()], link: LinkKind::Loopback };
    let b2c = b2.clone();
    tokio::spawn(async move {
        while let Some(ev) = b2ev.recv().await {
            if let EngineEvent::Incoming(r) = ev {
                b2c.respond(r.transfer, Decision::accept());
            }
        }
    });
    let mut s = a.engine.settings();
    s.bandwidth_limit_mbs = 0;
    a.engine.update_settings(s).unwrap();
    let id2 = a
        .engine
        .send(SendRequest { route: route2, expect: Some(b2.device_id()), peer_name: "B".into(), paths: vec![folder.clone()], text: None, invite: None })
        .unwrap();
    let r2 = wait_finished(&mut a.events, id2).await;
    assert_eq!(r2.state, TransferState::Done, "{}", r2.message);
    assert!(r2.moved_bytes < total * 3 / 4, "resume re-sent too much ({} of {total} bytes)", r2.moved_bytes);
    assert_same_tree(&folder, &save.join("Album"));
    // No part files, sidecars or resume journal left behind.
    assert!(files_under(&save).iter().all(|p| {
        let n = p.to_string_lossy();
        !n.contains("sharee-part") && !n.contains(".sharee-resume-")
    }));
}

/// Many small files in parallel, multi-chunk files with small chunks, and a receiver
/// cancel that must leave no files behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn small_chunks_and_receiver_cancel() {
    let src = tempfile::tempdir().unwrap();
    let folder = make_folder(src.path(), 120, 300 * 1024);

    // 1. Full transfer with 128 KiB chunks: every file spans several chunks.
    let mut a = node(|s| s.chunk_size_kib = 128).await;
    let b = node(|_| {}).await;
    let route = route_to(&b);
    let (_eb, save, recv, _d) = auto_answer(b, true);
    let id = a
        .engine
        .send(SendRequest { route, expect: None, peer_name: "B".into(), paths: vec![folder.clone()], text: None, invite: None })
        .unwrap();
    assert_eq!(wait_finished(&mut a.events, id).await.state, TransferState::Done);
    assert_eq!(recv.await.unwrap()[0].state, TransferState::Done);
    assert_same_tree(&folder, &save.join("Album"));

    // 2. The receiver cancels half-way: nothing it received stays on disk.
    let mut a = node(|s| s.bandwidth_limit_mbs = 8).await;
    let mut c = node(|_| {}).await;
    let route = route_to(&c);
    let ec = c.engine.clone();
    let csave = c.save.clone();
    let id = a
        .engine
        .send(SendRequest { route, expect: None, peer_name: "C".into(), paths: vec![folder.clone()], text: None, invite: None })
        .unwrap();
    let mut rid = None;
    loop {
        match c.events.recv().await.unwrap() {
            EngineEvent::Incoming(r) => ec.respond(r.transfer, Decision::accept()),
            EngineEvent::Started(i) => rid = Some(i.id),
            EngineEvent::Progress(p) if Some(p.id) == rid && p.done > 12 * 1024 * 1024 => {
                ec.cancel(p.id);
            }
            EngineEvent::Finished(r) => {
                assert_eq!(r.state, TransferState::Cancelled, "{}", r.message);
                break;
            }
            _ => {}
        }
    }
    let r = wait_finished(&mut a.events, id).await;
    assert_ne!(r.state, TransferState::Done);
    assert!(files_under(&csave).is_empty(), "left behind: {:?}", files_under(&csave));
}

/// Forwards connections to `target`; the `kill_nth` connection (0-based) is cut after
/// `after` bytes from the sender.
async fn flaky_proxy(target: std::net::SocketAddr, kill_nth: usize, after: usize) -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        let mut n = 0;
        while let Ok((c, _)) = l.accept().await {
            let kill = n == kill_nth;
            n += 1;
            tokio::spawn(async move {
                let Ok(s) = tokio::net::TcpStream::connect(target).await else { return };
                let (mut cr, mut cw) = c.into_split();
                let (mut sr, mut sw) = s.into_split();
                let up = async {
                    let mut buf = vec![0u8; 64 * 1024];
                    let mut sent = 0;
                    loop {
                        let k = match cr.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(k) => k,
                        };
                        if kill && sent + k > after {
                            break; // drop the connection mid-stream
                        }
                        sent += k;
                        if sw.write_all(&buf[..k]).await.is_err() {
                            break;
                        }
                    }
                };
                let down = async {
                    let _ = tokio::io::copy(&mut sr, &mut cw).await;
                };
                tokio::select! { _ = up => {}, _ = down => {} }
            });
        }
    });
    addr
}

/// A data stream that breaks mid-transfer does not fail the transfer: the other
/// streams continue and the receiver asks for the lost pieces again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn survives_a_broken_stream() {
    let src = tempfile::tempdir().unwrap();
    let big = src.path().join("video.bin");
    write_random(&big, 40 * 1024 * 1024 + 77, 9);

    let mut a = node(|_| {}).await;
    let b = node(|_| {}).await;
    let target = format!("127.0.0.1:{}", b.engine.port()).parse().unwrap();
    // Connection 0 is the control connection; cut the first data stream after 3 MB.
    let proxy = flaky_proxy(target, 1, 3 * 1024 * 1024).await;
    let expect = b.engine.device_id();
    let (_eb, save, recv, _d) = auto_answer(b, true);
    let id = a
        .engine
        .send(SendRequest {
            route: Route::Tcp { addrs: vec![proxy], link: LinkKind::Loopback },
            expect: Some(expect),
            peer_name: "B".into(),
            paths: vec![big.clone()],
            text: None,
            invite: None,
        })
        .unwrap();
    let r = wait_finished(&mut a.events, id).await;
    assert_eq!(r.state, TransferState::Done, "{}", r.message);
    assert_eq!(recv.await.unwrap()[0].state, TransferState::Done);
    assert!(same(&big, &save.join("video.bin")));
}

async fn node_v(version: u16) -> Node {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path().join("cfg")).unwrap();
    let (engine, events) = Engine::start(
        paths,
        StartOptions { port: Some(0), discovery: false, protocol_version: Some(version) },
    )
    .await
    .unwrap();
    let save = dir.path().join("recv");
    let mut s = engine.settings();
    s.save_dir = save.clone();
    s.receive_mode = ReceiveMode::Everyone;
    engine.update_settings(s).unwrap();
    Node { engine, events, _dir: dir, save }
}

/// An accepted Wi-Fi Direct invite accepts only the offer that names that invite,
/// once; a revoked approval (failed join) asks again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn invite_approval_is_scoped_and_revocable() {
    let src = tempfile::tempdir().unwrap();
    let f = src.path().join("a.txt");
    std::fs::write(&f, "hello").unwrap();
    let mut a = node(|_| {}).await;
    let mut b = node(|_| {}).await;
    let route = route_to(&b);
    let (aid, bid) = (a.engine.device_id(), b.engine.device_id());

    // Sends with `invite`; returns whether B prompted (it then declines).
    async fn try_send(a: &mut Node, b: &mut Node, route: &Route, bid: DeviceId, f: &Path, invite: Option<[u8; 6]>) -> bool {
        let id = a
            .engine
            .send(SendRequest { route: route.clone(), expect: Some(bid), peer_name: "B".into(), paths: vec![f.to_path_buf()], text: None, invite })
            .unwrap();
        let mut prompted = false;
        loop {
            match b.events.recv().await.unwrap() {
                EngineEvent::Incoming(r) => {
                    prompted = true;
                    b.engine.respond(r.transfer, Decision::decline());
                }
                EngineEvent::Finished(_) => break,
                _ => {}
            }
            if prompted {
                break;
            }
        }
        wait_finished(&mut a.events, id).await;
        prompted
    }

    b.engine.pre_approve(aid, [1; 6]);
    assert!(try_send(&mut a, &mut b, &route, bid, &f, None).await, "offer without the invite must ask");
    assert!(try_send(&mut a, &mut b, &route, bid, &f, Some([2; 6])).await, "another invite must ask");
    assert!(!try_send(&mut a, &mut b, &route, bid, &f, Some([1; 6])).await, "the approved invite is accepted");
    assert!(try_send(&mut a, &mut b, &route, bid, &f, Some([1; 6])).await, "approval is used once");

    b.engine.pre_approve(aid, [3; 6]);
    b.engine.revoke_approval(aid, [3; 6]); // joining the direct link failed
    assert!(try_send(&mut a, &mut b, &route, bid, &f, Some([3; 6])).await, "revoked approval must ask");
}

/// With an older peer (no `Need`), a broken stream ends the transfer as "Paused"
/// with partial data kept, and sending again finishes it without starting over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mixed_version_recovery_falls_back_to_resume() {
    for (sender_v, receiver_v) in [(2u16, 1u16), (1, 2)] {
        let src = tempfile::tempdir().unwrap();
        let big = src.path().join("movie.bin");
        let total = 40 * 1024 * 1024 + 5;
        write_random(&big, total, 11);

        let mut a = node_v(sender_v).await;
        let b = node_v(receiver_v).await;
        let save = b.save.clone();
        let bid = b.engine.device_id();
        let bport = b.engine.port();
        let mut b_done = accept_all(b.engine.clone(), b.events);
        let direct: std::net::SocketAddr = format!("127.0.0.1:{bport}").parse().unwrap();
        let proxy = flaky_proxy(direct, 1, 3 * 1024 * 1024).await;
        let send = |a: &Node, addr| {
            a.engine
                .send(SendRequest {
                    route: Route::Tcp { addrs: vec![addr], link: LinkKind::Loopback },
                    expect: Some(bid),
                    peer_name: "B".into(),
                    paths: vec![big.clone()],
                    text: None,
                    invite: None,
                })
                .unwrap()
        };
        let id = send(&a, proxy);
        let r = wait_finished(&mut a.events, id).await;
        assert_eq!(r.state, TransferState::Cancelled, "v{sender_v}->v{receiver_v}: {}", r.message);
        assert_eq!(r.message, "Paused", "v{sender_v}->v{receiver_v}");

        // Retry only once the receiver has saved what it got and its resume state.
        let rb = next_finished(&mut b_done).await;
        assert_ne!(rb.state, TransferState::Done, "v{sender_v}->v{receiver_v}");
        let id = send(&a, direct);
        let r = wait_finished(&mut a.events, id).await;
        assert_eq!(r.state, TransferState::Done, "v{sender_v}->v{receiver_v}: {}", r.message);
        assert!((r.moved_bytes as usize) < total, "v{sender_v}->v{receiver_v}: resent everything");
        assert_eq!(next_finished(&mut b_done).await.state, TransferState::Done);
        assert!(same(&big, &save.join("movie.bin")));
    }
}
