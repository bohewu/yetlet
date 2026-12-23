//! Explicitly selected native OIDC relying party over Auth and Memory Session.
//! See the checkout guide for configuration, qualification and deployment limits.
use super::{
    Authenticated, Authentication, InvalidAuthenticationInput, MAX_ISSUER_BYTES, MAX_SUBJECT_BYTES,
    MAX_TENANT_BYTES, Principal, ResolveFuture, authenticate, valid,
};
use crate::{
    secrets::{ExposeSecret, SecretProvider},
    session::{Session, SessionConfig, SessionError, SessionManager, session_middleware},
    view::{Element, View},
    web::{DEFAULT_CSP, DocumentMetadata, LanguageTag, render_page_with_metadata},
};
use axum::{
    Extension, Form, Router,
    extract::{
        DefaultBodyLimit, FromRequestParts, Query, Request, State,
        rejection::{FormRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header, request::Parts, uri::Authority},
    middleware::{Next, from_fn, from_fn_with_state},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use openidconnect::{
    AccessTokenHash, AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl, Nonce, NonceVerifier,
    OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, RefreshToken, Scope,
    TokenResponse,
    core::{
        CoreAuthPrompt, CoreAuthenticationFlow, CoreClient, CoreClientAuthMethod,
        CoreJwsSigningAlgorithm, CoreProviderMetadata, CoreTokenResponse,
    },
    reqwest,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    convert::Infallible,
    fmt,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex as AsyncMutex;

fn provider_ca(pem: &str) -> Result<reqwest::Certificate, OidcSetupError> {
    let mut certificates = reqwest::Certificate::from_pem_bundle(pem.as_bytes())
        .map_err(|_| OidcSetupError::InvalidConfiguration)?;
    if certificates.len() != 1 {
        return Err(OidcSetupError::InvalidConfiguration);
    }
    certificates
        .pop()
        .ok_or(OidcSetupError::InvalidConfiguration)
}

fn discovery_error<E: std::error::Error + 'static>(
    error: openidconnect::DiscoveryError<E>,
) -> OidcSetupError {
    use openidconnect::DiscoveryError;
    match error {
        DiscoveryError::Parse(_) | DiscoveryError::Validation(_) => OidcSetupError::InvalidProvider,
        DiscoveryError::UrlParse(_) => OidcSetupError::InvalidConfiguration,
        DiscoveryError::Response(status, _, _)
            if !status.is_server_error()
                && status != StatusCode::TOO_MANY_REQUESTS
                && status != StatusCode::REQUEST_TIMEOUT =>
        {
            OidcSetupError::InvalidProvider
        }
        _ => OidcSetupError::ProviderUnavailable,
    }
}

const NAME: &str = "oidc";
const LOGIN: &str = "/auth/login";
const CALLBACK: &str = "/auth/callback";
const LOGOUT: &str = "/auth/logout";
const PENDING_TTL: Duration = Duration::from_secs(300);
const MAP_TIMEOUT: Duration = Duration::from_secs(5);
const REFRESH_LEEWAY: Duration = Duration::from_secs(30);
const REFRESH_CLOCK_SKEW: i64 = 60;
const MAX_REFRESH_TOKEN_BYTES: usize = 16384;
const SUPPORTED_ALG: CoreJwsSigningAlgorithm = CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256;

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// Explicit startup configuration for one confidential OIDC client.
/// The secret reference is resolved through the supplied SecretProvider.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret_ref: String,
    pub redirect_uri: String,
    #[serde(default)]
    pub mode: OidcMode,
    /// Request offline access and renew the provider grant within the local Session.
    #[serde(default)]
    pub refresh_enabled: bool,
    #[serde(default)]
    pub accounts: Vec<AccountMapping>,
    #[serde(default = "root_path")]
    pub after_login: String,
    #[serde(default = "login_path")]
    pub after_logout: String,
    #[serde(default = "cookie_name")]
    pub session_cookie: String,
    #[serde(default = "session_ttl")]
    pub session_ttl_seconds: u64,
    #[serde(default = "session_capacity")]
    pub session_capacity: usize,
    #[serde(default)]
    pub allow_insecure_local_http: bool,
    #[serde(default)]
    pub provider_ca_pem: Option<String>,
}

/// Select external authentication or require application-owned account mapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OidcMode {
    /// Establish a session for a verified external identity without a local account.
    #[default]
    VerifiedIdentity,
    /// Require an explicitly mapped local account before sign-in and on rechecks.
    Mapped,
}

/// One explicitly assigned verified subject and existing local account reference.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountMapping {
    pub subject: String,
    pub account_id: String,
}

fn root_path() -> String {
    "/".into()
}
fn login_path() -> String {
    LOGIN.into()
}
fn cookie_name() -> String {
    "yetlet-oidc".into()
}
fn session_ttl() -> u64 {
    1800
}
fn session_capacity() -> usize {
    1000
}

