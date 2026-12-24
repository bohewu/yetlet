//! Provider protocol only. Browser binding, local sessions and account mapping belong to the caller.
use super::*;
use crate::auth::{ClaimMappingConfig, oauth_client::valid_scopes};
use OidcRequestError::{InvalidRequest, Unavailable};
use OidcSetupError::{InvalidConfiguration, InvalidProvider};
use base64::prelude::*;
use openidconnect::{
    AuthorizationCodeHash, JsonWebKeySetUrl,
    core::{CoreIdTokenVerifier, CoreJsonWebKeySet, CoreResponseType},
};
use openidconnect::{SubjectIdentifier, UserInfoError, core::CoreUserInfoClaims};
use reqwest::Url;
use std::{fmt::Write, sync::OnceLock};

/// Additional scopes and provider operations. Defaults preserve ordinary OIDC sign-in.
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OidcOptions {
    pub scopes: Vec<String>,
    pub user_info: bool,
    pub revocation_enabled: bool,
}

impl OidcOptions {
    pub(super) fn normalize(mut self, refresh: bool) -> Result<Self, OidcSetupError> {
        if refresh {
            self.scopes.push("offline_access".into());
        } else if self.scopes.iter().any(|s| s == "offline_access") {
            return Err(InvalidConfiguration);
        }
        // Count the implicit scope against the same request limit.
        self.scopes.push("openid".into());
        self.scopes = normalize_scopes(&self.scopes).map_err(|_| InvalidConfiguration)?;
        self.scopes.retain(|s| s != "openid");
        Ok(self)
    }
}

/// Select one verified source for both username and roles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OidcClaimSource {
    /// The signed ID token, even when UserInfo is also enabled.
    #[default]
    IdToken,
    /// Subject-bound UserInfo. Requires [`OidcOptions::user_info`].
    UserInfo,
}

/// Map login-time attributes from one source, without merging or fallback.
/// Refresh preserves this observation. Applications decide authorization.
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OidcClaimMapping {
    pub mapping: ClaimMapping,
    pub source: OidcClaimSource,
}

/// When to observe the selected source for username and roles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OidcClaimRefreshPolicy {
    /// Retain both login observations across grant renewals.
    #[default]
    LoginSnapshot,
    /// Require a new verified ID token or fetch subject-bound UserInfo with
    /// the renewed access token. Failure rejects renewal.
    OnRefresh,
}

/// Map both attributes from one verified source, without merging or fallback.
/// Applications decide authorization. Grant refresh must be enabled separately.
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OidcClaimOptions {
    pub mapping: ClaimMappingConfig,
    pub source: OidcClaimSource,
    pub refresh: OidcClaimRefreshPolicy,
}

impl From<OidcClaimMapping> for OidcClaimOptions {
    fn from(mapping: OidcClaimMapping) -> Self {
        Self {
            mapping: mapping.mapping.into(),
            source: mapping.source,
            refresh: OidcClaimRefreshPolicy::LoginSnapshot,
        }
    }
}

impl OidcClaimOptions {
    pub(super) fn validate(
        &self,
        options: &OidcOptions,
        refresh_enabled: bool,
    ) -> Result<(), OidcSetupError> {
        if (self.source == OidcClaimSource::UserInfo && !options.user_info)
            || (self.refresh == OidcClaimRefreshPolicy::OnRefresh && !refresh_enabled)
        {
            return Err(InvalidConfiguration);
        }
        self.mapping.validate().map_err(|_| InvalidConfiguration)
    }
}

/// Separate verified observations. Opt-in refresh updates only the selected
/// source. Check [`VerifiedClaims::observed_at`] on each snapshot.
#[derive(Clone)]
pub struct OidcClaims {
    pub(super) principal: Arc<Principal>,
    pub(super) id_token: VerifiedClaims,
    pub(super) user_info: Option<VerifiedClaims>,
}

impl OidcClaims {
    pub fn id_token(&self) -> &VerifiedClaims {
        &self.id_token
    }
    pub fn user_info(&self) -> Option<&VerifiedClaims> {
        self.user_info.as_ref()
    }
}

/// A confidential client registration, independent of local Session policy.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OidcProviderConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret_ref: String,
    pub redirect_uri: String,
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
    #[serde(default)]
    pub refresh_enabled: bool,
    #[serde(default)]
    pub allow_insecure_local_http: bool,
    #[serde(default)]
    pub provider_ca_pem: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OidcResponseMode {
    #[default]
    Query,
    FormPost,
}

impl OidcResponseMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::FormPost => "form_post",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OidcEndpointPolicy {
    #[default]
    TrustedDiscovery,
    SameOrigin,
}

// Validate the registered path before URL parsing can normalize dot segments.
fn registered_uri(raw: &str) -> Result<RedirectUrl, OidcSetupError> {
    let redirect = RedirectUrl::new(raw.to_owned()).map_err(|_| InvalidConfiguration)?;
    let url = redirect.url();
    let path = url.path();
    // Require the exact path, including case. Only the authority may differ from
    // URL serialization by hostname case or an explicit default HTTPS port.
    let authority = raw
        .strip_prefix(url.scheme())
        .and_then(|rest| rest.strip_prefix("://"))
        .and_then(|rest| rest.strip_suffix(path))
        .ok_or(InvalidConfiguration)?;
    let authority = if url.scheme() == "https" && url.port().is_none() {
        authority.strip_suffix(":443").unwrap_or(authority)
    } else {
        authority
    };
    if raw.len() > 2048
        || !valid_url(url)
        || url.query().is_some()
        || !authority.eq_ignore_ascii_case(url.authority())
        || !local_path(path)
        || matches!(path, LOGIN | LOGOUT)
        || path.contains(['{', '}', '*'])
        || path
            .split('/')
            .skip(1)
            .any(|part| part.is_empty() || part.starts_with(':'))
    {
        return Err(InvalidConfiguration);
    }
    Ok(redirect)
}

