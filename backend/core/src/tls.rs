//! Mutual TLS 1.3 with self-signed device certificates.
//!
//! Certificates are not checked against any CA. Instead both verifiers check the
//! handshake signature (proof the peer owns the key) and the caller pins the peer's
//! fingerprint afterwards: against the ID that discovery advertised (sender side) or
//! the trusted list / user's accept decision (receiver side).

use std::io;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::identity::{fingerprint_of, Fingerprint, Identity};
use crate::stream::BoxStream;

fn provider() -> Arc<CryptoProvider> {
    use rustls::crypto::ring as r;
    let mut p = r::default_provider();
    // AES-128-GCM first: hardware accelerated and the fastest suite on x86.
    p.cipher_suites = vec![
        r::cipher_suite::TLS13_AES_128_GCM_SHA256,
        r::cipher_suite::TLS13_AES_256_GCM_SHA384,
        r::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
    ];
    Arc::new(p)
}

#[derive(Debug)]
struct PinnedLaterServer(Arc<CryptoProvider>);

impl ServerCertVerifier for PinnedLaterServer {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[derive(Debug)]
struct PinnedLaterClient(Arc<CryptoProvider>);

impl ClientCertVerifier for PinnedLaterClient {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

pub struct Tls {
    connector: TlsConnector,
    acceptor: TlsAcceptor,
}

/// rustls asks the socket for at most 4–16 KB per read; a read buffer underneath it
/// turns ~250 system calls per 4 MiB chunk into ~16.
const SOCKET_READ_BUFFER: usize = 256 * 1024;

fn buffered(io: BoxStream) -> tokio::io::BufReader<BoxStream> {
    tokio::io::BufReader::with_capacity(SOCKET_READ_BUFFER, io)
}

impl Tls {
    pub fn new(id: &Identity) -> anyhow::Result<Self> {
        let p = provider();
        let cert = CertificateDer::from(id.cert_der.clone());
        let key = || PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(id.key_der.clone()));

        let mut client = rustls::ClientConfig::builder_with_provider(p.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedLaterServer(p.clone())))
            .with_client_auth_cert(vec![cert.clone()], key())?;
        client.resumption = rustls::client::Resumption::disabled();

        let mut server = rustls::ServerConfig::builder_with_provider(p.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_client_cert_verifier(Arc::new(PinnedLaterClient(p)))
            .with_single_cert(vec![cert], key())?;
        // No session tickets: data streams are write-only for the client, and unread
        // tickets make Windows reset (RST) the connection when the client closes it.
        server.send_tls13_tickets = 0;

        Ok(Self {
            connector: TlsConnector::from(Arc::new(client)),
            acceptor: TlsAcceptor::from(Arc::new(server)),
        })
    }

    /// Client side handshake. Returns the stream and the server's fingerprint.
    pub async fn connect(&self, io: BoxStream) -> io::Result<(BoxStream, Fingerprint)> {
        let name = ServerName::try_from("sharee.local")
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let s = self.connector.connect(name, buffered(io)).await?;
        let fp = s
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|c| c.first())
            .map(|c| fingerprint_of(c.as_ref()))
            .ok_or_else(|| no_cert())?;
        Ok((Box::new(s), fp))
    }

    /// Server side handshake. Returns the stream and the client's fingerprint.
    pub async fn accept(&self, io: BoxStream) -> io::Result<(BoxStream, Fingerprint)> {
        let s = self.acceptor.accept(buffered(io)).await?;
        let fp = s
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|c| c.first())
            .map(|c| fingerprint_of(c.as_ref()))
            .ok_or_else(|| no_cert())?;
        Ok((Box::new(s), fp))
    }
}

fn no_cert() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "peer sent no certificate")
}
