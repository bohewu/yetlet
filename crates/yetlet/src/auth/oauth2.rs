//! Native OAuth 2.0 service clients, device authorization and resource servers.
//!
//! Configure the provider endpoints explicitly. The application selects trusted
//! API destinations and authorizes each action using its own current policy.
use super::{
    Authenticated, Authentication, ClientAuthMethod, MAX_ISSUER_BYTES, Principal, ResolveFuture,
    authenticate,
    oauth_client::{ClientError, NativeHttp, select_client_auth},
    valid,
};
use crate::secrets::{ExposeSecret, SecretProvider};
use ::oauth2::{
    AccessToken, AuthType, Client, ClientId, ClientSecret, EndpointNotSet, EndpointSet,
    ExtraTokenFields, HttpRequest, HttpResponse, IntrospectionUrl, RequestTokenError, Scope,
    StandardRevocableToken, StandardTokenIntrospectionResponse, TokenIntrospectionResponse,
    TokenResponse, TokenUrl,
    basic::{
        BasicClient, BasicErrorResponse, BasicRevocationErrorResponse, BasicTokenResponse,
        BasicTokenType,
    },
    url::Url,
};
use axum::{
    Router,
    extract::{FromRequestParts, Request},
    http::{StatusCode, header, request::Parts},
    middleware::{Next, from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod device;
pub use device::{
    DeviceAuthorizationClient, DeviceAuthorizationConfig, DeviceAuthorizationError, DeviceGrant,
    PendingDeviceAuthorization,
};
mod jwt;
#[cfg(test)]
mod tests;

const NAME: &str = "oauth2";
const MAX_TOKEN: usize = 16 * 1024;
const MAX_ID: usize = 256;
const MAX_AUDIENCE: usize = 2048;
use OAuth2Error::{InvalidConfiguration, InvalidToken, SecretUnavailable, Unavailable};

/// Redacted failures for configuration, secret resolution and API access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OAuth2Error {
    InvalidConfiguration,
    SecretUnavailable,
    InvalidToken,
    Unavailable,
}

impl fmt::Display for OAuth2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            InvalidConfiguration => "invalid OAuth2 configuration",
            SecretUnavailable => "OAuth2 client secret unavailable",
            InvalidToken => "invalid access token",
            Unavailable => "OAuth2 provider unavailable",
        })
    }
}
impl std::error::Error for OAuth2Error {}

/// Confidential service registration and requested OAuth scopes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientCredentialsConfig {
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret_ref: String,
    #[serde(default)]
    pub client_auth: ClientAuthMethod,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub provider_ca_pem: Option<String>,
}

/// One confidential service registration. Clones reuse the HTTPS client.
#[derive(Clone)]
pub struct ClientCredentials {
    http: NativeHttp,
    client:
        BasicClient<EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>,
    scopes: Vec<Scope>,
}

/// A native-only Bearer credential for a trusted service destination.
pub struct ServiceAccessToken {
    token: AccessToken,
    expires_at: Instant,
}

impl fmt::Debug for ServiceAccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ServiceAccessToken([REDACTED])")
    }
}

impl ServiceAccessToken {
    /// Expose the raw credential only to construct a trusted API request.
    pub fn secret(&self) -> &str {
        self.token.secret()
    }

    /// Conservative deadline measured from the start of the grant request.
    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }
}

fn endpoint(value: &str) -> Result<Url, OAuth2Error> {
    let url = https_url(value)?;
    if url.query().is_some() {
        return Err(InvalidConfiguration);
    }
    Ok(url)
}

fn https_url(value: &str) -> Result<Url, OAuth2Error> {
    let url = Url::parse(value).map_err(|_| InvalidConfiguration)?;
    if !valid(value, 2048)
        || !value.is_ascii()
        || value.contains([' ', '\\'])
        || !value.split_once("://").is_some_and(|(_, rest)| {
            let authority = rest.split(['/', '?']).next().unwrap_or_default();
            !authority.is_empty() && !authority.contains('@')
        })
        || url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(InvalidConfiguration);
    }
    Ok(url)
}

async fn credentials(
    id: String,
    reference: String,
    method: ClientAuthMethod,
    secrets: &dyn SecretProvider,
) -> Result<(ClientId, ClientSecret, AuthType), OAuth2Error> {
    if !valid(&id, MAX_ID) || !valid(&reference, MAX_ID) {
        return Err(InvalidConfiguration);
    }
    let auth = select_client_auth(method, None).map_err(|_| InvalidConfiguration)?;
    let secret = tokio::time::timeout(Duration::from_secs(5), secrets.get(&reference))
        .await
        .map_err(|_| SecretUnavailable)?
        .map_err(|_| SecretUnavailable)?
        .filter(|s| !s.expose_secret().is_empty())
        .ok_or(SecretUnavailable)?;
    Ok((
        ClientId::new(id),
        ClientSecret::new(secret.expose_secret().to_owned()),
        auth,
    ))
}