impl OidcProviderConfig {
    pub(super) fn validate(&self) -> Result<(IssuerUrl, RedirectUrl), OidcSetupError> {
        let issuer = IssuerUrl::new(self.issuer.clone()).map_err(|_| InvalidConfiguration)?;
        let redirect = registered_uri(&self.redirect_uri)?;
        let callback = redirect.url();
        let local_http = callback.scheme() == "http"
            && self.allow_insecure_local_http
            && self.response_mode == OidcResponseMode::Query
            && self.post_logout_redirect_uri.is_none()
            && callback.host_str() == Some("127.0.0.1")
            && callback.port().is_some();
        if !valid(&self.issuer, MAX_ISSUER_BYTES)
            || !valid(&self.client_id, 256)
            || !valid(&self.client_secret_ref, 256)
            || !valid_url(issuer.url())
            || issuer.url().scheme() != "https"
            || issuer.url().query().is_some()
            || issuer.url().host_str() == callback.host_str()
            || (callback.scheme() != "https" && !local_http)
        {
            return Err(InvalidConfiguration);
        }
        if let Some(raw) = &self.post_logout_redirect_uri {
            let logout = registered_uri(raw)?;
            if logout.url().origin() != callback.origin() || logout.url().path() == callback.path()
            {
                return Err(InvalidConfiguration);
            }
        }
        Ok((issuer, redirect))
    }
}

// Missing optional fields use the default. Explicit null must not disable a protocol check.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
struct Extensions {
    #[serde(default, deserialize_with = "present")]
    pushed_authorization_request_endpoint: Option<String>,
    #[serde(default)]
    require_pushed_authorization_requests: bool,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
    #[serde(default, deserialize_with = "present")]
    end_session_endpoint: Option<String>,
}

// Only validated registrations reach discovery. Public clients have no
// confidential method, secret reference or logout redirect.
pub(super) struct Registration {
    issuer: IssuerUrl,
    redirect: RedirectUrl,
    client_id: String,
    credentials: Option<(ClientAuthMethod, ClientSecret)>,
    endpoint_policy: OidcEndpointPolicy,
    response_mode: OidcResponseMode,
    post_logout_redirect_uri: Option<String>,
    refresh_enabled: bool,
    require_par: bool,
    options: OidcOptions,
    mapping: OidcClaimOptions,
}

impl Registration {
    pub(super) fn confidential(
        config: OidcProviderConfig,
        secret: ClientSecret,
        options: OidcOptions,
        mapping: OidcClaimOptions,
    ) -> Result<Self, OidcSetupError> {
        let (issuer, redirect) = config.validate()?;
        Ok(Self {
            issuer,
            redirect,
            client_id: config.client_id,
            credentials: Some((config.client_auth, secret)),
            endpoint_policy: config.endpoint_policy,
            response_mode: config.response_mode,
            post_logout_redirect_uri: config.post_logout_redirect_uri,
            refresh_enabled: config.refresh_enabled,
            require_par: config.require_par,
            options,
            mapping,
        })
    }

    pub(super) fn public(
        config: &NativeLoopbackConfig,
        issuer: IssuerUrl,
        redirect: RedirectUrl,
        options: OidcOptions,
        mapping: OidcClaimOptions,
    ) -> Self {
        Self {
            issuer,
            redirect,
            client_id: config.client_id.clone(),
            credentials: None,
            endpoint_policy: config.endpoint_policy,
            response_mode: OidcResponseMode::Query,
            post_logout_redirect_uri: None,
            refresh_enabled: config.refresh_enabled,
            require_par: false,
            options,
            mapping,
        }
    }
}

pub(super) struct CodeExchange {
    pub(super) response: CoreTokenResponse,
    pub(super) verified: VerifiedToken,
    pub(super) claims: OidcClaims,
    pub(super) expires_at: SystemTime,
    pub(super) started: Instant,
    pub(super) nonce: Nonce,
}

pub(super) struct RenewedExchange {
    pub(super) grant: RefreshGrant,
    pub(super) response: CoreTokenResponse,
    pub(super) started: Instant,
    id_token_expires_at: Option<SystemTime>,
    pub(super) claims: Option<OidcClaims>,
}

pub(super) struct RefreshOutcome {
    pub(super) credentials: Credentials,
    pub(super) claims: Option<OidcClaims>,
}

struct Provider {
    client: Client,
    scopes: Vec<String>,
    user_info: bool,
    claim_mapping: OidcClaimOptions,
    revocation: Option<RevocationClient>,
    issuer: IssuerUrl,
    jwks: JsonWebKeySetUrl,
    http: NativeHttp,
    authorization_origin: String,
    response_mode: OidcResponseMode,
    require_iss: bool,
    refresh_enabled: bool,
    par: Option<(Url, Option<ClientSecret>)>,
    logout: Option<LogoutEndpoint>,
}

struct LogoutEndpoint {
    endpoint: Url,
    origin: String,
    redirect: String,
}

/// Clones share one configuration generation. Rediscovery starts a new generation.
#[derive(Clone)]
pub struct OidcProvider(Arc<Provider>);

pub struct OidcStart {
    url: String,
    delivery_deadline: Instant,
    transaction: OidcTransaction,
}

pub struct OidcTransaction {
    owner: Arc<Provider>,
    pub(super) state: String,
    nonce: Nonce,
    verifier: PkceCodeVerifier,
    pub(super) deadline: Instant,
}

/// Parsed input only. The caller must check request authority and browser binding first.
#[derive(Deserialize)]
pub struct OidcCallback {
    pub state: String,
    pub code: Option<String>,
    pub iss: Option<String>,
    pub error: Option<String>,
}

/// An application-owned, server-side login. Keep it private to one local session.
pub struct OidcLogin {
    pub(super) identity: VerifiedIdentity,
    pub(super) claims: OidcClaims,
    pub(super) credentials: Credentials,
    refresh_provider: Option<OidcProvider>,
    revocation: Option<RevocationClient>,
    expires_at: SystemTime,
    pub(super) logout: Option<OidcLogout>,
}

