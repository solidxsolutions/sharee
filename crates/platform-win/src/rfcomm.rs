//! Bluetooth Classic RFCOMM sockets via Winsock (`AF_BTH`).
//!
//! Slow (~100–250 KB/s) but works with no Wi-Fi at all. The server registers an SDP
//! record for [`SERVICE_UUID`] so clients only need the other PC's Bluetooth address.

use anyhow::{bail, Result};
use sharee_core::stream::{bridge_blocking, BoxStream};
use sharee_core::{Engine, LinkKind, StreamOpener};
use std::future::Future;
use std::io;
use std::mem::{size_of, zeroed};
use std::pin::Pin;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::Bluetooth::SOCKADDR_BTH;
use windows_sys::Win32::Networking::WinSock::*;

use crate::wide;

/// Sharee's RFCOMM service class: 6c5f3a52-9a4b-4c1e-8f6e-53484152 4545 ("SHAREE").
pub const SERVICE_UUID: GUID = GUID {
    data1: 0x6c5f3a52,
    data2: 0x9a4b,
    data3: 0x4c1e,
    data4: [0x8f, 0x6e, 0x53, 0x48, 0x41, 0x52, 0x45, 0x45],
};

const AF_BTH: u16 = 32;
const BTHPROTO_RFCOMM: i32 = 3;
const NS_BTH: u32 = 16;
const BT_PORT_ANY: u32 = 0xFFFF_FFFF;

fn wsa_init() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let mut data: WSADATA = zeroed();
        WSAStartup(0x0202, &mut data);
    });
}

fn last_error() -> io::Error {
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
}

/// An RFCOMM socket shared by a reader and a writer thread.
pub struct BtSocket(SOCKET);

unsafe impl Send for BtSocket {}
unsafe impl Sync for BtSocket {}

impl Drop for BtSocket {
    fn drop(&mut self) {
        unsafe {
            closesocket(self.0);
        }
    }
}

struct Half(Arc<BtSocket>);

impl io::Read for Half {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { recv(self.0 .0, buf.as_mut_ptr(), buf.len().min(i32::MAX as usize) as i32, 0) };
        if n < 0 {
            Err(last_error())
        } else {
            Ok(n as usize)
        }
    }
}

impl io::Write for Half {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = unsafe { send(self.0 .0, buf.as_ptr(), buf.len().min(i32::MAX as usize) as i32, 0) };
        if n < 0 {
            Err(last_error())
        } else {
            Ok(n as usize)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn into_stream(s: BtSocket) -> BoxStream {
    let s = Arc::new(s);
    bridge_blocking(Half(s.clone()), Half(s))
}

/// Connects to a remote Sharee RFCOMM service (blocking, may take a few seconds).
pub fn connect_blocking(addr: u64) -> io::Result<BtSocket> {
    wsa_init();
    unsafe {
        let s = socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM);
        if s == INVALID_SOCKET {
            return Err(last_error());
        }
        let sock = BtSocket(s);
        let mut sa: SOCKADDR_BTH = zeroed();
        sa.addressFamily = AF_BTH;
        sa.btAddr = addr;
        sa.serviceClassId = SERVICE_UUID;
        sa.port = 0;
        let r = connect(s, &sa as *const _ as *const SOCKADDR, size_of::<SOCKADDR_BTH>() as i32);
        if r != 0 {
            return Err(last_error());
        }
        Ok(sock)
    }
}

/// Route for the engine: every `open()` makes a new RFCOMM connection.
pub struct RfcommOpener {
    pub addr: u64,
}

impl StreamOpener for RfcommOpener {
    fn open(&self) -> Pin<Box<dyn Future<Output = io::Result<BoxStream>> + Send + 'static>> {
        let addr = self.addr;
        Box::pin(async move {
            let s = tokio::task::spawn_blocking(move || connect_blocking(addr))
                .await
                .map_err(io::Error::other)??;
            Ok(into_stream(s))
        })
    }
    fn max_streams(&self) -> usize {
        1
    }
    fn link(&self) -> LinkKind {
        LinkKind::Bluetooth
    }
}

