//! OAuth 2.0 authorization code with S256 PKCE, independent of OIDC.
use super::*;
use crate::auth::oauth_callback::{CallbackFields, LoopbackListener, valid_callback_path};
use ::oauth2::{
    AuthUrl, AuthorizationCode, CsrfToken, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl,
    RefreshToken,
};
use std::{
    borrow::Cow,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};
use subtle::ConstantTimeEq;
use tokio::time::timeout_at;

const MAX_WINDOW: Duration = Duration::from_secs(300);

/// Explicit HTTPS provider registration. Public clients omit the secret reference.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorizationCodeConfig {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub revocation_endpoint: Option<String>,
    pub expected_issuer: Option<String>,
    pub client_id: String,
    pub client_secret_ref: Option<String>,
    #[serde(default)]
    pub client_auth: ClientAuthMethod,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub refresh_enabled: bool,
    pub provider_ca_pem: Option<String>,
}

/// Redacted outcomes of an authorization or renewal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorizationCodeError {
    AccessDenied,
    Expired,
    InvalidResponse,
    Unavailable,
    RefreshUnavailable,
}

use AuthorizationCodeError as Error;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AccessDenied => "authorization denied",
            Self::Expired => "authorization expired",
            Self::InvalidResponse => "invalid authorization response",
            Self::Unavailable => "authorization provider unavailable",
            Self::RefreshUnavailable => "no refresh credential available",
        })
    }
}
impl std::error::Error for Error {}

struct Registration {
    http: NativeHttp,
    client: BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>,
    revocation: Option<RevocationClient>,
    issuer: Option<String>,
    scopes: Vec<Scope>,
    refresh_enabled: bool,
}

impl Registration {
    fn new(
        config: AuthorizationCodeConfig,
        confidential: Option<(ClientId, ClientSecret, AuthType)>,
        trust: ProviderTrust,
    ) -> Result<Arc<Self>, OAuth2Error> {
        let authorization = endpoint(&config.authorization_endpoint)?;
        let token = endpoint(&config.token_endpoint)?;
        if let Some(issuer) = &config.expected_issuer {
            endpoint(issuer)?;
        }
        let scopes = normalize_scopes(&config.scopes).map_err(|_| InvalidConfiguration)?;
        let (id, secret, auth) = if let Some((id, secret, auth)) = confidential {
            (id, Some(secret), auth)
        } else {
            if config.client_secret_ref.is_some()
                || config.client_auth != ClientAuthMethod::Auto
                || !valid(&config.client_id, MAX_ID)
            {
                return Err(InvalidConfiguration);
            }
            (ClientId::new(config.client_id), None, AuthType::RequestBody)
        };
        let http = NativeHttp::new(config.provider_ca_pem.as_deref(), trust)
            .map_err(|_| InvalidConfiguration)?;
        let (client, revocation) = registered_client(
            &http,
            config.revocation_endpoint.as_deref(),
            id,
            secret,
            auth,
        )?;
        Ok(Arc::new(Self {
            http,
            client: client
                .set_auth_uri(AuthUrl::from_url(authorization))
                .set_token_uri(TokenUrl::from_url(token)),
            revocation,
            issuer: config.expected_issuer,
            scopes: scopes.into_iter().map(Scope::new).collect(),
            refresh_enabled: config.refresh_enabled,
        }))
    }
}

/// A fixed redirect registration. Clones share transaction ownership.
#[derive(Clone)]
pub struct AuthorizationCodeClient {
    registration: Arc<Registration>,
    redirect: RedirectUrl,
}

/// Keep this URL and transaction private to the initiating browser.
pub struct AuthorizationCodeStart {
    url: Url,
    transaction: AuthorizationCodeTransaction,
}

/// Single-use, native-only PKCE state. Store it with the initiating browser session.
pub struct AuthorizationCodeTransaction {
    owner: Arc<Registration>,
    state: CsrfToken,
    verifier: PkceCodeVerifier,
    expires_at: Instant,
}

/// Fields from one unambiguous response at the registered callback route.
pub struct AuthorizationCodeCallback {
    pub state: String,
    pub code: Option<String>,
    pub iss: Option<String>,
    pub error: Option<String>,
}

fn fixed_redirect(raw: String) -> Result<RedirectUrl, OAuth2Error> {
    // Check the original path before URL parsing can normalize dot segments.
    let (scheme, rest) = raw.split_once("://").ok_or(InvalidConfiguration)?;
    let (authority, path) = rest.split_once('/').ok_or(InvalidConfiguration)?;
    if !valid_callback_path(&format!("/{path}")) {
        return Err(InvalidConfiguration);
    }
    match scheme {
        "https" => {
            endpoint(&raw)?;
        }
        "http" => {
            let addr = authority
                .parse::<SocketAddr>()
                .map_err(|_| InvalidConfiguration)?;
            if addr.port() == 0
                || !matches!(
                    addr.ip(),
                    IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
                )
            {
                return Err(InvalidConfiguration);
            }
        }
        _ => return Err(InvalidConfiguration),
    }
    RedirectUrl::new(raw).map_err(|_| InvalidConfiguration)
}