pub struct OidcLogout {
    owner: Arc<Provider>,
    hint: String,
}

pub struct OidcLogoutStart {
    url: String,
    transaction: OidcLogoutTransaction,
}

pub struct OidcLogoutTransaction {
    owner: Arc<Provider>,
    state: String,
    deadline: Instant,
}

impl OidcStart {
    /// Unchecked URL for compatibility. Use [`Self::try_redirect_url`] at handoff.
    pub fn redirect_url(&self) -> &str {
        &self.url
    }

    /// Check immediately before redirecting. Only the provider can determine
    /// whether a PAR reference actually reached it in time.
    pub fn try_redirect_url(&self) -> Result<&str, OidcRequestError> {
        if Instant::now() >= self.delivery_deadline {
            return Err(InvalidRequest);
        }
        Ok(self.redirect_url())
    }

    /// Login state and nonce each use 32 independent random bytes encoded as
    /// 43 unpadded base64url characters. Bind the browser separately.
    pub fn state(&self) -> &str {
        &self.transaction.state
    }

    /// Deliver before the PAR reference expires or the callback window ends,
    /// whichever comes first. Direct authorization uses the callback deadline.
    pub fn delivery_deadline(&self) -> Instant {
        self.delivery_deadline
    }

    /// Accept the browser-bound callback before this five-minute deadline,
    /// measured from authorization start. Keep any shorter local limits.
    pub fn callback_deadline(&self) -> Instant {
        self.transaction.deadline
    }

    /// Conservative alias for [`Self::delivery_deadline`]. Use
    /// [`Self::callback_deadline`] for the pending transaction after handoff.
    pub fn expires_at(&self) -> Instant {
        self.delivery_deadline()
    }

    pub fn into_transaction(self) -> OidcTransaction {
        self.transaction
    }
}

impl OidcLogin {
    /// Verified identity and mapped attributes, without a local tenant.
    pub fn principal(&self) -> &Principal {
        &self.claims.principal
    }

    pub fn claims(&self) -> &OidcClaims {
        &self.claims
    }

    /// Whether this login holds a grant for explicit renewal.
    pub fn can_refresh(&self) -> bool {
        self.credentials.refresh.is_some()
    }

    /// Suggested renewal time based on the access token lifetime, independent
    /// of the ID token expiry and the application's local session deadline.
    pub fn refresh_due_at(&self) -> Option<Instant> {
        self.credentials.refresh.as_ref().map(|grant| grant.due)
    }

    /// Consume this login and renew through its original provider registration.
    /// Atomically take the login from the live session before awaiting. Failure
    /// or cancellation retires the grant, so require a new login. Before storing
    /// the result, recheck the session and provider generation, local deadline,
    /// identity binding and current account admission. Recheck authorization
    /// separately, including when the configured claim policy retains snapshots.
    pub async fn refresh(mut self) -> Result<Self, OidcRequestError> {
        let provider = self
            .refresh_provider
            .as_ref()
            .ok_or(OidcRequestError::Forbidden)?;
        let grant = self
            .credentials
            .refresh
            .take()
            .ok_or(OidcRequestError::Forbidden)?;
        let renewed = provider.renew(grant, self.claims.clone()).await?;
        if let Some(expiry) = renewed.id_token_expires_at {
            self.expires_at = expiry;
            if let Some(logout) = &mut self.logout {
                logout.hint = renewed
                    .response
                    .id_token()
                    .expect("verified ID token")
                    .to_string();
            }
        }
        let outcome = provider.refresh_outcome(renewed)?;
        self.credentials = outcome.credentials;
        if let Some(claims) = outcome.claims {
            self.claims = claims;
        }
        Ok(self)
    }

    /// Consume this login even if a requested credential cannot be revoked.
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport {
        self.credentials
            .revoke(self.revocation.as_ref(), target)
            .await
    }

    pub fn identity(&self) -> &VerifiedIdentity {
        &self.identity
    }

    /// Expiry of the most recently verified ID token. A renewal without an
    /// ID token retains the previous expiry and logout hint. Claim snapshots
    /// follow the configured source and refresh policy independently.
    pub fn expires_at(&self) -> SystemTime {
        self.expires_at
    }
    pub fn into_logout(self) -> Option<OidcLogout> {
        self.logout
    }
}

impl OidcLogoutStart {
    pub fn redirect_url(&self) -> &str {
        &self.url
    }
    /// Separate opaque state from 32 fresh random bytes, encoded as 64 lowercase hex characters.
    pub fn state(&self) -> &str {
        &self.transaction.state
    }
    pub fn expires_at(&self) -> Instant {
        self.transaction.deadline
    }
    pub fn into_transaction(self) -> OidcLogoutTransaction {
        self.transaction
    }
}

fn check_endpoint(
    url: &Url,
    issuer: &Url,
    callback: &Url,
    policy: OidcEndpointPolicy,
) -> Result<(), OidcSetupError> {
    if !valid_url(url)
        || url.scheme() != "https"
        || url.host_str() == callback.host_str()
        || (policy == OidcEndpointPolicy::SameOrigin
            && (url.origin() != issuer.origin() || url.query().is_some()))
        || url.query_pairs().any(|(key, _)| {
            matches!(
                key.as_ref(),
                "client_id"
                    | "client_secret"
                    | "client_assertion"
                    | "client_assertion_type"
                    | "redirect_uri"
                    | "response_type"
                    | "response_mode"
                    | "state"
                    | "nonce"
                    | "scope"
                    | "prompt"
                    | "code_challenge"
                    | "code_challenge_method"
                    | "request_uri"
                    | "request"
                    | "id_token_hint"
                    | "post_logout_redirect_uri"
                    | "code"
                    | "grant_type"
                    | "refresh_token"
                    | "code_verifier"
            )
        })
    {
        return Err(InvalidProvider);
    }
    Ok(())
}

