use tokio::io::{AsyncRead, AsyncWrite};

/// Any bidirectional byte stream a transfer can run over (TCP, TLS).
pub trait AsyncStream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> AsyncStream for T {}

pub type BoxStream = Box<dyn AsyncStream>;