/// Redacted startup failure categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OidcSetupError {
    InvalidConfiguration,
    SecretUnavailable,
    ProviderUnavailable,
    InvalidProvider,
}

impl fmt::Display for OidcSetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidConfiguration => "Invalid OIDC configuration",
            Self::SecretUnavailable => "OIDC client secret unavailable",
            Self::ProviderUnavailable => "OIDC provider unavailable",
            Self::InvalidProvider => "Unsupported OIDC provider configuration",
        })
    }
}
impl std::error::Error for OidcSetupError {}

/// Redacted failures from the native relying party and request-bound session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OidcRequestError {
    InvalidRequest,
    Forbidden,
    Unavailable,
    Misconfigured,
}

impl fmt::Display for OidcRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidRequest => "Invalid authentication request",
            Self::Forbidden => "Authentication or account access denied",
            Self::Unavailable => "Authentication service unavailable",
            Self::Misconfigured => "Authentication configuration error",
        })
    }
}
impl std::error::Error for OidcRequestError {}
impl IntoResponse for OidcRequestError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::InvalidRequest => StatusCode::BAD_REQUEST,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::Misconfigured => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (
            status,
            [(header::CACHE_CONTROL, "no-store")],
            self.to_string(),
        )
            .into_response()
    }
}

impl From<SessionError> for OidcRequestError {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Expired | SessionError::Destroyed => Self::Forbidden,
            SessionError::Unavailable => Self::Unavailable,
        }
    }
}

/// Verified external identity; only this relying party constructs it.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedIdentity {
    issuer: String,
    subject: String,
}

impl VerifiedIdentity {
    pub fn issuer(&self) -> &str {
        &self.issuer
    }
    pub fn subject(&self) -> &str {
        &self.subject
    }
    fn principal(&self, tenant: Option<&str>) -> Result<Principal, InvalidAuthenticationInput> {
        Principal::from_verified(&self.issuer, &self.subject, NAME, tenant)
    }
}
impl fmt::Debug for VerifiedIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VerifiedIdentity { .. }")
    }
}

/// Application-owned local account reference and optional tenant. Also a
/// required extractor on mapped OIDC-protected routes; contains no permissions.
/// Identity-only sessions reject extraction.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    id: String,
    tenant: Option<String>,
}