/// Listening RFCOMM socket with a registered SDP record. Accepted connections are
/// handed to the engine.
pub struct RfcommServer {
    listen: SOCKET,
    stop: Arc<AtomicBool>,
    channel: u32,
}

impl RfcommServer {
    pub fn start(engine: Engine, rt: tokio::runtime::Handle) -> Result<RfcommServer> {
        wsa_init();
        unsafe {
            let s = socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM);
            if s == INVALID_SOCKET {
                bail!("Bluetooth sockets unavailable: {}", last_error());
            }
            let fail = |what: &str| -> anyhow::Error {
                let e = last_error();
                closesocket(s);
                anyhow::anyhow!("Bluetooth {what} failed: {e}")
            };
            let mut sa: SOCKADDR_BTH = zeroed();
            sa.addressFamily = AF_BTH;
            sa.port = BT_PORT_ANY;
            if bind(s, &sa as *const _ as *const SOCKADDR, size_of::<SOCKADDR_BTH>() as i32) != 0 {
                return Err(fail("bind"));
            }
            let mut len = size_of::<SOCKADDR_BTH>() as i32;
            if getsockname(s, &mut sa as *mut _ as *mut SOCKADDR, &mut len) != 0 {
                return Err(fail("getsockname"));
            }
            if listen(s, 4) != 0 {
                return Err(fail("listen"));
            }
            let channel = sa.port;
            if let Err(e) = register_service(&mut sa) {
                closesocket(s);
                return Err(e);
            }
            tracing::info!("Bluetooth RFCOMM server on channel {channel}");

            let stop = Arc::new(AtomicBool::new(false));
            let stop2 = stop.clone();
            let listen_sock = s;
            std::thread::Builder::new()
                .name("rfcomm-accept".into())
                .spawn(move || loop {
                    let c = accept(listen_sock, null_mut(), null_mut());
                    if stop2.load(Ordering::Acquire) {
                        if c != INVALID_SOCKET {
                            closesocket(c);
                        }
                        break;
                    }
                    if c == INVALID_SOCKET {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        continue;
                    }
                    tracing::info!("Bluetooth connection accepted");
                    let engine = engine.clone();
                    let _g = rt.enter();
                    let stream = into_stream(BtSocket(c));
                    engine.accept_external(stream, LinkKind::Bluetooth);
                })?;
            Ok(RfcommServer { listen: s, stop, channel })
        }
    }

    pub fn channel(&self) -> u32 {
        self.channel
    }
}

unsafe fn register_service(sa: &mut SOCKADDR_BTH) -> Result<()> {
    let mut name = wide("Sharee");
    let mut uuid = SERVICE_UUID;
    let mut csa: CSADDR_INFO = zeroed();
    csa.LocalAddr.lpSockaddr = sa as *mut _ as *mut SOCKADDR;
    csa.LocalAddr.iSockaddrLength = size_of::<SOCKADDR_BTH>() as i32;
    csa.iSocketType = SOCK_STREAM;
    csa.iProtocol = BTHPROTO_RFCOMM;
    let mut qs: WSAQUERYSETW = zeroed();
    qs.dwSize = size_of::<WSAQUERYSETW>() as u32;
    qs.lpszServiceInstanceName = name.as_mut_ptr();
    qs.lpServiceClassId = &mut uuid;
    qs.dwNameSpace = NS_BTH;
    qs.dwNumberOfCsAddrs = 1;
    qs.lpcsaBuffer = &mut csa;
    if WSASetServiceW(&qs, RNRSERVICE_REGISTER, 0) != 0 {
        bail!("Bluetooth service registration failed: {}", last_error());
    }
    Ok(())
}

impl Drop for RfcommServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Closing the listening socket unblocks accept().
        unsafe {
            closesocket(self.listen);
        }
    }
}
