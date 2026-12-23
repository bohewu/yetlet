# Configured native OIDC relying party

**Source-checkout capability (YT-319).** The optional `auth-oidc` feature adds a native relying party to `yetlet::auth::oidc`. It uses the existing Auth resolver, Memory Session and SecretProvider, and the maintained [openidconnect client](https://docs.rs/openidconnect/4.1.0/openidconnect/). Core remains empty-default. This capability is a checkout addition and does not change the published SDK reader edition.

## A configured application

For the checkout example, select `auth-oidc,config`; an application that deserializes settings itself can select only `auth-oidc`. Supply a protected client secret through the application's SecretProvider. Register an exact callback ending in `/auth/callback` at a trusted OpenID Provider. The provider's issuer and authorization endpoint hostname must differ from the application's hostname.

Create an application-owned settings directory with `base.toml` and an empty `development.toml` profile overlay. For a direct loopback development example:

```toml
listen = "127.0.0.1:3012"

[oidc]
issuer = "https://identity.example/"
client_id = "example-app"
client_secret_ref = "app-oidc"
redirect_uri = "http://127.0.0.1:3012/auth/callback"
allow_insecure_local_http = true
after_login = "/account"
after_logout = "/auth/login"

[[oidc.accounts]]
subject = "example-verified-subject"
account_id = "operator"
```

The issuer, client identifier, subject and callback must match the selected provider registration. For an HTTPS deployment, use the registered HTTPS callback and the secure default. `provider_ca_pem` is optional trusted startup configuration for a private HTTPS provider. It adds an explicit certificate to ordinary TLS verification. The development HTTP option is restricted to a direct 127.0.0.1 callback with a port, independent of the provider's HTTPS trust requirements.

The [compiling example](../examples/auth_oidc.rs) loads settings through Yetlet's explicit Config Loader and reads the example's secret from the `YT_OIDC_CLIENT_SECRET` environment variable. Supply that variable from your protected local secret source before running:

```sh
YT_OIDC_APP_ENVIRONMENT=Development cargo run --locked -p yetlet --features auth-oidc,config --example auth_oidc -- /path/to/settings
```

The Config Loader defaults to Production unless the profile is explicitly selected; a production settings directory uses its `production.toml` overlay. Visit the example listener and select **Private account**. The native login confirmation form starts sign-in, the registered callback validates the signed provider response and the default account map, and success rotates the local Session before redirecting to the configured private account page. The page provides a native sign-out link and a demonstration action visible to its application-selected operator. That action checks Session CSRF, rechecks the currently bound account and applies the application permission check before completion.

The default settings are `after_login = "/"`, `after_logout = "/auth/login"`, `session_cookie = "yetlet-oidc"`, `session_ttl_seconds = 1800` and `session_capacity = 1000`. The optional account map is empty by default, denying all unmapped identities. Each record has an exact verified `subject` string within the one configured issuer and an application-owned `account_id` reference. Duplicate subjects fail startup. The list allows arbitrary subject values through the Config Loader. The redirect destinations are fixed local paths; request input cannot select an external redirect. The trusted provider is selected and discovered at startup, and receives no app Session cookie.

## Application composition and authority

After explicit startup discovery, merge the capability's native routes at the root and protect only the selected business routes:

```rust
use axum::{Router, routing::get};
use yetlet::auth::{Authenticated, oidc::{Account, Oidc}};
use yetlet::secrets::SecretProvider;

async fn account(identity: Authenticated, account: Account) -> String {
    // Authenticate the external identity and resolve its local account.
    // Apply the application's resource and permission policy before data access.
    format!("{} ({})", account.id(), identity.principal().authentication_name())
}

async fn app(
    config: yetlet::auth::oidc::OidcConfig,
    secrets: &dyn SecretProvider,
) -> Result<Router, yetlet::auth::oidc::OidcSetupError> {
    let oidc = Oidc::discover(config, secrets).await?;
    Ok(Router::new()
        .merge(oidc.routes())
        .merge(oidc.protect(Router::new().route("/account", get(account)))))
}
```

`protect` installs the Session layer, the existing Auth resolver and a required-identity gate on already registered routes. The existing `Authenticated` yields a Principal whose issuer and subject are the exact verified external pair, authentication name is `oidc` and tenant is application-mapped. `Account` is a required extractor yielding the authoritative local account reference. To compose through Yetlet App, use `App::from_router` and `App::into_router`. Public routes are composed outside the selected group.

For dynamic policy, implement the asynchronous `AccountMapper` trait and pass it to `Oidc::discover_with_mapper` with an empty configuration map. Its read-only input is `VerifiedIdentity`. Return `Ok(Some(account))` after authoritative account lookup and `Account::new` validation, `Ok(None)` when the account is disabled or unmapped, or `Err(AccountError::Unavailable)` when the lookup fails. Convert invalid local reference/tenant input into an application-defined denied/error result. Mapping is bounded by a timeout and rechecked on protected requests. Changing the account reference or tenant invalidates the existing mapped continuity. The [Auth guide](auth.md) defines separate authentication and business authorization contracts.

The private OIDC Session is process-local and uses the existing Memory provider. `OidcSession` is a request-bound extractor on protected routes. It exposes `csrf_token()` for native unsafe forms, `verify_csrf(submitted)` and asynchronous `recheck()` to verify the originally resolved Session, external identity and account again before sensitive writes. The application still checks current resource access and performs its authoritative transaction. Recheck denies a retired Session even if an earlier extractor succeeded.

## Boundary and qualification

This slice selects a single configured confidential provider using Authorization Code, S256 PKCE, signed RS256 ID Token verification, bounded state/nonce transaction, committed pending consumption and Session rotation. It verifies the issuer and subject pair, uses no token or credential in hydration, and stays native-only. Key discovery and credential values are startup snapshots; reconstruct the capability and retire affected Sessions on trust changes. Local logout destroys local Session continuity. IdP logout, refresh tokens, automatic upstream account-disable propagation, automatic key rotation, Redis-backed OIDC continuity and multi-provider policy require separate implementation and qualification.

The existing workspace RSA advisory exception is limited to verification-only usage. The optional SDK relying party performs RSA public signature verification and no RSA private-key signing or decryption. Affected dependency versions, downstream audit and production deployment qualification are tracked separately. See [YT-319 design](../../../docs/YT-319-AUTH-OIDC-DESIGN.md) and [CI security review](../../../docs/CI-SECURITY-REVIEW.md).
