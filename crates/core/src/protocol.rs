//! Wire protocol. Every frame is `u32 LE length` + postcard-encoded [`Frame`].
//! A `Chunk` frame is followed directly by `header.len` raw payload bytes.

use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::identity::DeviceId;

/// 2 added `Need` (resend lost pieces), `InviteRef` and data-stream keep-alive pings.
/// Both are only used when both sides say 2 or later in `Hello`.
pub const PROTOCOL_VERSION: u16 = 2;
/// First version that understands `Need` and `InviteRef`.
pub const V_RECOVERY: u16 = 2;
/// Control frames can be large (an offer of 100k files), but bounded.
pub const MAX_FRAME: usize = 64 * 1024 * 1024;

pub type TransferId = u64;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Role {
    Control,
    Data { transfer: TransferId },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Hello {
    pub version: u16,
    pub device_id: DeviceId,
    pub name: String,
    pub role: Role,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    File,
    Dir,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OfferItem {
    /// Relative path, '/' separated. Sanitised again by the receiver.
    pub path: String,
    pub kind: ItemKind,
    pub size: u64,
    /// Modification time, unix seconds.
    pub mtime: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Offer {
    pub transfer: TransferId,
    pub items: Vec<OfferItem>,
    pub total_bytes: u64,
    pub chunk_size: u32,
    pub text: Option<String>,
    pub max_streams: u8,
}

/// Per-item state the receiver already has (resume) or wants skipped.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ItemHave {
    pub item: u32,
    pub skip: bool,
    /// Bitmap of chunks already received (bit i = chunk i).
    pub done: Vec<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Accept {
    pub have: Vec<ItemHave>,
    pub streams: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct ChunkHeader {
    pub item: u32,
    pub index: u32,
    /// Bytes following this frame on the wire.
    pub len: u32,
    /// Bytes after decompression.
    pub raw_len: u32,
    pub compressed: bool,
    /// BLAKE3 of the raw (decompressed) bytes.
    pub hash: [u8; 32],
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Frame {
    Hello(Hello),
    Offer(Offer),
    Accept(Accept),
    Decline { reason: String },
    Chunk(ChunkHeader),
    /// A data stream has nothing more to send.
    StreamDone,
    /// Sender has sent every chunk on every stream.
    AllSent,
    Complete { ok: bool, message: String },
    Cancel { reason: String },
    Ping,
    /// Receiver → sender after `AllSent`: pieces still missing (a data stream broke).
    /// Items not listed are complete. The sender resends and says `AllSent` again.
    Need(Vec<ItemHave>),
    /// Sender → receiver, before `Offer`: the Wi-Fi Direct invite this offer belongs to,
    /// so an "accept" given for that invite applies to this offer only.
    InviteRef([u8; 6]),
}

fn invalid<E: std::fmt::Display>(e: E) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

pub fn encode_frame(f: &Frame) -> io::Result<Vec<u8>> {
    let body = postcard::to_stdvec(f).map_err(invalid)?;
    let mut buf = Vec::with_capacity(4 + body.len());
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(&body);
    Ok(buf)
}

pub async fn write_frame<W: AsyncWrite + Unpin + ?Sized>(w: &mut W, f: &Frame) -> io::Result<()> {
    let buf = encode_frame(f)?;
    w.write_all(&buf).await
}

/// Writes a frame and flushes (control messages that the peer is waiting for).
pub async fn send_frame<W: AsyncWrite + Unpin + ?Sized>(w: &mut W, f: &Frame) -> io::Result<()> {
    write_frame(w, f).await?;
    w.flush().await
}

/// Like `read_exact`, but gives up as soon as `cancel` fires, or after `idle` passes
/// with no bytes arriving (the timer restarts with every read). Cancel-safe per read.
pub async fn read_exact_watch<R: AsyncRead + Unpin + ?Sized>(
    r: &mut R,
    buf: &mut [u8],
    cancel: &tokio_util::sync::CancellationToken,
    idle: std::time::Duration,
) -> io::Result<()> {
    let mut pos = 0;
    while pos < buf.len() {
        let n = tokio::select! {
            n = r.read(&mut buf[pos..]) => n?,
            _ = cancel.cancelled() => {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "transfer stopped"));
            }
            _ = tokio::time::sleep(idle) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("no data for {} s", idle.as_secs()),
                ));
            }
        };
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed"));
        }
        pos += n;
    }
    Ok(())
}