impl AuthorizationCodeClient {
    /// Configure one exact HTTPS or IP-literal loopback redirect.
    pub async fn new(
        config: AuthorizationCodeConfig,
        redirect_uri: String,
        secrets: &dyn SecretProvider,
    ) -> Result<Self, OAuth2Error> {
        Self::new_with_trust(config, redirect_uri, secrets, ProviderTrust::Default).await
    }

    /// Select provider TLS trust for the fixed redirect registration.
    pub async fn new_with_trust(
        config: AuthorizationCodeConfig,
        redirect_uri: String,
        secrets: &dyn SecretProvider,
        trust: ProviderTrust,
    ) -> Result<Self, OAuth2Error> {
        let redirect = fixed_redirect(redirect_uri)?;
        let confidential = match &config.client_secret_ref {
            Some(reference) => Some(
                credentials(
                    config.client_id.clone(),
                    reference.clone(),
                    config.client_auth,
                    secrets,
                )
                .await?,
            ),
            None => None,
        };
        Ok(Self {
            registration: Registration::new(config, confidential, trust)?,
            redirect,
        })
    }

    pub fn begin(&self) -> Result<AuthorizationCodeStart, Error> {
        Ok(self.start(Instant::now() + MAX_WINDOW))
    }

    fn start(&self, expires_at: Instant) -> AuthorizationCodeStart {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state) = self
            .registration
            .client
            .authorize_url(CsrfToken::new_random)
            .set_redirect_uri(Cow::Borrowed(&self.redirect))
            .set_pkce_challenge(challenge)
            .add_scopes(self.registration.scopes.iter().cloned())
            .url();
        AuthorizationCodeStart {
            url,
            transaction: AuthorizationCodeTransaction {
                owner: self.registration.clone(),
                state,
                verifier,
                expires_at,
            },
        }
    }

    /// The application must check callback authority, method, path, unique fields
    /// and browser binding before consuming its stored transaction.
    pub async fn finish(
        &self,
        transaction: AuthorizationCodeTransaction,
        callback: AuthorizationCodeCallback,
    ) -> Result<AuthorizationCodeGrant, Error> {
        let deadline = transaction.expires_at;
        if Instant::now() >= deadline {
            return Err(Error::Expired);
        }
        if !Arc::ptr_eq(&self.registration, &transaction.owner)
            || !transaction.matches(&callback.state, callback.iss.as_deref())
        {
            return Err(Error::InvalidResponse);
        }
        let code = match (callback.code, callback.error) {
            (Some(code), None) if valid(&code, 4096) => code,
            (None, Some(error)) if valid(&error, 4096) => return Err(Error::AccessDenied),
            _ => return Err(Error::InvalidResponse),
        };
        let started = Instant::now();
        let request = self
            .registration
            .client
            .exchange_code(AuthorizationCode::new(code))
            .set_redirect_uri(Cow::Borrowed(&self.redirect))
            .set_pkce_verifier(transaction.verifier);
        let response = timeout_at(
            deadline.into(),
            request.request_async(&ProviderRequest(&self.registration.http, None)),
        )
        .await
        .map_err(|_| Error::Expired)?
        .map_err(response_error)?;
        let grant = AuthorizationCodeGrant::from_response(
            self.registration.clone(),
            response,
            started,
            None,
        )?;
        if Instant::now() >= deadline {
            return Err(Error::Expired);
        }
        Ok(grant)
    }
}

impl AuthorizationCodeTransaction {
    fn matches(&self, state: &str, issuer: Option<&str>) -> bool {
        self.owner.issuer.as_deref() == issuer
            && bool::from(self.state.secret().as_bytes().ct_eq(state.as_bytes()))
    }
}

impl AuthorizationCodeStart {
    pub fn authorization_url(&self) -> &str {
        self.url.as_str()
    }
    pub fn state(&self) -> &str {
        self.transaction.state.secret()
    }
    pub fn expires_at(&self) -> Instant {
        self.transaction.expires_at
    }
    pub fn into_transaction(self) -> AuthorizationCodeTransaction {
        self.transaction
    }
}

/// Public registration with a new ephemeral IP-literal loopback port per operation.
pub struct NativeCodeLoopbackClient {
    registration: Arc<Registration>,
    ip: IpAddr,
    path: String,
}

/// Drop this handle or its finish future to cancel and close the listener.
pub struct NativeCodeLoopbackPending {
    client: AuthorizationCodeClient,
    start: AuthorizationCodeStart,
    listener: LoopbackListener,
}

impl NativeCodeLoopbackClient {
    pub fn new(
        config: AuthorizationCodeConfig,
        callback_path: String,
        ipv6: bool,
    ) -> Result<Self, OAuth2Error> {
        Self::new_with_trust(config, callback_path, ipv6, ProviderTrust::Default)
    }

