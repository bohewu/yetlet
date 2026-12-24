//! Direct HTTPS GETs to one application-approved private IP and port.
//!
//! Callers supply trust roots, route, authorization and budgets. Run on a Tokio
//! runtime with I/O and time enabled. Inspect the status before validating
//! headers or awaiting the body, especially when a denial revokes cached data.

use std::{error::Error as StdError, fmt, io, net::SocketAddr, sync::Arc, time::Duration};

use http_body_util::{BodyExt, Empty};
use hyper::{
    Request,
    body::{Bytes, Incoming},
    http::{HeaderMap, HeaderValue, header},
};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{self, connect::HttpConnector},
    rt::TokioExecutor,
};
use rustls::{ClientConfig, RootCertStore};
use tokio::time::{Instant, timeout_at};

/// A transport bound to one address and trust store. No credentials are retained.
pub struct Client {
    authority: String,
    transport: legacy::Client<HttpsConnector<HttpConnector>, Empty<Bytes>>,
}

/// The final HTTP head and a one-use body. Drop this to abandon the read.
pub struct Response {
    response: hyper::Response<Incoming>,
    deadline: Instant,
    limit: usize,
}

/// Transport failures contain no request or response data. HTTP statuses are
/// returned through [`Response::status`], including failures and redirects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidInput,
    Tls,
    Unreachable,
    Timeout,
    TooLarge,
    Body,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidInput => "invalid HTTPS read configuration or request",
            Self::Tls => "TLS verification or handshake failed",
            Self::Unreachable => "HTTPS exchange failed before response headers",
            Self::Timeout => "HTTPS read deadline expired",
            Self::TooLarge => "response exceeded the byte limit",
            Self::Body => "response body incomplete or invalid",
        })
    }
}

impl StdError for Error {}

fn connection_error(mut error: &(dyn StdError + 'static)) -> Error {
    loop {
        if error.is::<rustls::Error>() {
            return Error::Tls;
        }
        // io::Error::source can skip its boxed Rustls error.
        let Some(cause) = error
            .downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
            .map(|inner| inner as &(dyn StdError + 'static))
            .or_else(|| error.source())
        else {
            return Error::Unreachable;
        };
        error = cause;
    }
}

impl Client {
    /// Require a nonzero port, a private or loopback IP without scope or flow
    /// information and explicit roots. TLS verifies the literal IP SAN.
    pub fn new(address: SocketAddr, roots: RootCertStore) -> Result<Self, Error> {
        let private = match address {
            SocketAddr::V4(v4) => v4.ip().is_private() || v4.ip().is_loopback(),
            SocketAddr::V6(v6) => {
                v6.scope_id() == 0
                    && v6.flowinfo() == 0
                    && (v6.ip().is_unique_local() || v6.ip().is_loopback())
            }
        };
        if !private || address.port() == 0 || roots.is_empty() {
            return Err(Error::InvalidInput);
        }
        let tls =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|_| Error::InvalidInput)?
                .with_root_certificates(roots)
                .with_no_client_auth();
        let connector = HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_only()
            .enable_http1()
            .build();
        Ok(Self {
            authority: address.to_string(),
            transport: legacy::Client::builder(TokioExecutor::new())
                .retry_canceled_requests(false)
                .pool_max_idle_per_host(0)
                .build(connector),
        })
    }

    /// Send one GET with a sensitive copy of the complete Authorization value.
    /// Use a leading slash and nonempty ASCII alphanumeric, dot, underscore or
    /// hyphen segments. Dot segments, escapes, queries and fragments are invalid.
    /// The nonzero timeout includes the caller's time inspecting the head.
    pub async fn get(
        &self,
        path: &str,
        authorization: &HeaderValue,
        timeout: Duration,
        limit: usize,
    ) -> Result<Response, Error> {
        let deadline = Instant::now()
            .checked_add(timeout)
            .ok_or(Error::InvalidInput)?;
        let valid_path = path.strip_prefix('/').is_some_and(|suffix| {
            suffix.split('/').all(|segment| {
                !matches!(segment, "" | "." | "..")
                    && segment
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            })
        });
        if !valid_path || authorization.is_empty() || timeout.is_zero() || limit == 0 {
            return Err(Error::InvalidInput);
        }
        let mut credential = authorization.clone();
        credential.set_sensitive(true);
        let request = Request::get(format!("https://{}{path}", self.authority))
            .header(header::HOST, &self.authority)
            .header(header::AUTHORIZATION, credential)
            .header(header::ACCEPT, "application/json")
            .body(Empty::new())
            .map_err(|_| Error::InvalidInput)?;
        if Instant::now() >= deadline {
            return Err(Error::Timeout);
        }
        let response = timeout_at(deadline, self.transport.request(request))
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|error| connection_error(&error))?;
        Ok(Response {
            response,
            deadline,
            limit,
        })
    }
}

impl Response {
    /// The HTTP status, before any body validation.
    pub fn status(&self) -> u16 {
        self.response.status().as_u16()
    }

    /// The parsed response headers, including repeated values.
    pub fn headers(&self) -> &HeaderMap {
        self.response.headers()
    }

    /// Read the complete body after HTTP framing, without decompressing it.
    /// The byte limit counts all data, including trailing whitespace.
    pub async fn body(self) -> Result<Vec<u8>, Error> {
        let mut body = self.response.into_body();
        let mut bytes = Vec::new();
        loop {
            if Instant::now() >= self.deadline {
                return Err(Error::Timeout);
            }
            let frame = timeout_at(self.deadline, body.frame())
                .await
                .map_err(|_| Error::Timeout)?;
            // A ready frame or EOF can win a race with the timer.
            if Instant::now() >= self.deadline {
                return Err(Error::Timeout);
            }
            let Some(frame) = frame else {
                return Ok(bytes);
            };
            if let Ok(data) = frame.map_err(|_| Error::Body)?.into_data() {
                if data.len() > self.limit - bytes.len() {
                    return Err(Error::TooLarge);
                }
                bytes.extend_from_slice(&data);
            }
        }
    }
}
