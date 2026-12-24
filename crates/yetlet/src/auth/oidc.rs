//! Explicitly selected native OIDC relying party over Auth and Memory Session.
//! See the checkout guide for configuration, qualification and deployment limits.
use super::{
    Authenticated, Authentication, ClaimMapping, ClaimSource, ClientAuthMethod,
    InvalidAuthenticationInput, MAX_ISSUER_BYTES, MAX_SUBJECT_BYTES, MAX_TENANT_BYTES, Principal,
    ProviderTrust, ResolveFuture, RevocationReport, RevocationTarget, VerifiedClaims, authenticate,
    oauth_client::{
        ClientError, NativeHttp, RevocationClient, normalize_scopes, par_form, parse_claim_object,
        revoke_credentials, select_client_auth,
    },
    valid,
};
use crate::{
    secrets::{ExposeSecret, SecretProvider},
    session::{
        Session, SessionConfig, SessionError, SessionManager, SessionUpdateError,
        session_middleware,
    },
    view::{Element, View},
    web::{DEFAULT_CSP, DocumentMetadata, LanguageTag, render_page_with_metadata},
};
use axum::{
    Extension, Form, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Request, State, rejection::FormRejection},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header, request::Parts, uri::Authority},
    middleware::{Next, from_fn, from_fn_with_state},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use openidconnect::{
    AccessToken, AccessTokenHash, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl, Nonce, NonceVerifier,
    OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, RefreshToken, Scope,
    TokenResponse,
    core::{
        CoreAuthPrompt, CoreAuthenticationFlow, CoreClient, CoreJwsSigningAlgorithm,
        CoreProviderMetadata, CoreTokenResponse,
    },
    reqwest,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fmt,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex as AsyncMutex;

mod browser;
use browser::{BrowserBindings, callback_fields};
mod loopback;
pub use loopback::*;
mod provider;
pub use provider::*;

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
    #[serde(default)]
    pub client_auth: ClientAuthMethod,
    #[serde(default)]
    pub require_par: bool,
    #[serde(default)]
    pub response_mode: OidcResponseMode,
    #[serde(default)]
    pub endpoint_policy: OidcEndpointPolicy,
    #[serde(default)]
    pub post_logout_redirect_uri: Option<String>,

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

// One slot for both credentials, shared by all snapshots of a Session generation.
#[derive(Default)]
struct Credentials {
    refresh: Option<RefreshGrant>,
    access: Option<AccessToken>,
}

impl Credentials {
    async fn revoke(
        self,
        client: Option<&RevocationClient>,
        target: RevocationTarget,
    ) -> RevocationReport {
        revoke_credentials(client, target, self.access, self.refresh.map(|g| g.token)).await
    }
}

type RefreshSession = Arc<AsyncMutex<Credentials>>;

#[derive(Clone, Default)]
struct SessionState {
    pending: Option<Arc<std::sync::Mutex<Option<OidcTransaction>>>>,
    binding: Option<Binding>,
    claims: Option<OidcClaims>,
    refresh: Option<RefreshSession>,
    logout: Option<Arc<std::sync::Mutex<Option<OidcLogout>>>>,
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
    provider: OidcProviderConfig,
    origin: Origin,
    sessions: SessionConfig,
    callbacks: Option<BrowserBindings<Session<SessionState>>>,
    returns: Option<BrowserBindings<OidcLogoutTransaction>>,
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
        if !local_path(&self.after_login) || !local_path(&self.after_logout) {
            return Err(OidcSetupError::InvalidConfiguration);
        }
        let provider = OidcProviderConfig {
            issuer: self.issuer.clone(),
            client_id: self.client_id.clone(),
            client_secret_ref: self.client_secret_ref.clone(),
            redirect_uri: self.redirect_uri.clone(),
            client_auth: self.client_auth,
            require_par: self.require_par,
            response_mode: self.response_mode,
            endpoint_policy: self.endpoint_policy,
            post_logout_redirect_uri: self.post_logout_redirect_uri.clone(),
            refresh_enabled: self.refresh_enabled,
            allow_insecure_local_http: self.allow_insecure_local_http,
            provider_ca_pem: self.provider_ca_pem.clone(),
        };
        let (_, redirect) = provider.validate()?;
        let callback = redirect.url();
        let local_http = callback.scheme() == "http";
        let sessions = SessionConfig::new(
            &self.session_cookie,
            Duration::from_secs(self.session_ttl_seconds),
            self.session_capacity,
        )
        .map_err(|_| OidcSetupError::InvalidConfiguration)?;
        let callbacks = (self.response_mode == OidcResponseMode::FormPost)
            .then(|| {
                BrowserBindings::new(self, "callback", callback.path(), cookie::SameSite::None)
            })
            .transpose()?;
        let returns = self
            .post_logout_redirect_uri
            .as_deref()
            .map(|raw| {
                let url =
                    reqwest::Url::parse(raw).map_err(|_| OidcSetupError::InvalidConfiguration)?;
                BrowserBindings::new(self, "logout", url.path(), cookie::SameSite::Lax)
            })
            .transpose()?;
        Ok(Validated {
            callbacks,
            returns,
            origin: Origin::new(callback)?,
            sessions: if local_http {
                sessions.insecure_for_local_http()
            } else {
                sessions
            },
            provider,
        })
    }
}

