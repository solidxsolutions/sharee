//! Wire protocol. Every frame is `u32 LE length` + postcard-encoded [`Frame`].
//! A `Chunk` frame is followed directly by `header.len` raw payload bytes.

use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::identity::DeviceId;

pub const PROTOCOL_VERSION: u16 = 1;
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
