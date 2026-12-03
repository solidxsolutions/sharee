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
        })
        .unwrap();
    let r = wait_finished(&mut a.events, id).await;
    assert_eq!(r.state, TransferState::Done, "{}", r.message);
    let rr = recv.await.unwrap();
    assert_eq!(rr[0].state, TransferState::Done, "{}", rr[0].message);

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
        .send(SendRequest { route, expect: None, peer_name: "B".into(), paths: vec![f.clone()], text: None })
        .unwrap();
    assert_eq!(wait_finished(&mut a.events, id).await.state, TransferState::Declined);

    let c = node(|s| s.receive_mode = ReceiveMode::Off).await;
    let route = route_to(&c);
    let id = a
        .engine
        .send(SendRequest { route, expect: None, peer_name: "C".into(), paths: vec![f], text: None })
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
    let mut b = node(|_| {}).await;
    let route = route_to(&b);
    let eb = b.engine.clone();
    let save = b.save.clone();
    let expect = b.engine.device_id();
    let recv = tokio::spawn(async move {
        let mut results = Vec::new();
        while let Some(ev) = b.events.recv().await {
            match ev {
                EngineEvent::Incoming(r) => eb.respond(r.transfer, Decision::accept()),
                EngineEvent::Finished(r) => {
                    results.push(r);
                    if results.len() == 2 {
                        break;
                    }
                }
                _ => {}
            }
        }
        results
    });

    let id = a
        .engine
        .send(SendRequest { route: route.clone(), expect: Some(expect), peer_name: "B".into(), paths: vec![big.clone()], text: None })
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

    // Resume at full speed.
    let mut s = a.engine.settings();
    s.bandwidth_limit_mbs = 0;
    a.engine.update_settings(s).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let id2 = a
        .engine
        .send(SendRequest { route, expect: Some(expect), peer_name: "B".into(), paths: vec![big.clone()], text: None })
        .unwrap();
    let r2 = wait_finished(&mut a.events, id2).await;
    assert_eq!(r2.state, TransferState::Done, "{}", r2.message);
    assert!(
        r2.moved_bytes < 24 * 1024 * 1024,
        "resume re-sent everything ({} bytes)",
        r2.moved_bytes
    );
    let results = recv.await.unwrap();
    assert_eq!(results[1].state, TransferState::Done);
    assert!(same(&big, &save.join("movie.bin")));
}
