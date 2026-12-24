//! Native RFC 8628 device authorization, independent of application identity.
use super::*;
use ::oauth2::{
    DeviceAuthorizationUrl, DeviceCodeErrorResponseType, RefreshToken,
    StandardDeviceAuthorizationResponse,
};
use std::sync::OnceLock;
use tokio::time::{sleep, sleep_until, timeout_at};

/// Explicit registration at a trusted device authorization provider.
/// Public clients omit both the secret reference and authentication method.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceAuthorizationConfig {
    pub device_authorization_endpoint: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret_ref: Option<String>,
    #[serde(default)]
    pub client_auth: ClientAuthMethod,
    /// Only these scopes are requested. Include any provider-specific offline scope here.
    pub scopes: Vec<String>,
    /// Retain an optional refresh credential for explicit renewal. Defaults to false.
    #[serde(default)]
    pub refresh_enabled: bool,
    pub provider_ca_pem: Option<String>,
}

/// Redacted device grant outcomes. A new authorization requires user interaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceAuthorizationError {
    AccessDenied,
    Expired,
    InvalidResponse,
    Unavailable,
    RefreshUnavailable,
}

use DeviceAuthorizationError as Error;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AccessDenied => "device authorization denied",
            Self::Expired => "device authorization expired",
            Self::InvalidResponse => "invalid device authorization response",
            Self::Unavailable => "device authorization provider unavailable",
            Self::RefreshUnavailable => "no refresh credential available",
        })
    }
}
impl std::error::Error for Error {}

struct Registration {
    revocation: Option<RevocationClient>,
    http: NativeHttp,
    client: BasicClient<EndpointNotSet, EndpointSet, EndpointNotSet, EndpointNotSet, EndpointSet>,
    scopes: Vec<Scope>,
    refresh_enabled: bool,
}

/// One registered native client. Pending codes and grants stay bound to it.
#[derive(Clone)]
pub struct DeviceAuthorizationClient(Arc<Registration>);

/// Single-use verification instructions. Keep them private to the initiating user.
pub struct PendingDeviceAuthorization {
    registration: Arc<Registration>,
    details: StandardDeviceAuthorizationResponse,
    first_poll: Instant,
    expires_at: Instant,
}

/// An application-owned Bearer grant, with optional in-memory renewal.
pub struct DeviceGrant {
    registration: Arc<Registration>,
    access: ServiceAccessToken,
    refresh: Option<RefreshToken>,
}

impl fmt::Debug for PendingDeviceAuthorization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PendingDeviceAuthorization([REDACTED])")
    }
}

impl fmt::Debug for DeviceGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceGrant([REDACTED])")
    }
}

impl DeviceAuthorizationClient {
    /// Validate the registration and resolve any confidential client secret once.
    pub async fn new(
        config: DeviceAuthorizationConfig,
        secrets: &dyn SecretProvider,
    ) -> Result<Self, OAuth2Error> {
        Self::new_with_revocation(config, secrets, None).await
    }

    /// Bind optional RFC 7009 revocation to the device registration.
    pub async fn new_with_revocation(
        config: DeviceAuthorizationConfig,
        secrets: &dyn SecretProvider,
        revocation_endpoint: Option<String>,
    ) -> Result<Self, OAuth2Error> {
        Self::new_with_trust(config, secrets, revocation_endpoint, ProviderTrust::Default).await
    }

    /// Select provider TLS trust for device authorization, grants and optional revocation.
    pub async fn new_with_trust(
        config: DeviceAuthorizationConfig,
        secrets: &dyn SecretProvider,
        revocation_endpoint: Option<String>,
        trust: ProviderTrust,
    ) -> Result<Self, OAuth2Error> {
        let device_url = endpoint(&config.device_authorization_endpoint)?;
        let token_url = endpoint(&config.token_endpoint)?;
        let scopes = normalize_scopes(&config.scopes).map_err(|_| InvalidConfiguration)?;
        let http = NativeHttp::new(config.provider_ca_pem.as_deref(), trust)
            .map_err(|_| InvalidConfiguration)?;
        let (id, secret, auth) = if let Some(reference) = config.client_secret_ref {
            let (id, secret, auth) =
                credentials(config.client_id, reference, config.client_auth, secrets).await?;
            (id, Some(secret), auth)
        } else {
            if config.client_auth != ClientAuthMethod::Auto || !valid(&config.client_id, MAX_ID) {
                return Err(InvalidConfiguration);
            }
            (ClientId::new(config.client_id), None, AuthType::RequestBody)
        };
        let (client, revocation) =
            registered_client(&http, revocation_endpoint.as_deref(), id, secret, auth)?;
        Ok(Self(Arc::new(Registration {
            revocation,
            http,
            client: client
                .set_device_authorization_url(DeviceAuthorizationUrl::from_url(device_url))
                .set_token_uri(TokenUrl::from_url(token_url)),
            scopes: scopes.into_iter().map(Scope::new).collect(),
            refresh_enabled: config.refresh_enabled,
        })))
    }

    /// Start one user-initiated authorization. Nothing polls in the background.
    pub async fn begin(&self) -> Result<PendingDeviceAuthorization, Error> {
        let started = Instant::now();
        let details: StandardDeviceAuthorizationResponse = self
            .0
            .client
            .exchange_device_code()
            .add_scopes(self.0.scopes.iter().cloned())
            .request_async(&|request| self.0.response(request))
            .await
            .map_err(response_error)?;
        let device = details.device_code().secret();
        let user = details.user_code().secret();
        if !valid(device, MAX_TOKEN)
            || !valid(user, 128)
            || !user.is_ascii()
            || user.contains(device)
            || https_url(details.verification_uri()).is_err()
            || details.verification_uri().contains(device)
            || details.interval().is_zero()
        {
            return Err(Error::InvalidResponse);
        }
        let expires_at = started
            .checked_add(details.expires_in())
            .ok_or(Error::InvalidResponse)?;
        let now = Instant::now();
        if now >= expires_at {
            return Err(Error::Expired);
        }
        let first_poll = now
            .checked_add(details.interval())
            .ok_or(Error::InvalidResponse)?;
        Ok(PendingDeviceAuthorization {
            registration: self.0.clone(),
            details,
            first_poll,
            expires_at,
        })
    }
}