// RFC 6750 b64token and RFC 6749 scope-token, respectively.
fn bearer(token: &str) -> bool {
    let content = token.trim_end_matches('=');
    token.len() <= MAX_TOKEN
        && !content.is_empty()
        && content
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
}

fn valid_scopes<'a>(values: impl IntoIterator<Item = &'a str>) -> bool {
    let mut size = 0;
    values.into_iter().all(|value| {
        size += value.len() + 1;
        size <= MAX_TOKEN + 1
            && !value.is_empty()
            && value
                .bytes()
                .all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
    })
}

// The OAuth library accepts a JSON prefix and treats null optional fields as
// absent. Require one complete response and preserve that distinction here.
struct ProviderRequest<'a>(&'a NativeHttp);
impl<'a> ::oauth2::AsyncHttpClient<'a> for ProviderRequest<'_> {
    type Error = ClientError;
    type Future = std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<HttpResponse, ClientError>> + Send + 'a>,
    >;

    fn call(&'a self, request: HttpRequest) -> Self::Future {
        Box::pin(provider_response(self.0, request))
    }
}

async fn provider_response(
    http: &NativeHttp,
    request: HttpRequest,
) -> Result<HttpResponse, ClientError> {
    let response = http.send(request).await?;
    if response.status() != StatusCode::OK {
        return Err(ClientError::Unavailable);
    }
    let fields: serde_json::Value =
        serde_json::from_slice(response.body()).map_err(|_| ClientError::InvalidResponse)?;
    if ["scope", "iat", "nbf"]
        .iter()
        .any(|key| fields.get(key).is_some_and(|v| v.is_null()))
    {
        return Err(ClientError::InvalidResponse);
    }
    Ok(response)
}

impl ClientCredentials {
    /// Resolve the client secret once, without requesting a grant.
    pub async fn new(
        config: ClientCredentialsConfig,
        secrets: &dyn SecretProvider,
    ) -> Result<Self, OAuth2Error> {
        let url = endpoint(&config.token_endpoint)?;
        if !valid_scopes(config.scopes.iter().map(String::as_str)) {
            return Err(InvalidConfiguration);
        }
        let http =
            NativeHttp::new(config.provider_ca_pem.as_deref()).map_err(|_| InvalidConfiguration)?;
        let (id, secret, auth) = credentials(
            config.client_id,
            config.client_secret_ref,
            config.client_auth,
            secrets,
        )
        .await?;
        let client = BasicClient::new(id)
            .set_client_secret(secret)
            .set_auth_type(auth)
            .set_token_uri(TokenUrl::from_url(url));
        Ok(Self {
            http,
            client,
            scopes: config.scopes.into_iter().map(Scope::new).collect(),
        })
    }

    /// Request one grant. The caller owns caching and reacquisition.
    pub async fn acquire(&self) -> Result<ServiceAccessToken, OAuth2Error> {
        let started = Instant::now();
        let response = self
            .client
            .exchange_client_credentials()
            .add_scopes(self.scopes.iter().cloned())
            .request_async(&ProviderRequest(&self.http))
            .await
            .map_err(|_| Unavailable)?;
        ServiceAccessToken::from_response(&response, started)
    }
}

impl ServiceAccessToken {
    fn from_response(response: &BasicTokenResponse, started: Instant) -> Result<Self, OAuth2Error> {
        let token = response.access_token();
        if response.token_type() != &BasicTokenType::Bearer
            || !bearer(token.secret())
            || response
                .scopes()
                .is_some_and(|s| !valid_scopes(s.iter().map(|scope| scope.as_str())))
        {
            return Err(InvalidToken);
        }
        let expires_at = started
            .checked_add(response.expires_in().ok_or(InvalidToken)?)
            .filter(|time| *time > Instant::now())
            .ok_or(InvalidToken)?;
        Ok(ServiceAccessToken {
            token: token.clone(),
            expires_at,
        })
    }
}

/// Exact issuer and audience expected by this resource server.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceServerConfig {
    pub issuer: String,
    pub audience: String,
    pub validation: AccessTokenValidation,
    pub provider_ca_pem: Option<String>,
}

