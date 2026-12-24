# YT-319 — Verified claims, OAuth 2.0 Code and token revocation

**Proposed source-only implementation contract.** Baseline `0973cc1e49e190a498cc6eb0f5d431c3378797c3`. Extend the [reusable provider and API access contract](YT-319-OIDC-OAUTH2-DESIGN.md), [identity modes](YT-319-OIDC-IDENTITY-MODE-DESIGN.md), [refresh contract](YT-319-OIDC-REFRESH-DESIGN.md) and [ADR 0005](adr/0005-opt-in-capability-modules.md). Independent API and Security reviews must accept this design before runtime edits. Existing `auth-oidc` and `auth-oauth2` remain independently optional native features within `yetlet`. Add no package, global authority, additional grant, authorization server, WAF migration or deployment qualification. Application policy continues to decide local accounts, tenants, resources and permitted actions.

## Shared native interfaces (t2)

The following additions are available from `yetlet::auth` with either native provider feature. Keep `Principal`, `Authenticated`, and existing public config literals and constructors compatible. Add only the Hyper, Hyper-util and constant-time comparison dependency features needed by the independently enabled OAuth2 Code loopback path. Core and browser/Wasm remain free of the native provider dependencies.

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimSource { OidcIdToken, OidcUserInfo, OAuth2Jwt, OAuth2Introspection }
#[derive(Clone)]
pub struct VerifiedClaims; // immutable native-only snapshot with private fields
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClaimValueError;
impl VerifiedClaims {
    pub fn source(&self) -> ClaimSource;
    pub fn get(&self, name: &str) -> Option<&serde_json::Value>;
    pub fn get_as<T: serde::de::DeserializeOwned>(&self, name: &str)
        -> Result<Option<T>, ClaimValueError>;
}
```

Preserve JSON values (including arrays, nested objects, null and numbers), standard names and provider-specific names. A missing key gives `None`; a present incompatible type gives a redacted `ClaimValueError`, with JSON null interpreted according to the requested type. Private `Arc` storage makes cloning cheap; there are no mutation, public construction, automatic serialization, View conversion or whole-object Debug facilities that disclose values. Applications should explicitly select the attributes they use or display. Provider attributes may be personal or sensitive, and provenance does not make a provider attribute an application permission. No token response, access/refresh/ID token, credential, authorization code, PKCE verifier or transaction secret is exposed through a claim accessor. Exclude protocol/credential fields such as `nonce`, `access_token`, `refresh_token`, `id_token`, `client_secret`, `code`, `code_verifier` and `state` from published maps; provider-defined attributes still require application disclosure policy.

Freeze the following private seams in `auth::oauth_client` and a small shared claims module. A strict claim-object parser accepts one JSON object, rejects duplicate members at the top level and malformed JSON, and retains native JSON types. Its input and retained encoded object are bounded by the existing 256 KiB provider response cap and normal Serde nesting limits; compact token limits remain smaller where already established. `from_verified_object` is called only by the protocol verifier after all its checks succeed. Parsing or constructing an intermediate object establishes no authority.

```rust
// crate-private; use oauth2 types and serde_json::Map
fn parse_claim_object(bytes: &[u8]) -> Result<Map<String, Value>, ClientError>;
impl VerifiedClaims {
    pub(crate) fn from_verified_object(source: ClaimSource, object: Map<String, Value>)
        -> Result<Self, ClientError>;
}
fn normalize_scopes(scopes: &[String]) -> Result<Vec<String>, ClientError>;
```

Validate each configured scope token against RFC 6749 scope-token ASCII syntax (nonempty, excluding spaces, quotes and backslash). Limit the space-separated value to 16 KiB, deduplicate by exact case-sensitive value in first-occurrence order, and let the maintained library encode the request. Reject invalid configuration before contacting the provider. Reuse the same syntax/size check for granted/validated scope lists without broadening resource validation. Requested, granted and locally required scopes are distinct. The existing resource policy and application-owned checks remain authoritative.

All outbound requests use the existing `NativeHttp`: trusted explicit or checked-discovery HTTPS endpoints, verified TLS, optional single bounded CA, no redirects or retries, 5-second connect and 15-second total timeout, 256 KiB streamed response limit, sensitive Authorization header and redacted error categories. Never let a returned credential or claim choose an endpoint or auth method.

### Token revocation and credential retirement

Use RFC 7009 through the existing `oauth2` 5.0.0 `set_revocation_url`, `revoke_token(StandardRevocableToken)` and `request_async` APIs. Bind a private revocation handle to the original validated registration and selected client authentication; public clients use their client ID with no secret. Confidential clients retain their fixed Basic/Post method, never fall back to a different method, and respect explicitly advertised support when using discovery. Only a validated HTTPS revocation endpoint is eligible. No token or endpoint argument is accepted from application code at revoke time.

```rust
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum RevocationTarget { AccessToken, RefreshToken, Both }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevocationError { NotConfigured, MissingToken, Rejected, Unavailable }
#[derive(Debug, Eq, PartialEq)]
pub struct RevocationReport {
    pub access: Option<Result<(), RevocationError>>,
    pub refresh: Option<Result<(), RevocationError>>,
}
// crate-private immutable registration-bound endpoint/auth and shared HTTP client
#[derive(Clone)]
pub(crate) struct RevocationClient;
impl RevocationClient {
    pub(crate) fn new(http: NativeHttp, endpoint: oauth2::url::Url,
        id: oauth2::ClientId, secret: Option<oauth2::ClientSecret>, auth: oauth2::AuthType)
        -> Result<Self, ClientError>;
}
pub(crate) async fn revoke_credentials(client: Option<&RevocationClient>,
    target: RevocationTarget, access: Option<oauth2::AccessToken>,
    refresh: Option<oauth2::RefreshToken>) -> RevocationReport;