fn unavailable(status: StatusCode) -> bool {
    status.is_server_error()
        || matches!(
            status,
            StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT
        )
}

async fn send(
    http: NativeHttp,
    request: ::oauth2::HttpRequest,
) -> Result<::oauth2::HttpResponse, ClientError> {
    let response = http.send(request).await?;
    if unavailable(response.status()) {
        return Err(ClientError::Unavailable);
    }
    Ok(response)
}

async fn send_token(
    http: NativeHttp,
    request: ::oauth2::HttpRequest,
    refreshing: bool,
) -> Result<::oauth2::HttpResponse, ClientError> {
    let response = send(http, request).await?;
    if response.status() == StatusCode::OK {
        // Validate the returned list before OAuth deserialization can treat
        // an explicit null as omission. Only an absent replacement permits
        // retaining the prior refresh token.
        let fields = parse_claim_object(response.body())?;
        if fields.get("scope").is_some_and(|scope| {
            scope
                .as_str()
                .is_none_or(|value| !valid_scopes(value.split(' ')))
        }) || (refreshing
            && fields
                .get("refresh_token")
                .is_some_and(|token| !token.is_string()))
        {
            return Err(ClientError::InvalidResponse);
        }
    }
    Ok(response)
}

fn request_error(error: ClientError) -> OidcRequestError {
    match error {
        ClientError::Unavailable => Unavailable,
        _ => InvalidRequest,
    }
}

fn refresh_error(error: OidcRequestError) -> OidcRequestError {
    match error {
        Unavailable => Unavailable,
        _ => OidcRequestError::Forbidden,
    }
}

impl OidcProvider {
    /// Validate discovered endpoints before fetching keys or sending credentials.
    pub async fn discover(
        config: OidcProviderConfig,
        secrets: &dyn SecretProvider,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_options(config, secrets, OidcOptions::default()).await
    }

    pub async fn discover_with_options(
        config: OidcProviderConfig,
        secrets: &dyn SecretProvider,
        options: OidcOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_claim_mapping(config, secrets, options, OidcClaimMapping::default())
            .await
    }

    /// Configure the single verified source and claim names before discovery.
    pub async fn discover_with_claim_mapping(
        config: OidcProviderConfig,
        secrets: &dyn SecretProvider,
        options: OidcOptions,
        mapping: OidcClaimMapping,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_claim_options(config, secrets, options, mapping.into()).await
    }

    /// Select a verified source, claim selectors and observation policy before discovery.
    pub async fn discover_with_claim_options(
        config: OidcProviderConfig,
        secrets: &dyn SecretProvider,
        options: OidcOptions,
        claim_options: OidcClaimOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::discover_with_trust(
            config,
            secrets,
            options,
            claim_options,
            ProviderTrust::Default,
        )
        .await
    }

    /// Select provider TLS trust for discovery and all subsequent operations.
    pub async fn discover_with_trust(
        config: OidcProviderConfig,
        secrets: &dyn SecretProvider,
        options: OidcOptions,
        claim_options: OidcClaimOptions,
        trust: ProviderTrust,
    ) -> Result<Self, OidcSetupError> {
        config.validate()?;
        claim_options.validate(&options, config.refresh_enabled)?;
        let options = options.normalize(config.refresh_enabled)?;
        let secret = tokio::time::timeout(MAP_TIMEOUT, secrets.get(&config.client_secret_ref))
            .await
            .map_err(|_| OidcSetupError::SecretUnavailable)?
            .map_err(|_| OidcSetupError::SecretUnavailable)?
            .filter(|s| !s.expose_secret().is_empty())
            .ok_or(OidcSetupError::SecretUnavailable)?;
        let http = NativeHttp::new(config.provider_ca_pem.as_deref(), trust)
            .map_err(|_| InvalidConfiguration)?;
        let registration = Registration::confidential(
            config,
            ClientSecret::new(secret.expose_secret().to_owned()),
            options,
            claim_options,
        )?;
        Self::discover_registration(registration, http).await
    }

    pub(super) async fn discover_registration(
        registration: Registration,
        http: NativeHttp,
    ) -> Result<Self, OidcSetupError> {
        let url = registration
            .issuer
            .join(".well-known/openid-configuration")
            .map_err(|_| InvalidConfiguration)?;
        let request = ::oauth2::http::Request::get(url.as_str())
            .header(header::ACCEPT, "application/json")
            .body(Vec::new())
            .map_err(|_| InvalidConfiguration)?;
        let response = send(http.clone(), request).await.map_err(|e| match e {
            ClientError::Unavailable => OidcSetupError::ProviderUnavailable,
            _ => InvalidProvider,
        })?;
        if response.status() != StatusCode::OK || !json_response(&response) {
            return Err(InvalidProvider);
        }
        let provider = Self::from_metadata(registration, http, response.body())?;
        provider.keys().await?;
        Ok(provider)
    }

