//! Optional certificate configuration and TLS transport for managed Web Hosts.

use std::{
    collections::HashSet,
    error::Error,
    io::{self, IoSlice},
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::{Duration, Instant},
};

use axum::serve::Listener;
use futures_util::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use rustls::{
    ConfigBuilder, ServerConfig,
    crypto::{CryptoProvider, ring},
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::{ParsedCertificate, ResolvesServerCertUsingSni, WantsServerCert},
    sign::CertifiedKey,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore, watch},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};

use super::WebError;

/// TLS handshake metadata shared by every request on an accepted WebHost connection.
/// Plain HTTP requests omit this extension. Axum handlers can extract
/// `Option<axum::Extension<WebTlsConnectionInfo>>`.
#[derive(Clone, Debug)]
pub struct WebTlsConnectionInfo {
    server_name: Option<Arc<str>>,
}

impl WebTlsConnectionInfo {
    pub(super) fn from_stream<I>(stream: &TlsStream<I>) -> Self {
        Self {
            server_name: stream.get_ref().1.server_name().map(Arc::from),
        }
    }

    /// The client-supplied SNI name recorded by rustls, or `None` when omitted.
    /// Applications that require a match with the HTTP authority must check it per request.
    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }
}

/// Per-host HTTPS configuration. Each constructor takes a leaf-first PEM chain
/// and a matching unencrypted PEM private key. Clients verify trust and names.
pub struct WebTls {
    config: watch::Receiver<Arc<ServerConfig>>,
    max_connections: usize,
    http1_header_timeout: Duration,
}

impl WebTls {
    fn new(config: watch::Receiver<Arc<ServerConfig>>) -> Self {
        Self {
            config,
            max_connections: 1024,
            http1_header_timeout: Duration::from_secs(10),
        }
    }

    /// Configure the connection ceiling and HTTP/1 header deadline on this listener.
    ///
    /// The default ceiling is 1,024. It includes connections completing a TLS
    /// handshake and established connections, including upgrades. The default
    /// HTTP/1 timeout is 10 seconds for each request's headers. Certificate
    /// reloads keep both settings. Zero values and limits beyond the runtime's
    /// capacity return an invalid-input error.
    pub fn with_connection_limits(
        mut self,
        max_connections: usize,
        http1_header_timeout: Duration,
    ) -> Result<Self, WebError> {
        if !(1..=Semaphore::MAX_PERMITS).contains(&max_connections)
            || http1_header_timeout.is_zero()
            || Instant::now().checked_add(http1_header_timeout).is_none()
        {
            return Err(invalid_tls("invalid HTTPS connection limits").into());
        }
        self.max_connections = max_connections;
        self.http1_header_timeout = http1_header_timeout;
        Ok(self)
    }

    /// Start with this Host's Ring defaults. No process-wide provider is installed.
    pub fn builder() -> WebTlsBuilder {
        WebTlsBuilder {
            provider: ring::default_provider(),
        }
    }

    /// Keep this certificate for the lifetime of the Host.
    pub fn fixed(chain_pem: &[u8], key_pem: &[u8]) -> Result<Self, WebError> {
        Self::builder().fixed(chain_pem, key_pem)
    }

    /// Return the Host configuration and the handle that replaces its identity.
    pub fn reloadable(
        chain_pem: &[u8],
        key_pem: &[u8],
    ) -> Result<(Self, WebTlsReloader), WebError> {
        Self::builder().reloadable(chain_pem, key_pem)
    }