```

All grant-level revoke methods consume the entire holder, retiring both local credentials even for a single-target request, absent endpoint, provider error, timeout or dropped future. No automatic retry. Return `None` for an unrequested token kind, `MissingToken` when that requested token was never retained or was already retired, `NotConfigured` when a retained requested token has no trusted endpoint, and redacted `Rejected` or `Unavailable` on protocol/transport failure respectively. Both attempts run independently, refresh first, then access, each with the correct `token_type_hint`; one failed attempt cannot suppress the other during a normally completed call. A successful RFC 7009 HTTP 200 is an acknowledgement (including an already-invalid token); it proves neither upstream session logout nor cascading revocation. Cancellation may interrupt the remote attempts, leaving a retired local holder and unknown remote outcome. Dropping a grant remains local-only and makes no network request. Credentials explicitly copied by the application cannot be recalled by the SDK.

### Shared callback and loopback boundary

Move only the existing strict form-field parser and native Hyper listener/expiry code into private `auth::oauth_callback` (or equivalent). Preserve the public `OidcCallback` struct; each protocol maps parsed fields privately. Freeze these shared operations for t3/t5.

```rust
pub(crate) struct CallbackFields {
    pub state: String, pub code: Option<String>, pub iss: Option<String>, pub error: Option<String>,
}
pub(crate) fn callback_fields(raw: &[u8]) -> Result<CallbackFields, ClientError>;
pub(crate) struct LoopbackListener;
impl LoopbackListener {
    pub(crate) async fn bind(ip: std::net::IpAddr, path: &str, deadline: Instant)
        -> Result<Self, ClientError>;
    pub(crate) fn redirect_uri(&self) -> &str;
    pub(crate) fn narrow_deadline(&mut self, deadline: Instant) -> Result<(), ClientError>;
    pub(crate) async fn receive(self, matches: impl Fn(&CallbackFields) -> bool + Send)
        -> Result<CallbackFields, ClientError>;
}
```

Keep the existing bounded mature HTTP/1 parser, 8192-byte query cap, exact GET Host/path and origin-form check, body rejection, duplicate field/invalid encoding rejection, short per-connection read window and generic no-store/no-referrer/CSP response. Bind only IP literal `127.0.0.1` or `[::1]` at an ephemeral port, with a fixed safe registered path. The listener owns its expiry and closes on cancellation, expiry or first matching callback, before code exchange. Ignore unrelated malformed or wrong-state requests until deadline; a matching denial is terminal. Protocol-specific matching checks instance ownership, monotonic expiry, exact state in constant time, and applicable issuer before exchange. Enforce a single overall native deadline (requested duration capped at five minutes) including exchange and verification, narrowing it to any earlier provider deadline. After OIDC PAR, narrow the listener-owned expiry to the earlier PAR deadline before returning the pending handle, so even an idle pending handle closes on time. No detached HTTP service or global transaction registry. Caller-owned fixed callback flows must enforce equivalent HTTP authority, request method/path and browser binding before handing the parsed fields to `finish`.

## OIDC scopes, separate UserInfo and claims (t3)

Add options to all existing entry points through additive constructors. Default options preserve prior request and logout behavior; existing public `OidcConfig`, `OidcProviderConfig` and `NativeLoopbackConfig` fields remain intact. Examples can deserialize a distinct optional options settings table.

```rust
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OidcOptions {
    pub scopes: Vec<String>,
    pub user_info: bool,
    pub revocation_enabled: bool,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OidcWebOptions {
    pub provider: OidcOptions,
    pub revoke_on_logout: Option<RevocationTarget>,
}
impl OidcProvider {
    pub async fn discover_with_options(config: OidcProviderConfig,
        secrets: &dyn SecretProvider, options: OidcOptions) -> Result<Self, OidcSetupError>;
}
impl Oidc {
    pub async fn discover_with_options(config: OidcConfig, secrets: &dyn SecretProvider,
        options: OidcWebOptions) -> Result<Self, OidcSetupError>;
    pub async fn discover_with_mapper_and_options(config: OidcConfig, secrets: &dyn SecretProvider,
        mapper: Arc<dyn AccountMapper>, options: OidcWebOptions) -> Result<Self, OidcSetupError>;
}
impl NativeLoopbackClient {
    pub fn new_with_options(config: NativeLoopbackConfig, options: OidcOptions)
        -> Result<Self, OidcSetupError>;
}
#[derive(Clone)]
pub struct OidcClaims;
impl OidcClaims {
    pub fn id_token(&self) -> &VerifiedClaims;
    pub fn user_info(&self) -> Option<&VerifiedClaims>;
}
// Same getter on both OidcLogin and NativeLoopbackLogin.
// NativeLoopbackLogin retains its existing explicit access/refresh API.
impl OidcLogin {
    pub fn claims(&self) -> &OidcClaims;
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport;
}
impl NativeLoopbackLogin {
    pub fn claims(&self) -> &OidcClaims;
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport;
}
impl OidcSession {
    pub fn claims(&self) -> &OidcClaims;
}
```

Always include `openid` exactly once. Supply additional normalized scopes to the maintained authorization builder, with `offline_access` and consent exactly when the existing `refresh_enabled` is enabled; reject explicitly requested `offline_access` when refresh is disabled. Scope normalization applies equally to direct authorization, PAR and native loopback. No extra scope on refresh. Preserve the original confidential/public registration checks, PAR selection, response modes and browser-bound transactions.

After maintained ID-token verification and all existing issuer/signature/audience/authorized-party/nonce/date/hash checks, parse the bounded authenticated compact payload to retain standard and custom claims. Use the same authenticated payload for existing extension checks, rejecting ambiguous top-level fields. Keep `VerifiedIdentity` issuer/subject equality and its exact mapper and principal behavior. A change to custom claims must never alter `Binding` equality or account/tenant checks. Keep a separate login-time `OidcClaims` snapshot in `OidcLogin`, `NativeLoopbackLogin` and Web `SessionState`/request `ResolvedSession`. The Web getter is available on the existing authenticated `OidcSession` extractor in both identity and mapped modes, after the current resolver/mapper checks. Its lifetime is that request observation. The snapshot and source remain unchanged during refresh, even if a new ID token changes attributes or is omitted. Existing refresh verification and fail-closed continuity still apply. This is a login-time observation, not a continuously updated provider profile; obtain a new login to obtain new attributes, and apply current local policy for sensitive decisions. No claims are automatically serialized to Session cookies, SSR, hydration, logs or `Principal`.

UserInfo is explicit and disabled by default. At discovery require the selected issuer's metadata `userinfo_endpoint` when enabled and validate it before sending a bearer credential using the existing endpoint policy (including SameOrigin where selected). Require the selected UserInfo endpoint to have no query, userinfo or fragment, regardless of endpoint policy. Missing/null, malformed or untrusted selected endpoint fails setup. Preserve the existing trust rules for other endpoints and do not select the UserInfo endpoint when the option is disabled. At initial successful code exchange, after all ID-token checks, verify a bounded Bearer access token and call the maintained `CoreClient::user_info(access_token, Some(verified_subject))` and `request_async` over `NativeHttp`. Select the ordinary JSON UserInfo response profile for this slice. The UserInfo-specific HTTP adapter requires HTTP 200 and exactly one valid `Content-Type` header with media type `application/json` (permitting valid media-type parameters) before the maintained library parses the body; reject missing, ambiguous or other content types. A private additional-claims map or the exact complete JSON object from the checked library response may be retained, preserving standard/custom values; enforce exact returned `sub` equality, no duplicates, no partial result on errors. This endpoint response is authenticated by the checked HTTPS provider and subject binding. It has its own provenance and cannot overwrite ID-token identity, even when names overlap. Missing optional profile fields are permitted; missing/mismatched `sub`, rejected/malformed/oversized response, TLS failure or timeout fails the opted-in login. Disabled UserInfo causes no fetch and returns `None`. Fetch once within native deadline or Web callback, before mapping and session rotation; refresh does not silently refetch, and failure leaves no usable login. No new bearer getter on `OidcLogin` or Web extraction.

### OIDC revocation ownership

With `revocation_enabled`, select and validate the discovered `revocation_endpoint` under the same checked endpoint policy and fixed registration auth (including public-client `none`); require an endpoint with no query, userinfo or fragment and reject explicitly incompatible advertised revocation auth methods at setup. Apply this additional restriction only to the selected revocation endpoint. Disabled revocation does not select the endpoint or perform a provider request. Native and lower-level consuming login `revoke` uses only its original handle. Retain bounded Bearer access and opted-in refresh credentials privately when revocation is selected; otherwise retain the original minimum credentials. Native lower-level holder access/refresh requires the existing usable lifetime and token validation; Web access retention for revocation requires a bounded Bearer value, independent of access lifetime. OIDC refresh keeps the old refresh token only when a successful validated response omits replacement, installs replacement access and refresh atomically, and retires uncertain grants. Reject malformed replacement and do not silently restore an uncertain credential. Default Web logouts remain local retirement with existing optional provider logout redirect.

Web selection is `OidcWebOptions.revoke_on_logout`, which enables provider revocation even if `provider.revocation_enabled` was omitted. A provider option alone must not implicitly make default Web logout contact the endpoint. For opted-in Web logout, retain the current grant under the existing Session generation's shared private single-take slot and use the CSRF-checked POST. Read the slot handle, destroy the live Session and take its logout artifact before awaiting any remote revocation. Coordinate with refresh using the same private async mutex, never hold the Session manager lock across awaits. Refresh takes its credential before I/O and may install only a validated result for the still-live generation; a refresh racing with destroyed Session must not resurrect it. If credentials were already consumed by an in-flight/cancelled refresh, report missing/uncertain revocation rather than retry stale credentials. Other protected requests must observe retirement; the logout request may wait only for the bounded in-flight exchange, then send revocation for any available requested tokens. A partial or failed provider outcome leaves local sign-out complete, clears the cookie and returns a generic redacted local-sign-out/revocation-incomplete response; a fully acknowledged outcome may continue existing configured provider logout or local redirect. Pending/anonymous sign-out has no credential to revoke and retains existing behavior. Never claim provider session logout from revocation alone; preserve the ordinary cookie, CSP, Origin and browser binding checks.

## OAuth 2.0 resource claims (t4)

Add `VerifiedAccessToken::claims(&self) -> &VerifiedClaims`. Preserve existing `ResourceServer::validate`, extractor, `principal`, `client_id`, `scopes`, `expires_at` and protected-route behavior. Do not treat a grant response or a JWT's shape as resource verification.

JWT validation retains RFC 9068 RS256 access-token type, configured trusted JWKS, key eligibility, mandatory issuer/audience/subject/client ID/JTI/expiration/issued-at, optional `nbf` and scope syntax, sender-constrained-token rejection and existing date/profile constraints. A private strict map deserialization through the maintained signed `jsonwebtoken::decode` followed by typed claim validation can preserve original standard/custom JSON (including exact audience forms); publish only after `Claims::verify` finishes. For introspection send only to the configured authenticated HTTPS endpoint and retain one complete, bounded JSON object from the actual response used by the maintained introspection API. Require typed active Bearer, required issuer/audience/subject/client ID/expiry, valid dates/scopes and absence of `cnf` even if null. Maintain rejection of ambiguous/null protocol fields and do not infer access-token validity from a token-type hint. The resource validator supplies source `OAuth2Jwt` or `OAuth2Introspection` to the private constructor after all existing checks. No raw incoming credential or response wrapper is stored in `VerifiedAccessToken`. Claim access may inform explicit local policy; scope/role/tenant attributes never install permissions or a tenant on `Principal` by themselves.

## Pure OAuth 2.0 authorization code and explicit grant revocation (t5)

Authorization Code is independent from OIDC and uses existing `oauth2` 5.0.0 BasicClient, `authorize_url`, `PkceCodeChallenge::new_random_sha256` and `exchange_code(...).set_pkce_verifier(...)`. Configure one registration explicitly. No discovery, ID-token validation requirement, nonce, implicit OIDC scope, UserInfo, identity claim shortcut, Session creation or grant/profile fallback. The client must validate access tokens with the resource-server profile when its application requires verified provider claims. The proposed public interfaces under `auth::oauth2` are:

```rust
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorizationCodeConfig {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub revocation_endpoint: Option<String>,
    pub expected_issuer: Option<String>,
    pub client_id: String,
    pub client_secret_ref: Option<String>,
    #[serde(default)] pub client_auth: ClientAuthMethod,
    #[serde(default)] pub scopes: Vec<String>,
    #[serde(default)] pub refresh_enabled: bool,
    pub provider_ca_pem: Option<String>,
}
#[derive(Clone)]
pub struct AuthorizationCodeClient;
pub struct AuthorizationCodeStart;
pub struct AuthorizationCodeTransaction;
pub struct AuthorizationCodeCallback {
    pub state: String, pub code: Option<String>, pub iss: Option<String>, pub error: Option<String>,
}
pub struct AuthorizationCodeGrant;
pub struct NativeCodeLoopbackClient;
pub struct NativeCodeLoopbackPending;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorizationCodeError { AccessDenied, Expired, InvalidResponse, Unavailable, RefreshUnavailable }
impl AuthorizationCodeClient {
    pub async fn new(config: AuthorizationCodeConfig, redirect_uri: String,
        secrets: &dyn SecretProvider) -> Result<Self, OAuth2Error>;
    pub fn begin(&self) -> Result<AuthorizationCodeStart, AuthorizationCodeError>;
    pub async fn finish(&self, transaction: AuthorizationCodeTransaction,
        callback: AuthorizationCodeCallback) -> Result<AuthorizationCodeGrant, AuthorizationCodeError>;
}
impl AuthorizationCodeStart {
    pub fn authorization_url(&self) -> &str;
    pub fn state(&self) -> &str;
    pub fn expires_at(&self) -> Instant;
    pub fn into_transaction(self) -> AuthorizationCodeTransaction;
}
impl NativeCodeLoopbackClient {
    pub fn new(config: AuthorizationCodeConfig, callback_path: String, ipv6: bool)
        -> Result<Self, OAuth2Error>;
    pub async fn begin(&self, timeout: Duration)
        -> Result<NativeCodeLoopbackPending, AuthorizationCodeError>;
}
impl NativeCodeLoopbackPending {
    pub fn authorization_url(&self) -> &str;
    pub async fn finish(self) -> Result<AuthorizationCodeGrant, AuthorizationCodeError>;
}
impl AuthorizationCodeGrant {
    pub fn access_token(&self) -> Option<&str>;
    pub fn access_token_expires_at(&self) -> Instant;
    pub fn can_refresh(&self) -> bool;
    pub async fn refresh(&mut self) -> Result<(), AuthorizationCodeError>;
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport;
}
```

Validate the configured authorization, token and optional revocation endpoints using the existing strict HTTPS endpoint rules (no userinfo, query or fragment). Optional expected issuer is validated as an HTTPS identifier; if configured, require an exact response `iss`, and if absent reject a supplied issuer that cannot be checked. No callback field can select or change an endpoint. Public mode omits secret and selects no client authentication (`Auto` is the only allowed config value); confidential fixed callback mode resolves a selected secret reference once via `SecretProvider` with existing timeout and uses fixed Basic/Post. The native ephemeral wrapper accepts public registrations only. Fixed redirect URI comes from trusted config, exact HTTPS path or explicitly configured HTTP IP-literal loopback callback with port, with no userinfo/query/fragment, dot segments or ambiguous path encoding. The same registered redirect string is used at authorize and token exchange. Caller owns the actual callback route, browser/session binding and one-shot transaction storage; the native wrapper owns its listener and transaction until completion/cancel/expiry.

Each begin generates fresh random state and S256 verifier/challenge through the maintained library, normalized configured scopes, exact redirect URI and a five-minute transaction deadline. Secret/verifier remain native. Return an opaque owner-bound, single-use transaction with private fields and no sensitive Debug/serialization; consume it on `finish`, including rejected callbacks. Validate state, owner generation, deadline, exactly one bounded nonempty code or provider error, and applicable issuer before exchanging. A matching denial ends without exchange. The fixed finish operation also bounds exchange to the original deadline. No retries or silently weaker PKCE. Native `begin`/`finish` uses the shared listener and its earlier requested deadline. Close before exchange, cancellation or refusal; do not log authorization URLs, tokens, codes or responses. The application opens the system browser without a shell and decides trusted API destinations and local policy.

Use existing bounded `Bearer`/token lifetime validation patterns and strictly complete response JSON. Require successful Bearer, bounded nonempty access credential, positive representable expiration measured from request start, valid returned scopes and bounded replacement refresh token when retained; malformed/null replacement must fail. A valid response with no refresh grant is a successful access-only grant, and refresh is opt-in with caller-selected scopes. Reject provider errors, invalid/missing access grant and expired deadlines. Renewal uses the same registration and no expanded scopes, consuming the old refresh and retiring access before I/O so cancellation or failure leaves no reusable credential. Only validated success restores access and refresh; an omitted replacement retains the previous refresh token. No raw refresh secret getter or serialization.

Extend existing service/client credentials and device registrations through additive constructors; optional revocation endpoint is the same strict configured HTTPS profile. Existing clients' `new` constructors delegate with `None`. A service handle captures the original revocation client when the SDK acquires its access token; device and Code grants retain their owning registration. Do not permit callers to pair arbitrary credentials with a revocation URL. The common consuming retirement contract applies even if a service or device registration omitted a revocation endpoint; an available refresh credential exists only on opted-in device/Code grants. Existing service/device token access/expiry behavior remains compatible.

```rust
impl ClientCredentials {
    pub async fn new_with_revocation(config: ClientCredentialsConfig, secrets: &dyn SecretProvider,
        revocation_endpoint: Option<String>) -> Result<Self, OAuth2Error>;
}
impl DeviceAuthorizationClient {
    pub async fn new_with_revocation(config: DeviceAuthorizationConfig, secrets: &dyn SecretProvider,
        revocation_endpoint: Option<String>) -> Result<Self, OAuth2Error>;
}
impl ServiceAccessToken {
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport;
}
impl DeviceGrant {
    pub async fn revoke(self, target: RevocationTarget) -> RevocationReport;
}
```

## Delivery and acceptance (t2–t7)

| Task | File ownership and verification |
| --- | --- |
| t2 | `auth/mod.rs`, `auth/oauth_client.rs`, private claims/callback modules, `crates/yetlet/Cargo.toml` feature wiring, and only callback extraction edits in `auth/oidc/browser.rs` and `auth/oidc/loopback.rs`. Freeze and communicate shared signatures before t3/t4. Unit/integration coverage for redacted typed values, scope syntax/encoding, RFC 7009 target/auth and bounded transport errors, callback regression, feature graphs. |
| t3 | `auth/oidc.rs` and `auth/oidc/` (including tests) after t2. Verify ID claims, distinct UserInfo, exact subject, scopes, both native/Web login and extraction, explicit revocation, refresh/retirement races, failure/timeout, existing session/mapper/logout/callback behavior. Verify selected UserInfo/revocation endpoint query rejection without changing other endpoint or disabled-option behavior, UserInfo JSON content-type rejection, and earlier PAR expiry of an idle native listener. |
| t4 | `auth/oauth2.rs`, `auth/oauth2/jwt.rs` and resource tests. Verify standard/custom JWT and introspection claims, rejected invalid/inactive/ambiguous inputs, required scopes through explicit application policy and existing route behavior. |
| t5 | After t4, `auth/oauth2.rs` and `auth/oauth2/` including tests. Verify fixed public/confidential Code and native loopback, S256, configured scopes, exact callback, no ID token, denial/cancel/timeout/replay/expiry, no refresh grant, optional renewal, and registration-bound service/device/Code revocation and retirement. |
| t6 | `examples/auth_oidc.rs`, `examples/auth_oidc_loopback.rs` and `guides/auth-oidc.md` under `crates/yetlet`; demonstrate both scoped OIDC native and Web flows, claims/UserInfo and explicit local-first logout/revocation via local synthetic provider. |
| t7 | `examples/auth_oauth2_code.rs`, `examples/auth_oauth2.rs`, `examples/auth_oauth2_device.rs`, `guides/auth-oauth2.md` and coordinated Cargo example entry under `crates/yetlet`; demonstrate scoped pure OAuth Code without ID token, validated resource claims, optional renewal and explicit revocation. |

Tasks t3/t4 may implement in parallel after t2. t5 follows t4, t6/t7 follow completed protocol changes with serialized Cargo/browser checks. Test acceptance `ac-claims`, `ac-scopes`, `ac-userinfo`, `ac-code`, `ac-revoke`, `ac-sample` and `ac-compat` using existing repository fixtures/tooling. Demonstrate application-owned permission checks, matched/mismatched UserInfo, verified and rejected metadata, access- and refresh-specific acknowledgement versus failure, timeout/cancel and local credential/listener cleanup. Use a real local Chrome browser for changed interactive Web/native paths, record provider/version, browser/platform/source identity, actual request/SDK results and limits separately from compile, CSP, timeout and existing flow regressions. Never record credentials in receipts. No new validation infrastructure or external provider qualification. Preserve English source-only guides, affected docs check, strict Clippy against the captured pre-edit baseline and independent final API/Security review (`ac-reviews`). The orchestrator owns `ac-delivery`: workflow review, authorized local commit after strict builtin staged Commit Guard, and defensive scan of the exact committed diff. Global trackers remain for integration.

## Protocol and library references

- [OpenID Connect Core 1.0, UserInfo response subject verification](https://openid.net/specs/openid-connect-core-1_0.html#UserInfoResponse), and [ID-token validation](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation).
- [RFC 6749, authorization code and scopes](https://www.rfc-editor.org/rfc/rfc6749.html), [RFC 7636, PKCE](https://www.rfc-editor.org/rfc/rfc7636.html), [RFC 8252, native applications](https://www.rfc-editor.org/rfc/rfc8252.html), [RFC 9207, response issuer](https://www.rfc-editor.org/rfc/rfc9207.html).
- [RFC 7009, token revocation](https://www.rfc-editor.org/rfc/rfc7009.html), [RFC 7662, token introspection](https://www.rfc-editor.org/rfc/rfc7662.html), [RFC 9068, JWT access tokens](https://www.rfc-editor.org/rfc/rfc9068.html).
- Maintained installed `openidconnect` 4.1.0 (`client.rs`, `user_info.rs`, `id_token/mod.rs`), `oauth2` 5.0.0 (`revocation.rs`, authorization-code and PKCE types), and existing `jsonwebtoken` 12.0.0 signature verification. Retain existing library versions and bounded native HTTP adapter.
