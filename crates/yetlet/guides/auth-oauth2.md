# OAuth 2.0 authorization code, device clients, services and protected APIs

**Source checkout only (YT-319).** Enable `auth-oauth2` for native `yetlet::auth::oauth2`. Choose Authorization Code with PKCE when a native application can launch a browser, device authorization when it cannot, or Client Credentials for a confidential service. A resource server validates Bearer tokens on selected Axum routes. These roles work independently of OIDC, HTML and Session. For interactive sign-in, see the [OIDC guide](auth-oidc.md). This checkout leaves the published reader edition unchanged.

## Choose provider TLS trust

Existing constructors use `yetlet::auth::ProviderTrust::Default`, with built-in roots plus an optional single certificate in `provider_ca_pem` (16 KiB maximum). To use only a private CA bundle, set that field to its PEM text and pass `ProviderTrust::ExclusivePem` as the final argument to the constructor for each role.

| Role | Constructor |
|---|---|
| Authorization code | `AuthorizationCodeClient::new_with_trust(config, redirect_uri, secrets, trust)` |
| Public loopback | `NativeCodeLoopbackClient::new_with_trust(config, callback_path, ipv6, trust)` |
| Device grant | `DeviceAuthorizationClient::new_with_trust(config, secrets, revocation_endpoint, trust)` |
| Service grant | `ClientCredentials::new_with_trust(config, secrets, revocation_endpoint, trust)` |
| API validation | `ResourceServer::new_with_trust(config, secrets, mapping, trust)` |

Await all except the public loopback constructor. Use `None` for an unused revocation endpoint and `ClaimMappingConfig::default()` for default API mapping. Exclusive trust requires a nonempty bundle of PEM CA certificates of at most 256 KiB total. Each must assert CA basic constraints and permit certificate signing if key usage is present. Invalid input fails setup. Provider calls use direct HTTPS with hostname verification, without proxy discovery or additional roots. This includes refresh, revocation, JWKS and introspection. Browser trust and the application's own API connection are configured separately.

## Authorize a native application in a browser

Register a public native client with S256 PKCE and the loopback redirect `http://127.0.0.1/callback`. The provider must allow the port to vary. For IPv6 register `http://[::1]/callback` and add `--ipv6`. The [Code CLI](../examples/auth_oauth2_code.rs) binds an ephemeral port before opening the browser. It sends the same exact redirect URI at authorization and exchange. Keep client secrets out of native installations.

Save the following as `code.json` with your trusted registration settings. Configure `expected_issuer` to match the provider's exact authorization response `iss`. Omit it only for a provider that omits `iss`. An unexpected issuer fails the check. The optional `revocation_endpoint` makes this example retire and revoke its retained credentials before normal exit.

```json
{
  "authorization_endpoint": "https://identity.example/authorize",
  "token_endpoint": "https://identity.example/token",
  "revocation_endpoint": "https://identity.example/revoke",
  "expected_issuer": "https://identity.example",
  "client_id": "report-desktop",
  "scopes": ["reports.read"]
}
```

```sh
cargo run --locked -p yetlet --no-default-features --features auth-oauth2 --example auth_oauth2_code -- code.json --timeout-seconds 180
```

The default opener is `xdg-open`. Pass `--browser /path/to/trusted-opener` to select a program that accepts a single URL argument without a shell. Protect the browser history and process arguments. Keep the authorization URL, callback query, verifier, codes and tokens out of logs. Review the provider and requested access in the browser. Denial ends the flow without exchange. Ctrl-C cancels locally. The listener closes on cancellation, timeout (1–300 seconds) or receipt of a matching callback, before code exchange.

Set `scopes` to the provider's allowed values, including any required offline scope for renewal. Duplicate values are removed in order. The CLI adds no `openid` scope, requires no ID token and creates no authenticated session. Add `--refresh-once` to retain an optional refresh credential and exchange it once without asking for more scopes. This flag controls `refresh_enabled` in the example. A provider can grant access without issuing a refresh token. Failed or cancelled Code renewal retires both credentials.