struct Inner {
    provider: OidcProvider,
    callback: String,
    origin: Origin,
    after_login: String,
    after_logout: String,
    login_csp: HeaderValue,
    logout_csp: HeaderValue,
    callbacks: Option<BrowserBindings<Session<SessionState>>>,
    returns: Option<BrowserBindings<OidcLogoutTransaction>>,

    sessions: SessionManager<SessionState>,
    mapper: Option<Arc<dyn AccountMapper>>,
    refresh_enabled: bool,
    revoke_on_logout: Option<RevocationTarget>,
}

/// Enable provider options separately from the decision to revoke on local logout.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OidcWebOptions {
    pub provider: OidcOptions,
    pub revoke_on_logout: Option<RevocationTarget>,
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
        Self::discover_with_options(config, secrets, OidcWebOptions::default()).await
    }

    pub async fn discover_with_options(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        options: OidcWebOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_claim_mapping(config, secrets, options, OidcClaimMapping::default())
            .await
    }

    /// Map verified login attributes independently of local account selection.
    pub async fn discover_with_claim_mapping(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        options: OidcWebOptions,
        mapping: OidcClaimMapping,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_claim_options(config, secrets, options, mapping.into()).await
    }

    /// Select a verified claim source, mapping and refresh policy.
    pub async fn discover_with_claim_options(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        options: OidcWebOptions,
        mapping: OidcClaimOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_trust(config, secrets, options, mapping, ProviderTrust::Default).await
    }

    /// Select provider TLS trust for verified identity or static account mapping.
    pub async fn discover_with_trust(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        options: OidcWebOptions,
        mapping: OidcClaimOptions,
        trust: ProviderTrust,
    ) -> Result<Self, OidcSetupError> {
        if config.mode == OidcMode::VerifiedIdentity {
            if !config.accounts.is_empty() {
                return Err(OidcSetupError::InvalidConfiguration);
            }
            return Self::configure(config, secrets, None, options, mapping, trust).await;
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
        Self::configure(
            config,
            secrets,
            Some(Arc::new(StaticAccounts(accounts))),
            options,
            mapping,
            trust,
        )
        .await
    }

    /// Use an application's asynchronous authoritative account mapper in mapped mode.
    pub async fn discover_with_mapper(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Arc<dyn AccountMapper>,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_mapper_and_options(config, secrets, mapper, OidcWebOptions::default())
            .await
    }

    pub async fn discover_with_mapper_and_options(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Arc<dyn AccountMapper>,
        options: OidcWebOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_mapper_and_claim_mapping(
            config,
            secrets,
            mapper,
            options,
            OidcClaimMapping::default(),
        )
        .await
    }

    /// The mapper retains authority over the account and tenant. Mapped claims
    /// represent login-time attributes and grant no permissions.
    pub async fn discover_with_mapper_and_claim_mapping(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Arc<dyn AccountMapper>,
        options: OidcWebOptions,
        mapping: OidcClaimMapping,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_mapper_and_claim_options(
            config,
            secrets,
            mapper,
            options,
            mapping.into(),
        )
        .await
    }

    /// Select claim mapping and renewal independently of the local account and tenant.
    pub async fn discover_with_mapper_and_claim_options(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Arc<dyn AccountMapper>,
        options: OidcWebOptions,
        mapping: OidcClaimOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_mapper_and_trust(
            config,
            secrets,
            mapper,
            options,
            mapping,
            ProviderTrust::Default,
        )
        .await
    }

    /// Select provider TLS trust with an application-owned account mapper.
    pub async fn discover_with_mapper_and_trust(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Arc<dyn AccountMapper>,
        options: OidcWebOptions,
        mapping: OidcClaimOptions,
        trust: ProviderTrust,
    ) -> Result<Self, OidcSetupError> {
        if config.mode != OidcMode::Mapped || !config.accounts.is_empty() {
            return Err(OidcSetupError::InvalidConfiguration);
        }
        Self::configure(config, secrets, Some(mapper), options, mapping, trust).await
    }

    async fn configure(
        config: OidcConfig,
        secrets: &dyn SecretProvider,
        mapper: Option<Arc<dyn AccountMapper>>,
        mut options: OidcWebOptions,
        mapping: OidcClaimOptions,
        trust: ProviderTrust,
    ) -> Result<Self, OidcSetupError> {
        let validated = config.validate()?;
        options.provider.revocation_enabled |= options.revoke_on_logout.is_some();
        let provider = OidcProvider::discover_with_trust(
            validated.provider,
            secrets,
            options.provider,
            mapping,
            trust,
        )
        .await?;
        let form_csp = |origin: &str| {
            HeaderValue::from_str(&DEFAULT_CSP.replace(
                "form-action 'self'",
                &format!("form-action 'self' {origin}"),
            ))
            .map_err(|_| OidcSetupError::InvalidProvider)
        };
        let login_csp = form_csp(provider.authorization_origin())?;
        let logout_csp = provider
            .logout_origin()
            .map(form_csp)
            .transpose()?
            .unwrap_or(HeaderValue::from_static(DEFAULT_CSP));
        Ok(Self(Arc::new(Inner {
            callback: provider.callback_path().to_owned(),
            provider,
            origin: validated.origin,
            after_login: config.after_login,
            after_logout: config.after_logout,
            login_csp,
            logout_csp,
            callbacks: validated.callbacks,
            returns: validated.returns,

            sessions: SessionManager::new(validated.sessions),
            mapper,
            refresh_enabled: config.refresh_enabled,
            revoke_on_logout: options.revoke_on_logout,
        })))
    }

    /// Fixed native login, callback and logout routes; merge at the application root.
    pub fn routes<S: Clone + Send + Sync + 'static>(&self) -> Router<S> {
        let mut routes = Router::new()
            .route(LOGIN, get(login_page).post(begin))
            .route(LOGOUT, get(logout_page).post(logout));
        if self.0.callbacks.is_none() {
            routes = routes.route(&self.0.callback, get(callback));
        }
        let mut routes = routes
            .layer(DefaultBodyLimit::max(4096))
            .route_layer(from_fn_with_state(
                self.0.sessions.clone(),
                session_middleware::<SessionState>,
            ));
        // Cross-site callbacks must not open or create a Session from browser input.
        if self.0.callbacks.is_some() {
            routes = routes.route(&self.0.callback, post(callback_post));
        }
        if let Some(returns) = &self.0.returns {
            routes = routes.route(&returns.path, get(logout_return));
        }
        routes
            .with_state(self.clone())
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
    ) -> Result<(Principal, OidcClaims), OidcRequestError> {
        if session.read()?.binding.as_ref() != Some(binding) {
            return Err(OidcRequestError::Forbidden);
        }
        if self.0.refresh_enabled {
            self.refresh_if_due(session, binding, |grant, previous| {
                self.0.provider.exchange_refresh(grant, previous)
            })
            .await?;
        }
        let current = self.map(&binding.identity).await?;
        let state = session.read()?;
        if current != binding.account || state.binding.as_ref() != Some(binding) {
            return Err(OidcRequestError::Forbidden);
        }
        let claims = state.claims.ok_or(OidcRequestError::Misconfigured)?;
        let principal = binding
            .principal()
            .and_then(|principal| principal.with_mapped_attributes(&claims.principal))
            .map_err(|_| OidcRequestError::Misconfigured)?;
        Ok((principal, claims))
    }

    async fn refresh_if_due<F, Fut>(
        &self,
        session: &Session<SessionState>,
        binding: &Binding,
        exchange: F,
    ) -> Result<(), OidcRequestError>
    where
        F: FnOnce(RefreshGrant, OidcClaims) -> Fut,
        Fut: Future<Output = Result<RefreshOutcome, OidcRequestError>>,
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
        let current = session.read()?;
        check_refresh_binding(&current, binding, &refresh)?;
        let Some(grant) = slot.refresh.as_ref() else {
            session.destroy()?;
            return Err(OidcRequestError::Forbidden);
        };
        if grant.due > Instant::now() {
            return Ok(());
        }
        let previous = current.claims.ok_or(OidcRequestError::Misconfigured)?;
        // A cancelled or ambiguous exchange must never reuse a potentially
        // consumed token. Taking it leaves the shared slot invalid on cancellation.
        let grant = slot.refresh.take().ok_or(OidcRequestError::Forbidden)?;
        slot.access = None;
        match exchange(grant, previous).await {
            // The generation check and installation share the Session store lock.
            // All network I/O runs outside that lock.
            Ok(outcome) => session
                .try_update(|current| {
                    check_refresh_binding(current, binding, &refresh)?;
                    if let Some(claims) = outcome.claims {
                        current.claims = Some(claims);
                    }
                    *slot = outcome.credentials;
                    Ok(())
                })
                .map_err(|error| match error {
                    SessionUpdateError::Session(error) => error.into(),
                    SessionUpdateError::Application(error) => error,
                }),
            Err(error) => {
                session.destroy()?;
                Err(error)
            }
        }
    }
}

