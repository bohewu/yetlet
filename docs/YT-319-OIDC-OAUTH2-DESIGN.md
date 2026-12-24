# YT-319 — Reusable OIDC provider and OAuth 2.0 API access

**Selected implementation contract.** Source baseline `55aa9cc9ac68b840c874f19ea632a68472b51bd1`. The existing [configured relying party](YT-319-AUTH-OIDC-DESIGN.md), [identity modes](YT-319-OIDC-IDENTITY-MODE-DESIGN.md) and [refresh contract](YT-319-OIDC-REFRESH-DESIGN.md) remain the basis for the SDK wrapper. The WAF comparison at `78fd91c6a973eb3791a675b0d3eee16c246fb188` establishes a second consumer of provider operations with its own routes, pending transactions, local authority and Sessions. This checkout will expose that reusable protocol boundary, support query and form_post responses, and add independently selectable OAuth 2.0 API client and resource-server roles. Separate API and Security design reviews must accept this contract before runtime edits. This is a source-only SDK change. WAF migration, an authorization server, additional grants, federation, sender-constrained access tokens, external deployment and production qualification are outside this slice.

## Shared native client boundary (t2)

Keep the existing default-off `auth-oidc` and add default-off `auth-oauth2` within the same SDK package. `auth-oauth2` depends on native Auth and Secrets and the necessary native HTTP/Serde dependencies, independently of OIDC, HTML and Session. Use `openidconnect = 4.1.0` for OIDC and `oauth2 = 5.0.0` for OAuth requests, with defaults disabled and reqwest/rustls TLS. Select `jsonwebtoken = 12.0.0`, defaults disabled, feature `aws_lc_rs`, for JWT access-token verification only. Keep all these dependencies and APIs off the default Core and Browser/Wasm graphs. Existing `auth-oidc` retains its current feature dependencies. There are no new packages.

Under `yetlet::auth`, export the common deserializable enum `ClientAuthMethod` (`Auto`, `ClientSecretBasic`, `ClientSecretPost`, snake_case settings, default `Auto`). The private `auth::oauth_client` module is shared by both features. Its minimal crate-private contract is as follows. `url::Url`, HTTP request and response types can be taken from OAuth2's reexports.

```rust
// Private module; the enum alone is reexported from auth.
pub enum ClientAuthMethod { Auto, ClientSecretBasic, ClientSecretPost }
pub(crate) enum ClientError { InvalidConfiguration, Unavailable, InvalidResponse }
pub(crate) struct NativeHttp;
impl NativeHttp {
    pub(crate) fn new(ca_pem: Option<&str>) -> Result<Self, ClientError>;
    pub(crate) async fn send(&self, request: oauth2::HttpRequest)
        -> Result<oauth2::HttpResponse, ClientError>;
}
pub(crate) fn select_client_auth(
    requested: ClientAuthMethod, advertised: Option<&[String]>,
) -> Result<oauth2::AuthType, ClientError>;
pub(crate) fn authenticated_form(
    endpoint: &oauth2::url::Url, auth: &oauth2::AuthType,
    client_id: &str, secret: &str, fields: &[(String, String)],
) -> Result<oauth2::HttpRequest, ClientError>;
```

The signatures describe the cross-task interface, with `NativeHttp` holding a private reqwest client and implementing `oauth2::AsyncHttpClient` for the maintained library's `request_async`. Enforce HTTPS, verified TLS, one optional explicitly trusted CA certificate (up to the existing 16 KiB setting limit), 5-second connect and 15-second request timeouts, disabled redirects, disabled automatic retries, and a 256 KiB bound on actual response bytes. Apply the bounds while reading, including chunked responses. Mark credential-bearing Authorization headers sensitive and redact all transport, response and parsing failures. Only configured or validated-discovery endpoints reach this client. The existing application's SecretProvider resolves confidential credentials once at setup using a bounded timeout; the helpers must never log the secret or expose it to browser state.

