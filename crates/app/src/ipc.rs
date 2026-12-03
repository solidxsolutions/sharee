//! Single instance: the first Sharee owns a named pipe; later launches (e.g. Explorer's
//! "Send with Sharee", one per selected file) forward their arguments to it and exit.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};

#[derive(Serialize, Deserialize, Debug, Default, Clone)]
pub struct Message {
    pub send: Vec<PathBuf>,
    pub show: bool,
}

fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    let safe: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!(r"\\.\pipe\sharee-ipc-{safe}")
}

/// Returns the pipe server if we are the first instance, None if another one runs.
pub fn claim() -> Option<NamedPipeServer> {
    ServerOptions::new()
        .first_pipe_instance(true)
        .create(pipe_name())
        .ok()
}

/// Sends `msg` to the running instance.
pub async fn forward(msg: &Message) -> std::io::Result<()> {
    let mut last = None;
    for _ in 0..20 {
        match ClientOptions::new().open(pipe_name()) {
            Ok(mut c) => {
                let data = serde_json::to_vec(msg)?;
                c.write_all(&data).await?;
                c.flush().await?;
                return Ok(());
            }
            Err(e) => {
                last = Some(e);
                // All pipe instances busy: retry shortly.
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("pipe unavailable")))
}

/// Serves forwarded messages forever.
pub async fn serve(first: NamedPipeServer, on_message: impl Fn(Message) + Send + 'static) {
    let mut server = first;
    loop {
        if server.connect().await.is_err() {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let next = match ServerOptions::new().create(pipe_name()) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("IPC pipe: {e}");
                return;
            }
        };
        let mut conn = std::mem::replace(&mut server, next);
        let mut buf = Vec::new();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), conn.read_to_end(&mut buf)).await;
        if let Ok(m) = serde_json::from_slice::<Message>(&buf) {
            on_message(m);
        }
    }
}
