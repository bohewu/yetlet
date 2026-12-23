# OAuth 2.0 service clients and protected APIs

**Source checkout only (YT-319).** Enable `auth-oauth2` for native `yetlet::auth::oauth2`. The two roles work independently. A confidential service uses Client Credentials to obtain a Bearer access token. A resource server authenticates Bearer tokens on selected Axum routes. Neither role needs a browser, OIDC, HTML or Session. For interactive sign-in, see the [OIDC guide](auth-oidc.md). This checkout leaves the published reader edition unchanged.

## Run a service request

The [example](../examples/auth_oauth2.rs) combines both roles for one request. It calls the configured provider over HTTPS, then sends the credential to a fixed in-process Axum route using Tower. It opens no API listener and prints only the HTTP status.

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

An enabled assignment with matching client, subject and scope returns 200. Set `enabled = false` and repeat with a valid grant to see the application deny access with 403. The policy is a startup snapshot in this example. Recheck live assignments and resource permissions on every operation when they can change.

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

## Protect selected routes

Build `ResourceServer::new(config, secrets).await?` once. Apply `api.protect(routes)` to already registered private routes and merge public routes separately. The gate also covers handlers without extractors. Only a single Authorization Bearer header is accepted, with a token of at most 16 KiB. Cookies, form fields and query parameters cannot authenticate an API request.

| Outcome | HTTP response |
| --- | --- |
| Missing or invalid credential | 401 with a Bearer challenge |
| Provider unavailable during validation | 503 |
| Authenticated caller denied by the example policy | 403 |

The `VerifiedAccessToken` extractor supplies a verified Principal, client ID, scopes and expiry. The [Auth](auth.md) identity uses the verified issuer and subject with authentication name `oauth2` and no tenant. Application code decides account admission, scope requirements and current resource permissions. For other native integrations, `api.validate(token).await` checks the credential directly. The caller then owns request parsing and enforcement.

These profiles cover confidential service grants and Bearer access only. Authorization server operation, other grants, automatic token forwarding and production qualification are outside this slice. See the [YT-319 design](../../../docs/YT-319-OIDC-OAUTH2-DESIGN.md).