`Auto` selects Basic if advertised or metadata is absent, otherwise Post if advertised, otherwise fails setup. Explicit Basic or Post must appear in an advertised methods list when supplied; absent metadata permits an explicitly configured method based on the operator's client registration. For OAuth endpoints supplied directly without discovery, Auto selects Basic. The selected method is fixed for the lifetime of the client. Use `AuthType::BasicAuth` or `AuthType::RequestBody` with OAuth2/OpenIDConnect's typed clients. For PAR, the common form helper encodes the credentials exactly as [RFC 6749 section 2.3.1](https://www.rfc-editor.org/rfc/rfc6749.html#section-2.3.1) requires, including form encoding before Basic encoding; with Post it adds `client_id` and `client_secret` as form pairs. Reject duplicate/reserved credential parameters supplied by callers and do not send both methods. In browser authorization requests the public client identifier is present and the client secret is absent. Endpoint failure cannot trigger another auth method.

## Provider protocol independent of application Session (t3)

Public module remains `yetlet::auth::oidc`. Introduce `OidcProviderConfig`, with public fields and deserialization rejecting unknown fields. Required fields are the existing strings `issuer`, `client_id`, `client_secret_ref`, `redirect_uri`. Optional fields and defaults are below. Keep the existing `OidcConfig` flat settings format and fields, adding the same optional provider fields. The wrapper internally constructs the provider configuration and retains its current `mode`, `accounts`, `after_login`, `after_logout`, `session_cookie`, `session_ttl_seconds` and `session_capacity` defaults. Existing documented TOML settings continue to load. Rust struct literals in checkout callers must explicitly supply the new fields.

| Field | Type and default |
| --- | --- |
| `client_auth` | `ClientAuthMethod`, `Auto` |
| `require_par` | `bool`, `false` |
| `response_mode` | `OidcResponseMode` (`Query`, `FormPost`), `Query`, snake_case |
| `endpoint_policy` | `OidcEndpointPolicy` (`TrustedDiscovery`, `SameOrigin`), `TrustedDiscovery`, snake_case |
| `post_logout_redirect_uri` | `Option<String>`, `None` (local logout remains the default) |
| `refresh_enabled` | `bool`, `false` |
| `allow_insecure_local_http` | `bool`, `false` |
| `provider_ca_pem` | `Option<String>`, `None` |

Select the registered callback path from `redirect_uri`, allowing safe configured application paths for WAF-owned routes. The built-in wrapper retains fixed `/auth/login` and `/auth/logout` and the historical `/auth/callback` when configured; its callback and optional logout-return path derive from registered URIs. Reject unsafe paths, route-pattern syntax (including `{`, `}`, `*`), dot segments, empty interior path segments, reserved route collisions and conflicting logout-return paths. Preserve the prior exact authority, scheme, local redirect path and issuer validation. Both registered return URIs must use the same configured RP origin, omit userinfo, query and fragment, and have a path matching the actual registered route. FormPost or configured provider logout requires HTTPS even when local HTTP is enabled. Query-only mode with local-only logout retains the explicit direct `127.0.0.1` HTTP development exception. Provider hostnames (including browser authorization and logout endpoints) must differ from the RP hostname. Forwarded headers never choose trust or return URLs.

Public protocol operations and artifacts have the following boundary. Each opaque result uses private fields and redacted or absent Debug; no serialization or View conversion. The provider handle is cheaply cloneable; transaction, result, and logout artifacts are owned and single-use. The following signatures are the public contract (private implementation members omitted).

```rust
#[derive(Clone)]
pub struct OidcProvider;
pub struct OidcStart;
pub struct OidcTransaction;
pub struct OidcLogin;
pub struct OidcLogout;
pub struct OidcLogoutStart;
pub struct OidcLogoutTransaction;

pub struct OidcCallback {
    pub state: String,
    pub code: Option<String>,
    pub iss: Option<String>,
    pub error: Option<String>,
}
impl OidcProvider {
    pub async fn discover(config: OidcProviderConfig, secrets: &dyn SecretProvider)
        -> Result<Self, OidcSetupError>;
    pub fn response_mode(&self) -> OidcResponseMode;
    pub fn authorization_origin(&self) -> &str;
    pub fn logout_origin(&self) -> Option<&str>;
    pub async fn begin(&self) -> Result<OidcStart, OidcRequestError>;
    pub async fn finish(&self, transaction: OidcTransaction, response: OidcCallback)
        -> Result<OidcLogin, OidcRequestError>;
    pub fn begin_logout(&self, logout: OidcLogout)
        -> Result<OidcLogoutStart, OidcRequestError>;
    pub fn finish_logout(&self, transaction: OidcLogoutTransaction, state: &str)
        -> Result<(), OidcRequestError>;
}
impl OidcStart {
    pub fn redirect_url(&self) -> &str;
    pub fn state(&self) -> &str;
    pub fn expires_at(&self) -> std::time::Instant;
    pub fn into_transaction(self) -> OidcTransaction;
}
impl OidcLogin {
    pub fn identity(&self) -> &VerifiedIdentity;
    pub fn expires_at(&self) -> std::time::SystemTime;
    pub fn into_logout(self) -> Option<OidcLogout>;
}
impl OidcLogoutStart {
    pub fn redirect_url(&self) -> &str;
    pub fn state(&self) -> &str;
    pub fn expires_at(&self) -> std::time::Instant;
    pub fn into_transaction(self) -> OidcLogoutTransaction;
}
```

The original `VerifiedIdentity` exact issuer and subject getters remain. `OidcLogin::expires_at` exposes the verified ID-token expiration so a caller can apply its own local lifetime cap. Lower-level consumers can own an `OidcTransaction` inside their private store, copy only the redirect URL, state and deadline needed for browser handling, and consume it once after checking their own browser binding and configuration generation. The callback input has only bounded protocol fields; provider finish validates state, issuer, error and code, and performs exchange and maintained token verification. The transaction is associated with the exact provider instance (clones share it) to prevent cross-configuration completion. The opaque login result contains the optional refresh grant and logout artifact internally; only the wrapper uses the private refresh path. No access token or refresh token getter is exposed on this OIDC API. Lower-level callers own route authority, CSRF, state storage/consumption, local Session lifetime, mapping, revocation and generation checks. The provider neither requires nor creates a Session. There is one implementation of discovery, PAR, callback verification, code/refresh exchange and token verification shared with `Oidc`.

Retrieve discovery from the configured issuer's well-known OIDC metadata URL using the bounded native client. Parse typed Core metadata and the required extension fields (`pushed_authorization_request_endpoint`, `require_pushed_authorization_requests`, `authorization_response_iss_parameter_supported`, `end_session_endpoint`). Validate the exact issuer and every used endpoint before fetching JWKS or sending credentials; do not use a discovery helper that fetches an unchecked metadata URL. Require the supported code response and RS256; reject a selected response mode excluded by advertised metadata (query is the default when omitted; FormPost is explicit operator selection). Validate absolute HTTPS endpoints with no userinfo or fragment. `TrustedDiscovery` preserves explicitly trusted issuer metadata's existing cross-origin support; validate static query parameters without allowing collision with protocol-generated authorization or logout parameters. `SameOrigin` adds exact origin equality to the issuer for all used endpoints and prohibits endpoint queries, matching the WAF trust policy. Endpoint and metadata identity remain startup snapshots; changes require reconfiguration and retirement of affected local state. Fetch the JWKS anew for each ID-token verification, from only the validated metadata JWKS URI. Keep initial keyset validation at discovery. Construct the maintained verifier from that fresh set, permit only RS256 and fail closed on malformed/unavailable keys, untrusted signatures, issuer, audience, expiry, nonce, authorized-party or `at_hash` violations. Do not consult token-controlled key URLs or fall back to cached keys after refresh failure. The same verifier is used for ID tokens returned during existing refresh; preserve original verified issuer/subject/audience, authorized party, authentication-time and issued-at constraints. Rotation does not broaden the allowed algorithm. Existing dependency-advisory applicability remains public RSA verification only.

Generate fresh state, nonce and S256 PKCE with the maintained OpenIDConnect library. Preserve `openid`, and only when `refresh_enabled`, `offline_access` and consent. Send explicit `response_mode` for the selected callback mode. Under [RFC 9126](https://www.rfc-editor.org/rfc/rfc9126.html), an advertised PAR endpoint always selects authenticated PAR. Required PAR is the logical OR of the local setting and provider metadata; missing required endpoint or an advertised invalid endpoint (including null) fails setup. Send the same generated authorization parameters via the selected client auth, with exactly one `client_id`. Expect HTTP 201 and a usable bounded `request_uri` and positive representable `expires_in`; treat the URI as an opaque response parameter, never fetch it. Redirect to the selected authorization endpoint using `client_id` and `request_uri` (plus any validated static endpoint query). The local transaction deadline is the earlier of five minutes and the PAR deadline, conservatively measured from the start of the PAR call. Failed/malformed PAR or expired result cannot produce a direct fallback. When neither required nor advertised, use the generated direct authorization URL. This covers the WAF GET flow as well as form_post.

Consume the caller's owned transaction before exchange. Reject empty/oversized/malformed callbacks, expired transaction, state mismatch in constant time, provider error, missing code or a code above the existing 4096-byte bound. Under [RFC 9207](https://www.rfc-editor.org/rfc/rfc9207.html), require `iss` when advertised and compare any supplied issuer exactly with the configured issuer, before code exchange. Provider finish additionally requires verified ID-token `iat` no later than the current time and strictly before `exp`. Enforce any present `nbf` as a valid representable integral NumericDate no later than the current time, without positive acceptance leeway. Verify any present `c_hash` against the exact authorization code exchanged, using the verified token's RS256 algorithm and signing key. Perform these checks on authenticated token data after maintained signature and claim verification, before returning a login result or retaining a logout artifact. Missing optional `nbf` and `c_hash` are permitted. These checks preserve the WAF provider's validation contract while keeping token data and claims private. Existing validation of ID-token claims and refresh grant rotation, no retries after uncertain use, fail-closed continuity and mapped/default identity semantics remain. Return existing redacted `OidcSetupError` and `OidcRequestError` categories; transport/availability failures remain unavailable and malformed responses are invalid/forbidden. Lower-level consumers receive those same typed errors.

## Built-in routing, browser binding and logout (t4)

`Oidc::discover`, `discover_with_mapper`, `routes`, `protect`, `OidcSession`, `AccountMapper` and `Account` retain their existing public contracts. `Oidc` composes `OidcProvider` with native Auth and Memory Session, with no duplicate provider operations. Preserve default verified_identity, explicit mapped modes, exact account and tenant rechecks, SSR, application CSRF and Session retirement behavior. Existing refresh remains opt-in, serialized per Session and private, with the same deadlines, absolute local TTL, cancellation and fail-closed semantics. The SDK does not cap its existing local Session TTL to provider ID-token expiry; consumers of the lower-level result can independently choose that cap. The existing main Session cookie remains HttpOnly, SameSite=Lax, Path=/, Secure by default.

For Query mode, use the existing CSRF-confirmed local POST, rotate to a pending anonymous Session, then a GET callback bound to that same live Session. Store the owned transaction in a private shared single-take slot so cloning a Session snapshot cannot clone the transaction. For FormPost, the browser typically omits the Lax cookie during cross-site POST. Select only the configured callback method; reject ambiguity between query and form parameters. Use a dedicated host-only callback cookie named `<session_cookie>-callback`, distinct from the main and logout cookies, and validate its name at setup. Its value is an independent random opaque binding of at least 128 bits, with `Secure; HttpOnly; SameSite=None`, exact callback path and Max-Age bounded by the transaction deadline (at most 300 seconds); no Domain. It contains neither main Session ID nor protocol values. Maintain a private bounded in-memory map (capacity at most `session_capacity`, expire/prune on access, fail closed at capacity) from random binding to the original pending Session reference and deadline. A new login rotates the original Session and invalidates its old pending record; logout must retire the record even when the user returns locally during a pending login. A stale bridge entry cannot resurrect an expired/retired Session. No locks span provider or mapper awaits. Store and issue binding only after a successful begin and live Session rotation; on failure leave no usable transaction.

The callback POST route bypasses ordinary Session cookie opening. Verify exact configured RP Host/authority and exactly one `Origin` equal to the trusted authorization endpoint origin; reject missing, `null`, duplicate or foreign Origin. Require `application/x-www-form-urlencoded`, at most 8192 bytes total body, and no query parameters. GET retains the prior supplied-RP-Origin rule and bounded query (8192 bytes). Reject malformed encoding and duplicate protocol fields in both modes. Require exactly one valid binding cookie for POST; atomically take the map entry and the transaction from that original live Session before any provider I/O, then check state/issuer/deadline. A missing binding, mismatch, replay, logout, replaced or expired original Session denies completion. Clear the narrow callback cookie with matching attributes on consumed callback; expiry is also enforced server-side. A provided main Session cookie is never used to adopt another Session for POST. For legitimate same-site submission it may match the original pending Session; the private bridge remains the sole authority for POST.

The only shared Session change is two crate-private `cfg(feature = "auth-oidc")` helpers, owned by t4. `Session<T>::resume_for_callback(&self) -> Result<Self, SessionError>` creates a fresh request-local handle for the same live original record from the stored server-side handle, with no cookie directive; it must not open an unknown or retired record, or share cookie directives with the earlier request. `Session<T>::apply_callback_cookie(&self, response: &mut Response)` delegates the existing manager's response cookie finalization. No public Session method, transport change or widened cookie is needed. The POST route resumes the original handle before taking its transaction, maps only a verified identity, and uses existing `replace_and_rotate` after asynchronous work to commit authentication only if the original record is still live. Apply the resulting ordinary Lax Set-Cookie to this callback response, including existing stale-rotation semantics. A local logout or newer local login that retires the original pending Session while exchange/mapping is in flight must prevent authentication. Query uses the same single-take transaction slot and existing middleware. `form_post` follows the [OpenID Form Post Response Mode](https://openid.net/specs/oauth-v2-form-post-response-mode-1_0.html); a provider must emit the selected trusted origin for this slice.

When a registered `post_logout_redirect_uri` is configured and a validated `end_session_endpoint` is advertised, retain the verified ID token only as an opaque private `OidcLogout` artifact in the authenticated record (a shared single-take slot across snapshots). The optional provider logout artifact is independent of the refresh grant; continued refresh must never retain unverified token data. Use the last successfully verified ID token if replacing the hint; retaining the original verified hint is sufficient for RP logout. Keep the hint out of logs, HTML, serialization and application identity. `begin_logout` consumes the artifact from the same provider instance, generates fresh state and a five-minute one-shot transaction, and constructs the selected provider's logout URL with `client_id`, `id_token_hint`, fixed registered `post_logout_redirect_uri` and state. The hint is exposed only in the actual protocol submission/redirect, never via a getter. `finish_logout` verifies the provider instance, deadline and constant-time state match while consuming the transaction. Lower-level callers must retire local authority and check their own browser binding before invoking these operations. This follows [RP-Initiated Logout](https://openid.net/specs/openid-connect-rpinitiated-1_0.html).

Built-in logout GET only renders the existing confirmation; POST requires current Session CSRF and configured RP Origin validation. Read/take the optional hint, then successfully destroy the local Session before constructing any upstream response. Absent provider support, absent hint, exhausted binding store or unusable provider request returns the existing local `after_logout` redirect after retirement. The browser may fail to reach the provider; local logout still stands. For an upstream redirect, use an independent bounded five-minute logout map and host-only random `<session_cookie>-logout` cookie (Secure, HttpOnly, SameSite=Lax, exact configured logout-return path), binding state and deadline. Require matching binding and state at the fixed return path via GET with the same strict authority and supplied RP Origin checks; atomically consume and clear the logout transaction and redirect only to the configured local `after_logout`. This callback cannot establish or retire a separate main Session. Invalid/replayed return cannot resume local identity. No provider or user-controlled return URL is accepted.

The login confirmation and its redirect chain may add only the selected authorization origin to CSP `form-action 'self'`; logout confirmation and redirect may add only the selected logout origin. Preserve otherwise strict CSP. Confirmation pages keep `Referrer-Policy: same-origin` for proper local form Origin; all callback and credential-bearing protocol redirects use `no-referrer` and `Cache-Control: no-store`. Include strict CSP and redacted errors on both success and failure. No script is required by Yetlet's SSR routes. Provider-side form submission may use its own scripts or a native submit. Exclude protocol query/body, cookie values, Location containing a hint, credentials and Principal from diagnostics and hydration.

## Optional OAuth 2.0 API access (t5)

Public module `yetlet::auth::oauth2` supports two independent native roles using explicitly configured HTTPS endpoints. Config types are deserializable, reject unknown fields, and use the existing SecretProvider for credentials. Startup trust derives from configuration only. In both roles, verify TLS and use the bounded shared transport. Neither role requires OIDC, an ID token, user Session, interactive browser or CSRF token.

The confidential service client uses the following contract.

```rust
pub struct ClientCredentialsConfig {
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret_ref: String,
    pub client_auth: ClientAuthMethod, // default Auto (Basic without metadata)
    pub scopes: Vec<String>,           // default empty
    pub provider_ca_pem: Option<String>, // default None
}
#[derive(Clone)]
pub struct ClientCredentials;
pub struct ServiceAccessToken;
impl ClientCredentials {
    pub async fn new(config: ClientCredentialsConfig, secrets: &dyn SecretProvider)
        -> Result<Self, OAuth2Error>;
    pub async fn acquire(&self) -> Result<ServiceAccessToken, OAuth2Error>;
}
impl ServiceAccessToken {
    pub fn secret(&self) -> &str;
    pub fn expires_at(&self) -> std::time::Instant;
}
```

Use the maintained OAuth2 `BasicClient::exchange_client_credentials` with the selected authentication method and configured scopes, following [RFC 6749 section 4.4](https://www.rfc-editor.org/rfc/rfc6749.html#section-4.4). Require usable nonempty bounded Bearer token and positive representable `expires_in`, measured from request start; reject expired-at-return response. Validate token and scope syntax and never request more scopes than configured. Ignore unsolicited refresh and ID tokens. Store access token privately in a secret-bearing type with an explicitly named native accessor for application API requests, a monotonic expiry, no serde/View and redacted Debug. Application owns service destination trust, caching/reacquisition and authorization; no generic HTTP proxy or automatic credential forwarding.

The Resource Server supports an explicit selected validation mode, with no format-guessing or fallback after any invalid credential. Configuration includes exact trusted issuer and audience, and TLS CA as above. JWT JWKS URI and opaque introspection endpoint are explicitly configured absolute HTTPS URLs without userinfo, query or fragment. Required fields are shown without comments; `provider_ca_pem` defaults to None and introspection `client_auth` defaults to Auto.

```rust
pub struct ResourceServerConfig {
    pub issuer: String,
    pub audience: String,
    pub validation: AccessTokenValidation,
    pub provider_ca_pem: Option<String>,
}
// Serde internally tagged by "mode", snake_case.
pub enum AccessTokenValidation {
    Jwt { jwks_uri: String },
    Introspection {
        endpoint: String, client_id: String, client_secret_ref: String,
        client_auth: ClientAuthMethod,
    },
}
pub enum OAuth2Error { InvalidConfiguration, SecretUnavailable, InvalidToken, Unavailable }
#[derive(Clone)]
pub struct ResourceServer;
pub struct VerifiedAccessToken;
impl ResourceServer {
    pub async fn new(config: ResourceServerConfig, secrets: &dyn SecretProvider)
        -> Result<Self, OAuth2Error>;
    pub async fn validate(&self, token: &str) -> Result<VerifiedAccessToken, OAuth2Error>;
    pub fn protect<S: Clone + Send + Sync + 'static>(&self, routes: axum::Router<S>)
        -> axum::Router<S>;
}
impl VerifiedAccessToken {
    pub fn principal(&self) -> &Principal;
    pub fn client_id(&self) -> &str;
    pub fn scopes(&self) -> &[String];
    pub fn expires_at(&self) -> std::time::SystemTime;
}
```

`VerifiedAccessToken` has private construction, redacted Debug, no raw token or serde/View conversion. It also implements a required native extractor that checks the private verified request-local result and the current `Authenticated` identity. `ResourceServer::protect` uses Auth's existing resolver and required-auth gate even on handlers without extractors: parse a single Authorization Bearer header (HTTP scheme case-insensitive, valid and bounded token, maximum 16 KiB), reject duplicate, malformed or unsupported credentials, and validate before resolving. No query/body/cookie token acceptance. Missing or invalid tokens receive redacted 401 with `WWW-Authenticate: Bearer` (generic `invalid_token` for invalid credentials), provider outage returns 503, application-owned authorization can return 403. No credentials in challenges or responses. Exact verified issuer and subject construct a `Principal` using authentication name `oauth2`, no inferred tenant, roles, or local account. The supplied token scopes are verified input for application authorization; no resource or scope authority is granted automatically. Application checks client, identity, scopes and current policy for every protected action. Public routes remain separate. Only selected Bearer-protected routes receive this middleware.

- **JWT profile.** Implement the asymmetric RS256 subset of [RFC 9068](https://www.rfc-editor.org/rfc/rfc9068.html), with explicit `typ` of `at+jwt` or `application/at+jwt` (media type case-insensitive), required exact issuer, subject, audience containing configured audience, client ID, `jti`, `iat`, `exp` and optional `nbf` and scope. Reject malformed/empty/beyond-bound fields, expired or not-yet-valid tokens, future `iat`, inconsistent dates, missing/invalid claims and sender-constrained `cnf` claims. Require integral representable NumericDates; no positive acceptance leeway. Only freshly retrieved, configured JWKS may verify signatures (no token-directed network requests). Restrict `alg` to RS256, choose one compatible RSA public signing key using `kid` or a unique match if absent, enforce advertised key algorithm/use/key_ops and reject ambiguity or unsupported critical/remote-key headers. Use `jsonwebtoken::decode` with RS256-only validation, exact issuer/audience and required expiration; enforce all additional typed profile checks on the verified claims. Reject untrusted signatures, malformed JWKS, ambiguous keys, and unusable claims; no ID token or unsecured/symmetric token is valid as an RFC 9068 access token. Fetch a fresh bounded JWKS for validation, failing closed on outage, so trusted signing-key rotation works without a stale-key fallback. The [jsonwebtoken 12 crypto provider contract](https://docs.rs/jsonwebtoken/12.0.0/jsonwebtoken/crypto/struct.CryptoProvider.html) is process-level; check `CryptoProvider::try_get_default()` at JWT-mode startup and require a compatible built-in AWS LC provider (check identity against `crypto::aws_lc::DEFAULT_PROVIDER`), otherwise fail configuration. Never call `install_default`, silently choose another backend, or use an insecure decode path. A consumer whose unified features or installed provider conflict must resolve that at its process composition boundary. Introspection and client credentials do not require JWT backend initialization.
- **Opaque introspection profile.** Use the maintained OAuth2 introspection request at the explicitly trusted endpoint with configured confidential authentication and `token_type_hint=access_token`, following [RFC 7662](https://www.rfc-editor.org/rfc/rfc7662.html). Require `active=true`, explicit `token_type` Bearer, exact issuer, audience containing the configured audience, nonempty bounded subject/client ID, positive unexpired `exp`, and valid `iat`/`nbf` when returned. Reject malformed claims, future times, inconsistent dates and sender-constrained `cnf`. Scope follows the same validated space-separated syntax. Require an introspection deployment that reports active Bearer access credentials for the selected resource and never reports refresh/ID/other credentials as active bearer access tokens; the token-type hint alone is insufficient and responses lacking the required access-token metadata fail closed. Use a typed introspection response with the needed extra claims, including `cnf` presence detection. Treat the presented credential as opaque and make an authenticated call on each validation; no cache, no JWT fallback and no retry after uncertain transport. Inactive or invalid responses deny, and failed endpoint authentication, outage or unusable availability produces a redacted service error without granting access.

## Delivery and acceptance (t1–t6)

The source-only implementation stays within [YT-319](BACKLOG.md) and uses focused tests and the existing examples/fixtures. The controller obtains independent API and Security design acceptance (t1) before releasing shared native feature setup and common transport/client-auth tests (t2 owns `crates/yetlet/Cargo.toml`, workspace lock, module declarations/reexports, `auth/oauth_client.rs` and Cargo example registration). After t2, t3 owns `auth/oidc.rs` and `auth/oidc/` provider/tests; t5 independently owns `auth/oauth2.rs` or `auth/oauth2/` and its local tests. t4 follows t3 with the same OIDC ownership plus only the two described `session/mod.rs` helpers. t6 owns the SDK English guides and example sources (`auth_oidc`, new `auth_oauth2` example). Shared-file edits after t2 require controller coordination. Preserve WAF and global roadmap, backlog and capabilities for integration.

| Acceptance IDs | Required focused evidence |
| --- | --- |
| `ac-par`, `tc-par`, `tc-required` | Captured synthetic HTTPS requests prove both selected authentication methods, advertised/required PAR and refusal of failed mandatory PAR. |
| `ac-callback`, `tc-callback`, `tc-issuer` | Both configured modes, strict callback authority/Origin, correct one-shot browser binding, bounded parsing, invalid issuer rejection before exchange, rotation, and stale original Session rejection. |
| `ac-keys`, `tc-keys` | Fresh trusted keys verify rotation for code and refresh when an ID token is returned; invalid signatures fail closed. Provider finish accepts valid `iat` at or before the current time and strictly before `exp`, rejects future `iat` and `iat` at or after `exp`, accepts absent or valid current/past `nbf`, rejects future or malformed `nbf`, accepts absent or matching `c_hash`, and rejects malformed or mismatched `c_hash`. Rejected claims yield neither a verified login result nor a retained logout artifact. |
| `ac-logout`, `tc-logout` | Optional provider redirect after local invalidation, independent logout-return binding, fixed return path, missing/failed upstream capability with local logout preserved. |
| `ac-api`, `tc-client`, `tc-api` | Local synthetic confidential client grant and expiry; explicit JWT and introspection validation profiles, separate failure categories, valid API requests without OIDC identity or Session. |
| `ac-compat`, `tc-compat` | Existing verified_identity, mapped/custom mapper, state/nonce/S256/RS256, CSRF and rotation, refresh serialization/rotation/cancellation and existing protected route regressions. |
| `ac-authority`, `tc-authority` | Identity and verified scopes do not themselves grant resource permissions; protocol credentials and Principal stay out of browser serialization. |
| `tc-browser` | Supported real browser over direct local HTTPS with distinct sites/hostnames, explicit CA trust, native SSR query and form_post, PAR redirect, protected access and local/provider logout. Record normal CSP and separately any deliberate enforcement evidence. |

Adapt the existing local synthetic provider and browser fixture for the changed response modes, PAR and RP logout, retaining earlier receipts at their original source identity. Use isolated trusted local HTTPS directly for both sites; keep Yetlet's page script-free and exercise the provider's native submit form where feasible. Do not contact external providers or introduce validation infrastructure. Report precise platform, browser/version, source identity, tested behavior, zero normal CSP violation evidence if observed, and cleanup/limitations. Check scoped native tests, default Core and Wasm isolation, independent OIDC/OAuth feature graphs and combined builds, strict Clippy, rustfmt and `cargo xtask check docs`. Preserve nonzero historical ignored-evidence diagnostics under repository policy. Final separate API/Security implementation review and any explicitly authorized Commit Guard are independent gates. No release claim follows from local fixture tests.
