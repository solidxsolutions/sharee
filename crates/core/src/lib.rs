//! Sharee core: everything that is not UI and not Windows-radio specific.
//!
//! * [`engine::Engine`] owns the TCP listener, the LAN discovery task, the peer
//!   registry and all running transfers, and reports to the UI via [`EngineEvent`].
//! * Transfers run over mutually-authenticated TLS 1.3 using a per-device
//!   self-signed certificate ([`identity`]), split into parallel streams and
//!   per-chunk BLAKE3-verified ([`transfer`]).

pub mod approvals;
pub mod ble_payload;
pub mod discovery;
pub mod engine;
pub mod history;
pub mod identity;
pub mod netif;
pub mod paths;
pub mod peers;
pub mod protocol;
pub mod settings;
pub mod stream;
pub mod tls;
pub mod transfer;
pub mod trust;
pub mod util;

pub use engine::{
    Decision, Engine, EngineEvent, IncomingRequest, LinkKind, ProgressUpdate, Route, SendRequest,
    StartOptions, StreamOpener, TransferId, TransferInfo, TransferResult, TransferState,
};
pub use identity::{DeviceId, Fingerprint, Identity};
pub use paths::AppPaths;
pub use peers::{Peer, PeerRegistry};
pub use settings::Settings;
pub use stream::BoxStream;