An access grant alone gives no verified claims. Use `grant.access_token()` while available, observing `access_token_expires_at()`, only for an intended API that checks the token against its own [validation profile](#choose-the-api-validation-profile). The requested scopes, actual grant and application requirements can differ. The CLI makes no API request. The [service example](../examples/auth_oauth2.rs) demonstrates the resource boundary and a local policy.

### Use a fixed registered callback

For an application that owns its callback route, construct `AuthorizationCodeClient::new(config, redirect_uri, secrets).await?` with the exact registered HTTPS URL or an explicit HTTP loopback IP and port. Use a fixed path without query or fragment. A public registration omits both secret reference and authentication method. A confidential server supplies `client_secret_ref` through its configured `SecretProvider` and selects `client_secret_basic` (the default with a secret) or `client_secret_post`. Keep this registration and the original client instance for the entire flow.

1. Call `client.begin()?` on user action. Bind `start.state()` to the initiating browser session and store `start.into_transaction()` once on the server with its original five-minute expiry. Obtain the redirect from `start.authorization_url()` before consuming the start.
2. On the registered route, strictly parse the bounded callback query, rejecting duplicates and malformed encoding. Check the browser binding and take the matching transaction once. Build `AuthorizationCodeCallback` from `state`, optional `iss` and exactly one of `code` or `error`.
3. Call `client.finish(transaction, callback).await?` once. The SDK checks ownership, state, deadline and issuer, then uses the original S256 verifier and registration to exchange a successful code. Start a fresh flow after failure. Never take an endpoint, client registration or redirect URI from callback fields.

## Authorize a device from a CLI

Use the [native CLI example](../examples/auth_oauth2_device.rs) with a provider that supports RFC 8628 and a public client registered for the device grant. Save this as `device.json`, substituting the provider's trusted HTTPS endpoints, client ID and allowed scopes. Supply `"scopes": []` to omit the scope parameter.

```json
{
  "device_authorization_endpoint": "https://identity.example/device",
  "token_endpoint": "https://identity.example/token",
  "client_id": "report-terminal",
  "scopes": ["reports.read"]
}
```

From a private terminal at the checkout root, start authorization explicitly.

```sh
cargo run --locked -p yetlet --no-default-features --features auth-oauth2 --example auth_oauth2_device -- device.json
```

Open the displayed URI yourself on a trusted device. Check the provider's domain, enter the user code from your own terminal and review the requested access before approving. Keep the instructions private. The CLI opens no browser and prints no device or token credentials. It exits after approval, denial or expiry. Press Ctrl-C to cancel local polling.

To try renewal, enable refresh for the registration and include any provider-required offline scope (for example, `offline_access`) in `scopes`. Run the same command with `--refresh-once` after `device.json`. This flag controls `refresh_enabled` in the example. With the flag, the CLI exchanges an issued refresh token once immediately after approval. If the provider issues none, authorization still succeeds. Without the flag, the client discards any refresh token. Grants live in memory only. Set `YT_OAUTH_DEVICE_REVOCATION_ENDPOINT` to the trusted registration’s HTTPS revocation endpoint to request revocation on normal completion. Otherwise the CLI simply drops the grant.

Public clients omit `client_secret_ref` and `client_auth`. Only for a confidential deployment that can protect a secret, add a `client_secret_ref` name to trusted settings and supply its value through `YT_OAUTH_CLIENT_SECRET`. The default `auto` selects Basic. Set `client_auth` to `client_secret_post` if required by the registration. Never ship a shared secret in a distributed CLI. Optional `provider_ca_pem` adds a trusted CA certificate.

### Use the device grant in an application

Construct `DeviceAuthorizationClient::new(config, secrets).await?` with a `DeviceAuthorizationConfig` and a secret provider. Call `client.begin().await?` on user request. Show `verification_uri()` and `user_code()` only to that user. If you offer the optional `verification_uri_complete()` shortcut, still show the code for comparison. Await `pending.poll()` once. The SDK observes the polling interval, handles pending and slow-down responses, and stops at the original deadline. Dropping the future cancels polling.

Check the returned `DeviceGrant` deadline with `expires_at()`. Use `secret()` only for a trusted API request. With `refresh_enabled` set to true and `can_refresh()` true, call `grant.refresh().await?` to renew. A successful exchange replaces the access token and retains the previous refresh token if the provider omits a replacement. A failed or cancelled exchange retires the refresh credential. Start a new user-approved flow when renewal is unavailable and access expires. Your application owns identity, sessions and permission decisions.

## Run a service request

The [example](../examples/auth_oauth2.rs) combines both roles for one request. It calls the configured provider over HTTPS, then sends the credential to a fixed in-process Axum route using Tower. It opens no API listener and prints the HTTP status. To request revocation after the call, add `revocation_endpoint = "https://identity.example/revoke"` **before** the first table in `base.toml`. The example then also reports the revocation outcome.

Use a confidential service registration allowed to request `reports.read` for the reports audience. Configure the provider to issue that audience for this grant. Replace the example URLs, issuer, identifiers and expected service subject with your registration. Store these settings in `base.toml` alongside an empty `development.toml` overlay.

```toml
[client]
token_endpoint = "https://identity.example/token"
client_id = "report-worker"
client_secret_ref = "report-client"
client_auth = "client_secret_basic"
scopes = ["reports.read"]

[resource]
issuer = "https://identity.example/"
audience = "https://reports.example"

[resource.validation]
mode = "jwt"
jwks_uri = "https://identity.example/keys"

[policy]
client_id = "report-worker"
subject = "service-account-42"
enabled = true
```

Supply `YT_OAUTH_CLIENT_SECRET` from a protected secret source. The example uses `SettingsSecrets` to resolve the configured reference. The additional `config` feature loads the example settings. Applications supplying typed configuration directly need only `auth-oauth2`.

```sh
YT_OAUTH_APP_ENVIRONMENT=Development cargo run --locked -p yetlet --no-default-features --features auth-oauth2,config --example auth_oauth2 -- /path/to/settings
```

An enabled assignment with matching client, verified `sub` and `reports.read` returns 200. To require a custom string attribute as well, add `department = "finance"` to `[policy]`. An absent, mistyped or different department then returns 403. Set `enabled = false` and repeat with a valid grant to see the application deny access with 403. The policy is a startup snapshot in this example. Recheck live assignments and resource permissions on every operation when they can change.

### Require a report role

To require a role in addition to the assignment and scope checks, add
`required_role = "report-reader"` inside the existing `[policy]` table. Add a
separate table to select claims from the verified access token or introspection
response.

```toml
[claim_mapping]
username_claim = "preferred_username"
roles_claim = "report_roles"
```

For a nested role array replace `roles_claim` with
`roles_claim_pointer = "/realm_access/roles"`. For a nested username replace
`username_claim` with `username_claim_pointer = "/profile/display"`.
The [Keycloak sample](../examples/keycloak/README.md) shows how to configure
a service audience, scope and introspection registration.

The example passes `yetlet::auth::ClaimMappingConfig` to
`ResourceServer::new_with_claim_mapping_config(config, secrets, mapping)`.
The previous `new_with_claim_mapping` constructor still accepts literal keys.
The default
username is the subject and role mapping is disabled. The application can read
`token.principal().username()` for display. It still checks the verified subject
for the assignment. A missing or invalid custom username or malformed role
claim rejects the credential with 401.

The handler checks `principal.has_role(role)` when a role is required.
Both `"report-reader"` and `["report-reader", "auditor"]` satisfy this check.
If the claim is missing or role mapping is disabled, the Principal has no roles
and the requirement fails with 403. See the
[shared mapping rules](auth.md#username-and-roles-in-the-source-checkout).
Each protected request uses that validation's claims. The example prints
the local `claims.observed_at()` time in Unix milliseconds, even if the
provider attributes are unchanged. A signed JWT keeps its
issued attributes until replaced. Active introspection can return different
attributes on the next request. Keep checking current application permissions
independently.

## Choose the API validation profile

Select exactly one mode. A failed check never tries the other mode. The token cannot choose the issuer, audience or verification endpoint.

- **JWT** accepts the RS256 subset of RFC 9068 with `typ` of `at+jwt` or `application/at+jwt`. It requires an exact issuer, a subject, the configured audience, `client_id`, `jti`, `iat` and `exp`. It checks optional `nbf` and scope and requires a unique compatible public signing key from the configured JWKS. Verification fetches fresh keys with no stale fallback. JWT setup requires the built-in AWS LC provider for `jsonwebtoken` 12. Resolve incompatible process-level crypto provider or Cargo feature choices in the application. Yetlet does not install a replacement.
- **Introspection** treats the credential as opaque and makes a confidential RFC 7662 request on each validation. The provider must return `active = true`, Bearer token type, exact issuer, subject, matching audience, client ID and unexpired `exp`. It also checks any returned `iat`, `nbf` and scope. Only use a provider that reports active Bearer **access** tokens for this resource. A token type hint alone cannot distinguish a refresh credential or ID token.

For introspection, replace the entire `[resource.validation]` table with this one and supply `YT_OAUTH_INTROSPECTION_SECRET` for the API's separate registration.

```toml
[resource.validation]
mode = "introspection"
endpoint = "https://identity.example/introspect"
client_id = "reports-api"
client_secret_ref = "reports-introspection"
client_auth = "client_secret_post"
```

Both profiles reject expired or future-dated credentials and sender-constrained `cnf` claims. Neither profile turns an OIDC identity into API access. Expect provider availability to affect requests. Configure HTTPS endpoints explicitly without userinfo, query or fragment. Optional `provider_ca_pem` in `[client]` or `[resource]` adds one trusted certificate for that role. Provider HTTP calls have a five-second connection timeout, a 15-second request timeout and a 256 KiB response limit, with redirects and automatic retries disabled.

## Keep service credentials private

Call `ClientCredentials::new(config, secrets).await?` at setup, then `client.acquire().await?` for a grant. The client requests only the configured scopes. For both confidential registrations, `client_auth` defaults to `auto`, which selects Basic without discovery. Set `client_secret_basic` or `client_secret_post` to match the registration. Credentials are resolved at startup. Rebuild the client after rotating them.

A usable response requires a Bearer access token and positive `expires_in`. The returned `ServiceAccessToken` has a monotonic `expires_at()` measured from the start of the grant request. The application owns caching and reacquisition. Expose `secret()` only to build the sensitive Authorization header for the intended API. For network calls enforce HTTPS, a trusted destination and no credential forwarding across redirects. Keep credentials, headers and token responses out of logs, browser state and error bodies.

## Retire a grant and request revocation

For service and device registrations, `new_with_revocation(config, secrets, Some(endpoint)).await?` binds the trusted HTTPS endpoint at startup. The original `new` constructors leave revocation disabled. Code clients take the endpoint in `AuthorizationCodeConfig`. Keep endpoint settings under the same control as the registration. No revoke call accepts an arbitrary URL or credential.

Use `grant.revoke(RevocationTarget::Both).await` to request refresh and access revocation, in that order. Import `RevocationTarget` from `yetlet::auth`. The examples select `AccessToken` when they hold only access. Choosing `RefreshToken` alone also consumes the entire local grant. Dropping a grant without calling `revoke` performs no network request. Application copies remain the application's responsibility.

Check `report.refresh` and `report.access` independently. An unrequested kind is `None`. A requested kind returns `Some(Ok(()))` for provider acknowledgement, including an already-invalid token, or a redacted error (`MissingToken`, `NotConfigured`, `Rejected` or `Unavailable`). Failure of the first request still permits the second. Cancellation retires local ownership and can leave remote outcomes unknown. There is no automatic retry. Acknowledgement does not establish provider logout or revocation of related credentials.

## Protect selected routes

Build `ResourceServer::new(config, secrets).await?` once. Apply `api.protect(routes)` to already registered private routes and merge public routes separately. The gate also covers handlers without extractors. Only a single Authorization Bearer header is accepted, with a token of at most 16 KiB. Cookies, form fields and query parameters cannot authenticate an API request.

| Outcome | HTTP response |
| --- | --- |
| Missing or invalid credential | 401 with a Bearer challenge |
| Provider unavailable during validation | 503 |
| Authenticated caller denied by the example policy | 403 |

The `VerifiedAccessToken` extractor supplies a verified Principal, client ID, scopes and expiry. The [Auth](auth.md) identity uses the verified issuer and subject with authentication name `oauth2` and no tenant. Application code decides account admission, scope requirements and current resource permissions. For other native integrations, `api.validate(token).await` checks the credential directly. The caller then owns request parsing and enforcement.

Read `token.claims()` only after successful validation. Its `source()` identifies `OAuth2Jwt` or `OAuth2Introspection`. The example checks `token.principal().subject()` and, when configured, `claims.get_as::<String>("department")`. Typed access distinguishes a missing claim (`Ok(None)`) from an incompatible value (`Err`). Provider attributes can be sensitive. Select only necessary fields, keep them out of logs and client state, and apply local authorization independently. Only explicit role mapping populates roles. The Principal has no tenant.

Authorization server operation, additional grants, automatic token forwarding and production qualification are outside this slice. For the service and resource server profiles, see the [YT-319 design](../../../docs/YT-319-OIDC-OAUTH2-DESIGN.md).