impl Account {
    pub fn new(id: &str, tenant: Option<&str>) -> Result<Self, InvalidAuthenticationInput> {
        if !valid(id, MAX_SUBJECT_BYTES) || tenant.is_some_and(|v| !valid(v, MAX_TENANT_BYTES)) {
            return Err(InvalidAuthenticationInput);
        }
        Ok(Self {
            id: id.into(),
            tenant: tenant.map(str::to_owned),
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn tenant(&self) -> Option<&str> {
        self.tenant.as_deref()
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Account { .. }")
    }
}

/// A mapping failure means unavailable authority, not anonymous identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountError {
    Unavailable,
}

pub type AccountFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<Account>, AccountError>> + Send + 'a>>;

/// Resolve an existing local account from the verified external pair. Return
/// None for a disabled or unassigned identity; business authorization is separate.
pub trait AccountMapper: Send + Sync {
    fn map<'a>(&'a self, identity: &'a VerifiedIdentity) -> AccountFuture<'a>;
}

struct StaticAccounts(BTreeMap<String, Account>);
impl AccountMapper for StaticAccounts {
    fn map<'a>(&'a self, identity: &'a VerifiedIdentity) -> AccountFuture<'a> {
        Box::pin(async move { Ok(self.0.get(identity.subject()).cloned()) })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Binding {
    identity: VerifiedIdentity,
    account: Option<Account>,
}

impl Binding {
    fn principal(&self) -> Result<Principal, InvalidAuthenticationInput> {
        self.identity
            .principal(self.account.as_ref().and_then(Account::tenant))
    }
}

#[derive(Clone)]
struct Pending {
    state: String,
    nonce: Nonce,
    verifier: String,
    deadline: Instant,
}

struct VerifiedToken {
    identity: VerifiedIdentity,
    audiences: Vec<String>,
    authorized_party: Option<String>,
    auth_time: Option<(i64, u32)>,
    issued_at: i64,
}

impl VerifiedToken {
    fn verify_refresh(
        &self,
        refreshed: &Self,
        started: i64,
        now: i64,
    ) -> Result<(), OidcRequestError> {
        if self.identity != refreshed.identity
            || self.audiences != refreshed.audiences
            || self.authorized_party != refreshed.authorized_party
            || refreshed
                .auth_time
                .is_some_and(|time| Some(time) != self.auth_time)
            || refreshed.issued_at < self.issued_at
            || refreshed.issued_at < started.saturating_sub(REFRESH_CLOCK_SKEW)
            || refreshed.issued_at > now.saturating_add(REFRESH_CLOCK_SKEW)
        {
            return Err(OidcRequestError::Forbidden);
        }
        Ok(())
    }
}

struct RefreshGrant {
    token: RefreshToken,
    due: Instant,
    original: VerifiedToken,
    nonce: Nonce,
}

impl RefreshGrant {
    fn verify_nonce(&self, nonce: Option<&Nonce>) -> Result<(), String> {
        if nonce.is_some() {
            (&self.nonce).verify(nonce)
        } else {
            Ok(())
        }
    }

    fn initial(
        response: &CoreTokenResponse,
        original: VerifiedToken,
        nonce: Nonce,
        started: Instant,
    ) -> Result<Self, OidcRequestError> {
        let token = response
            .refresh_token()
            .ok_or(OidcRequestError::Forbidden)?;
        if !valid(token.secret(), MAX_REFRESH_TOKEN_BYTES) {
            return Err(OidcRequestError::InvalidRequest);
        }
        Ok(Self {
            token: token.clone(),
            due: refresh_deadline(response, started)?,
            original,
            nonce,
        })
    }

    fn replace_from_response(
        mut self,
        response: &CoreTokenResponse,
        started: Instant,
    ) -> Result<Self, OidcRequestError> {
        self.due = refresh_deadline(response, started)?;
        if let Some(replacement) = response.refresh_token() {
            if !valid(replacement.secret(), MAX_REFRESH_TOKEN_BYTES) {
                return Err(OidcRequestError::InvalidRequest);
            }
            self.token = replacement.clone();
        }
        Ok(self)
    }
}

fn refresh_deadline(
    response: &CoreTokenResponse,
    started: Instant,
) -> Result<Instant, OidcRequestError> {
    let access_token = response.access_token().secret();
    if access_token.trim().is_empty() || access_token.chars().any(char::is_control) {
        return Err(OidcRequestError::InvalidRequest);
    }
    let lifetime = response
        .expires_in()
        .filter(|lifetime| !lifetime.is_zero())
        .ok_or(OidcRequestError::InvalidRequest)?;
    started
        .checked_add(lifetime - REFRESH_LEEWAY.min(lifetime / 2))
        .ok_or(OidcRequestError::InvalidRequest)
}

fn unix_seconds() -> Result<i64, OidcRequestError> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| OidcRequestError::Unavailable)?
        .as_secs();
    i64::try_from(seconds).map_err(|_| OidcRequestError::Unavailable)
}

// Session snapshots share the same slot; None means consumed or invalid.
type RefreshSession = Arc<AsyncMutex<Option<RefreshGrant>>>;

#[derive(Clone, Default)]
struct SessionState {
    pending: Option<Pending>,
    binding: Option<Binding>,
    refresh: Option<RefreshSession>,
}

struct Origin {
    value: String,
    host: String,
    default_port: u16,
    port: u16,
}

impl Origin {
    fn new(url: &reqwest::Url) -> Result<Self, OidcSetupError> {
        Ok(Self {
            value: url.origin().ascii_serialization(),
            host: url
                .host_str()
                .ok_or(OidcSetupError::InvalidConfiguration)?
                .to_owned(),
            default_port: if url.scheme() == "https" { 443 } else { 80 },
            port: url
                .port_or_known_default()
                .ok_or(OidcSetupError::InvalidConfiguration)?,
        })
    }

    fn matches(&self, authority: &Authority) -> bool {
        if authority.as_str().contains('@') || !authority.host().eq_ignore_ascii_case(&self.host) {
            return false;
        }
        // Authority::port_u16 returns None for both absent and malformed ports.
        let port = match authority.port_u16() {
            Some(port) => port,
            None if authority.as_str() == authority.host() => self.default_port,
            None => return false,
        };
        port == self.port
    }

    fn check_authority(&self, headers: &HeaderMap, uri: &Uri) -> Result<(), OidcRequestError> {
        let mut hosts = headers.get_all(header::HOST).iter();
        let host = hosts.next();
        if hosts.next().is_some() || (host.is_none() && uri.authority().is_none()) {
            return Err(OidcRequestError::InvalidRequest);
        }
        if let Some(host) = host {
            let authority: Authority = host
                .to_str()
                .map_err(|_| OidcRequestError::InvalidRequest)?
                .parse()
                .map_err(|_| OidcRequestError::InvalidRequest)?;
            if !self.matches(&authority) {
                return Err(OidcRequestError::Forbidden);
            }
        }
        if uri.authority().is_some_and(|a| !self.matches(a)) {
            return Err(OidcRequestError::Forbidden);
        }
        Ok(())
    }

    fn check_origin(&self, headers: &HeaderMap) -> Result<(), OidcRequestError> {
        let mut values = headers.get_all(header::ORIGIN).iter();
        if let Some(value) = values.next()
            && (value.as_bytes() != self.value.as_bytes() || values.next().is_some())
        {
            return Err(OidcRequestError::Forbidden);
        }
        Ok(())
    }
}

struct Validated {
    issuer: IssuerUrl,
    redirect: RedirectUrl,
    origin: Origin,
    sessions: SessionConfig,
}

fn valid_url(url: &reqwest::Url) -> bool {
    url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn local_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= 1024
        && path
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'%' | b'?' | b'#'))
}

