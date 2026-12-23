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
```

The issuer, client identifier and callback must match the selected provider registration. No subject is required in settings. The relying party owns the fixed `/auth/callback` path; configure the full `redirect_uri` for the deployment's scheme, hostname and port. For an HTTPS deployment, use the registered HTTPS callback and the secure default. `provider_ca_pem` is optional trusted startup configuration for a private HTTPS provider. It adds an explicit certificate to ordinary TLS verification. The development HTTP option is restricted to a direct 127.0.0.1 callback with a port, independent of the provider's HTTPS trust requirements.

The [compiling example](../examples/auth_oidc.rs) loads settings through Yetlet's explicit Config Loader and reads the example's secret from the `YT_OIDC_CLIENT_SECRET` environment variable. Supply that variable from your protected local secret source before running:

```sh
YT_OIDC_APP_ENVIRONMENT=Development cargo run --locked -p yetlet --features auth-oidc,config --example auth_oidc -- /path/to/settings
```

The Config Loader defaults to Production unless the profile is explicitly selected; a production settings directory uses its `production.toml` overlay. Visit the example listener and select **Your signed-in identity**. The native login confirmation form starts sign-in. The registered callback verifies the provider response, establishes the external identity and rotates the local Session before redirecting to the configured application page. The page displays the verified issuer and subject, provides a native sign-out link and lets the signed-in user confirm their own identity. That form checks Session CSRF and rechecks the currently bound identity. The demonstration accesses only the current identity and performs no persistent business operation.

The default settings are `mode = "verified_identity"`, `after_login = "/"`, `after_logout = "/auth/login"`, `session_cookie = "yetlet-oidc"`, `session_ttl_seconds = 1800` and `session_capacity = 1000`. The redirect destinations are fixed local paths; request input cannot select an external redirect. The trusted provider is selected and discovered at startup, and receives no app Session cookie.

## Application composition and authority

After explicit startup discovery, merge the capability's native routes at the root and protect only the selected business routes:

```rust
use axum::{Router, routing::get};
use yetlet::auth::{Authenticated, oidc::Oidc};
use yetlet::secrets::SecretProvider;