    pub(super) fn from_metadata(
        config: Registration,
        http: NativeHttp,
        body: &[u8],
    ) -> Result<Self, OidcSetupError> {
        let issuer = config.issuer;
        let redirect = config.redirect;
        let metadata: CoreProviderMetadata =
            serde_json::from_slice(body).map_err(|_| InvalidProvider)?;
        let extra: Extensions = serde_json::from_slice(body).map_err(|_| InvalidProvider)?;
        if issuer.as_str() != metadata.issuer().as_str()
            || !metadata
                .response_types_supported()
                .iter()
                .any(|r| r.as_slice() == [CoreResponseType::Code])
            || !metadata
                .id_token_signing_alg_values_supported()
                .contains(&SUPPORTED_ALG)
            || metadata.response_modes_supported().is_some_and(|modes| {
                !modes
                    .iter()
                    .any(|m| m.as_ref() == config.response_mode.as_str())
            })
            || ((config.require_par || extra.require_pushed_authorization_requests)
                && extra.pushed_authorization_request_endpoint.is_none())
        {
            return Err(InvalidProvider);
        }
        let check =
            |url: &Url| check_endpoint(url, issuer.url(), redirect.url(), config.endpoint_policy);
        let endpoint = |raw: String| {
            let url = Url::parse(&raw).map_err(|_| InvalidProvider)?;
            check(&url)?;
            Ok::<_, OidcSetupError>(url)
        };
        let authorization = metadata.authorization_endpoint().url();
        check(authorization)?;
        check(metadata.token_endpoint().ok_or(InvalidProvider)?.url())?;
        check(metadata.jwks_uri().url())?;
        let par = extra
            .pushed_authorization_request_endpoint
            .map(endpoint)
            .transpose()?;
        let logout = match (extra.end_session_endpoint, config.post_logout_redirect_uri) {
            (Some(url), Some(redirect)) => {
                let endpoint = endpoint(url)?;
                Some(LogoutEndpoint {
                    origin: endpoint.origin().ascii_serialization(),
                    endpoint,
                    redirect,
                })
            }
            _ => None,
        };
        let methods = metadata
            .token_endpoint_auth_methods_supported()
            .map(|methods| {
                methods
                    .iter()
                    .map(|m| m.as_ref().to_owned())
                    .collect::<Vec<_>>()
            });
        let (auth, secret) = match config.credentials {
            Some((method, secret)) => (
                select_client_auth(method, methods.as_deref()).map_err(|_| InvalidProvider)?,
                Some(secret),
            ),
            None if methods
                .as_ref()
                .is_some_and(|m| m.iter().any(|name| name == "none")) =>
            {
                (::oauth2::AuthType::RequestBody, None)
            }
            None => return Err(InvalidProvider),
        };
        if config.options.user_info {
            let url = metadata.userinfo_endpoint().ok_or(InvalidProvider)?.url();
            check(url)?;
            if url.query().is_some() {
                return Err(InvalidProvider);
            }
        }
        let id = ClientId::new(config.client_id);
        let revocation = if config.options.revocation_enabled {
            #[derive(Deserialize)]
            struct RevocationMetadata {
                revocation_endpoint: String,
                #[serde(default, deserialize_with = "present")]
                revocation_endpoint_auth_methods_supported: Option<Vec<String>>,
            }
            let selected: RevocationMetadata =
                serde_json::from_slice(body).map_err(|_| InvalidProvider)?;
            let method = match (&secret, &auth) {
                (None, _) => "none",
                (Some(_), ::oauth2::AuthType::BasicAuth) => "client_secret_basic",
                (Some(_), ::oauth2::AuthType::RequestBody) => "client_secret_post",
                _ => return Err(InvalidProvider),
            };
            if selected
                .revocation_endpoint_auth_methods_supported
                .is_some_and(|methods| !methods.iter().any(|m| m == method))
            {
                return Err(InvalidProvider);
            }
            Some(
                RevocationClient::new(
                    http.clone(),
                    endpoint(selected.revocation_endpoint)?,
                    id.clone(),
                    secret.clone(),
                    auth.clone(),
                )
                .map_err(|_| InvalidProvider)?,
            )
        } else {
            None
        };
        let par = par.map(|url| (url, secret.clone()));
        let authorization_origin = authorization.origin().ascii_serialization();
        let jwks = metadata.jwks_uri().clone();
        let client = CoreClient::from_provider_metadata(metadata, id, secret)
            .set_auth_type(auth)
            .set_redirect_uri(redirect);
        Ok(Self(Arc::new(Provider {
            client,
            scopes: config.options.scopes,
            user_info: config.options.user_info,
            claim_mapping: config.mapping,
            revocation,
            issuer,
            jwks,
            http,
            authorization_origin,
            response_mode: config.response_mode,
            require_iss: extra.authorization_response_iss_parameter_supported,
            refresh_enabled: config.refresh_enabled,
            par,
            logout,
        })))
    }

    async fn keys(&self) -> Result<CoreJsonWebKeySet, OidcSetupError> {
        let keys = CoreJsonWebKeySet::fetch_async(&self.0.jwks, &self.0.http)
            .await
            .map_err(|e| match e {
                openidconnect::DiscoveryError::Request(ClientError::InvalidResponse) => {
                    InvalidProvider
                }
                _ => discovery_error(e),
            })?;
        if keys.keys().is_empty() {
            return Err(InvalidProvider);
        }
        Ok(keys)
    }

    pub(super) fn callback_path(&self) -> &str {
        self.0
            .client
            .redirect_uri()
            .expect("configured redirect")
            .url()
            .path()
    }
    pub fn response_mode(&self) -> OidcResponseMode {
        self.0.response_mode
    }
    pub fn authorization_origin(&self) -> &str {
        &self.0.authorization_origin
    }
    pub fn logout_origin(&self) -> Option<&str> {
        self.0.logout.as_ref().map(|e| e.origin.as_str())
    }