impl OidcConfig {
    fn validate(&self) -> Result<Validated, OidcSetupError> {
        if !valid(&self.issuer, MAX_ISSUER_BYTES)
            || !valid(&self.client_id, 256)
            || !valid(&self.client_secret_ref, 256)
            || self.redirect_uri.len() > 2048
            || !local_path(&self.after_login)
            || !local_path(&self.after_logout)
            || self
                .provider_ca_pem
                .as_ref()
                .is_some_and(|pem| pem.len() > 16384)
        {
            return Err(OidcSetupError::InvalidConfiguration);
        }
        let issuer = IssuerUrl::new(self.issuer.clone())
            .map_err(|_| OidcSetupError::InvalidConfiguration)?;
        let redirect = RedirectUrl::new(self.redirect_uri.clone())
            .map_err(|_| OidcSetupError::InvalidConfiguration)?;
        let callback = redirect.url();
        let local_http = callback.scheme() == "http"
            && self.allow_insecure_local_http
            && callback.host_str() == Some("127.0.0.1")
            && callback.port().is_some();
        if !valid_url(issuer.url())
            || issuer.url().scheme() != "https"
            || issuer.url().query().is_some()
            || !valid_url(callback)
            || (callback.scheme() != "https" && !local_http)
            || callback.path() != CALLBACK
            || callback.query().is_some()
            || issuer.url().host_str() == callback.host_str()
        {
            return Err(OidcSetupError::InvalidConfiguration);
        }
        let sessions = SessionConfig::new(
            &self.session_cookie,
            Duration::from_secs(self.session_ttl_seconds),
            self.session_capacity,
        )
        .map_err(|_| OidcSetupError::InvalidConfiguration)?;
        Ok(Validated {
            origin: Origin::new(callback)?,
            sessions: if local_http {
                sessions.insecure_for_local_http()
            } else {
                sessions
            },
            issuer,
            redirect,
        })
    }
}

struct Inner {
    issuer: String,
    origin: Origin,
    after_login: String,
    after_logout: String,
    login_csp: HeaderValue,
    client: Client,
    http: reqwest::Client,
    sessions: SessionManager<SessionState>,
    mapper: Option<Arc<dyn AccountMapper>>,
    refresh_enabled: bool,
}

/// Configured relying party; clones share one provider snapshot and Memory Session store.
#[derive(Clone)]
pub struct Oidc(Arc<Inner>);

impl Oidc {
    /// Discover the issuer using the selected identity or static mapping mode.
    pub async fn discover(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
    ) -> Result<Self, OidcSetupError> {
        if config.mode == OidcMode::VerifiedIdentity {
            if !config.accounts.is_empty() {
                return Err(OidcSetupError::InvalidConfiguration);
            }
            return Self::configure(config, secrets, None).await;
        }
        let mut accounts = BTreeMap::new();
        for mapping in &config.accounts {
            Principal::from_verified(&config.issuer, &mapping.subject, NAME, None)
                .map_err(|_| OidcSetupError::InvalidConfiguration)?;
            let account = Account::new(&mapping.account_id, None)
                .map_err(|_| OidcSetupError::InvalidConfiguration)?;
            if accounts.insert(mapping.subject.clone(), account).is_some() {
                return Err(OidcSetupError::InvalidConfiguration);
            }
        }
        Self::configure(config, secrets, Some(Arc::new(StaticAccounts(accounts)))).await
    }

    /// Use an application's asynchronous authoritative account mapper in mapped mode.
    pub async fn discover_with_mapper(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Arc<dyn AccountMapper>,
    ) -> Result<Self, OidcSetupError> {
        if config.mode != OidcMode::Mapped || !config.accounts.is_empty() {
            return Err(OidcSetupError::InvalidConfiguration);
        }
        Self::configure(config, secrets, Some(mapper)).await
    }

