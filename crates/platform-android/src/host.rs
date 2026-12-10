//! Events for the Kotlin service, and its answers.

use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::oneshot;

struct Queue {
    tx: Mutex<Sender<String>>,
    rx: Mutex<Receiver<String>>,
}

fn queue() -> &'static Queue {
    static QUEUE: OnceLock<Queue> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = channel();
        Queue { tx: Mutex::new(tx), rx: Mutex::new(rx) }
    })
}

type Waiters = HashMap<i64, oneshot::Sender<Result<(), String>>>;
static WAITING: Mutex<Option<Waiters>> = Mutex::new(None);
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

/// Queues an event for the service.
pub fn post(event: Value) {
    let _ = queue().tx.lock().send(event.to_string());
}

/// The next event, waiting up to a second for one (called on the service's thread).
pub fn next() -> Option<String> {
    queue().rx.lock().recv_timeout(Duration::from_millis(500)).ok()
}

/// Forgets queued events (they belong to an engine that has stopped).
pub fn clear() {
    let rx = queue().rx.lock();
    while rx.try_recv().is_ok() {}
}

/// Asks the service to do something and waits for the outcome.
pub async fn call(mut event: Value, timeout: Duration) -> Result<(), String> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    event["id"] = id.into();
    let (tx, rx) = oneshot::channel();
    WAITING.lock().get_or_insert_with(HashMap::new).insert(id, tx);
    post(event);
    let result = tokio::time::timeout(timeout, rx).await;
    if let Some(w) = WAITING.lock().as_mut() {
        w.remove(&id);
    }
    match result {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => Err("cancelled".into()),
        Err(_) => Err("timed out".into()),
    }
}

/// The service's answer to [`call`]; `error` is None when it worked.
pub fn reply(id: i64, error: Option<String>) {
    let waiter = WAITING.lock().as_mut().and_then(|w| w.remove(&id));
    if let Some(tx) = waiter {
        let _ = tx.send(error.map_or(Ok(()), Err));
    }
}