    /// Keep the owned transaction server-side until a browser-bound callback arrives.
    pub async fn begin(&self) -> Result<OidcStart, OidcRequestError> {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let request = self
            .0
            .client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                || CsrfToken::new_random_len(32),
                || Nonce::new_random_len(32),
            )
            .set_pkce_challenge(challenge)
            .add_extra_param("response_mode", self.response_mode().as_str());
        let request = request.add_scopes(self.0.scopes.iter().cloned().map(Scope::new));
        let request = if self.0.refresh_enabled {
            request.add_prompt(CoreAuthPrompt::Consent)
        } else {
            request
        };
        let (mut url, state, nonce) = request.url();
        let started = Instant::now();
        let deadline = started + PENDING_TTL;
        let mut delivery_deadline = deadline;
        if let Some((endpoint, secret)) = &self.0.par {
            let authorization = self.0.client.auth_uri().url();
            // Static authorization endpoint parameters stay on that endpoint.
            let fields: Vec<_> = url
                .query_pairs()
                .into_owned()
                .skip(authorization.query_pairs().count())
                .filter(|(k, _)| k != "client_id")
                .collect();
            let client_id = self.0.client.client_id().as_str();
            let request = par_form(
                endpoint,
                client_id,
                secret
                    .as_ref()
                    .map(|s| (self.0.client.auth_type(), s.secret().as_str())),
                &fields,
            )
            .map_err(request_error)?;
            let response = send(self.0.http.clone(), request)
                .await
                .map_err(request_error)?;
            if response.status() != StatusCode::CREATED || !json_response(&response) {
                return Err(InvalidRequest);
            }
            #[derive(Deserialize)]
            struct Pushed {
                request_uri: String,
                expires_in: u64,
            }
            let pushed: Pushed =
                serde_json::from_slice(response.body()).map_err(|_| InvalidRequest)?;
            if !valid(&pushed.request_uri, 4096)
                || pushed.request_uri.chars().any(char::is_whitespace)
                || Url::parse(&pushed.request_uri).is_err()
            {
                return Err(InvalidRequest);
            }
            delivery_deadline = deadline.min(
                started
                    .checked_add(Duration::from_secs(pushed.expires_in))
                    .ok_or(InvalidRequest)?,
            );
            url = authorization.clone();
            url.query_pairs_mut()
                .append_pair("client_id", client_id)
                .append_pair("request_uri", &pushed.request_uri);
        }
        let start = OidcStart {
            url: url.into(),
            delivery_deadline,
            transaction: OidcTransaction {
                owner: self.0.clone(),
                state: state.secret().clone(),
                nonce,
                verifier,
                deadline,
            },
        };
        start.try_redirect_url()?;
        Ok(start)
    }

    /// Consume the transaction, validate the response issuer and verify the exchanged ID token.
    pub async fn finish(
        &self,
        transaction: OidcTransaction,
        response: OidcCallback,
    ) -> Result<OidcLogin, OidcRequestError> {
        let CodeExchange {
            response,
            verified,
            claims,
            expires_at,
            started,
            nonce,
        } = self.exchange_code(transaction, response).await?;
        let identity = verified.identity.clone();
        let refresh = if self.0.refresh_enabled {
            Some(RefreshGrant::initial(&response, verified, nonce, started)?)
        } else {
            None
        };
        let logout = self.0.logout.as_ref().map(|_| OidcLogout {
            owner: self.0.clone(),
            hint: response.id_token().expect("verified ID token").to_string(),
        });
        Ok(OidcLogin {
            identity,
            claims,
            credentials: Credentials {
                refresh,
                access: self.revocable_access(&response)?,
            },
            refresh_provider: self.0.refresh_enabled.then(|| self.clone()),
            revocation: self.0.revocation.clone(),
            expires_at,
            logout,
        })
    }

    pub(super) fn matches_callback(
        &self,
        transaction: &OidcTransaction,
        response: &OidcCallback,
    ) -> bool {
        Arc::ptr_eq(&self.0, &transaction.owner)
            && transaction.deadline > Instant::now()
            && bool::from(
                transaction
                    .state
                    .as_bytes()
                    .ct_eq(response.state.as_bytes()),
            )
            && (!self.0.require_iss || response.iss.is_some())
            && response
                .iss
                .as_deref()
                .is_none_or(|iss| iss == self.0.issuer.as_str())
    }

    pub(super) async fn exchange_code(
        &self,
        transaction: OidcTransaction,
        response: OidcCallback,
    ) -> Result<CodeExchange, OidcRequestError> {
        if !self.matches_callback(&transaction, &response) || response.error.is_some() {
            return Err(InvalidRequest);
        }
        let code = AuthorizationCode::new(
            response
                .code
                .filter(|c| valid(c, 4096))
                .ok_or(InvalidRequest)?,
        );
        let started = Instant::now();
        let response = self
            .0
            .client
            .exchange_code(code.clone())
            .map_err(|_| OidcRequestError::Misconfigured)?
            .set_pkce_verifier(transaction.verifier)
            .request_async(&{
                let http = self.0.http.clone();
                move |request| send_token(http.clone(), request, false)
            })
            .await
            .map_err(|e| match e {
                openidconnect::RequestTokenError::Request(e) => request_error(e),
                _ => InvalidRequest,
            })?;
        let (verified, expires_at, id_token) = self
            .verify_response(&response, &transaction.nonce, Some(&code))
            .await?;
        let user_info = if self.0.user_info {
            Some(
                self.user_info(&response, verified.identity.subject())
                    .await?,
            )
        } else {
            None
        };
        Ok(CodeExchange {
            claims: self.map_claims(&verified.identity, id_token, user_info)?,
            response,
            verified,
            expires_at,
            started,
            nonce: transaction.nonce,
        })
    }

    fn map_claims(
        &self,
        identity: &VerifiedIdentity,
        id_token: VerifiedClaims,
        user_info: Option<VerifiedClaims>,
    ) -> Result<OidcClaims, OidcRequestError> {
        let mapping = &self.0.claim_mapping;
        let source = match mapping.source {
            OidcClaimSource::IdToken => &id_token,
            OidcClaimSource::UserInfo => user_info.as_ref().ok_or(InvalidRequest)?,
        };
        let principal = identity
            .principal(None)
            .and_then(|principal| mapping.mapping.apply(principal, source))
            .map_err(|_| InvalidRequest)?;
        Ok(OidcClaims {
            principal: Arc::new(principal),
            id_token,
            user_info,
        })
    }

    async fn user_info(
        &self,
        response: &CoreTokenResponse,
        subject: &str,
    ) -> Result<VerifiedClaims, OidcRequestError> {
        let object = Arc::new(OnceLock::new());
        let http = |request| {
            let object = object.clone();
            let http = self.0.http.clone();
            async move {
                let mut response = send(http, request).await?;
                if response.status() != StatusCode::OK || !user_info_json(response.headers()) {
                    return Err(ClientError::InvalidResponse);
                }
                // The library compares the exact prefix before a semicolon,
                // including optional whitespace. Pass the validated media type.
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                );
                let claims = parse_claim_object(response.body())?;
                object
                    .set(claims)
                    .map_err(|_| ClientError::InvalidResponse)?;
                Ok(response)
            }
        };
        let checked: CoreUserInfoClaims = self
            .0
            .client
            .user_info(
                bearer_token(response)?.clone(),
                Some(SubjectIdentifier::new(subject.into())),
            )
            .map_err(|_| OidcRequestError::Misconfigured)?
            .request_async(&http)
            .await
            .map_err(|error| match error {
                UserInfoError::Request(error) => request_error(error),
                _ => InvalidRequest,
            })?;
        if checked.subject().as_str() != subject {
            return Err(InvalidRequest);
        }
        VerifiedClaims::from_verified_object(
            ClaimSource::OidcUserInfo,
            Arc::into_inner(object)
                .and_then(OnceLock::into_inner)
                .ok_or(InvalidRequest)?,
        )
        .map_err(request_error)
    }

    pub(super) fn revocation(&self) -> Option<&RevocationClient> {
        self.0.revocation.as_ref()
    }

    fn revocable_access(
        &self,
        response: &CoreTokenResponse,
    ) -> Result<Option<AccessToken>, OidcRequestError> {
        self.revocation()
            .map(|_| bearer_token(response).cloned())
            .transpose()
    }

    /// Retire local authority before redirecting. Never log the resulting URL.
    pub fn begin_logout(&self, logout: OidcLogout) -> Result<OidcLogoutStart, OidcRequestError> {
        if !Arc::ptr_eq(&self.0, &logout.owner) {
            return Err(InvalidRequest);
        }
        let config = self.0.logout.as_ref().ok_or(InvalidRequest)?;
        let mut bytes = [0_u8; 32];
        getrandom::getrandom(&mut bytes).map_err(|_| Unavailable)?;
        let mut state = String::with_capacity(64);
        for byte in bytes {
            write!(state, "{byte:02x}").expect("writing to a String cannot fail");
        }
        let mut url = config.endpoint.clone();
        url.query_pairs_mut()
            .append_pair("client_id", self.0.client.client_id().as_str())
            .append_pair("id_token_hint", &logout.hint)
            .append_pair("post_logout_redirect_uri", &config.redirect)
            .append_pair("state", &state);
        Ok(OidcLogoutStart {
            url: url.into(),
            transaction: OidcLogoutTransaction {
                state,
                owner: self.0.clone(),
                deadline: Instant::now() + PENDING_TTL,
            },
        })
    }

    pub fn finish_logout(
        &self,
        transaction: OidcLogoutTransaction,
        state: &str,
    ) -> Result<(), OidcRequestError> {
        if !Arc::ptr_eq(&self.0, &transaction.owner)
            || transaction.deadline <= Instant::now()
            || !bool::from(transaction.state.as_bytes().ct_eq(state.as_bytes()))
        {
            return Err(InvalidRequest);
        }
        Ok(())
    }
    pub(super) fn updates_claims_on_refresh(&self) -> bool {
        self.0.claim_mapping.refresh == OidcClaimRefreshPolicy::OnRefresh
    }

    pub(super) async fn exchange_refresh(
        &self,
        grant: RefreshGrant,
        previous: OidcClaims,
    ) -> Result<RefreshOutcome, OidcRequestError> {
        let renewed = self.renew(grant, previous).await?;
        self.refresh_outcome(renewed)
    }

    fn refresh_outcome(
        &self,
        renewed: RenewedExchange,
    ) -> Result<RefreshOutcome, OidcRequestError> {
        Ok(RefreshOutcome {
            credentials: Credentials {
                refresh: Some(renewed.grant),
                access: self
                    .revocable_access(&renewed.response)
                    .map_err(|_| OidcRequestError::Forbidden)?,
            },
            claims: renewed.claims,
        })
    }

    pub(super) async fn renew(
        &self,
        grant: RefreshGrant,
        previous: OidcClaims,
    ) -> Result<RenewedExchange, OidcRequestError> {
        let started = Instant::now();
        let started_seconds = unix_seconds()?;
        let response = self
            .0
            .client
            .exchange_refresh_token(&grant.token)
            .map_err(|_| OidcRequestError::Misconfigured)?
            .request_async(&{
                let http = self.0.http.clone();
                move |request| send_token(http.clone(), request, true)
            })
            .await
            .map_err(|error| match error {
                openidconnect::RequestTokenError::Request(ClientError::Unavailable) => {
                    OidcRequestError::Unavailable
                }
                _ => OidcRequestError::Forbidden,
            })?;
        let (grant, id_token) = self
            .validate_refresh_response(grant, &response, started, started_seconds)
            .await?;
        let id_token_expires_at = id_token.as_ref().map(|(_, expiry)| *expiry);
        let claims = if self.updates_claims_on_refresh() {
            let identity = &grant.original.identity;
            // Only the selected source changes, even if a new ID token also
            // accompanied the access token used for UserInfo.
            let (id_token, user_info) = match self.0.claim_mapping.source {
                OidcClaimSource::IdToken => (
                    id_token.ok_or(OidcRequestError::Forbidden)?.0,
                    previous.user_info,
                ),
                OidcClaimSource::UserInfo => {
                    let fresh = self
                        .user_info(&response, identity.subject())
                        .await
                        .map_err(refresh_error)?;
                    (previous.id_token, Some(fresh))
                }
            };
            Some(
                self.map_claims(identity, id_token, user_info)
                    .map_err(refresh_error)?,
            )
        } else {
            None
        };
        Ok(RenewedExchange {
            grant,
            response,
            started,
            id_token_expires_at,
            claims,
        })
    }

    pub(super) async fn validate_refresh_response(
        &self,
        grant: RefreshGrant,
        response: &CoreTokenResponse,
        started: Instant,
        started_seconds: i64,
    ) -> Result<(RefreshGrant, Option<(VerifiedClaims, SystemTime)>), OidcRequestError> {
        let id_token = if response.id_token().is_some() {
            let (refreshed, expires_at, claims) = self
                .verify_response(
                    response,
                    |nonce: Option<&Nonce>| grant.verify_nonce(nonce),
                    None,
                )
                .await
                .map_err(refresh_error)?;
            grant
                .original
                .verify_refresh(&refreshed, started_seconds, unix_seconds()?)?;
            Some((claims, expires_at))
        } else {
            None
        };
        let grant = grant
            .replace_from_response(response, started)
            .map_err(refresh_error)?;
        Ok((grant, id_token))
    }

    pub(super) async fn verify_response(
        &self,
        response: &CoreTokenResponse,
        nonce: impl NonceVerifier,
        code: Option<&AuthorizationCode>,
    ) -> Result<(VerifiedToken, SystemTime, VerifiedClaims), OidcRequestError> {
        let token = response.id_token().ok_or(InvalidRequest)?;
        if token.signing_alg().map_err(|_| InvalidRequest)? != &SUPPORTED_ALG {
            return Err(InvalidRequest);
        }
        let keys = self.keys().await.map_err(|err| match err {
            OidcSetupError::ProviderUnavailable => Unavailable,
            _ => InvalidRequest,
        })?;
        let verifier = CoreIdTokenVerifier::new_public_client(
            self.0.client.client_id().clone(),
            self.0.issuer.clone(),
            keys,
        )
        .set_allowed_algs([SUPPORTED_ALG]);
        let claims = token.claims(&verifier, nonce).map_err(|_| InvalidRequest)?;
        let key = token.signing_key(&verifier).map_err(|_| InvalidRequest)?;
        if let Some(expected) = claims.access_token_hash() {
            let actual = AccessTokenHash::from_token(response.access_token(), &SUPPORTED_ALG, key)
                .map_err(|_| InvalidRequest)?;
            if actual != *expected {
                return Err(InvalidRequest);
            }
        }
        if claims
            .authorized_party()
            .is_some_and(|party| party != self.0.client.client_id())
        {
            return Err(InvalidRequest);
        }
        let compact = token.to_string();
        let payload = BASE64_URL_SAFE_NO_PAD
            .decode(compact.split('.').nth(1).ok_or(InvalidRequest)?)
            .map_err(|_| InvalidRequest)?;
        let object = parse_claim_object(&payload).map_err(request_error)?;
        if let Some(code) = code {
            // Read extension claims only from the already authenticated compact token.
            #[derive(Deserialize)]
            struct Dates {
                #[serde(default, deserialize_with = "present")]
                nbf: Option<i64>,
                #[serde(default, deserialize_with = "present")]
                c_hash: Option<String>,
            }
            let extra: Dates = serde_json::from_slice(&payload).map_err(|_| InvalidRequest)?;
            let now = SystemTime::now();
            if SystemTime::from(claims.issue_time()) > now
                || claims.issue_time() >= claims.expiration()
                || extra
                    .nbf
                    .is_some_and(|seconds| numeric_date(seconds).is_none_or(|date| date > now))
            {
                return Err(InvalidRequest);
            }
            if let Some(expected) = extra.c_hash {
                let actual = AuthorizationCodeHash::from_code(code, &SUPPORTED_ALG, key)
                    .map_err(|_| InvalidRequest)?;
                if expected != actual.as_str() {
                    return Err(InvalidRequest);
                }
            }
        }
        let identity = VerifiedIdentity {
            issuer: claims.issuer().as_str().to_owned(),
            subject: claims.subject().as_str().to_owned(),
        };
        if identity.issuer != self.0.issuer.as_str() || identity.principal(None).is_err() {
            return Err(InvalidRequest);
        }
        let mut audiences: Vec<_> = claims
            .audiences()
            .iter()
            .map(|aud| aud.as_str().to_owned())
            .collect();
        audiences.sort();
        Ok((
            VerifiedToken {
                identity,
                audiences,
                authorized_party: claims
                    .authorized_party()
                    .map(|party| party.as_str().to_owned()),
                auth_time: claims
                    .auth_time()
                    .map(|time| (time.timestamp(), time.timestamp_subsec_nanos())),
                issued_at: claims.issue_time().timestamp(),
            },
            claims.expiration().into(),
            VerifiedClaims::from_verified_object(ClaimSource::OidcIdToken, object)
                .map_err(request_error)?,
        ))
    }
}