    async fn configure(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Option<Arc<dyn AccountMapper>>,
    ) -> Result<Self, OidcSetupError> {
        let validated = config.validate()?;
        let secret = tokio::time::timeout(MAP_TIMEOUT, secrets.get(&config.client_secret_ref))
            .await
            .map_err(|_| OidcSetupError::SecretUnavailable)?
            .map_err(|_| OidcSetupError::SecretUnavailable)?
            .filter(|s| !s.expose_secret().is_empty())
            .ok_or(OidcSetupError::SecretUnavailable)?;
        let mut builder = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15));
        if config.refresh_enabled {
            // A refresh request may have consumed a rotating credential even
            // when the transport cannot return its response.
            builder = builder.retry(reqwest::retry::never());
        }
        if let Some(pem) = &config.provider_ca_pem {
            builder = builder.add_root_certificate(provider_ca(pem)?);
        }
        let http = builder
            .build()
            .map_err(|_| OidcSetupError::InvalidConfiguration)?;
        let metadata = CoreProviderMetadata::discover_async(validated.issuer, &http)
            .await
            .map_err(discovery_error)?;
        let authorization = metadata.authorization_endpoint().url();
        let secure = |url: &reqwest::Url| valid_url(url) && url.scheme() == "https";
        if !secure(authorization)
            || authorization.host_str() == Some(&validated.origin.host)
            || !secure(metadata.jwks_uri().url())
            || metadata
                .token_endpoint()
                .is_none_or(|url| !secure(url.url()))
            || !metadata
                .id_token_signing_alg_values_supported()
                .contains(&SUPPORTED_ALG)
            || metadata
                .token_endpoint_auth_methods_supported()
                .is_some_and(|methods| !methods.contains(&CoreClientAuthMethod::ClientSecretBasic))
        {
            return Err(OidcSetupError::InvalidProvider);
        }
        let login_csp = HeaderValue::from_str(&DEFAULT_CSP.replace(
            "form-action 'self'",
            &format!(
                "form-action 'self' {}",
                authorization.origin().ascii_serialization()
            ),
        ))
        .map_err(|_| OidcSetupError::InvalidProvider)?;
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(config.client_id),
            Some(ClientSecret::new(secret.expose_secret().to_owned())),
        )
        .set_auth_type(AuthType::BasicAuth)
        .set_redirect_uri(validated.redirect);
        Ok(Self(Arc::new(Inner {
            issuer: config.issuer,
            origin: validated.origin,
            after_login: config.after_login,
            after_logout: config.after_logout,
            login_csp,
            client,
            http,
            sessions: SessionManager::new(validated.sessions),
            mapper,
            refresh_enabled: config.refresh_enabled,
        })))
    }

    /// Fixed native login, callback and logout routes; merge at the application root.
    pub fn routes<S: Clone + Send + Sync + 'static>(&self) -> Router<S> {
        Router::new()
            .route(LOGIN, get(login_page).post(begin))
            .route(CALLBACK, get(callback))
            .route(LOGOUT, get(logout_page).post(logout))
            .layer(DefaultBodyLimit::max(4096))
            .with_state(self.clone())
            .route_layer(from_fn_with_state(
                self.0.sessions.clone(),
                session_middleware::<SessionState>,
            ))
            .route_layer(from_fn_with_state(self.clone(), auth_boundary))
    }

    /// Require OIDC identity on the already registered routes, even when the
    /// handler does not request an extractor. Business authorization stays in
    /// the application. Public routes must be composed outside this group.
    pub fn protect<S: Clone + Send + Sync + 'static>(&self, routes: Router<S>) -> Router<S> {
        let auth = Authentication::new(NAME, self.clone(), resolve, || {
            Redirect::to(LOGIN).into_response()
        })
        .expect("fixed valid authentication name");
        routes
            .route_layer(from_fn(require_identity))
            .route_layer(from_fn_with_state(auth, authenticate::<Self>))
            .route_layer(from_fn_with_state(
                self.0.sessions.clone(),
                session_middleware::<SessionState>,
            ))
            .route_layer(from_fn_with_state(self.clone(), protected_authority))
    }

    async fn map(&self, identity: &VerifiedIdentity) -> Result<Option<Account>, OidcRequestError> {
        let Some(mapper) = &self.0.mapper else {
            return Ok(None);
        };
        tokio::time::timeout(MAP_TIMEOUT, mapper.map(identity))
            .await
            .map_err(|_| OidcRequestError::Unavailable)?
            .map_err(|_| OidcRequestError::Unavailable)?
            .ok_or(OidcRequestError::Forbidden)
            .map(Some)
    }

    async fn check_binding(
        &self,
        session: &Session<SessionState>,
        binding: &Binding,
    ) -> Result<Principal, OidcRequestError> {
        if session.read()?.binding.as_ref() != Some(binding) {
            return Err(OidcRequestError::Forbidden);
        }
        if self.0.refresh_enabled {
            self.refresh_if_due(session, binding, |grant| self.exchange_refresh(grant))
                .await?;
        }
        let current = self.map(&binding.identity).await?;
        if current != binding.account || session.read()?.binding.as_ref() != Some(binding) {
            return Err(OidcRequestError::Forbidden);
        }
        binding
            .principal()
            .map_err(|_| OidcRequestError::Misconfigured)
    }

    async fn refresh_if_due<F, Fut>(
        &self,
        session: &Session<SessionState>,
        binding: &Binding,
        exchange: F,
    ) -> Result<(), OidcRequestError>
    where
        F: FnOnce(RefreshGrant) -> Fut,
        Fut: Future<Output = Result<RefreshGrant, OidcRequestError>>,
    {
        let current = session.read()?;
        if current.binding.as_ref() != Some(binding) {
            return Err(OidcRequestError::Forbidden);
        }
        let Some(refresh) = current.refresh else {
            session.destroy()?;
            return Err(OidcRequestError::Forbidden);
        };
        let mut slot = refresh.lock().await;
        check_refresh_binding(session, binding, &refresh)?;
        let Some(grant) = slot.as_ref() else {
            session.destroy()?;
            return Err(OidcRequestError::Forbidden);
        };
        if grant.due > Instant::now() {
            return Ok(());
        }
        // A cancelled or ambiguous exchange must never reuse a potentially
        // consumed token. Taking it leaves the shared slot invalid on cancellation.
        let grant = slot.take().ok_or(OidcRequestError::Forbidden)?;
        let result = exchange(grant).await;
        check_refresh_binding(session, binding, &refresh)?;
        match result {
            Ok(grant) => {
                *slot = Some(grant);
                Ok(())
            }
            Err(error) => {
                session.destroy()?;
                Err(error)
            }
        }
    }

    async fn exchange_refresh(
        &self,
        grant: RefreshGrant,
    ) -> Result<RefreshGrant, OidcRequestError> {
        let started = Instant::now();
        let started_seconds = unix_seconds()?;
        let response = self
            .0
            .client
            .exchange_refresh_token(&grant.token)
            .map_err(|_| OidcRequestError::Misconfigured)?
            .request_async(&self.0.http)
            .await
            .map_err(|error| match error {
                openidconnect::RequestTokenError::Request(_) => OidcRequestError::Unavailable,
                _ => OidcRequestError::Forbidden,
            })?;
        self.validate_refresh_response(grant, &response, started, started_seconds)
    }

    fn validate_refresh_response(
        &self,
        grant: RefreshGrant,
        response: &CoreTokenResponse,
        started: Instant,
        started_seconds: i64,
    ) -> Result<RefreshGrant, OidcRequestError> {
        if response.id_token().is_some() {
            let refreshed = self
                .verify_response(response, |nonce: Option<&Nonce>| grant.verify_nonce(nonce))
                .map_err(|_| OidcRequestError::Forbidden)?;
            grant
                .original
                .verify_refresh(&refreshed, started_seconds, unix_seconds()?)?;
        }
        grant
            .replace_from_response(response, started)
            .map_err(|_| OidcRequestError::Forbidden)
    }

    fn start(&self) -> (String, Pending) {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let request = self
            .0
            .client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .set_pkce_challenge(challenge);
        let request = if self.0.refresh_enabled {
            request
                .add_scope(Scope::new("offline_access".into()))
                .add_prompt(CoreAuthPrompt::Consent)
        } else {
            request
        };
        let (url, state, nonce) = request.url();
        (
            url.to_string(),
            Pending {
                state: state.secret().clone(),
                nonce,
                verifier: verifier.secret().clone(),
                deadline: Instant::now() + PENDING_TTL,
            },
        )
    }

    async fn finish(
        &self,
        code: String,
        pending: Pending,
    ) -> Result<(VerifiedIdentity, Option<RefreshSession>), OidcRequestError> {
        let started = Instant::now();
        let response = self
            .0
            .client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|_| OidcRequestError::Misconfigured)?
            .set_pkce_verifier(PkceCodeVerifier::new(pending.verifier))
            .request_async(&self.0.http)
            .await
            .map_err(|error| match error {
                openidconnect::RequestTokenError::Request(_) => OidcRequestError::Unavailable,
                _ => OidcRequestError::InvalidRequest,
            })?;
        let verified = self.verify_response(&response, &pending.nonce)?;
        let identity = verified.identity.clone();
        let refresh = if self.0.refresh_enabled {
            let grant = RefreshGrant::initial(&response, verified, pending.nonce, started)?;
            Some(Arc::new(AsyncMutex::new(Some(grant))))
        } else {
            None
        };
        Ok((identity, refresh))
    }

    fn verify_response(
        &self,
        response: &CoreTokenResponse,
        nonce: impl NonceVerifier,
    ) -> Result<VerifiedToken, OidcRequestError> {
        let token = response
            .id_token()
            .ok_or(OidcRequestError::InvalidRequest)?;
        let verifier = self
            .0
            .client
            .id_token_verifier()
            .set_allowed_algs([SUPPORTED_ALG]);
        let claims = token
            .claims(&verifier, nonce)
            .map_err(|_| OidcRequestError::InvalidRequest)?;
        if let Some(expected) = claims.access_token_hash() {
            let actual = AccessTokenHash::from_token(
                response.access_token(),
                token
                    .signing_alg()
                    .map_err(|_| OidcRequestError::InvalidRequest)?,
                token
                    .signing_key(&verifier)
                    .map_err(|_| OidcRequestError::InvalidRequest)?,
            )
            .map_err(|_| OidcRequestError::InvalidRequest)?;
            if actual != *expected {
                return Err(OidcRequestError::InvalidRequest);
            }
        }
        let identity = VerifiedIdentity {
            issuer: claims.issuer().as_str().to_owned(),
            subject: claims.subject().as_str().to_owned(),
        };
        if identity.issuer != self.0.issuer || identity.principal(None).is_err() {
            return Err(OidcRequestError::InvalidRequest);
        }
        let mut audiences: Vec<String> = claims
            .audiences()
            .iter()
            .map(|aud| aud.as_str().to_owned())
            .collect();
        audiences.sort();
        Ok(VerifiedToken {
            identity,
            audiences,
            authorized_party: claims
                .authorized_party()
                .map(|party| party.as_str().to_owned()),
            auth_time: claims
                .auth_time()
                .map(|time| (time.timestamp(), time.timestamp_subsec_nanos())),
            issued_at: claims.issue_time().timestamp(),
        })
    }
}