/// Select one validation protocol. Token contents never select an endpoint.
#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum AccessTokenValidation {
    /// RS256 RFC 9068 access tokens verified against fresh trusted keys.
    Jwt { jwks_uri: String },
    /// RFC 7662 provider that identifies only access tokens as active Bearer credentials.
    Introspection {
        endpoint: String,
        client_id: String,
        client_secret_ref: String,
        #[serde(default)]
        client_auth: ClientAuthMethod,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ExtraClaims {
    // A sender-constrained token is outside the Bearer profile, even for null cnf.
    #[serde(default, deserialize_with = "present")]
    cnf: Option<serde_json::Value>,
}
impl ExtraTokenFields for ExtraClaims {}

fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(de: D) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

type IntrospectionClient = Client<
    BasicErrorResponse,
    BasicTokenResponse,
    StandardTokenIntrospectionResponse<ExtraClaims, BasicTokenType>,
    StandardRevocableToken,
    BasicRevocationErrorResponse,
    EndpointNotSet,
    EndpointNotSet,
    EndpointSet,
>;

enum Validator {
    Jwt(Url),
    Introspection(Box<IntrospectionClient>),
}

struct Server {
    issuer: String,
    audience: String,
    validator: Validator,
    http: NativeHttp,
}

/// An explicit validation profile shared by selected native API routes.
#[derive(Clone)]
pub struct ResourceServer(Arc<Server>);

/// Verified request metadata. Application policy still decides access.
#[derive(Clone)]
pub struct VerifiedAccessToken {
    principal: Principal,
    client_id: String,
    scopes: Vec<String>,
    expires_at: SystemTime,
}

impl fmt::Debug for VerifiedAccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VerifiedAccessToken([REDACTED])")
    }
}

impl VerifiedAccessToken {
    pub fn principal(&self) -> &Principal {
        &self.principal
    }
    pub fn client_id(&self) -> &str {
        &self.client_id
    }
    pub fn scopes(&self) -> &[String] {
        &self.scopes
    }
    pub fn expires_at(&self) -> SystemTime {
        self.expires_at
    }
}

impl ResourceServer {
    /// Configure a verifier. JWT mode needs no client secret.
    pub async fn new(
        config: ResourceServerConfig,
        secrets: &dyn SecretProvider,
    ) -> Result<Self, OAuth2Error> {
        if !valid(&config.issuer, MAX_ISSUER_BYTES) || !valid(&config.audience, MAX_AUDIENCE) {
            return Err(InvalidConfiguration);
        }
        let http =
            NativeHttp::new(config.provider_ca_pem.as_deref()).map_err(|_| InvalidConfiguration)?;
        let validator = match config.validation {
            AccessTokenValidation::Jwt { jwks_uri } => {
                jwt::require_provider()?;
                Validator::Jwt(endpoint(&jwks_uri)?)
            }
            AccessTokenValidation::Introspection {
                endpoint: uri,
                client_id,
                client_secret_ref,
                client_auth,
            } => {
                let url = endpoint(&uri)?;
                let (id, secret, auth) =
                    credentials(client_id, client_secret_ref, client_auth, secrets).await?;
                let client: IntrospectionClient = Client::new(id)
                    .set_client_secret(secret)
                    .set_auth_type(auth)
                    .set_introspection_url(IntrospectionUrl::from_url(url));
                Validator::Introspection(Box::new(client))
            }
        };
        Ok(Self(Arc::new(Server {
            issuer: config.issuer,
            audience: config.audience,
            validator,
            http,
        })))
    }

    /// Verify a raw access token once, without caching or falling back to another profile.
    pub async fn validate(&self, token: &str) -> Result<VerifiedAccessToken, OAuth2Error> {
        if !bearer(token) {
            return Err(InvalidToken);
        }
        let server = &*self.0;
        let claims = match &server.validator {
            Validator::Jwt(uri) => jwt::validate(server, uri, token).await?,
            Validator::Introspection(client) => server.introspect(client, token).await?,
        };
        claims.verify(server)
    }

    /// Require Bearer authentication on the supplied routes, including handlers
    /// without an extractor. Merge public routes outside this group.
    pub fn protect<S: Clone + Send + Sync + 'static>(&self, routes: Router<S>) -> Router<S> {
        let auth = Authentication::new(NAME, self.clone(), resolve, || challenge("Bearer"))
            .expect("fixed valid authentication name");
        routes
            .route_layer(from_fn(require_identity))
            .route_layer(from_fn_with_state(auth, authenticate::<Self>))
    }
}

struct Claims {
    issuer: String,
    subject: String,
    audiences: Vec<String>,
    client_id: String,
    exp: u64,
    iat: Option<u64>,
    nbf: Option<u64>,
    scopes: Vec<String>,
}