async fn account(identity: Authenticated) -> String {
    let principal = identity.principal();
    format!("{} / {}", principal.issuer(), principal.subject())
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

`protect` installs the Session layer, the existing Auth resolver and a required-identity gate on already registered routes. The existing `Authenticated` yields a Principal whose issuer and subject are the exact verified external pair and authentication name is `oidc`. In default mode the Principal has no tenant and the Session has no local `Account`. To compose through Yetlet App, use `App::from_router` and `App::into_router`. Public routes are composed outside the selected group.

The built-in callback obtains the verified identity internally. Set `after_login` to an application-owned protected route, for example `/login/complete` or `/account`, to receive the Principal in ordinary handler code as above. The application can use `(principal.issuer(), principal.subject())` to look up an active account, admit a new account according to its own registration policy, or deny access. Checking local admission and resource permissions is required on every business route, including direct requests that do not visit the completion route. `protect` establishes external authentication. In `verified_identity` mode it does not establish that the user has an active local account or any business permission.

For applications requiring a known local account before the Session is established, select `mapped` mode. Add these settings inside the existing `[oidc]` section:

```toml
mode = "mapped"

[[oidc.accounts]]
subject = "example-verified-subject"
account_id = "operator"
```

Each record has an exact verified `subject` within the one configured issuer and an application-owned `account_id` reference. An empty mapped list denies all identities; duplicate subjects fail startup. The list supports opaque subject values through the Config Loader. The `Account` extractor in mapped mode yields the authoritative local account reference, and the Principal includes a tenant when mapped. Identity-only sessions reject `Account` extraction. No mode assigns permissions from a subject string.

**Migration:** Earlier checkout configurations used a mapped allowlist implicitly. Add `mode = "mapped"` before upgrading if the application relies on that behavior, including an omitted or empty allowlist that previously denied all identities. Nonempty lists without explicit mapped mode fail startup. An omitted mode and empty or omitted list now establish verified external identity continuity; review every business route's local admission policy before opting into this default.

For dynamic pre-Session admission, implement the asynchronous `AccountMapper` trait and pass it to `Oidc::discover_with_mapper` with explicit `mode = "mapped"` and an empty configuration map. Its read-only input is `VerifiedIdentity`. Return `Ok(Some(account))` after authoritative account lookup and `Account::new` validation, `Ok(None)` when the account is disabled or unmapped, or `Err(AccountError::Unavailable)` when the lookup fails. Convert invalid local reference/tenant input into an application-defined denied/error result. Mapping is bounded by a timeout and rechecked on protected requests. Changing the account reference or tenant invalidates the existing mapped continuity. The [Auth guide](auth.md) defines separate authentication and business authorization contracts.

The private OIDC Session is process-local and uses the existing Memory provider. `OidcSession` is a request-bound extractor on protected routes. It exposes `csrf_token()` for native unsafe forms, `verify_csrf(submitted)` and asynchronous `recheck_identity()` to verify the originally resolved Session and external identity again before sensitive writes. Mapped mode also revalidates the current mapping and provides the account-specific `recheck()` method. Identity-only sessions reject account-specific rechecks. The application still checks local account validity, current resource access and performs its authoritative transaction. Recheck denies a retired Session even if an earlier extractor succeeded.

## Optional provider grant refresh

Enable standard Refresh Token support by adding these keys within `[oidc]` (before any `[[oidc.accounts]]` tables):

```toml
refresh_enabled = true
session_ttl_seconds = 28800
```

Refresh is disabled by default. Enable the provider's offline access and refresh grant for the confidential client. The relying party adds `offline_access` and requests consent on sign-in. When explicitly enabled, a successful callback needs a valid refresh token and positive access-token `expires_in` before establishing the authenticated Session. Provider-specific offline-access and consent policies can deny this grant. The updated example displays the configured refresh setting on the protected page. With a short-lived provider access token, wait until renewal is due and reload the protected page or submit **Confirm identity** to exercise automatic refresh through ordinary request handling. The example requires no additional browser code.

The refresh deadline uses the provider's reported access-token lifetime and a lead time of up to 30 seconds, capped at half the lifetime. When a protected request or request-bound identity recheck reaches that deadline, the native relying party exchanges the private Refresh Token over the existing verified HTTPS connection. A returned ID token is verified against the original identity and authentication binding. The response may omit an ID token; the original verified identity remains bound to the existing grant. A replacement Refresh Token supersedes the previous one. If the provider omits a replacement, the current credential remains in use. One exchange per Session can run at a time. Provider rejection, invalid responses, cancellation and uncertain exchange failures retire local authenticated continuity rather than retrying a potentially consumed credential. A subsequent protected request requires sign-in.

The local Session lifetime remains absolute, with its existing one-second through 30-day bounds. Refresh preserves the same Session ID, CSRF token, and original expiry. The eight-hour value above is an explicit application choice; the default remains 30 minutes. Only requests to protected routes or explicit rechecks can trigger refresh; idle Sessions do not run background exchanges. Logout, expiry, replacement and process restart discard local grant continuity without an upstream logout or revocation call. Provider-side grant expiration, revocation and upstream account changes follow the provider's own policy. Local application admission and permissions remain authoritative, and mapped mode rechecks the current account before access.

The Refresh Token never enters a cookie, Principal or browser payload. Renewed Access Tokens are used internally for token-response validation and discarded. See the [refresh design](../../../docs/YT-319-OIDC-REFRESH-DESIGN.md) and [OIDC Core offline access and refresh](https://openid.net/specs/openid-connect-core-1_0.html#OfflineAccess).

## Boundary and qualification

This slice selects a single configured confidential provider using Authorization Code, S256 PKCE, signed RS256 ID Token verification, bounded state/nonce transaction, committed pending consumption and Session rotation. It verifies the issuer and subject pair, uses no token or credential in hydration, and stays native-only. Key discovery and client credential values are startup snapshots; reconstruct the capability and retire affected Sessions on trust changes. Local logout destroys local Session continuity. Optional refresh is supported at the native Memory Session scope described above. IdP logout and grant revocation, automatic upstream account-disable propagation, automatic key rotation, Redis-backed OIDC continuity and multi-provider policy require separate implementation and qualification.

The existing workspace RSA advisory exception is limited to verification-only usage. The optional SDK relying party performs RSA public signature verification and no RSA private-key signing or decryption. Affected dependency versions, downstream audit and production deployment qualification are tracked separately. See [YT-319 design](../../../docs/YT-319-AUTH-OIDC-DESIGN.md), [identity mode revision](../../../docs/YT-319-OIDC-IDENTITY-MODE-DESIGN.md) and [CI security review](../../../docs/CI-SECURITY-REVIEW.md).