fn check_refresh_binding(
    session: &Session<SessionState>,
    binding: &Binding,
    refresh: &RefreshSession,
) -> Result<(), OidcRequestError> {
    let current = session.read()?;
    if current.binding.as_ref() != Some(binding)
        || !current
            .refresh
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, refresh))
    {
        return Err(OidcRequestError::Forbidden);
    }
    Ok(())
}

#[derive(Clone)]
struct ResolvedSession {
    oidc: Oidc,
    session: Session<SessionState>,
    binding: Binding,
}

fn resolve<'a>(parts: &'a mut Parts, oidc: &'a Oidc) -> ResolveFuture<'a> {
    Box::pin(async move {
        parts.extensions.remove::<ResolvedSession>();
        let session = parts
            .extensions
            .get::<Session<SessionState>>()
            .ok_or_else(|| OidcRequestError::Misconfigured.into_response())?
            .clone();
        let Some(binding) = session
            .read()
            .map_err(|e| OidcRequestError::from(e).into_response())?
            .binding
        else {
            return Ok(None);
        };
        let principal = oidc
            .check_binding(&session, &binding)
            .await
            .map_err(IntoResponse::into_response)?;
        parts.extensions.insert(ResolvedSession {
            oidc: oidc.clone(),
            session,
            binding,
        });
        Ok(Some(principal))
    })
}

