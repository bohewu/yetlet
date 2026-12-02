use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use axum::{
    extract::Request,
    http::{Method, StatusCode, uri::PathAndQuery},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
};

#[cfg(feature = "web-tls")]
use {
    rustls::{
        ClientConfig, RootCertStore,
        crypto::ring,
        pki_types::{CertificateDer, DnsName, ServerName, pem::PemObject},
    },
    std::sync::Arc,
    tokio_rustls::TlsConnector,
};

use super::WebError;

const MAX_STATUS_LINE: usize = 1024;
const MAX_PROBE_PATH: usize = 1024;

/// An explicitly selected startup HTTP probe.
///
/// Before ordinary group admission, only this exact method and path-and-query
/// may reach the application. The exception ends when shutdown fences admission.
/// The probe uses one retained deadline, expects the selected status exactly,
/// and reads at most 1024 bytes of the response status line.
#[derive(Clone, Debug)]
pub struct HttpProbe {
    method: Method,
    path: String,
    expected: StatusCode,
    timeout: Duration,
}

impl HttpProbe {
    pub fn new(method: Method, path: impl Into<String>, expected_status: StatusCode) -> Self {
        Self {
            method,
            path: path.into(),
            expected: expected_status,
            timeout: Duration::from_secs(5),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub(super) fn validate(&self) -> Result<(), WebError> {
        let valid = self.path.starts_with('/')
            && self.path.len() <= MAX_PROBE_PATH
            && self.path.is_ascii()
            && !self.path.contains('#')
            && !self
                .path
                .bytes()
                .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
            && self.path.parse::<PathAndQuery>().is_ok();
        if valid {
            Ok(())
        } else {
            Err(WebError::message(
                io::ErrorKind::InvalidInput,
                "HTTP probe requires an ASCII path-and-query of at most 1024 bytes",
            ))
        }
    }

    pub(super) fn matches(&self, request: &Request) -> bool {
        request.method() == self.method
            && request
                .uri()
                .path_and_query()
                .is_some_and(|path| path.as_str() == self.path)
    }
}

/// An explicitly selected startup HTTPS probe for a managed TLS WebHost.
///
/// It connects to the Host's own bound listener over HTTP/1.1. The DNS name
/// supplies SNI and certificate verification, and the HTTP Host header also
/// includes the bound port. Trust comes from the supplied PEM certificates.
#[cfg(feature = "web-tls")]
#[derive(Clone, Debug)]
pub struct HttpsProbe {
    request: HttpProbe,
    server_name: DnsName<'static>,
    client: Arc<ClientConfig>,
}

#[cfg(feature = "web-tls")]
impl HttpsProbe {
    /// Configure an exact method, path-and-query and response status. Supply
    /// a DNS name without a trailing dot and a nonempty PEM trust bundle.
    pub fn new(
        method: Method,
        path: impl Into<String>,
        expected_status: StatusCode,
        server_name: impl Into<String>,
        trust_pem: &[u8],
    ) -> Result<Self, WebError> {
        let invalid_name = || {
            WebError::message(
                io::ErrorKind::InvalidInput,
                "HTTPS probe requires a DNS name without a trailing dot",
            )
        };
        let name = server_name.into().to_ascii_lowercase();
        if name.ends_with('.') {
            return Err(invalid_name());
        }
        let ServerName::DnsName(server_name) =
            ServerName::try_from(name).map_err(|_| invalid_name())?
        else {
            return Err(invalid_name());
        };
        let mut roots = RootCertStore::empty();
        for certificate in CertificateDer::pem_slice_iter(trust_pem) {
            let certificate =
                certificate.map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
            roots
                .add(certificate)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        }
        if roots.is_empty() {
            return Err(WebError::message(
                io::ErrorKind::InvalidInput,
                "HTTPS probe requires at least one PEM trust certificate",
            ));
        }
        let mut client = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        client.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Self {
            request: HttpProbe::new(method, path, expected_status),
            server_name,
            client: Arc::new(client),
        })
    }

    /// Share this deadline across the TCP connection, TLS handshake and HTTP exchange.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.request = self.request.with_timeout(timeout);
        self
    }

    fn authority(&self, port: u16) -> String {
        format!("{}:{port}", self.server_name.as_ref())
    }

    fn matches_authority(&self, request: &Request, port: u16) -> bool {
        use crate::web::WebTlsConnectionInfo;
        use axum::http::{Version, header::HOST};

        if request.version() != Version::HTTP_11
            || request.uri().authority().is_some()
            || !request
                .extensions()
                .get::<WebTlsConnectionInfo>()
                .and_then(WebTlsConnectionInfo::server_name)
                .is_some_and(|sni| sni.eq_ignore_ascii_case(self.server_name.as_ref()))
        {
            return false;
        }
        let authority = self.authority(port);
        let mut hosts = request.headers().get_all(HOST).iter();
        hosts
            .next()
            .is_some_and(|host| host.as_bytes().eq_ignore_ascii_case(authority.as_bytes()))
            && hosts.next().is_none()
    }
}

#[derive(Clone)]
pub(super) enum StartupProbe {
    Http(HttpProbe),
    #[cfg(feature = "web-tls")]
    Https(HttpsProbe),
}

