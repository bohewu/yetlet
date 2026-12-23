//! RFC 8252 public clients. Only the one-shot redirect uses cleartext HTTP.
use super::*;
use OidcRequestError::{Forbidden, InvalidRequest, Misconfigured, Unavailable};
use OidcSetupError::InvalidConfiguration;
use axum::http::Method;
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use openidconnect::core::CoreTokenType;
use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::Mutex,
};
use tokio::{net::TcpListener, task::JoinSet, time::timeout_at};

/// Application-selected, trusted public registration. Register the exact IP
/// literal and path with a variable port. The provider must advertise `none`.
pub struct NativeLoopbackConfig {
    pub issuer: String,
    pub client_id: String,
    pub callback_path: String,
    /// Bind [::1] instead of 127.0.0.1.
    pub ipv6: bool,
    /// Optional additional trusted provider root certificate.
    pub provider_ca_pem: Option<String>,
    pub endpoint_policy: OidcEndpointPolicy,
    /// Request offline_access with consent and retain an issued refresh grant.
    pub refresh_enabled: bool,
}

impl NativeLoopbackConfig {
    pub fn new(issuer: impl Into<String>, client_id: impl Into<String>) -> Self {
        Self {
            issuer: issuer.into(),
            client_id: client_id.into(),
            callback_path: "/callback".into(),
            ipv6: false,
            provider_ca_pem: None,
            endpoint_policy: OidcEndpointPolicy::SameOrigin,
            refresh_enabled: false,
        }
    }
}

/// Reusable public registration. Each sign-in owns a fresh listener and transaction.
pub struct NativeLoopbackClient {
    config: NativeLoopbackConfig,
    issuer: IssuerUrl,
    ip: IpAddr,
    http: NativeHttp,
}

impl NativeLoopbackClient {
    pub fn new(config: NativeLoopbackConfig) -> Result<Self, OidcSetupError> {
        let ip = if config.ipv6 {
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        } else {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        };
        let issuer = IssuerUrl::new(config.issuer.clone()).map_err(|_| InvalidConfiguration)?;
        let path = &config.callback_path;
        if !valid(&config.issuer, MAX_ISSUER_BYTES)
            || !valid(&config.client_id, 256)
            || !valid_url(issuer.url())
            || issuer.url().scheme() != "https"
            || issuer.url().query().is_some()
            || issuer.url().host_str() == Some(if config.ipv6 { "[::1]" } else { "127.0.0.1" })
            || !local_path(path)
            || path.split('/').skip(1).any(|part| {
                matches!(part, "" | "." | "..")
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
            })
        {
            return Err(InvalidConfiguration);
        }
        let http =
            NativeHttp::new(config.provider_ca_pem.as_deref()).map_err(|_| InvalidConfiguration)?;
        Ok(Self {
            config,
            issuer,
            ip,
            http,
        })
    }

    /// Bound the entire operation, including discovery, browser interaction and
    /// verification, to the requested duration or five minutes, whichever is shorter.
    pub async fn begin(
        &self,
        timeout: Duration,
    ) -> Result<NativeLoopbackPending, OidcRequestError> {
        let deadline = Instant::now() + timeout.min(PENDING_TTL);
        timeout_at(deadline.into(), async {
            let listener = TcpListener::bind((self.ip, 0))
                .await
                .map_err(|_| Unavailable)?;
            let host = listener.local_addr().map_err(|_| Unavailable)?.to_string();
            let redirect = RedirectUrl::new(format!("http://{host}{}", self.config.callback_path))
                .map_err(|_| Misconfigured)?;
            let registration = Registration::public(&self.config, self.issuer.clone(), redirect);
            let provider = OidcProvider::discover_registration(registration, self.http.clone())
                .await
                .map_err(|e| match e {
                    OidcSetupError::ProviderUnavailable => Unavailable,
                    _ => Misconfigured,
                })?;
            let start = provider.begin().await?;
            let deadline = deadline.min(start.expires_at());
            if Instant::now() >= deadline {
                return Err(Unavailable);
            }
            // Expire an idle handle even when the application never calls finish.
            // Only the pending owner holds a strong reference to the listener.
            let listener = Arc::new(Mutex::new(Some(listener)));
            let weak = Arc::downgrade(&listener);
            let mut expiry = JoinSet::new();
            expiry.spawn(async move {
                tokio::time::sleep_until(deadline.into()).await;
                if let Some(slot) = weak.upgrade()
                    && let Ok(mut guard) = slot.lock()
                {
                    guard.take();
                }
            });
            Ok(NativeLoopbackPending {
                provider,
                start,
                deadline,
                listener,
                host,
                expiry,
                refresh_enabled: self.config.refresh_enabled,
            })
        })
        .await
        .map_err(|_| Unavailable)?
    }
}

/// Drop to cancel. The authorization URL contains private transaction values.
pub struct NativeLoopbackPending {
    provider: OidcProvider,
    start: OidcStart,
    deadline: Instant,
    listener: Arc<Mutex<Option<TcpListener>>>,
    host: String,
    expiry: JoinSet<()>,
    refresh_enabled: bool,
}

impl NativeLoopbackPending {
    /// Open this URL in the system browser without logging it or invoking a shell.
    pub fn authorization_url(&self) -> &str {
        self.start.redirect_url()
    }