/// [`read_frame`] with cancellation and an inactivity timeout (see [`read_exact_watch`]).
pub async fn read_frame_watch<R: AsyncRead + Unpin + ?Sized>(
    r: &mut R,
    cancel: &tokio_util::sync::CancellationToken,
    idle: std::time::Duration,
) -> io::Result<Frame> {
    let mut len = [0u8; 4];
    read_exact_watch(r, &mut len, cancel, idle).await?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(invalid(format!("frame too large ({len} bytes)")));
    }
    let mut buf = vec![0u8; len];
    read_exact_watch(r, &mut buf, cancel, idle).await?;
    postcard::from_bytes(&buf).map_err(invalid)
}

/// Reads one whole frame. Not cancel-safe: dropping it mid-frame loses the bytes read
/// so far, so never race it in `select!` against something that can win — give the
/// stream to a dedicated reader task instead.
pub async fn read_frame<R: AsyncRead + Unpin + ?Sized>(r: &mut R) -> io::Result<Frame> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(invalid(format!("frame too large ({len} bytes)")));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    postcard::from_bytes(&buf).map_err(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_round_trip() {
        let frames = vec![
            Frame::Hello(Hello {
                version: PROTOCOL_VERSION,
                device_id: DeviceId([1, 2, 3, 4, 5, 6, 7, 8]),
                name: "PC".into(),
                role: Role::Data { transfer: 42 },
            }),
            Frame::Offer(Offer {
                transfer: 7,
                items: vec![OfferItem {
                    path: "a/b.txt".into(),
                    kind: ItemKind::File,
                    size: 10,
                    mtime: 5,
                }],
                total_bytes: 10,
                chunk_size: 4 << 20,
                text: Some("hi".into()),
                max_streams: 4,
            }),
            Frame::Chunk(ChunkHeader {
                item: 1,
                index: 2,
                len: 3,
                raw_len: 4,
                compressed: true,
                hash: [9; 32],
            }),
            Frame::AllSent,
        ];
        let mut buf = Vec::new();
        for f in &frames {
            write_frame(&mut buf, f).await.unwrap();
        }
        let mut r = &buf[..];
        for f in &frames {
            assert_eq!(&read_frame(&mut r).await.unwrap(), f);
        }
    }

    #[tokio::test]
    async fn rejects_huge_frame() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&(u32::MAX).to_le_bytes());
        let mut r = &buf[..];
        assert!(read_frame(&mut r).await.is_err());
    }
}

#[cfg(test)]
mod watch_tests {
    use super::*;
    use std::time::{Duration, Instant};
    use tokio::io::AsyncWriteExt;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn cancel_interrupts_a_stalled_payload() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        a.write_all(&[1u8; 100]).await.unwrap(); // half of what the reader wants, then silence
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            c2.cancel();
        });
        let t = Instant::now();
        let mut buf = [0u8; 200];
        let e = read_exact_watch(&mut b, &mut buf, &cancel, Duration::from_secs(60)).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        drop(a);
    }

    #[tokio::test]
    async fn idle_timeout_resets_while_bytes_arrive() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let cancel = CancellationToken::new();
        // A slow but steady sender (a byte every 40 ms for ~0.8 s) beats a 200 ms timeout.
        let w = tokio::spawn(async move {
            for _ in 0..20 {
                a.write_all(&[7]).await.unwrap();
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            a
        });
        let mut buf = [0u8; 20];
        read_exact_watch(&mut b, &mut buf, &cancel, Duration::from_millis(200)).await.unwrap();
        let _a = w.await.unwrap();
        // Then silence: the timeout fires.
        let e = read_exact_watch(&mut b, &mut buf[..1], &cancel, Duration::from_millis(200)).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
    }
}
