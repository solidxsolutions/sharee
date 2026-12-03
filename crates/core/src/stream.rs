use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Any bidirectional byte stream a transfer can run over (TCP, TLS, Bluetooth bridge...).
pub trait AsyncStream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> AsyncStream for T {}

pub type BoxStream = Box<dyn AsyncStream>;

/// Turns a blocking reader/writer pair (e.g. two handles of one Bluetooth socket)
/// into an async stream, using one thread per direction.
pub fn bridge_blocking<R, W>(reader: R, writer: W) -> BoxStream
where
    R: std::io::Read + Send + 'static,
    W: std::io::Write + Send + 'static,
{
    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    let (mut from_app, mut to_app) = tokio::io::split(theirs);
    let handle = tokio::runtime::Handle::current();
    let h2 = handle.clone();

    std::thread::Builder::new()
        .name("bridge-read".into())
        .spawn(move || {
            let mut reader = reader;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if handle.block_on(to_app.write_all(&buf[..n])).is_err() {
                            break;
                        }
                    }
                }
            }
            let _ = handle.block_on(to_app.shutdown());
        })
        .expect("spawn bridge thread");

    std::thread::Builder::new()
        .name("bridge-write".into())
        .spawn(move || {
            let mut writer = writer;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match h2.block_on(from_app.read(&mut buf)) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if writer.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                }
            }
            let _ = writer.flush();
        })
        .expect("spawn bridge thread");

    Box::new(ours)
}
