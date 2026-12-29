# Configured native OIDC relying party

The optional `auth-oidc` feature adds a native relying party to `yetlet::auth::oidc`. It uses the existing Auth resolver, Memory Session and SecretProvider, and the maintained [openidconnect client](https://docs.rs/openidconnect/4.1.0/openidconnect/). Core retains empty default features.

Try the [local Keycloak sample](../examples/keycloak/README.md) for a complete HTTPS issuer, nested attributes, role removal and reauthentication.

## A configured application

For the packaged Web example, select `auth-oidc,config`; an application that deserializes settings itself can select only `auth-oidc`. Supply a protected client secret through the application's SecretProvider. Register an exact callback at a trusted OpenID Provider. Use a different hostname from the application for the issuer and provider endpoints.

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

The issuer, client identifier and callback must match the selected provider registration. No subject is required in settings. The relying party registers the path from `redirect_uri`, here `/auth/callback`. Configure the exact public scheme, hostname, port and path. Reserve `/auth/login` and `/auth/logout` for the built-in routes. For an HTTPS deployment, use the registered HTTPS callback and the secure default. `provider_ca_pem` is optional trusted startup configuration for a private HTTPS provider. It adds an explicit certificate to ordinary TLS verification. The development HTTP option is restricted to a direct 127.0.0.1 callback with a port, query responses and local logout. The provider still requires HTTPS.

The [compiling example](../examples/auth_oidc.rs) loads settings through Yetlet's explicit Config Loader and reads the example's secret from the `YT_OIDC_CLIENT_SECRET` environment variable. Supply that variable from your protected local secret source before running:

```sh
YT_OIDC_APP_ENVIRONMENT=Development cargo run --locked -p yetlet --features auth-oidc,config --example auth_oidc -- /path/to/settings
```

The Config Loader defaults to Production unless the profile is explicitly selected; a production settings directory uses its `production.toml` overlay. Visit the example listener and select **Your signed-in identity**. The native login confirmation form starts sign-in. The registered callback verifies the provider response, establishes the external identity and rotates the local Session before redirecting to the configured application page. The page displays the verified issuer and subject, provides a native sign-out link and lets the signed-in user confirm their own identity. That form checks Session CSRF and rechecks the currently bound identity. The demonstration accesses only the current identity and performs no persistent business operation.

The default settings are `mode = "verified_identity"`, `after_login = "/"`, `after_logout = "/auth/login"`, `session_cookie = "yetlet-oidc"`, `session_ttl_seconds = 1800` and `session_capacity = 1000`. The redirect destinations are fixed local paths; request input cannot select an external redirect. The trusted provider is selected and discovered at startup, and receives no app Session cookie.

## Choose provider TLS trust

Existing constructors use `yetlet::auth::ProviderTrust::Default`. They use built-in roots and allow one additional certificate in `provider_ca_pem` (up to 16 KiB). To trust only a private set of roots, put the complete PEM text in the same field and pass `ProviderTrust::ExclusivePem` as the last constructor argument. This selection belongs to the application. Adding several certificates alone does not enable it.

- Use `OidcProvider::discover_with_trust(config, secrets, options, claim_options, trust)` for application-owned routes, or `Oidc::discover_with_trust` with Web options for the wrapper. With an account mapper use `Oidc::discover_with_mapper_and_trust(config, secrets, mapper, web_options, claim_options, trust)`.
- For a public native client use `NativeLoopbackClient::new_with_trust(config, options, claim_options, trust)`.
- Exclusive mode requires one or more PEM CA certificates within 256 KiB total. Include only certificate blocks separated by whitespace. Each certificate must assert CA basic constraints and permit certificate signing if it has key usage. A missing, empty or malformed bundle fails setup. Never include a private key.

Exclusive mode uses direct HTTPS without proxy discovery or fallback to built-in roots. Hostname and certificate verification still apply to discovery and every provider request, including pushed requests, JWKS, exchange, UserInfo, refresh and revocation. Configure browser trust separately. To rotate roots, deploy both trusted CAs during the overlap, then remove the old one. Rebuild the registration and retire affected local Sessions whenever trust changes.

## Extra scopes and login attributes

To request additional scopes and fetch UserInfo, add a separate table to the example settings. Register the requested scopes with the provider first.

```toml
[options.provider]
scopes = ["profile", "email"]
user_info = true
```

The default requests only `openid`. The SDK includes it once, removes duplicate scope tokens in order and rejects invalid tokens or a scope string over 16 KiB. Supply one token per entry. Use `refresh_enabled` in `[oidc]` to request `offline_access` with consent. Specifying that scope without enabling refresh fails configuration. Direct and pushed requests follow the same rules. A requested scope does not guarantee a returned attribute or give the caller permission to use application data.

Both identity modes expose the request’s verified snapshots through `OidcSession::claims()` on a protected request. The lower-level and native examples can call `login.claims()` directly. Read each source separately.

- `claims.id_token()` exposes attributes from the verified, signed ID token.
- `claims.user_info()` defaults to `None`. When enabled, the SDK requires a trusted HTTPS UserInfo endpoint with no embedded credentials, query or fragment. After ID-token verification it uses the access token once to fetch a JSON response. A missing or mismatched `sub`, bad response or timeout fails login before mapping or Session rotation. UserInfo never replaces ID-token attributes, even for identical names.
- Each `VerifiedClaims` reports its `source()`. Use `get("sub")` for a JSON value or `get_as::<Vec<String>>("groups")` for a typed result. A missing field gives `Ok(None)` for a typed lookup. An incompatible value gives a redacted error.

With UserInfo enabled, the two examples compare the standard `sub` values and show **Profile preview: available** only for a signed `example_preview` boolean of `true` and a UserInfo `groups` string array containing `previewers`. These two attributes are provider-specific. Configure the provider to issue them for your registration or expect **Profile preview: unavailable**. The examples show the profile decision without exposing the groups list. Keep private fields out of logs, Session cookies, HTML and hydration. By default refresh retains both observations. Opt into updated attributes as described below. Consult current local policy before any sensitive action.

## Map a username and roles at login

By default the username is the verified subject and roles are empty. To use
provider attributes, add these tables to the Web example's settings. Choose
claims your provider issues for this client and a username suitable for display.

```toml
[claim_mapping]
source = "id_token"

[claim_mapping.mapping]
username_claim = "preferred_username"
roles_claim = "report_roles"
```

The default `id_token` source uses the signed ID token. To use subject-bound
UserInfo instead, set `source = "user_info"` and enable `user_info = true` in
`[options.provider]` as above. Enabling UserInfo alone leaves the source unchanged.
Both selectors use one snapshot with no fallback. An absent or malformed custom
username fails login. See the [shared mapping rules](auth.md#username-and-roles-in-the-source-checkout)
for limits and invalid values.

The Web page and private CLI show a username when it differs from the subject.
When role mapping is enabled, the example allows a report preview if
`principal.has_any_role(&["report-reader", "report-editor"])` succeeds. Either
`"report-reader"` or `["viewer", "report-editor"]` in `report_roles` gives
**Report preview: allowed**. A missing claim gives no roles and **Report preview: denied**.
The example shows the decision only. It serves no report data. The issuer and
subject remain the account key in both identity modes.

### Update mapped attributes on refresh

The Web example passes `OidcClaimOptions` after `OidcWebOptions` to
`Oidc::discover_with_claim_options` or `Oidc::discover_with_mapper_and_claim_options`.
The standalone provider accepts
`OidcProvider::discover_with_claim_options(config, secrets, options, claim_options)`.
Existing `OidcClaimMapping` constructors and settings that omit `refresh` retain
the login snapshots, including their observation times (`login_snapshot`).

To update attributes on successful renewal, set `refresh_enabled = true` in
`[oidc]` and replace the mapping tables with the following. Configure the
provider to include these nested claims in each signed ID token.

```toml
[claim_mapping]
source = "id_token"
refresh = "on_refresh"

[claim_mapping.mapping]
username_claim_pointer = "/profile_data/display"
roles_claim_pointer = "/realm_access/roles"
```

`on_refresh` requires grant refresh. It requires a fresh verified ID token
for `id_token`, or a new subject-bound UserInfo response fetched with the
renewed access token for `user_info`. The other source keeps its previous
snapshot. Compare each source's `observed_at()` with the mapped Principal's
`claims_updated_at()`. The examples show the latter in Unix milliseconds.

A missing role path clears previous roles. A malformed role, missing required
username or failed source check ends continuity. Sign in again. Any ID token
returned during renewal must verify even when mapping from UserInfo.
A request's extracted claims are a snapshot. Use the Principal returned by
`recheck_identity().await?` for a sensitive operation and check current
application policy. A successful renewal preserves issuer, subject and any
bound local account and tenant.

## HTTPS callbacks, PAR and provider logout

For cross-site form submission and provider logout, replace the loopback callback and HTTP option in `[oidc]` with these settings. Register both public HTTPS URLs exactly with the provider. The example listens on plain loopback HTTP. Put a trusted HTTPS listener in front of it that preserves the public Host and Origin and restrict direct access to the private listener. Forwarded headers cannot choose the relying party's origin.

```toml
redirect_uri = "https://app.example/auth/callback"
response_mode = "form_post"
post_logout_redirect_uri = "https://app.example/auth/returned"
client_auth = "auto"
endpoint_policy = "same_origin"
require_par = true
```

Use distinct literal callback and logout-return paths on the same application origin, without query, fragment, route patterns or dot segments. Existing flat TOML files can omit the new options. Rust `OidcConfig` literals must supply the five added fields shown after `redirect_uri`, using their typed equivalents.

- **Client registration.** The default `auto` chooses `client_secret_basic` when advertised or when metadata is absent. It selects `client_secret_post` if only Post is supported among these methods. Choose either method explicitly to match a registration. Unsupported advertised combinations fail setup. An exchange failure never switches methods.
- **Endpoint trust.** The default `trusted_discovery` allows the trusted issuer to designate other HTTPS origins. Choose `same_origin` to require the issuer's origin for all used endpoints and exclude endpoint queries. The issuer and endpoint configuration are startup trust decisions.
- **Pushed authorization requests (PAR).** The client always uses an advertised PAR endpoint. The confidential server pushes the request and redirects with `client_id` and an opaque `request_uri`. Deliver the redirect before the earlier of the PAR reference expiry and the five-minute callback deadline. A reference delivered in time can complete after its PAR lifetime. The independent callback window runs from authorization start and never extends on delivery. Providers and local Sessions can impose shorter limits. Missing required PAR or failed PAR cannot fall back to a direct request. Direct authorization is available only when the endpoint is absent and neither metadata nor local settings require it. The local default is `require_par = false`.
- **Callback.** The default `query` accepts a GET bound to the pending Session. Selecting `form_post` accepts only a URL-encoded POST from the authorization endpoint origin, without query parameters. A missing or null Origin fails. The provider may use JavaScript to submit its form. Yetlet's own pages need none. Both modes bound input to 8192 bytes, consume the pending transaction once and check state and any returned issuer. The issuer parameter is mandatory when advertised.
- **Cookies.** Keep the main HTTPS Session cookie Secure, HttpOnly and SameSite=Lax. On a cross-site POST the browser normally omits it. The wrapper instead binds a separate host-only `<session_cookie>-callback` cookie to the original pending Session. This opaque cookie is Secure, HttpOnly, SameSite=None, scoped to the callback path and valid for at most five minutes. Blocking that cookie prevents completion. Successful login rotates the main Session. A retired Session cannot be resumed.

**Sign out** opens the local confirmation. Only a CSRF-checked POST destroys the local Session. By default the browser goes directly to `after_logout`. With a registered `post_logout_redirect_uri` and an advertised `end_session_endpoint`, the wrapper can then send the browser to the provider with a verified ID-token hint and fresh state. It binds the GET return using an independent host-only Secure, HttpOnly, SameSite=Lax `<session_cookie>-logout` cookie limited to the return path for at most five minutes. The return consumes that transaction and redirects to `after_logout`. Choose a cookie name that allows both applicable suffixes and narrow paths, avoiding the `__Host-` prefix when using these cookies.

Local logout holds even if the provider is unavailable, lacks logout support or the user cancels upstream. An upstream redirect is no guarantee of provider sign-out or token revocation. Keep protocol URLs, Location headers, request bodies, cookies and credentials out of logs, traces and hydration. In particular the logout redirect carries a sensitive hint. Authentication responses use `no-store`, confirmation pages use `same-origin` referrer policy and protocol redirects use `no-referrer`. The login and logout CSP form actions allow only self and the respective selected provider origin when applicable.

## Optional token revocation

To revoke an access token at Web sign-out, add this top-level table **before** `[options.provider]` in the settings file.

```toml
[options]
revoke_on_logout = "access_token"
```

Use `"refresh_token"` or `"both"` when `refresh_enabled = true` in `[oidc]`. This selection enables discovery of a trusted HTTPS revocation endpoint with no embedded credentials, query or fragment. The registration must support its configured client authentication there. Leaving out `revoke_on_logout` keeps logout local unless a separate provider logout redirect is configured. Setting only `options.provider.revocation_enabled` does not cause Web logout to revoke tokens.

After a valid sign-out POST the wrapper destroys the local Session before waiting for any in-flight renewal and attempting revocation. A missing requested token, rejection or timeout leaves the user signed out locally. The example returns HTTP 502 with a generic incomplete-revocation message and clears the cookie. It skips the provider logout redirect in this case. If all requested revocations are acknowledged, ordinary logout redirects continue. Anonymous or pending Sessions have no grant to revoke.

For `both`, the SDK requests refresh revocation first and then access revocation, even if the first attempt fails. Each request has a five-second connection limit and a 15-second total timeout with no retry. HTTP 200 acknowledges the request even for an already invalid token. It does not prove that the provider ended a browser session or revoked related grants. Cancellation can leave remote results unknown. Expiry, replacement, process exit and dropping a login only retire local state.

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

To exercise the [example mapper](../examples/auth_oidc.rs), keep `mode = "mapped"`, omit `[[oidc.accounts]]` and add this separate top-level table. The example checks both issuer and subject against one configured directory entry and constructs an account with a tenant. Replace the lookup with your live authority for dynamic admission.

```toml
[directory]
issuer = "https://identity.example/"
subject = "example-verified-subject"
account_id = "operator"
tenant = "example"
```

The private OIDC Session is process-local and uses the existing Memory provider. `OidcSession` is a request-bound extractor on protected routes. It exposes `csrf_token()` for native unsafe forms, `verify_csrf(submitted)` and asynchronous `recheck_identity()` to verify the originally resolved Session and external identity again before sensitive writes. Mapped mode also revalidates the current mapping and provides the account-specific `recheck()` method. Identity-only sessions reject account-specific rechecks. The application still checks local account validity, current resource access and performs its authoritative transaction. Recheck denies a retired Session even if an earlier extractor succeeded.

## Provider operations for application-owned routes

An application such as a WAF that already owns pending requests, local Sessions and account admission can use `OidcProvider` directly. Deserialize `OidcProviderConfig` with the same issuer, client ID, secret reference, callback and optional protocol settings above, excluding wrapper fields such as `mode`, `accounts`, local redirect targets and Session options. Choose `same_origin` for an issuer-only endpoint policy. Discover once with `OidcProvider::discover(config, secrets).await?` and keep that instance or its clones for the configuration generation.

The SDK generates login state and nonce independently from 32 random bytes each, encoded as 43 unpadded base64url characters. Logout uses a separate 32 random bytes encoded as 64 lowercase hexadecimal characters. Treat these values as opaque and compare them exactly through the SDK. Direct sign-in sends state and nonce in the authorization request. With PAR the provider receives them over the back channel.

The two operations below run in separate requests. The caller must persist the owned transaction privately before redirecting and atomically take it on a matching browser callback.

```rust
use std::time::Instant;
use yetlet::auth::oidc::{
    OidcCallback, OidcLogin, OidcProvider, OidcRequestError, OidcTransaction,
};

async fn start(provider: &OidcProvider)
    -> Result<(String, Instant, OidcTransaction), OidcRequestError>
{
    let start = provider.begin().await?;
    let redirect = start.try_redirect_url()?.to_owned();
    Ok((redirect, start.callback_deadline(), start.into_transaction()))
}

async fn complete(
    provider: &OidcProvider,
    pending: OidcTransaction,
    callback: OidcCallback,
) -> Result<OidcLogin, OidcRequestError> {
    provider.finish(pending, callback).await
}
```

Call `try_redirect_url()` immediately before handoff, without intervening asynchronous work. If a queue delays delivery, check `delivery_deadline()` again and discard expired starts. Only the provider knows when the browser arrived. For compatibility, `redirect_url()` remains unchecked and `expires_at()` aliases the earlier delivery deadline. Use `callback_deadline()` for the pending record. Direct requests have equal deadlines.

1. Validate local authority and CSRF before starting. Bind the transaction to the browser, active Session, deadline and configuration generation. If indexing by `start.state()`, also require an independent browser binding. Send only the redirect to the browser. Use `response_mode()` and `authorization_origin()` to enforce the selected callback method and origin policy.
2. Check authority, encoding, sizes, duplicate fields and browser binding before constructing `OidcCallback { state, code, iss, error }`. Consume the matching pending entry once before exchange. After completion, check that the Session and generation remain live. Use `login.identity().issuer()` and `login.identity().subject()` for admission. Apply your own Session lifetime cap using the verified ID-token expiration from `login.expires_at()`. Rotate the Session and check resource permissions independently.
3. If using provider logout, retain the optional `login.into_logout()` result privately. Retire local authority after CSRF verification before calling `provider.begin_logout(artifact)`. Bind its `into_transaction()` to a separate one-shot browser record with the supplied deadline before redirecting to `redirect_url()`. Use `logout_origin()` for the trusted form action. Consume the bound return once and call `provider.finish_logout(transaction, state)`. Only redirect to your fixed local destination.

To select scopes, UserInfo or revocation, call `OidcProvider::discover_with_options(config, secrets, options)` with `OidcOptions`. If `revocation_enabled` is true, you can retire local authority and consume the login with `login.revoke(RevocationTarget::Both).await` instead of consuming it with `into_logout()`. Import `RevocationTarget` from `yetlet::auth`. The provider creates no local Session and exposes no access or refresh credential. Use the built-in wrapper for automatic refresh or the independent [OAuth 2.0 guide](auth-oauth2.md) for service calls and Bearer-protected APIs.

### Renew an application-owned login

The [provider example](../examples/auth_oidc_provider.rs) uses an application-owned Memory Session, one fixed provider generation and an exact issuer and subject allowlist. Follow the [Keycloak steps](../examples/keycloak/README.md#renew-an-application-owned-login) to exercise its manual **Refresh** action.

1. Enable `refresh_enabled` on the registration and retain the complete `OidcLogin` privately after admission. Check `can_refresh()` before offering renewal. With refresh disabled it returns false, `refresh_due_at()` returns `None` and calling `refresh()` consumes the login and fails.
2. For scheduled renewal compare `Instant::now()` with `refresh_due_at()`. This is a suggested time based on the access-token lifetime. Enforce your own absolute Session deadline and ID-token expiry policy separately. The example allows an earlier manual renewal and requires a current ID token.
3. Verify the request and atomically take the sole login from the live Session. Release the store lock before `let renewed = login.refresh().await?;`. The original provider performs the exchange. Failure or cancellation leaves the Session without a login. Require fresh sign-in and never retry the consumed grant.
4. Before committing, recheck the same live Session and provider generation, deadlines, exact identity and current account admission. Discard late results after logout, replacement or expiry. The example rotates on sign-in and logout, checks the original Session on commit and replaces the provider and store together at restart. Recheck business permissions separately.

Read `renewed.identity()`, `principal()`, `claims()` and `expires_at()` without accessing raw credentials. A verified replacement ID token updates the expiry and any configured logout hint. If omitted, the previous expiry and hint remain unchanged. The default `login_snapshot` retains the original attributes even with a replacement token. The `on_refresh` policy requires a fresh observation from the selected source as described above. A replacement refresh token supersedes the prior one, and omission retains the existing one. Explicit revocation and provider logout each consume the login, so choose the required operation after retiring local authority.

## Optional provider grant refresh

Enable standard Refresh Token support by adding these keys within `[oidc]` (before any `[[oidc.accounts]]` tables):

```toml
refresh_enabled = true
session_ttl_seconds = 28800
```

Refresh is disabled by default. Enable the provider's offline access and refresh grant for the confidential client. The relying party adds `offline_access` and requests consent on sign-in. When explicitly enabled, a successful callback needs a valid refresh token and positive access-token `expires_in` before establishing the authenticated Session. Provider-specific offline-access and consent policies can deny this grant. The updated example displays the configured refresh setting on the protected page. With a short-lived provider access token, wait until renewal is due and reload the protected page or submit **Confirm identity** to exercise automatic refresh through ordinary request handling. The example requires no additional browser code.

The refresh deadline uses the provider's reported access-token lifetime and a lead time of up to 30 seconds, capped at half the lifetime. When a protected request or request-bound identity recheck reaches that deadline, the native relying party exchanges the private Refresh Token over the existing verified HTTPS connection. A returned ID token is verified against the original identity and authentication binding. The response may omit an ID token unless updating mapped attributes from that source. The original verified identity remains bound to the grant. A replacement Refresh Token supersedes the previous one. If the provider omits a replacement, the current credential remains in use. One exchange per Session can run at a time. Provider rejection, invalid responses, cancellation and uncertain exchange failures retire local authenticated continuity rather than retrying a potentially consumed credential. A subsequent protected request requires sign-in.

The local Session lifetime remains absolute, with its existing one-second through 30-day bounds. Refresh preserves the same Session ID, CSRF token, and original expiry. The eight-hour value above is an explicit application choice; the default remains 30 minutes. Only requests to protected routes or explicit rechecks can trigger refresh; idle Sessions do not run background exchanges. Logout, expiry, replacement and process restart discard local grant continuity. Only explicit logout can start the optional provider logout flow. Only a configured sign-out POST can request token revocation through the wrapper. Provider-side grant expiration, revocation and upstream account changes follow the provider's own policy. Local application admission and permissions remain authoritative, and mapped mode rechecks the current account before access.

The Refresh Token never enters a cookie, Principal or browser payload. The wrapper can retain the latest access token privately for configured revocation. Refresh never requests broader scopes. See the [refresh design](https://github.com/bohewu/yetlet/blob/master/docs/YT-319-OIDC-REFRESH-DESIGN.md) and [OIDC Core offline access and refresh](https://openid.net/specs/openid-connect-core-1_0.html#OfflineAccess).

## Boundary and qualification

This slice selects a single configured confidential provider using Authorization Code, S256 PKCE, signed RS256 ID Token verification, bounded state/nonce transaction, committed pending consumption and Session rotation. It verifies the issuer and subject pair, uses no token or credential in hydration, and stays native-only. Discovery metadata and client credentials are startup snapshots. Reconstruct the capability and retire affected Sessions on trust changes. The client checks the configured provider's JWKS at discovery and fetches fresh keys from that trusted endpoint for each ID-token verification, including refresh responses containing ID tokens. This supports signing-key rotation and makes key availability necessary for verification. There is no stale-key fallback. The wrapper uses its own absolute Session TTL, independent of the original ID-token expiry. Automatic upstream account-disable propagation, Redis-backed OIDC continuity and multi-provider policy require separate implementation and qualification. See the [provider and API design](https://github.com/bohewu/yetlet/blob/master/docs/YT-319-OIDC-OAUTH2-DESIGN.md).

SDK `1.0.0-rc.13` upgrades to `openidconnect` 4.1.1 and retires the historical verification-only workspace exception for `RUSTSEC-2023-0071`. The optional SDK relying party performs RSA public signature verification and no RSA private-key signing or decryption. Affected dependency versions, downstream audit and production deployment qualification are tracked separately. See [YT-319 design](https://github.com/bohewu/yetlet/blob/master/docs/YT-319-AUTH-OIDC-DESIGN.md), [identity mode revision](https://github.com/bohewu/yetlet/blob/master/docs/YT-319-OIDC-IDENTITY-MODE-DESIGN.md) and [CI security review](https://github.com/bohewu/yetlet/blob/master/docs/CI-SECURITY-REVIEW.md).

## Native CLI sign-in with a loopback redirect

The [packaged CLI example](../examples/auth_oidc_loopback.rs) uses a separate **public native client**. Register Authorization Code with S256 PKCE, query responses, RS256 ID tokens and `token_endpoint_auth_method = none`. The trusted HTTPS issuer must advertise public client authentication (`none`) and serve the selected endpoints on its own origin. Keep the client secret field empty. Register `http://127.0.0.1/callback` with [RFC 8252 loopback port handling](https://www.rfc-editor.org/rfc/rfc8252#section-7.3). The provider must allow the port chosen by the OS at each sign-in and match the IP literal and path exactly. For IPv6 register `http://[::1]/callback` and pass `--ipv6`.

Run from a private terminal on the same machine as the browser. Replace the issuer and client ID with your registration.

```sh
cargo run --locked -p yetlet --features auth-oidc --example auth_oidc_loopback -- https://identity.example/ example-native
```

The example passes the authorization URL as one argument to `xdg-open`. Use `--browser PROGRAM` to select a trusted browser executable or system opener, such as `/usr/bin/open` on macOS. Supply only the executable path, without shell commands or extra arguments. Keep the URL private, including browser history and local process arguments. For a private HTTPS issuer, set `YT_OIDC_PROVIDER_CA` to the path of a trusted PEM root certificate. Configure browser trust separately.

Sign in and approve the request in the browser. The plain callback page acknowledges receipt only. Check the terminal for the verified issuer and subject after state, issuer, PKCE and ID-token verification including the nonce. The listener closes on the matching callback, cancellation or expiry. Press Ctrl-C to cancel. The default 180-second limit covers discovery through sign-in verification. Use `--timeout-seconds 1..300` to select another limit. This limit includes an opted-in UserInfo request. Use `try_authorization_url()` immediately before opening the browser. The PAR delivery deadline limits this handoff. Once delivered, the listener waits until the independent callback deadline, bounded by the overall operation timeout. Subsequent renewal and revocation have their own request timeouts. Denial and timeout exit with an error. Timeout shares the service-unavailable error. Close the tab and start again for a fresh transaction.

Add `--refresh-once` to request `offline_access` with consent and try one immediate renewal. Enable the refresh grant at the provider for this option. If no refresh grant is issued, sign-in still succeeds and the example reports that another sign-in will be needed. A successful renewal preserves the verified issuer and subject. A returned ID token must verify against the original binding. An ID token is required for `on_refresh` mapping from that source. The client retains a replacement refresh token when issued. A failed or cancelled exchange retires the credentials. Sign in again to recover.

For the same preview policy as the Web example, pass each extra scope separately and enable UserInfo. This command also requests one renewal and revokes both current credentials before exit.

```sh
cargo run --locked -p yetlet --features auth-oidc --example auth_oidc_loopback -- https://identity.example/ example-native --scope profile --scope email --user-info --refresh-once --revoke both
```

To use the report policy, add `--username-claim preferred_username --roles-claim report_roles`
to the command. The source defaults to `id_token`. For the UserInfo version,
include both `--user-info` and `--claim-source user_info`. To use the nested
example above, replace the literal selectors with
`--username-claim-pointer /profile_data/display --roles-claim-pointer /realm_access/roles`.
Use `--refresh-once --claim-refresh on_refresh` for a fresh observation.
The default is `login_snapshot`. The CLI calls
`NativeLoopbackClient::new_with_claim_options(config, options, mapping)` and
shows the mapped time and preview decision again after renewal. After failed
or cancelled renewal, treat retained snapshots as historical and sign in again.

Register public client authentication at the revocation endpoint for `--revoke`. Choose `access_token`, `refresh_token` or `both`. A requested refresh credential requires `--refresh-once` and an issued grant. A failed renewal stops the example with retired credentials. After a successful renewal, revocation uses the replacement credentials. Without a refresh grant, `both` reports `MissingToken` for refresh and still attempts access revocation.

Calling `login.revoke(target).await` consumes the whole login even for a single target. The report has separate `access` and `refresh` results. An unrequested target gives `None`. A missing credential, unconfigured endpoint, rejection or transport failure produces a redacted error. The CLI exits unsuccessfully for any incomplete requested revocation. Retiring credentials cannot recall copies already made by an application.

The example prints identity and status only. The application owns the in-memory login and decides resource permissions. Use `access_token()` only for the intended resource server and check `access_token_expires_at()` for expiry. Without `--revoke`, exiting drops local credentials without revoking the provider grant or ending the browser session.
