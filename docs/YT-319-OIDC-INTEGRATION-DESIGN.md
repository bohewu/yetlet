# YT-319 — Optional OIDC integration

**Decision for review, 2026-12-23.** Retain application-owned OIDC. At
`e81f79c51c3c238bcf1a4ddcd6b30b0b951f3f49`, the checkout still has one
protocol implementation. Defer an SDK feature, dependency and migration.

## What changed since YT-116

The [YT-116 study](https://github.com/bohewu/yetlet/blob/4ad0978f8a70b36c307f5e538aa1a3aa496a7403/docs/YT-116-OIDC-ADAPTER-STUDY.md)
found no duplicate protocol work. The [Board](../examples/lab-operations-board/src/oidc.rs)
still owns discovery, login, callback and mapping. [Admin startup](../examples/admin-dashboard/src/main.rs)
enables that flow explicitly. Its [configuration function](../examples/admin-dashboard/src/oidc.rs)
resolves the client secret through `SecretProvider` and calls the same
`Oidc::discover`. [Auth Notes](../examples/auth-notes/README.md) uses synthetic
login codes. The newer [proxy and shared Session work](PROVIDER-OPERATIONS.md#oidc-cross-instance-origin-and-callback)
exercises multiple instances of the same flow. Extracting it would couple the
SDK to one application's origin, storage and account policy without removing
duplicate handlers. Keep native Axum/Tower composition under
[ADR 0005](adr/0005-opt-in-capability-modules.md) and [ADR 0014](adr/0014-layered-host-resource-lifecycle.md).

## Client and advisory assessment

The [Board manifest](../examples/lab-operations-board/Cargo.toml) pins optional
[`openidconnect` 4.1.0](https://docs.rs/openidconnect/4.1.0/openidconnect/)
with `reqwest`, `rustls-tls` and defaults disabled, replacing YT-116's 4.0.1.
Keep its discovery, typed code flow and ID Token verifier. Using the underlying
[`oauth2` 5.0.0](https://docs.rs/oauth2/5.0.0/oauth2/) alone would leave OIDC
discovery and identity validation to another implementation. Keep those checks
in maintained libraries following [OIDC Core](https://openid.net/specs/openid-connect-core-1_0.html)
and [OAuth security guidance](https://www.rfc-editor.org/rfc/rfc9700.html).

Both [workspace](../Cargo.lock) and [Admin](../examples/admin-dashboard/Cargo.lock)
locks resolve Board → `openidconnect` 4.1.0 → `rsa` 0.9.10.
[RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html)
now lists patched versions from 0.10.0. Both locks remain affected by version.
For this consumer, `Oidc::finish` delegates signature verification to the client.
Its [RSA verification path](https://github.com/ramosbugs/openidconnect-rs/blob/e20ddbb01ca68356f2979bc125f5613ab45b4e7e/src/core/crypto.rs)
uses the issuer's public key. The Board neither signs nor decrypts with an RSA
private key. Its client secret does not perform either operation. This supports
the existing [workspace exception](https://github.com/bohewu/yetlet/blob/77409fa6122952ae40230ded7a320793224c8dc3/.cargo/audit.toml) only for that use.
The ignore covers an advisory ID across the lock. Follow the [audit policy](CI-SECURITY-REVIEW.md)
for independent Admin audits, retaining unfiltered results. Reassess on any
consumer, dependency, algorithm or key-use change. No new audit or fix is claimed.

## Login and trust boundaries

1. The application selects one trusted HTTPS issuer, client ID, secret,
   subject map and registered callback. The sample restricts callbacks to
   loopback HTTP at `/board/oidc/callback`. The [Board routes](../examples/lab-operations-board/src/lib.rs)
   check exact Host and any supplied callback Origin. Forwarded headers cannot
   select discovery or redirects. Backchannel HTTP requires HTTPS, timeouts
   and disabled redirects.
2. Login POST requires Session CSRF. Rotate into an unauthenticated Session
   with fresh state, nonce, S256 PKCE verifier and a five-minute deadline.
   After query parsing, atomically take the pending transaction before exchange.
   Reject replay, expiration, state mismatch, provider error, mismatched
   optional `iss` or invalid code. A consumed attempt requires a new login.
3. Exchange the code with its verifier. Require a signed ID Token, verified
   issuer, audience, expiry and nonce, and check `at_hash` when present.
   Only the exact verified `(iss, sub)` selects an existing local account via
   that issuer's map. Unmapped subjects get 403. Email, names and provider
   roles grant nothing. Rotate Session and CSRF again on success.
4. Keep credentials, verifier and tokens server-side. Exclude protocol values
   and callback queries from logs, diagnostics and hydration. Preserve
   `no-referrer` and `no-store` on callbacks and limit the additional CSP
   `form-action` origin to the discovered authorization origin on the login page.

## Session, identity and freshness

The [Board record](../examples/lab-operations-board/src/domain.rs) retains a
local user after login. The [optional Admin resolver](../examples/lab-operations-board/src/auth.rs)
reads that binding and current local policy under `urn:yetlet:admin:local-accounts`.
It cannot recover the external pair. [Auth](../crates/yetlet/src/auth/mod.rs)
checks input shape in `Principal::from_verified`. The application must verify
identity first. Any future external mapping must preserve the exact issuer,
subject and scheme in protected server state or an authoritative reference,
validate tenant and current account binding, and reject invalid values without
truncation or inference from a local name.

Install Session outside `authenticate`. Return `Ok(None)` only for known
anonymous state. Required access can challenge or redirect to login. Deny
unauthorized resources with 403. Keep failures distinct even on optional routes.

- The synchronous [Memory bridge](../crates/yetlet/src/auth/session.rs) can see
  a fresh anonymous record after cookie expiry. In-flight retirement uses the
  application's failure response, unavailability returns 503 and missing
  middleware returns 500. The Board uses its own [Session wrapper](../examples/lab-operations-board/src/sessions.rs).
- Redis/Valkey resolution stays application-owned and async. Preserve
  [revision conflicts and uncertain outcomes](PROVIDER-OPERATIONS.md#redis-session-cas-operation-outcome-and-cookie-ordering).
  A timeout proves neither consumption nor rollback. Never blindly retry,
  assume successful rotation, grant access on outage or fall back to Memory.

The application owns authentication policy, project and write permissions,
CSRF and sensitive-write rechecks of current Session and account authority.
Local absolute expiry is independent of token expiry. CSRF-protected logout
revokes local continuity only. Discovery, JWKS, credentials and mappings are
startup snapshots. Coordinate restart and retire affected Sessions on trust
changes. The application must define reauthentication bounds, key refresh,
revocation and outage handling before migration. No automatic upstream disable
propagation, token refresh, introspection or IdP logout is established.

## Evidence and reopening criteria

[YT-094](https://github.com/bohewu/yetlet/blob/4ad0978f8a70b36c307f5e538aa1a3aa496a7403/docs/YT-094-OIDC.md)
covers its historical Linux loopback Chrome flow with JavaScript disabled.
The [Board tests](../examples/lab-operations-board/src/oidc/tests.rs) include
synthetic callbacks, public signature vectors and single-process cross-listener
consumption. Neither establishes a current live-provider exchange, cross-process
Admin login, production TLS or key rotation. This source comparison runs no
build, browser, CSP enforcement or provider tests.

Reopen when an independent application duplicates concrete discovery or
callback work. Compare both call sites and isolate only the repeated native
operation. Require separate passing API and Security design reviews before
implementation. Qualify any selected slice with [protocol rejection cases](THREAT-MODEL.md#7-authentication-protocol-requirements),
Session races and failures, real-provider login and logout, applicable browser
and CSP checks, and independent implementation review.