    /// Select provider TLS trust independently of the local HTTP callback.
    pub fn new_with_trust(
        config: AuthorizationCodeConfig,
        callback_path: String,
        ipv6: bool,
        trust: ProviderTrust,
    ) -> Result<Self, OAuth2Error> {
        if !valid_callback_path(&callback_path) {
            return Err(InvalidConfiguration);
        }
        Ok(Self {
            registration: Registration::new(config, None, trust)?,
            ip: if ipv6 {
                Ipv6Addr::LOCALHOST.into()
            } else {
                Ipv4Addr::LOCALHOST.into()
            },
            path: callback_path,
        })
    }

    /// Bound browser interaction and token exchange to at most five minutes.
    pub async fn begin(&self, timeout: Duration) -> Result<NativeCodeLoopbackPending, Error> {
        let deadline = Instant::now() + timeout.min(MAX_WINDOW);
        let listener = timeout_at(
            deadline.into(),
            LoopbackListener::bind(self.ip, &self.path, deadline),
        )
        .await
        .map_err(|_| Error::Expired)?
        .map_err(|_| listener_error(deadline))?;
        let client = AuthorizationCodeClient {
            registration: self.registration.clone(),
            redirect: RedirectUrl::new(listener.redirect_uri().to_owned())
                .map_err(|_| Error::InvalidResponse)?,
        };
        Ok(NativeCodeLoopbackPending {
            start: client.start(deadline),
            client,
            listener,
        })
    }
}

fn listener_error(deadline: Instant) -> Error {
    if Instant::now() >= deadline {
        Error::Expired
    } else {
        Error::Unavailable
    }
}

impl NativeCodeLoopbackPending {
    /// Open in the system browser without logging the URL or invoking a shell.
    pub fn authorization_url(&self) -> &str {
        self.start.authorization_url()
    }

    pub async fn finish(self) -> Result<AuthorizationCodeGrant, Error> {
        let transaction = self.start.into_transaction();
        let CallbackFields {
            state,
            code,
            iss,
            error,
        } = self
            .listener
            .receive(|fields| transaction.matches(&fields.state, fields.iss.as_deref()))
            .await
            .map_err(|_| listener_error(transaction.expires_at))?;
        self.client
            .finish(
                transaction,
                AuthorizationCodeCallback {
                    state,
                    code,
                    iss,
                    error,
                },
            )
            .await
    }
}

fn response_error(error: RequestTokenError<ClientError, BasicErrorResponse>) -> Error {
    match error {
        RequestTokenError::Request(ClientError::Unavailable) => Error::Unavailable,
        _ => Error::InvalidResponse,
    }
}

/// Native Bearer grant. Validate the access token separately for resource claims.
pub struct AuthorizationCodeGrant {
    registration: Arc<Registration>,
    access: Option<AccessToken>,
    expires_at: Instant,
    refresh: Option<RefreshToken>,
}

impl AuthorizationCodeGrant {
    fn from_response(
        registration: Arc<Registration>,
        response: BasicTokenResponse,
        started: Instant,
        previous: Option<RefreshToken>,
    ) -> Result<Self, Error> {
        let access = ServiceAccessToken::from_response(&response, started, None)
            .map_err(|_| Error::InvalidResponse)?;
        let refresh = if registration.refresh_enabled {
            if response
                .refresh_token()
                .is_some_and(|token| !valid(token.secret(), MAX_TOKEN))
            {
                return Err(Error::InvalidResponse);
            }
            response.refresh_token().cloned().or(previous)
        } else {
            None
        };
        Ok(Self {
            registration,
            access: Some(access.token),
            expires_at: access.expires_at,
            refresh,
        })
    }

    pub fn access_token(&self) -> Option<&str> {
        self.access
            .as_ref()
            .filter(|_| Instant::now() < self.expires_at)
            .map(|token| token.secret().as_str())
    }
    pub fn access_token_expires_at(&self) -> Instant {
        self.expires_at
    }
    pub fn can_refresh(&self) -> bool {
        self.refresh.is_some()
    }

    /// Retire both credentials before sending. Only a valid response restores them.
    pub async fn refresh(&mut self) -> Result<(), Error> {
        let previous = self.refresh.take().ok_or(Error::RefreshUnavailable)?;
        self.access = None;
        let started = Instant::now();
        let response = self
            .registration
            .client
            .exchange_refresh_token(&previous)
            .request_async(&ProviderRequest(&self.registration.http, None))
            .await
            .map_err(response_error)?;
        *self = Self::from_response(self.registration.clone(), response, started, Some(previous))?;
        Ok(())
    }

    /// Consume the grant, even if revocation fails or only one token was selected.
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport {
        revoke_credentials(
            self.registration.revocation.as_ref(),
            target,
            self.access,
            self.refresh,
        )
        .await
    }
}