    /// Wait for a single matching redirect and close the listener before exchange.
    /// Dropping this future cancels the operation.
    pub async fn finish(mut self) -> Result<NativeLoopbackLogin, OidcRequestError> {
        let deadline = self.deadline;
        let login = timeout_at(deadline.into(), async move {
            self.expiry.shutdown().await;
            let listener = self
                .listener
                .lock()
                .map_err(|_| Unavailable)?
                .take()
                .ok_or(Unavailable)?;
            let transaction = self.start.into_transaction();
            let callback = receive(listener, &self.host, &self.provider, &transaction).await?;
            if Instant::now() >= deadline {
                return Err(Unavailable);
            }
            if callback.error.is_some() {
                return Err(Forbidden);
            }
            let exchange = self.provider.exchange_code(transaction, callback).await?;
            let access = Bearer::new(&exchange.response, exchange.started)?;
            let identity = exchange.verified.identity.clone();
            let grant = if self.refresh_enabled && exchange.response.refresh_token().is_some() {
                Some(RefreshGrant::initial(
                    &exchange.response,
                    exchange.verified,
                    exchange.nonce,
                    exchange.started,
                )?)
            } else {
                None
            };
            Ok(NativeLoopbackLogin {
                provider: self.provider,
                identity,
                grant,
                access,
            })
        })
        .await
        .map_err(|_| Unavailable)??;
        if Instant::now() >= deadline {
            return Err(Unavailable);
        }
        Ok(login)
    }
}

async fn receive(
    listener: TcpListener,
    host: &str,
    provider: &OidcProvider,
    transaction: &OidcTransaction,
) -> Result<OidcCallback, OidcRequestError> {
    // One request per connection. No detached services, body collection or
    // keep-alive. A stalled preconnect cannot consume the entire browser window.
    loop {
        let (stream, _) = listener.accept().await.map_err(|_| Unavailable)?;
        let accepted = Mutex::new(None);
        let service = service_fn(|req: hyper::Request<Incoming>| {
            let (parts, _) = req.into_parts();
            let fields = parse_callback(&parts, host, provider, transaction);
            let mut response = if let Some(fields) = fields {
                *accepted.lock().expect("local callback slot") = Some(fields);
                (
                    StatusCode::OK,
                    "Response received. Return to the application.",
                )
                    .into_response()
            } else {
                (StatusCode::BAD_REQUEST, "Invalid callback.").into_response()
            };
            let headers = response.headers_mut();
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            headers.insert(
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            );
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"));
            std::future::ready(Ok::<_, Infallible>(response))
        });
        let connection = http1::Builder::new()
            .keep_alive(false)
            .max_headers(64)
            .max_buf_size(16 * 1024)
            .header_read_timeout(None)
            .serve_connection(TokioIo::new(stream), service);
        // The callback is consumed even if the browser disconnects on reply.
        let _ = tokio::time::timeout(Duration::from_secs(2), connection).await;
        if let Some(fields) = accepted.into_inner().map_err(|_| Unavailable)? {
            return Ok(fields);
        }
    }
}

fn parse_callback(
    parts: &Parts,
    host: &str,
    provider: &OidcProvider,
    transaction: &OidcTransaction,
) -> Option<OidcCallback> {
    let mut hosts = parts.headers.get_all(header::HOST).iter();
    if parts.method != Method::GET
        || parts.uri.authority().is_some()
        || parts.uri.scheme().is_some()
        || parts.uri.path() != provider.callback_path()
        || hosts.next()?.as_bytes() != host.as_bytes()
        || hosts.next().is_some()
        || parts.headers.contains_key(header::TRANSFER_ENCODING)
        || parts
            .headers
            .get(header::CONTENT_LENGTH)
            .is_some_and(|v| v != "0")
    {
        return None;
    }
    let fields = callback_fields(parts.uri.query()?.as_bytes()).ok()?;
    let value = match (&fields.code, &fields.error) {
        (Some(code), None) => code,
        (None, Some(error)) => error,
        _ => return None,
    };
    (valid(value, 4096) && provider.matches_callback(transaction, &fields)).then_some(fields)
}

struct Bearer {
    token: String,
    expires_at: Instant,
}

impl Bearer {
    fn new(response: &CoreTokenResponse, started: Instant) -> Result<Self, OidcRequestError> {
        let token = response.access_token().secret();
        let value = token.trim_end_matches('=');
        if response.token_type() != &CoreTokenType::Bearer
            || token.len() > 16384
            || value.is_empty()
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
        {
            return Err(InvalidRequest);
        }
        let expires_at = started
            .checked_add(response.expires_in().ok_or(InvalidRequest)?)
            .filter(|t| *t > Instant::now())
            .ok_or(InvalidRequest)?;
        Ok(Self {
            token: token.clone(),
            expires_at,
        })
    }
}

/// A verified identity and in-memory native credentials. Application policy
/// determines permissions and local lifetime. Drop this value to sign out locally.
pub struct NativeLoopbackLogin {
    provider: OidcProvider,
    identity: VerifiedIdentity,
    grant: Option<RefreshGrant>,
    access: Bearer,
}

impl NativeLoopbackLogin {
    pub fn identity(&self) -> &VerifiedIdentity {
        &self.identity
    }

    /// Private Bearer credential for the intended resource server only.
    /// Never log it or include it in browser state.
    pub fn access_token(&self) -> Option<&str> {
        (Instant::now() < self.access.expires_at).then_some(self.access.token.as_str())
    }

    pub fn access_token_expires_at(&self) -> Instant {
        self.access.expires_at
    }

    pub fn can_refresh(&self) -> bool {
        self.grant.is_some()
    }

    /// Explicitly renew with the original registration. Failure or cancellation
    /// after starting the exchange retires both credentials. Sign in again.
    pub async fn refresh(&mut self) -> Result<(), OidcRequestError> {
        let grant = self.grant.take().ok_or(Forbidden)?;
        self.access.expires_at = Instant::now();
        self.access.token.clear();
        let (grant, response, started) = self.provider.renew(grant).await?;
        self.access = Bearer::new(&response, started)?;
        self.grant = Some(grant);
        Ok(())
    }
}