// Require complete JSON. In particular a null replacement must never be
// interpreted as permission to reuse the old refresh credential.
impl Registration {
    async fn response(&self, request: HttpRequest) -> Result<HttpResponse, ClientError> {
        let response = self.http.send(request).await?;
        let fields: serde_json::Value =
            serde_json::from_slice(response.body()).map_err(|_| ClientError::InvalidResponse)?;
        match response.status() {
            StatusCode::OK
                if fields.get("error").is_none()
                    && !["scope", "refresh_token", "interval"]
                        .iter()
                        .any(|key| fields.get(key).is_some_and(|value| value.is_null())) =>
            {
                Ok(response)
            }
            StatusCode::BAD_REQUEST
                if fields.get("error").is_some()
                    && fields.get("access_token").is_none()
                    && fields.get("refresh_token").is_none() =>
            {
                Ok(response)
            }
            _ => Err(ClientError::InvalidResponse),
        }
    }
}

fn response_error(error: RequestTokenError<ClientError, BasicErrorResponse>) -> Error {
    match error {
        RequestTokenError::Request(ClientError::Unavailable) => Error::Unavailable,
        _ => Error::InvalidResponse,
    }
}

impl PendingDeviceAuthorization {
    /// Code to enter and verify on the provider's own page.
    pub fn user_code(&self) -> &str {
        self.details.user_code().secret()
    }

    /// Provider-supplied HTTPS URI for manual verification.
    pub fn verification_uri(&self) -> &str {
        self.details.verification_uri()
    }

    /// Optional same-origin HTTPS shortcut. Always show the user code for comparison.
    pub fn verification_uri_complete(&self) -> Option<&str> {
        let value = self.details.verification_uri_complete()?.secret();
        let url = https_url(value).ok()?;
        (url.origin() == self.details.verification_uri().url().origin()
            && !value.contains(self.details.device_code().secret()))
        .then_some(value)
    }

    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }

    /// Wait for the first interval and then poll until a terminal response or
    /// the original monotonic deadline. Drop this future to cancel the flow.
    pub async fn poll(self) -> Result<DeviceGrant, Error> {
        let started = OnceLock::new();
        let exchange = async {
            sleep_until(self.first_poll.into()).await;
            let send = |request| async {
                let now = Instant::now();
                if now >= self.expires_at {
                    return Ok(HttpResponse::default());
                }
                match self.registration.response(request).await {
                    Ok(response) => {
                        if response.status() == StatusCode::OK {
                            let _ = started.set(now);
                        }
                        Ok(response)
                    }
                    // oauth2 retries every transport error. Only network failures
                    // may back off. An empty response terminates as a parse failure.
                    Err(ClientError::Unavailable) => Err(ClientError::Unavailable),
                    Err(_) => Ok(HttpResponse::default()),
                }
            };
            self.registration
                .client
                .exchange_device_access_token(&self.details)
                // The default ten-second cap can undo a provider's slow_down.
                .set_max_backoff_interval(self.details.expires_in())
                .request_async(&send, sleep, None)
                .await
        };
        let result = timeout_at(self.expires_at.into(), exchange)
            .await
            .map_err(|_| Error::Expired)?;
        if Instant::now() >= self.expires_at {
            return Err(Error::Expired);
        }
        let response = result.map_err(|error| match error {
            RequestTokenError::ServerResponse(reason) => match reason.error() {
                DeviceCodeErrorResponseType::AccessDenied => Error::AccessDenied,
                DeviceCodeErrorResponseType::ExpiredToken => Error::Expired,
                _ => Error::InvalidResponse,
            },
            _ => Error::InvalidResponse,
        })?;
        DeviceGrant::from_response(
            self.registration,
            response,
            started.into_inner().ok_or(Error::InvalidResponse)?,
            None,
        )
    }
}

impl DeviceGrant {
    /// Retire both credentials, requesting revocation for the selected kinds.
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport {
        revoke_credentials(
            self.registration.revocation.as_ref(),
            target,
            Some(self.access.token),
            self.refresh,
        )
        .await
    }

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
            access,
            refresh,
        })
    }

    /// Expose the Bearer credential only to construct a trusted API request.
    pub fn secret(&self) -> &str {
        self.access.secret()
    }

    pub fn expires_at(&self) -> Instant {
        self.access.expires_at()
    }

    /// Whether the provider granted renewal and the client opted in.
    pub fn can_refresh(&self) -> bool {
        self.refresh.is_some()
    }

    /// Renew once without requesting additional scopes. Cancellation or failure
    /// retires the refresh credential. Only a validated success may restore it.
    pub async fn refresh(&mut self) -> Result<(), Error> {
        let previous = self.refresh.take().ok_or(Error::RefreshUnavailable)?;
        let started = Instant::now();
        let response = self
            .registration
            .client
            .exchange_refresh_token(&previous)
            .request_async(&|request| self.registration.response(request))
            .await
            .map_err(response_error)?;
        *self = Self::from_response(self.registration.clone(), response, started, Some(previous))?;
        Ok(())
    }
}