impl StartupProbe {
    pub(super) fn request(&self) -> &HttpProbe {
        match self {
            Self::Http(probe) => probe,
            #[cfg(feature = "web-tls")]
            Self::Https(probe) => &probe.request,
        }
    }

    pub(super) fn matches(&self, request: &Request, port: u16) -> bool {
        match (self, port) {
            (Self::Http(probe), _) => probe.matches(request),
            #[cfg(feature = "web-tls")]
            (Self::Https(probe), port) => {
                probe.request.matches(request) && probe.matches_authority(request, port)
            }
        }
    }
}

pub(super) async fn run(endpoint: SocketAddr, probe: StartupProbe) -> Result<(), WebError> {
    let deadline = tokio::time::Instant::now()
        .checked_add(probe.request().timeout)
        .ok_or_else(|| {
            WebError::message(
                io::ErrorKind::InvalidInput,
                "HTTP probe deadline is out of range",
            )
        })?;
    // timeout_at polls the exchange before its timer. A retained exchange can
    // become ready after this deadline while the borrowing drive is suspended.
    // Check the same absolute deadline before publishing successful readiness.
    match tokio::time::timeout_at(deadline, exchange(endpoint, &probe)).await {
        Ok(Ok(())) if tokio::time::Instant::now() < deadline => Ok(()),
        Ok(Err(error)) => Err(error),
        _ => Err(WebError::message(
            io::ErrorKind::TimedOut,
            "HTTP startup probe timed out",
        )),
    }
}

async fn exchange(mut endpoint: SocketAddr, probe: &StartupProbe) -> Result<(), WebError> {
    // Wildcard listeners are probed through the matching loopback family.
    if endpoint.ip().is_unspecified() {
        endpoint.set_ip(match endpoint.ip() {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        });
    }
    let stream = TcpStream::connect(endpoint).await?;
    match probe {
        StartupProbe::Http(probe) => exchange_http(stream, probe, &endpoint.to_string()).await,
        #[cfg(feature = "web-tls")]
        StartupProbe::Https(probe) => {
            let stream = TlsConnector::from(probe.client.clone())
                .connect(ServerName::DnsName(probe.server_name.clone()), stream)
                .await?;
            exchange_http(stream, &probe.request, &probe.authority(endpoint.port())).await
        }
    }
}

async fn exchange_http(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    probe: &HttpProbe,
    authority: &str,
) -> Result<(), WebError> {
    let request = format!(
        "{} {} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        probe.method, probe.path,
    );
    stream.write_all(request.as_bytes()).await?;
    let mut line = Vec::with_capacity(128);
    loop {
        let byte = stream.read_u8().await?;
        line.push(byte);
        if byte == b'\n' {
            break;
        }
        if line.len() >= MAX_STATUS_LINE {
            return Err(WebError::message(
                io::ErrorKind::InvalidData,
                "HTTP startup probe status line exceeded 1024 bytes",
            ));
        }
    }
    let actual = parse_status(&line)?;
    if actual == probe.expected {
        Ok(())
    } else {
        Err(WebError::message(
            io::ErrorKind::Other,
            format!(
                "HTTP startup probe expected {}, received {actual}",
                probe.expected
            ),
        ))
    }
}

fn parse_status(line: &[u8]) -> Result<StatusCode, WebError> {
    let text = std::str::from_utf8(line).map_err(|_| {
        WebError::message(io::ErrorKind::InvalidData, "invalid HTTP probe status line")
    })?;
    let Some(text) = text.strip_suffix("\r\n") else {
        return Err(WebError::message(
            io::ErrorKind::InvalidData,
            "invalid HTTP probe status line",
        ));
    };
    let mut fields = text.splitn(3, ' ');
    let version = fields.next();
    let status = fields.next();
    if !matches!(version, Some("HTTP/1.0" | "HTTP/1.1")) {
        return Err(WebError::message(
            io::ErrorKind::InvalidData,
            "invalid HTTP probe version",
        ));
    }
    match status
        .filter(|status| status.len() == 3 && status.bytes().all(|byte| byte.is_ascii_digit()))
    {
        Some(status) => StatusCode::from_bytes(status.as_bytes()).map_err(|_| {
            WebError::message(io::ErrorKind::InvalidData, "invalid HTTP probe status")
        }),
        None => Err(WebError::message(
            io::ErrorKind::InvalidData,
            "invalid HTTP probe status",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_configuration_rejects_request_line_injection_and_preserves_query() {
        assert!(
            HttpProbe::new(Method::GET, "/health?ready=1", StatusCode::NO_CONTENT)
                .validate()
                .is_ok()
        );
        for path in [
            "/health HTTP/1.1",
            "/health\r\nInjected: yes",
            "https://example.test/health",
            "/health#fragment",
        ] {
            assert!(
                HttpProbe::new(Method::GET, path, StatusCode::OK)
                    .validate()
                    .is_err()
            );
        }
    }

    #[test]
    fn status_line_requires_an_exact_http_status() {
        assert_eq!(
            parse_status(b"HTTP/1.1 204 No Content\r\n").unwrap(),
            StatusCode::NO_CONTENT
        );
        for line in [
            &b"HTTP/1.1 2000 Wrong\r\n"[..],
            b"HTTP/2 200 OK\r\n",
            b"HTTP/1.1 200 OK\n",
            b"garbage",
        ] {
            assert!(parse_status(line).is_err());
        }
    }
}
