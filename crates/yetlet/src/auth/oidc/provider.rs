//! Provider protocol only. Browser binding, local sessions and account mapping belong to the caller.
use super::*;
use OidcRequestError::{InvalidRequest, Unavailable};
use OidcSetupError::{InvalidConfiguration, InvalidProvider};
use base64::prelude::*;
use openidconnect::{
    AuthorizationCodeHash, JsonWebKeySetUrl,
    core::{CoreIdTokenVerifier, CoreJsonWebKeySet, CoreResponseType},
};
use reqwest::Url;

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
}

impl Registration {
    pub(super) fn confidential(
        config: OidcProviderConfig,
        secret: ClientSecret,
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
        })
    }

    pub(super) fn public(
        config: &NativeLoopbackConfig,
        issuer: IssuerUrl,
        redirect: RedirectUrl,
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
        }
    }
}

pub(super) struct CodeExchange {
    pub(super) response: CoreTokenResponse,
    pub(super) verified: VerifiedToken,
    pub(super) expires_at: SystemTime,
    pub(super) started: Instant,
    pub(super) nonce: Nonce,
}

struct Provider {
    client: Client,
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

pub struct OidcLogin {
    pub(super) identity: VerifiedIdentity,
    pub(super) refresh: Option<RefreshSession>,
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
    pub fn redirect_url(&self) -> &str {
        &self.url
    }
    pub fn state(&self) -> &str {
        &self.transaction.state
    }
    pub fn expires_at(&self) -> Instant {
        self.transaction.deadline
    }
    pub fn into_transaction(self) -> OidcTransaction {
        self.transaction
    }
}

impl OidcLogin {
    pub fn identity(&self) -> &VerifiedIdentity {
        &self.identity
    }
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

fn request_error(error: ClientError) -> OidcRequestError {
    match error {
        ClientError::Unavailable => Unavailable,
        _ => InvalidRequest,
    }
}

impl OidcProvider {
    /// Validate discovered endpoints before fetching keys or sending credentials.
    pub async fn discover(
        config: OidcProviderConfig,
        secrets: &dyn SecretProvider,
    ) -> Result<Self, OidcSetupError> {
        config.validate()?;
        let secret = tokio::time::timeout(MAP_TIMEOUT, secrets.get(&config.client_secret_ref))
            .await
            .map_err(|_| OidcSetupError::SecretUnavailable)?
            .map_err(|_| OidcSetupError::SecretUnavailable)?
            .filter(|s| !s.expose_secret().is_empty())
            .ok_or(OidcSetupError::SecretUnavailable)?;
        let http =
            NativeHttp::new(config.provider_ca_pem.as_deref()).map_err(|_| InvalidConfiguration)?;
        let registration = Registration::confidential(
            config,
            ClientSecret::new(secret.expose_secret().to_owned()),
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
        let par = par.map(|url| (url, secret.clone()));
        let authorization_origin = authorization.origin().ascii_serialization();
        let jwks = metadata.jwks_uri().clone();
        let client =
            CoreClient::from_provider_metadata(metadata, ClientId::new(config.client_id), secret)
                .set_auth_type(auth)
                .set_redirect_uri(redirect);
        Ok(Self(Arc::new(Provider {
            client,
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
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .set_pkce_challenge(challenge)
            .add_extra_param("response_mode", self.response_mode().as_str());
        let request = if self.0.refresh_enabled {
            request
                .add_scope(Scope::new("offline_access".into()))
                .add_prompt(CoreAuthPrompt::Consent)
        } else {
            request
        };
        let (mut url, state, nonce) = request.url();
        let started = Instant::now();
        let mut deadline = started + PENDING_TTL;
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
            deadline = deadline.min(
                started
                    .checked_add(Duration::from_secs(pushed.expires_in))
                    .ok_or(InvalidRequest)?,
            );
            if Instant::now() >= deadline {
                return Err(InvalidRequest);
            }
            url = authorization.clone();
            url.query_pairs_mut()
                .append_pair("client_id", client_id)
                .append_pair("request_uri", &pushed.request_uri);
        }
        Ok(OidcStart {
            url: url.into(),
            transaction: OidcTransaction {
                owner: self.0.clone(),
                state: state.secret().clone(),
                nonce,
                verifier,
                deadline,
            },
        })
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
            expires_at,
            started,
            nonce,
        } = self.exchange_code(transaction, response).await?;
        let identity = verified.identity.clone();
        let refresh = if self.0.refresh_enabled {
            let grant = RefreshGrant::initial(&response, verified, nonce, started)?;
            Some(Arc::new(AsyncMutex::new(Some(grant))))
        } else {
            None
        };
        let logout = self.0.logout.as_ref().map(|_| OidcLogout {
            owner: self.0.clone(),
            hint: response.id_token().expect("verified ID token").to_string(),
        });
        Ok(OidcLogin {
            identity,
            refresh,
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
                move |request| send(http.clone(), request)
            })
            .await
            .map_err(|e| match e {
                openidconnect::RequestTokenError::Request(e) => request_error(e),
                _ => InvalidRequest,
            })?;
        let (verified, expires_at) = self
            .verify_response(&response, &transaction.nonce, Some(&code))
            .await?;
        Ok(CodeExchange {
            response,
            verified,
            expires_at,
            started,
            nonce: transaction.nonce,
        })
    }

    /// Retire local authority before redirecting. Never log the resulting URL.
    pub fn begin_logout(&self, logout: OidcLogout) -> Result<OidcLogoutStart, OidcRequestError> {
        if !Arc::ptr_eq(&self.0, &logout.owner) {
            return Err(InvalidRequest);
        }
        let config = self.0.logout.as_ref().ok_or(InvalidRequest)?;
        let state = CsrfToken::new_random().secret().clone();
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
    pub(super) async fn exchange_refresh(
        &self,
        grant: RefreshGrant,
    ) -> Result<RefreshGrant, OidcRequestError> {
        self.renew(grant).await.map(|(grant, _, _)| grant)
    }

    pub(super) async fn renew(
        &self,
        grant: RefreshGrant,
    ) -> Result<(RefreshGrant, CoreTokenResponse, Instant), OidcRequestError> {
        let started = Instant::now();
        let started_seconds = unix_seconds()?;
        let response = self
            .0
            .client
            .exchange_refresh_token(&grant.token)
            .map_err(|_| OidcRequestError::Misconfigured)?
            .request_async(&{
                let http = self.0.http.clone();
                move |request| send(http.clone(), request)
            })
            .await
            .map_err(|error| match error {
                openidconnect::RequestTokenError::Request(ClientError::Unavailable) => {
                    OidcRequestError::Unavailable
                }
                _ => OidcRequestError::Forbidden,
            })?;
        let grant = self
            .validate_refresh_response(grant, &response, started, started_seconds)
            .await?;
        Ok((grant, response, started))
    }

    pub(super) async fn validate_refresh_response(
        &self,
        grant: RefreshGrant,
        response: &CoreTokenResponse,
        started: Instant,
        started_seconds: i64,
    ) -> Result<RefreshGrant, OidcRequestError> {
        if response.id_token().is_some() {
            let (refreshed, _) = self
                .verify_response(
                    response,
                    |nonce: Option<&Nonce>| grant.verify_nonce(nonce),
                    None,
                )
                .await
                .map_err(|err| {
                    if err == Unavailable {
                        err
                    } else {
                        OidcRequestError::Forbidden
                    }
                })?;
            grant
                .original
                .verify_refresh(&refreshed, started_seconds, unix_seconds()?)?;
        }
        grant
            .replace_from_response(response, started)
            .map_err(|_| OidcRequestError::Forbidden)
    }

    pub(super) async fn verify_response(
        &self,
        response: &CoreTokenResponse,
        nonce: impl NonceVerifier,
        code: Option<&AuthorizationCode>,
    ) -> Result<(VerifiedToken, SystemTime), OidcRequestError> {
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
        if let Some(code) = code {
            // Read extension claims only from the already authenticated compact token.
            #[derive(Deserialize)]
            struct Dates {
                #[serde(default, deserialize_with = "present")]
                nbf: Option<i64>,
                #[serde(default, deserialize_with = "present")]
                c_hash: Option<String>,
            }
            let compact = token.to_string();
            let payload = BASE64_URL_SAFE_NO_PAD
                .decode(compact.split('.').nth(1).ok_or(InvalidRequest)?)
                .map_err(|_| InvalidRequest)?;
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
