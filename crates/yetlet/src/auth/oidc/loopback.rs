//! RFC 8252 public clients. Only the one-shot redirect uses cleartext HTTP.
use super::*;
use crate::auth::oauth_callback::{LoopbackListener, valid_callback_path};
use OidcRequestError::{Forbidden, InvalidRequest, Misconfigured, Unavailable};
use OidcSetupError::InvalidConfiguration;
use openidconnect::core::CoreTokenType;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use tokio::time::timeout_at;

/// Application-selected, trusted public registration. Register the exact IP
/// literal and path with a variable port. The provider must advertise `none`.
pub struct NativeLoopbackConfig {
    pub issuer: String,
    pub client_id: String,
    pub callback_path: String,
    /// Bind [::1] instead of 127.0.0.1.
    pub ipv6: bool,
    /// Provider root certificate or exclusive CA bundle, selected by [`ProviderTrust`].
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
    options: OidcOptions,
    mapping: OidcClaimOptions,
    issuer: IssuerUrl,
    ip: IpAddr,
    http: NativeHttp,
}

impl NativeLoopbackClient {
    pub fn new(config: NativeLoopbackConfig) -> Result<Self, OidcSetupError> {
        Self::new_with_options(config, OidcOptions::default())
    }

    pub fn new_with_options(
        config: NativeLoopbackConfig,
        options: OidcOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::new_with_claim_mapping(config, options, OidcClaimMapping::default())
    }

    /// Select login-time attributes before opening a listener or contacting the issuer.
    pub fn new_with_claim_mapping(
        config: NativeLoopbackConfig,
        options: OidcOptions,
        mapping: OidcClaimMapping,
    ) -> Result<Self, OidcSetupError> {
        Self::new_with_claim_options(config, options, mapping.into())
    }

    /// Select a verified source, mapping and refresh policy before discovery.
    pub fn new_with_claim_options(
        config: NativeLoopbackConfig,
        options: OidcOptions,
        mapping: OidcClaimOptions,
    ) -> Result<Self, OidcSetupError> {
        Self::new_with_trust(config, options, mapping, ProviderTrust::Default)
    }

    /// Select TLS trust for the provider independently of the local HTTP callback.
    pub fn new_with_trust(
        config: NativeLoopbackConfig,
        options: OidcOptions,
        mapping: OidcClaimOptions,
        trust: ProviderTrust,
    ) -> Result<Self, OidcSetupError> {
        mapping.validate(&options, config.refresh_enabled)?;
        let options = options.normalize(config.refresh_enabled)?;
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
            || !valid_callback_path(path)
        {
            return Err(InvalidConfiguration);
        }
        let http = NativeHttp::new(config.provider_ca_pem.as_deref(), trust)
            .map_err(|_| InvalidConfiguration)?;
        Ok(Self {
            config,
            options,
            mapping,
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
            let mut listener =
                LoopbackListener::bind(self.ip, &self.config.callback_path, deadline)
                    .await
                    .map_err(|_| Unavailable)?;
            let redirect =
                RedirectUrl::new(listener.redirect_uri().to_owned()).map_err(|_| Misconfigured)?;
            let registration = Registration::public(
                &self.config,
                self.issuer.clone(),
                redirect,
                self.options.clone(),
                self.mapping.clone(),
            );
            let provider = OidcProvider::discover_registration(registration, self.http.clone())
                .await
                .map_err(|e| match e {
                    OidcSetupError::ProviderUnavailable => Unavailable,
                    _ => Misconfigured,
                })?;
            let start = provider.begin().await?;
            let deadline = deadline.min(start.callback_deadline());
            listener
                .narrow_deadline(deadline)
                .map_err(|_| Unavailable)?;
            let pending = NativeLoopbackPending {
                provider,
                start,
                deadline,
                listener,
                refresh_enabled: self.config.refresh_enabled,
            };
            pending.try_authorization_url()?;
            Ok(pending)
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
    listener: LoopbackListener,
    refresh_enabled: bool,
}

impl NativeLoopbackPending {
    /// Unchecked URL for compatibility. Use [`Self::try_authorization_url`] at handoff.
    pub fn authorization_url(&self) -> &str {
        self.start.redirect_url()
    }

    /// Check immediately before opening the system browser. Never log this URL or invoke a shell.
    pub fn try_authorization_url(&self) -> Result<&str, OidcRequestError> {
        if Instant::now() >= self.deadline {
            return Err(Unavailable);
        }
        self.start.try_redirect_url()
    }

    /// Deliver before the PAR reference or the overall operation expires.
    pub fn delivery_deadline(&self) -> Instant {
        self.deadline.min(self.start.delivery_deadline())
    }

    /// The entire operation, including callback and verification, must finish by this deadline.
    pub fn callback_deadline(&self) -> Instant {
        self.deadline
    }

    /// Wait for a single matching redirect and close the listener before exchange.
    /// Dropping this future cancels the operation.
    pub async fn finish(self) -> Result<NativeLoopbackLogin, OidcRequestError> {
        let deadline = self.deadline;
        let login = timeout_at(deadline.into(), async move {
            let transaction = self.start.into_transaction();
            let callback = self
                .listener
                .receive(|fields| {
                    self.provider
                        .matches_callback(&transaction, &fields.clone().into())
                })
                .await
                .map_err(|_| Unavailable)?;
            if Instant::now() >= deadline {
                return Err(Unavailable);
            }
            if callback.error.is_some() {
                return Err(Forbidden);
            }
            let exchange = self
                .provider
                .exchange_code(transaction, callback.into())
                .await?;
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
                claims: exchange.claims,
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

struct Bearer {
    token: String,
    expires_at: Instant,
}

pub(super) fn bearer_token(response: &CoreTokenResponse) -> Result<&AccessToken, OidcRequestError> {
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
    Ok(response.access_token())
}

impl Bearer {
    fn new(response: &CoreTokenResponse, started: Instant) -> Result<Self, OidcRequestError> {
        let token = bearer_token(response)?.secret();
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
    claims: OidcClaims,
    grant: Option<RefreshGrant>,
    access: Bearer,
}

impl NativeLoopbackLogin {
    /// Current attributes. After a failed or cancelled on-refresh exchange
    /// only the original identity remains, without roles or observation time.
    pub fn principal(&self) -> &Principal {
        &self.claims.principal
    }

    /// Last verified snapshots. These are historical after a failed or cancelled
    /// exchange. Sign in again before relying on them for access decisions.
    pub fn claims(&self) -> &OidcClaims {
        &self.claims
    }

    /// Consume both credentials locally, even if provider revocation fails.
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport {
        let access = (!self.access.token.is_empty()).then(|| AccessToken::new(self.access.token));
        revoke_credentials(
            self.provider.revocation(),
            target,
            access,
            self.grant.map(|g| g.token),
        )
        .await
    }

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
        let previous = self.claims.clone();
        if self.provider.updates_claims_on_refresh() {
            self.claims.principal =
                Arc::new(self.identity.principal(None).map_err(|_| Misconfigured)?);
        }
        let renewed = self.provider.renew(grant, previous).await?;
        self.access = Bearer::new(&renewed.response, renewed.started)?;
        self.grant = Some(renewed.grant);
        if let Some(claims) = renewed.claims {
            self.claims = claims;
        }
        Ok(())
    }
}