fn json_response(response: &::oauth2::HttpResponse) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| {
            s.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
}

fn numeric_date(seconds: i64) -> Option<SystemTime> {
    let delta = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(delta)
    } else {
        UNIX_EPOCH.checked_add(delta)
    }
}

// Require a single JSON media type. The library otherwise defaults missing
// Content-Type to JSON and also accepts signed JWT responses.
fn user_info_json(headers: &HeaderMap) -> bool {
    fn token(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^`|~_".contains(&byte)
    }
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    let Some(value) = values.next().and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let (media, mut params) = value.split_at(value.find(';').unwrap_or(value.len()));
    if values.next().is_some() || !media.trim().eq_ignore_ascii_case("application/json") {
        return false;
    }
    while !params.is_empty() {
        let Some(param) = params.strip_prefix(';') else {
            return false;
        };
        let Some((name, value)) = param.trim_start().split_once('=') else {
            return false;
        };
        if name.is_empty() || !name.bytes().all(token) {
            return false;
        }
        if let Some(quoted) = value.strip_prefix('"') {
            let mut bytes = quoted.bytes();
            loop {
                match bytes.next() {
                    Some(b'"') => break,
                    Some(b'\\') if bytes.next().is_none() => return false,
                    Some(_) => (),
                    None => return false,
                }
            }
            params = quoted[quoted.len() - bytes.len()..].trim_start();
        } else {
            let end = value.bytes().take_while(|b| token(*b)).count();
            if end == 0 {
                return false;
            }
            params = value[end..].trim_start();
        }
    }
    true
}