    /// Select a fixed certificate by the client's TLS server name (SNI).
    ///
    /// At least one identity is required. Names are exact, case-insensitive DNS
    /// names without a trailing dot. Unknown or missing SNI fails the handshake.
    pub fn fixed_sni(identities: &[WebTlsSniIdentity<'_>]) -> Result<Self, WebError> {
        Self::builder().fixed_sni(identities)
    }

    /// Select certificates by SNI and return the handle that replaces the map.
    ///
    /// Each name must be unique and match its leaf certificate. The initial map
    /// is validated before the Host is created.
    pub fn reloadable_sni(
        identities: &[WebTlsSniIdentity<'_>],
    ) -> Result<(Self, WebTlsSniReloader), WebError> {
        Self::builder().reloadable_sni(identities)
    }
}

/// Per-host key exchange selection for fixed and reloadable identities.
pub struct WebTlsBuilder {
    provider: CryptoProvider,
}

impl WebTlsBuilder {
    /// Offer the AWS-LC X25519MLKEM768 hybrid group alongside Ring's classical groups.
    /// The client's offer determines which shared group is negotiated.
    #[cfg(feature = "web-tls-post-quantum")]
    #[must_use]
    pub fn with_post_quantum_key_exchange(mut self) -> Self {
        use rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768;
        self.provider.kx_groups = [&[X25519MLKEM768][..], ring::DEFAULT_KX_GROUPS].concat();
        self
    }

    /// Build a fixed certificate configuration as in [`WebTls::fixed`].
    pub fn fixed(self, chain_pem: &[u8], key_pem: &[u8]) -> Result<WebTls, WebError> {
        let (tls, _) = self.reloadable(chain_pem, key_pem)?;
        Ok(tls)
    }

    /// Build a reloadable certificate configuration as in [`WebTls::reloadable`].
    pub fn reloadable(
        self,
        chain_pem: &[u8],
        key_pem: &[u8],
    ) -> Result<(WebTls, WebTlsReloader), WebError> {
        let config = server_config(Arc::new(self.provider), chain_pem, key_pem)?;
        let (sender, receiver) = watch::channel(config);
        Ok((WebTls::new(receiver), WebTlsReloader(sender)))
    }

    /// Build a fixed SNI configuration as in [`WebTls::fixed_sni`].
    pub fn fixed_sni(self, identities: &[WebTlsSniIdentity<'_>]) -> Result<WebTls, WebError> {
        let (tls, _) = self.reloadable_sni(identities)?;
        Ok(tls)
    }

    /// Build a reloadable SNI configuration as in [`WebTls::reloadable_sni`].
    pub fn reloadable_sni(
        self,
        identities: &[WebTlsSniIdentity<'_>],
    ) -> Result<(WebTls, WebTlsSniReloader), WebError> {
        let config = sni_server_config(Arc::new(self.provider), identities)?;
        let (sender, receiver) = watch::channel(config);
        Ok((WebTls::new(receiver), WebTlsSniReloader(sender)))
    }
}

/// A DNS name and its borrowed PEM certificate chain and unencrypted key.
#[derive(Clone, Copy)]
pub struct WebTlsSniIdentity<'a> {
    server_name: &'a str,
    chain_pem: &'a [u8],
    key_pem: &'a [u8],
}

impl<'a> WebTlsSniIdentity<'a> {
    /// Describe one identity to validate when building or replacing an SNI map.
    pub const fn new(server_name: &'a str, chain_pem: &'a [u8], key_pem: &'a [u8]) -> Self {
        Self {
            server_name,
            chain_pem,
            key_pem,
        }
    }
}

/// Updates the associated Host without closing existing connections.
#[derive(Clone)]
pub struct WebTlsReloader(watch::Sender<Arc<ServerConfig>>);

impl WebTlsReloader {
    /// Atomically install a complete configuration for subsequently accepted TCP
    /// connections. A rejected certificate/key pair leaves the current one active.
    pub fn reload(&self, chain_pem: &[u8], key_pem: &[u8]) -> Result<(), WebError> {
        let provider = self.0.borrow().crypto_provider().clone();
        publish(&self.0, server_config(provider, chain_pem, key_pem)?)
    }
}

/// Replaces an SNI map without closing established TLS connections.
#[derive(Clone)]
pub struct WebTlsSniReloader(watch::Sender<Arc<ServerConfig>>);

impl WebTlsSniReloader {
    /// Validate the complete map and publish it atomically for newly accepted
    /// TCP connections. A rejected update leaves every previous identity active.
    pub fn reload(&self, identities: &[WebTlsSniIdentity<'_>]) -> Result<(), WebError> {
        let provider = self.0.borrow().crypto_provider().clone();
        publish(&self.0, sni_server_config(provider, identities)?)
    }
}

fn publish(
    sender: &watch::Sender<Arc<ServerConfig>>,
    config: Arc<ServerConfig>,
) -> Result<(), WebError> {
    sender.send(config).map_err(|_| {
        io::Error::new(
            io::ErrorKind::NotConnected,
            "Web TLS configuration was dropped",
        )
    })?;
    Ok(())
}

fn server_config(
    provider: Arc<CryptoProvider>,
    chain_pem: &[u8],
    key_pem: &[u8],
) -> Result<Arc<ServerConfig>, WebError> {
    let (chain, key) = parse_identity(chain_pem, key_pem)?;
    let config = server_builder(provider)?
        .with_single_cert(chain, key)
        .map_err(invalid_tls)?;
    Ok(finish_server_config(config))
}

fn sni_server_config(
    provider: Arc<CryptoProvider>,
    identities: &[WebTlsSniIdentity<'_>],
) -> Result<Arc<ServerConfig>, WebError> {
    if identities.is_empty() {
        return Err(invalid_tls("expected at least one SNI identity").into());
    }
    let mut resolver = ResolvesServerCertUsingSni::new();
    let mut names = HashSet::with_capacity(identities.len());
    for identity in identities {
        let name = identity.server_name.to_ascii_lowercase();
        if name.ends_with('.') {
            return Err(invalid_tls("SNI names cannot have a trailing dot").into());
        }
        if !names.insert(name) {
            return Err(invalid_tls("duplicate SNI name").into());
        }
        let (chain, key) = parse_identity(identity.chain_pem, identity.key_pem)?;
        let signing_key = provider
            .key_provider
            .load_private_key(key)
            .map_err(invalid_tls)?;
        let certificate = CertifiedKey::new(chain, signing_key);
        certificate.keys_match().map_err(invalid_tls)?;
        resolver
            .add(identity.server_name, certificate)
            .map_err(invalid_tls)?;
    }
    let config = server_builder(provider)?.with_cert_resolver(Arc::new(resolver));
    Ok(finish_server_config(config))
}

fn finish_server_config(mut config: ServerConfig) -> Arc<ServerConfig> {
    if cfg!(feature = "web-http2") {
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    }
    Arc::new(config)
}

fn server_builder(
    provider: Arc<CryptoProvider>,
) -> Result<ConfigBuilder<ServerConfig, WantsServerCert>, WebError> {
    Ok(ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(invalid_tls)?
        .with_no_client_auth())
}

fn parse_identity(
    chain_pem: &[u8],
    key_pem: &[u8],
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), WebError> {
    let chain = CertificateDer::pem_slice_iter(chain_pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid_tls("invalid PEM certificate chain"))?;
    // The caller checks the leaf and its key. Parse the other certificates too.
    for certificate in chain.iter().skip(1) {
        ParsedCertificate::try_from(certificate)
            .map_err(|_| invalid_tls("invalid intermediate certificate"))?;
    }
    let mut keys = PrivateKeyDer::pem_slice_iter(key_pem);
    let key = match (keys.next(), keys.next()) {
        (Some(Ok(key)), None) => key,
        _ => return Err(invalid_tls("expected one unencrypted PEM private key").into()),
    };
    Ok((chain, key))
}

fn invalid_tls(reason: impl Into<Box<dyn Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

// Handshakes are owned by the listener, so shutdown drops unfinished peers
// immediately while the HTTP driver drains established responses.
const MAX_HANDSHAKES: usize = 64;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
type Handshake = BoxFuture<'static, Option<(TlsStream<AdmittedSocket>, SocketAddr)>>;

// The socket owns admission, including when Hyper moves the transport into
// an upgraded connection whose lifetime can outlast the HTTP connection task.
pub(super) struct AdmittedSocket {
    tcp: TcpStream,
    _permit: OwnedSemaphorePermit,
}

impl AsyncRead for AdmittedSocket {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_read(cx, buffer)
    }
}

impl AsyncWrite for AdmittedSocket {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.tcp).poll_write(cx, buffer)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffers: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.tcp).poll_write_vectored(cx, buffers)
    }

    fn is_write_vectored(&self) -> bool {
        self.tcp.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }
}

pub(super) struct TlsListener {
    tcp: TcpListener,
    tls: WebTls,
    connections: Arc<Semaphore>,
    pending: FuturesUnordered<Handshake>,
}

impl TlsListener {
    pub(super) fn new(tcp: TcpListener, tls: WebTls) -> Self {
        Self {
            tcp,
            connections: Arc::new(Semaphore::new(tls.max_connections)),
            tls,
            pending: FuturesUnordered::new(),
        }
    }

    pub(super) fn http1_header_timeout(&self) -> Duration {
        self.tls.http1_header_timeout
    }
}

impl Listener for TlsListener {
    type Io = TlsStream<AdmittedSocket>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            tokio::select! {
                completed = self.pending.next(), if !self.pending.is_empty() => {
                    if let Some(Some(connection)) = completed {
                        return connection;
                    }
                }
                (socket, addr) = async {
                    let permit = self.connections.clone().acquire_owned().await
                        .expect("listener never closes the semaphore");
                    let (tcp, addr) = Listener::accept(&mut self.tcp).await;
                    (AdmittedSocket { tcp, _permit: permit }, addr)
                }, if self.pending.len() < MAX_HANDSHAKES => {
                    let acceptor = TlsAcceptor::from(self.tls.config.borrow().clone());
                    let handshake = timeout(HANDSHAKE_TIMEOUT, acceptor.accept(socket));
                    self.pending.push(Box::pin(async move {
                        Some((handshake.await.ok()?.ok()?, addr))
                    }));
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.tcp.local_addr()
    }
}