fn check_refresh_binding(
    current: &SessionState,
    binding: &Binding,
    refresh: &RefreshSession,
) -> Result<(), OidcRequestError> {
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
    claims: OidcClaims,
}

fn resolve<'a>(parts: &'a mut Parts, oidc: &'a Oidc) -> ResolveFuture<'a> {
    Box::pin(async move {
        parts.extensions.remove::<ResolvedSession>();
        let session = parts
            .extensions
            .get::<Session<SessionState>>()
            .ok_or_else(|| OidcRequestError::Misconfigured.into_response())?
            .clone();
        let current = session
            .read()
            .map_err(|e| OidcRequestError::from(e).into_response())?;
        let Some(binding) = current.binding else {
            return Ok(None);
        };
        let (principal, claims) = oidc
            .check_binding(&session, &binding)
            .await
            .map_err(IntoResponse::into_response)?;
        parts.extensions.insert(ResolvedSession {
            oidc: oidc.clone(),
            session,
            binding,
            claims,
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
    /// Snapshot used to authenticate this request, including any refresh it triggered.
    /// Later rechecks do not change this request's snapshot.
    pub fn claims(&self) -> &OidcClaims {
        &self.0.claims
    }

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
    /// Return the current principal after any due refresh, which can differ
    /// from the request snapshot returned by [`Self::claims`].
    /// Mapped mode also revalidates the account and tenant with its mapper.
    pub async fn recheck_identity(&self) -> Result<Principal, OidcRequestError> {
        self.0
            .oidc
            .check_binding(&self.0.session, &self.0.binding)
            .await
            .map(|(principal, _)| principal)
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
    let path = request.uri().path();
    let login = path == LOGIN;
    let logout = path == LOGOUT;
    let callback = !login && !logout;
    let form = path == oidc.0.callback && oidc.0.callbacks.is_some();
    let confirmation = !callback && request.method() == axum::http::Method::GET;
    let checked = oidc
        .0
        .origin
        .check_authority(request.headers(), request.uri())
        .and_then(|()| {
            if form {
                let mut origins = request.headers().get_all(header::ORIGIN).iter();
                if origins.next().map(HeaderValue::as_bytes)
                    != Some(oidc.0.provider.authorization_origin().as_bytes())
                    || origins.next().is_some()
                {
                    return Err(OidcRequestError::Forbidden);
                }
                if request.uri().query().is_some() {
                    return Err(OidcRequestError::InvalidRequest);
                }
            } else {
                oidc.0.origin.check_origin(request.headers())?;
                if callback
                    && (request.method() == axum::http::Method::HEAD
                        || request.uri().query().is_some_and(|s| s.len() > 8192))
                {
                    return Err(OidcRequestError::InvalidRequest);
                }
            }
            Ok(())
        });
    let mut response = match checked {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static(if confirmation {
            "same-origin"
        } else {
            "no-referrer"
        }),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    let csp = if login {
        oidc.0.login_csp.clone()
    } else if logout {
        oidc.0.logout_csp.clone()
    } else {
        HeaderValue::from_static(DEFAULT_CSP)
    };
    headers.insert(header::CONTENT_SECURITY_POLICY, csp);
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
    Extension(session): Extension<Session<SessionState>>,
) -> Result<Response, OidcRequestError> {
    confirmation(&session, "Sign in", LOGIN)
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
    let start = oidc.0.provider.begin().await?;
    let mut response = Redirect::to(start.try_redirect_url()?).into_response();
    let deadline = start.callback_deadline();
    let pending = Arc::new(std::sync::Mutex::new(Some(start.into_transaction())));
    session.replace_and_rotate(SessionState {
        pending: Some(pending.clone()),
        ..Default::default()
    })?;
    if let Some(callbacks) = &oidc.0.callbacks {
        let cookie = callbacks
            .insert(deadline, session, |handle| handle.read().is_ok())
            .inspect_err(|_| {
                if let Ok(mut slot) = pending.lock() {
                    slot.take();
                }
            })?;
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

async fn callback(
    State(oidc): State<Oidc>,
    Extension(session): Extension<Session<SessionState>>,
    uri: Uri,
) -> Result<Response, OidcRequestError> {
    let fields = callback_fields(uri.query().unwrap_or_default().as_bytes())?;
    complete(&oidc, &session, fields).await
}

async fn callback_post(
    State(oidc): State<Oidc>,
    request: Request,
) -> Result<Response, OidcRequestError> {
    let callbacks = oidc
        .0
        .callbacks
        .as_ref()
        .ok_or(OidcRequestError::Misconfigured)?;
    let (parts, body) = request.into_parts();
    let mut types = parts.headers.get_all(header::CONTENT_TYPE).iter();
    if !types
        .next()
        .and_then(|value| value.to_str().ok())
        .is_some_and(|s| {
            s.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        })
        || types.next().is_some()
    {
        return Err(OidcRequestError::InvalidRequest);
    }
    let bytes = axum::body::to_bytes(body, 8192)
        .await
        .map_err(|_| OidcRequestError::InvalidRequest)?;
    let fields = callback_fields(&bytes)?;
    let original = callbacks.take(&parts.headers)?;
    let mut response = match original.resume_for_callback() {
        Ok(session) => {
            let mut response = complete(&oidc, &session, fields).await.into_response();
            session.apply_callback_cookie(&mut response);
            response
        }
        Err(error) => OidcRequestError::from(error).into_response(),
    };
    callbacks.clear(&mut response)?;
    Ok(response)
}

async fn complete(
    oidc: &Oidc,
    session: &Session<SessionState>,
    fields: OidcCallback,
) -> Result<Response, OidcRequestError> {
    let slot = session.read()?.pending.ok_or(OidcRequestError::Forbidden)?;
    let pending = slot
        .lock()
        .map_err(|_| OidcRequestError::Unavailable)?
        .take()
        .ok_or(OidcRequestError::Forbidden)?;
    let OidcLogin {
        identity,
        claims,
        credentials,
        logout,
        ..
    } = oidc.0.provider.finish(pending, fields).await?;
    let account = oidc.map(&identity).await?;
    session.replace_and_rotate(SessionState {
        pending: None,
        binding: Some(Binding { identity, account }),
        claims: Some(claims),
        refresh: (oidc.0.refresh_enabled || oidc.0.revoke_on_logout.is_some())
            .then(|| Arc::new(AsyncMutex::new(credentials))),
        logout: logout.map(|artifact| Arc::new(std::sync::Mutex::new(Some(artifact)))),
    })?;
    Ok(Redirect::to(&oidc.0.after_login).into_response())
}

async fn logout(
    State(oidc): State<Oidc>,
    Extension(session): Extension<Session<SessionState>>,
    form: Result<Form<CsrfForm>, FormRejection>,
) -> Result<Response, OidcRequestError> {
    require_csrf(&session, form)?;
    let current = session.read()?;
    session.destroy()?;
    let artifact = current.logout.and_then(|slot| slot.lock().ok()?.take());
    if let Some(target) = oidc.0.revoke_on_logout
        && current.binding.is_some()
    {
        let credentials = match current.refresh {
            Some(slot) => std::mem::take(&mut *slot.lock().await),
            None => Credentials::default(),
        };
        let report = credentials
            .revoke(oidc.0.provider.revocation(), target)
            .await;
        if report.access.is_some_and(|r| r.is_err()) || report.refresh.is_some_and(|r| r.is_err()) {
            return Ok((
                StatusCode::BAD_GATEWAY,
                "Signed out locally. Token revocation incomplete.",
            )
                .into_response());
        }
    }
    if let (Some(returns), Some(artifact)) = (&oidc.0.returns, artifact)
        && let Ok(start) = oidc.0.provider.begin_logout(artifact)
        && let Ok(mut location) = HeaderValue::from_str(start.redirect_url())
        && let Ok(cookie) = returns.insert(start.expires_at(), start.into_transaction(), |_| true)
    {
        location.set_sensitive(true);
        let mut response = StatusCode::SEE_OTHER.into_response();
        response.headers_mut().insert(header::LOCATION, location);
        response.headers_mut().append(header::SET_COOKIE, cookie);
        return Ok(response);
    }
    Ok(Redirect::to(&oidc.0.after_logout).into_response())
}

async fn logout_return(
    State(oidc): State<Oidc>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, OidcRequestError> {
    let returns = oidc
        .0
        .returns
        .as_ref()
        .ok_or(OidcRequestError::Misconfigured)?;
    let transaction = returns.take(&headers)?;
    let result = callback_fields(uri.query().unwrap_or_default().as_bytes()).and_then(|fields| {
        if fields.code.is_some() || fields.error.is_some() {
            return Err(OidcRequestError::InvalidRequest);
        }
        oidc.0.provider.finish_logout(transaction, &fields.state)
    });
    let mut response = result
        .map(|()| Redirect::to(&oidc.0.after_logout))
        .into_response();
    returns.clear(&mut response)?;
    Ok(response)
}

#[cfg(test)]
mod tests;