#[expect(
    clippy::result_large_err,
    reason = "preserve the native Auth extractor response without another allocation"
)]
async fn resolved<S: Send + Sync>(
    parts: &mut Parts,
    state: &S,
) -> Result<ResolvedSession, Response> {
    let auth = Authenticated::from_request_parts(parts, state).await?;
    let resolved = parts
        .extensions
        .get::<ResolvedSession>()
        .cloned()
        .ok_or_else(|| OidcRequestError::Misconfigured.into_response())?;
    let expected = resolved
        .binding
        .principal()
        .map_err(|_| OidcRequestError::Misconfigured.into_response())?;
    let actual = auth.principal();
    if !actual.same_identity(&expected)
        || actual.tenant() != expected.tenant()
        || actual.authentication_name() != NAME
    {
        return Err(OidcRequestError::Misconfigured.into_response());
    }
    Ok(resolved)
}

impl<S: Send + Sync> FromRequestParts<S> for Account {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        resolved(parts, state)
            .await?
            .binding
            .account
            .ok_or_else(|| OidcRequestError::Forbidden.into_response())
    }
}

/// Request-bound OIDC session access for native application forms and sensitive
/// writes. Recheck is a fresh identity observation, not a business transaction.
pub struct OidcSession(ResolvedSession);
impl OidcSession {
    pub fn csrf_token(&self) -> Result<String, OidcRequestError> {
        self.0.session.csrf_token().map_err(Into::into)
    }
    pub fn verify_csrf(&self, submitted: &str) -> Result<(), OidcRequestError> {
        if self.0.session.verify_csrf(submitted)? {
            Ok(())
        } else {
            Err(OidcRequestError::Forbidden)
        }
    }
    /// Recheck the currently bound verified identity in either mode.
    /// Mapped mode also revalidates the account and tenant with its mapper.
    pub async fn recheck_identity(&self) -> Result<Principal, OidcRequestError> {
        self.0
            .oidc
            .check_binding(&self.0.session, &self.0.binding)
            .await
    }

    /// Recheck the mapped local account. Identity-only sessions are forbidden.
    pub async fn recheck(&self) -> Result<Account, OidcRequestError> {
        self.recheck_identity().await?;
        self.0
            .binding
            .account
            .clone()
            .ok_or(OidcRequestError::Forbidden)
    }
}
impl<S: Send + Sync> FromRequestParts<S> for OidcSession {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        Ok(Self(resolved(parts, state).await?))
    }
}

async fn require_identity(_identity: Authenticated, request: Request, next: Next) -> Response {
    next.run(request).await
}

async fn protected_authority(State(oidc): State<Oidc>, request: Request, next: Next) -> Response {
    if let Err(error) = oidc
        .0
        .origin
        .check_authority(request.headers(), request.uri())
    {
        return error.into_response();
    }
    next.run(request).await
}