impl Server {
    async fn introspect(
        &self,
        client: &IntrospectionClient,
        token: &str,
    ) -> Result<Claims, OAuth2Error> {
        let token = AccessToken::new(token.to_owned());
        let response = client
            .introspect(&token)
            .set_token_type_hint("access_token")
            .request_async(&ProviderRequest(&self.http))
            .await
            .map_err(|error| match error {
                RequestTokenError::Parse(..)
                | RequestTokenError::Request(ClientError::InvalidResponse) => InvalidToken,
                _ => Unavailable,
            })?;
        if !response.active()
            || response.token_type() != Some(&BasicTokenType::Bearer)
            || response.extra_fields().cnf.is_some()
        {
            return Err(InvalidToken);
        }
        let seconds = |timestamp: i64| u64::try_from(timestamp).map_err(|_| InvalidToken);
        Ok(Claims {
            issuer: response.iss().ok_or(InvalidToken)?.to_owned(),
            subject: response.sub().ok_or(InvalidToken)?.to_owned(),
            audiences: response.aud().ok_or(InvalidToken)?.clone(),
            client_id: response.client_id().ok_or(InvalidToken)?.to_string(),
            exp: seconds(response.exp().ok_or(InvalidToken)?.timestamp())?,
            iat: response
                .iat()
                .map(|date| seconds(date.timestamp()))
                .transpose()?,
            nbf: response
                .nbf()
                .map(|date| seconds(date.timestamp()))
                .transpose()?,
            scopes: response
                .scopes()
                .into_iter()
                .flatten()
                .map(|scope| scope.to_string())
                .collect(),
        })
    }
}

impl Claims {
    fn verify(self, server: &Server) -> Result<VerifiedAccessToken, OAuth2Error> {
        let now = SystemTime::now();
        let expires_at = UNIX_EPOCH
            .checked_add(Duration::from_secs(self.exp))
            .ok_or(InvalidToken)?;
        if self.issuer != server.issuer
            || !self.audiences.contains(&server.audience)
            || !self.audiences.iter().all(|s| valid(s, MAX_AUDIENCE))
            || !valid(&self.client_id, MAX_ID)
            || !valid_scopes(self.scopes.iter().map(String::as_str))
            || expires_at <= now
            || [self.iat, self.nbf].into_iter().flatten().any(|time| {
                UNIX_EPOCH
                    .checked_add(Duration::from_secs(time))
                    .is_none_or(|date| date > now)
            })
        {
            return Err(InvalidToken);
        }
        let principal = Principal::from_verified(&self.issuer, &self.subject, NAME, None)
            .map_err(|_| InvalidToken)?;
        Ok(VerifiedAccessToken {
            principal,
            client_id: self.client_id,
            scopes: self.scopes,
            expires_at,
        })
    }
}

fn challenge(value: &'static str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, value)],
    )
        .into_response()
}

fn invalid_bearer() -> Response {
    challenge("Bearer error=\"invalid_token\"")
}

#[derive(Clone)]
struct Verified(VerifiedAccessToken);

fn resolve<'a>(parts: &'a mut Parts, server: &'a ResourceServer) -> ResolveFuture<'a> {
    Box::pin(async move {
        let mut values = parts.headers.get_all(header::AUTHORIZATION).iter();
        let Some(header) = values.next() else {
            return Ok(None);
        };
        let (scheme, value) = header
            .to_str()
            .ok()
            .and_then(|h| h.split_once(' '))
            .ok_or_else(invalid_bearer)?;
        if values.next().is_some() || !scheme.eq_ignore_ascii_case("Bearer") {
            return Err(invalid_bearer());
        }
        let result = server
            .validate(value.trim_start_matches(' '))
            .await
            .map_err(|error| match error {
                InvalidToken => invalid_bearer(),
                _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
            })?;
        let principal = result.principal.clone();
        parts.extensions.insert(Verified(result));
        Ok(Some(principal))
    })
}

async fn require_identity(_identity: Authenticated, request: Request, next: Next) -> Response {
    next.run(request).await
}

impl<S: Send + Sync> FromRequestParts<S> for VerifiedAccessToken {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        let identity = Authenticated::from_request_parts(parts, state).await?;
        let current = identity.principal();
        parts
            .extensions
            .get::<Verified>()
            .filter(|verified| {
                current.authentication_name() == NAME
                    && current.tenant().is_none()
                    && current.same_identity(verified.0.principal())
            })
            .map(|verified| verified.0.clone())
            .ok_or_else(super::misconfigured)
    }
}