async fn auth_boundary(State(oidc): State<Oidc>, request: Request, next: Next) -> Response {
    let callback = request.uri().path() == CALLBACK;
    let checked = oidc
        .0
        .origin
        .check_authority(request.headers(), request.uri())
        .and_then(|()| oidc.0.origin.check_origin(request.headers()))
        .and_then(|()| {
            if callback && request.uri().query().is_some_and(|s| s.len() > 8192) {
                Err(OidcRequestError::InvalidRequest)
            } else {
                Ok(())
            }
        });
    let mut response = match checked {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static(if callback {
            "no-referrer"
        } else {
            "same-origin"
        }),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(DEFAULT_CSP));
    response
}

fn confirmation(
    session: &Session<SessionState>,
    title: &str,
    action: &str,
) -> Result<Response, OidcRequestError> {
    let view: View = Element::new("main")
        .child(Element::new("h1").child(View::text(title)))
        .child(
            Element::new("form")
                .attribute("method", "post")
                .attribute("action", action)
                .child(
                    Element::new("input")
                        .attribute("type", "hidden")
                        .attribute("name", "csrf")
                        .attribute("value", session.csrf_token()?),
                )
                .child(
                    Element::new("button")
                        .attribute("type", "submit")
                        .child(View::text(title)),
                ),
        )
        .into();
    let language = LanguageTag::new("en").map_err(|_| OidcRequestError::Misconfigured)?;
    render_page_with_metadata(&DocumentMetadata::with_language(title, language), &view)
        .map_err(|_| OidcRequestError::Misconfigured)
}

async fn login_page(
    State(oidc): State<Oidc>,
    Extension(session): Extension<Session<SessionState>>,
) -> Result<Response, OidcRequestError> {
    let mut response = confirmation(&session, "Sign in", LOGIN)?;
    response
        .headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, oidc.0.login_csp.clone());
    Ok(response)
}
async fn logout_page(
    Extension(session): Extension<Session<SessionState>>,
) -> Result<Response, OidcRequestError> {
    confirmation(&session, "Sign out", LOGOUT)
}

#[derive(Deserialize)]
struct CsrfForm {
    csrf: String,
}

fn require_csrf(
    session: &Session<SessionState>,
    form: Result<Form<CsrfForm>, FormRejection>,
) -> Result<(), OidcRequestError> {
    let Form(form) = form.map_err(|_| OidcRequestError::InvalidRequest)?;
    if !session.verify_csrf(&form.csrf)? {
        return Err(OidcRequestError::Forbidden);
    }
    Ok(())
}

async fn begin(
    State(oidc): State<Oidc>,
    Extension(session): Extension<Session<SessionState>>,
    form: Result<Form<CsrfForm>, FormRejection>,
) -> Result<Response, OidcRequestError> {
    require_csrf(&session, form)?;
    let (url, pending) = oidc.start();
    session.replace_and_rotate(SessionState {
        pending: Some(pending),
        binding: None,
        refresh: None,
    })?;
    Ok(Redirect::to(&url).into_response())
}

#[derive(Deserialize)]
struct CallbackQuery {
    state: Option<String>,
    code: Option<String>,
    iss: Option<String>,
    error: Option<String>,
}

async fn callback(
    State(oidc): State<Oidc>,
    Extension(session): Extension<Session<SessionState>>,
    result: Result<Query<CallbackQuery>, QueryRejection>,
) -> Result<Response, OidcRequestError> {
    let Query(query) = result.map_err(|_| OidcRequestError::InvalidRequest)?;
    // The take must commit before any rejection or asynchronous call.
    let pending = match session.try_update(|state| Ok::<_, Infallible>(state.pending.take())) {
        Ok(value) => value,
        Err(crate::session::SessionUpdateError::Session(error)) => return Err(error.into()),
        Err(crate::session::SessionUpdateError::Application(never)) => match never {},
    }
    .ok_or(OidcRequestError::Forbidden)?;
    let state = query.state.as_deref().unwrap_or_default();
    if pending.deadline <= Instant::now()
        || !bool::from(pending.state.as_bytes().ct_eq(state.as_bytes()))
        || query.error.is_some()
        || query
            .iss
            .as_ref()
            .is_some_and(|issuer| issuer != &oidc.0.issuer)
    {
        return Err(OidcRequestError::InvalidRequest);
    }
    let code = query
        .code
        .filter(|code| !code.is_empty() && code.len() <= 4096)
        .ok_or(OidcRequestError::InvalidRequest)?;
    let (identity, refresh) = oidc.finish(code, pending).await?;
    let account = oidc.map(&identity).await?;
    session.replace_and_rotate(SessionState {
        pending: None,
        binding: Some(Binding { identity, account }),
        refresh,
    })?;
    Ok(Redirect::to(&oidc.0.after_login).into_response())
}

async fn logout(
    State(oidc): State<Oidc>,
    Extension(session): Extension<Session<SessionState>>,
    form: Result<Form<CsrfForm>, FormRejection>,
) -> Result<Response, OidcRequestError> {
    require_csrf(&session, form)?;
    session.destroy()?;
    Ok(Redirect::to(&oidc.0.after_logout).into_response())
}

#[cfg(test)]
mod tests;
