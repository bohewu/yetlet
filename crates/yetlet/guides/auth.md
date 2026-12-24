# yetlet::auth

Install native identity resolution only on selected routes. Authentication
establishes a verified identity; business authorization remains application-owned.

**Experimental SDK module.** Included in `yetlet` SDK `1.0.0-rc.9`;
use the documented feature/target and source matching the version you consume.


## Prerequisites

Use Rust 1.99+ and the selected SDK source. Select `yetlet::auth`
explicitly in a native Axum application. Supply a resolver, its typed state,
an anonymous-response closure and resource authorization. The wiring below
assumes a fallible setup function; it is not a listener or a real login provider.
Enable `auth-session` only for the separately documented Memory bridge.

Two native integrations are available only in this checkout. Enable
`auth-oidc` for the [configured OIDC relying party](auth-oidc.md), including
its Memory Session wrapper or application-owned callback flow. Enable
`auth-oauth2` for [OAuth 2.0 clients and Bearer validation](auth-oauth2.md)
independently of OIDC and Session. Both features can be selected together.
Neither is included in the published rc.9 package.

## Minimal integration

### Native composition

Depend on this crate explicitly, then apply native Axum/Tower middleware only
to selected routes. Required extraction is `Authenticated`; optional extraction
is `Option<Authenticated>`. Both read the layer's private resolved state, without
consuming the body. State injected into the authentication layer is separate
from native handler State; ordinary application structs and Arc handles work.

This compiling wiring example deliberately resolves everyone as anonymous and
has a deny-by-default application policy. Replace the resolver with a maintained
provider's verified result and the policy with authoritative resource checks.
No submitted identity becomes trusted merely by calling the constructor.

```rust
use axum::{
    Router, http::{StatusCode, request::Parts},
    middleware::from_fn_with_state,
    response::{IntoResponse, Redirect}, routing::get,
};
use yetlet::auth::{
    Authenticated, Authentication, Principal, ResolveFuture, authenticate,
};

fn resolve<'a>(_parts: &'a mut Parts, _state: &'a ()) -> ResolveFuture<'a> {
    Box::pin(async { Ok(None) })
}
fn authorize(_principal: &Principal, _resource: &str) -> Result<(), StatusCode> {
    // No explicit application allow means denial.
    Err(StatusCode::FORBIDDEN)
}
async fn private_page(identity: Authenticated) -> Result<&'static str, StatusCode> {
    authorize(identity.principal(), "account")?;
    Ok("Private account")
}
let authentication = Authentication::new("application", (), resolve, || {
    Redirect::to("/login").into_response()
})?;
let app: Router = Router::new()
    .route("/account", get(private_page))
    .route_layer(from_fn_with_state(authentication, authenticate::<()>));
# Ok::<(), yetlet::auth::InvalidAuthenticationInput>(())
```

The same layer works with `App::route_layer`; no dependency on the server adapter
is needed in this crate's normal graph. Register routes before their layer;
sibling groups remain independent. Duplicate resolver layers on one request
produce a generic 500; nested authorization layers reuse the resolved identity.
Native Router 404/405 and middleware ordering rules remain authoritative.

## Expected result

The shown resolver returns `Ok(None)`: a request to the assembled `/account`
scope selects the explicit `/login` redirect, rather than granting access. The
example constructs no `/login` page. A real verified principal still needs the
application authorization check; the policy shown defaults to denial.

## Configuration and errors

### Principal and resolver

`Principal::from_verified(issuer, subject, authentication_name, tenant)` accepts trusted,
already-verified input and checks only shape. Nonempty, non-whitespace-only,
control-free values have these UTF-8 byte limits, without normalization or
truncation: issuer 2048, subject 255, authentication name 64, optional tenant 255.
Invalid inputs return value-free `InvalidAuthenticationInput`; the same error
covers invalid `Authentication::new` registration configuration. Provider-specific
protocol/claim rules are additional obligations. `same_identity` compares only
the exact issuer and subject. A change in authentication name, tenant, username
or roles leaves that comparison unchanged.
Debug redacts identity. There is no serde, Default, View or implicit principal
extraction from public extensions, headers or browser state.

`authentication_name()` returns the application-configured authentication
registration/resolver label, with the byte bound `MAX_AUTHENTICATION_NAME_BYTES`.
It is not an HTTP `WWW-Authenticate` protocol scheme, issuer, storage-backend type
or permission. Matching uses the exact configured string, without normalization.
The fixed Display message is `invalid principal or authentication scheme`;
it includes no rejected values. Both constructors return `InvalidAuthenticationInput`.

`Resolver<S>` is a borrowed Parts/state function returning `ResolveFuture`:
`Result<Option<Principal>, Response>`. One boxed future is used per installed
request; configuration/state is shared through Arc. These are selected costs,
not a zero-overhead claim for installed authentication.

| Resolver result / condition | Effect |
|---|---|
| `Ok(Some(principal))` with the selected authentication name | Required/optional extraction succeeds; application authorization is still required |
| `Ok(None)` | Optional extraction returns None; required extraction calls the explicitly supplied anonymous-response closure |
| `Err(response)` | Stops the request; invalid credentials, malformed input and unavailable services must remain errors, even on optional routes |
| No installed layer, duplicate layer, mismatched principal authentication name | Generic 500, never anonymous or a handler call |

The resolver must validate credentials, enforce its validity/freshness bounds,
return redacted responses (normally 400 malformed, 401 invalid credentials,
503 unavailable), and never fall back to a weaker provider. Authentication
errors and application policy errors are native responses; no result hierarchy
or policy engine is added. A raw Principal extension is removed before
resolution. This private-state boundary protects against untrusted request
assertions; it cannot sandbox malicious application/provider middleware.

Failure mapping is explicit. An HTTP 401 needs a nonempty applicable
`WWW-Authenticate` challenge; a missing/empty challenge fails closed to generic
500. The application owns complete challenge syntax and applicability: the
crate does not implement an HTTP authentication scheme. A cookie/form consumer
may explicitly select a local 303 login redirect instead. No Basic/Bearer
challenge, redirect, identity-header parser or permission is installed by default.
Never redirect outages, policy denial or attacker-controlled return URLs.

Every response inside the selected scope, including errors and redirects, is
`Cache-Control: no-store`; existing Set-Cookie, Vary and other headers survive
ordinary processing. Response bodies remain streaming. Explicitly choose
escaped display data for SSR; never render Principal or credentials. The
application/provider owns error/log redaction, authorization and any CSRF,
cookie, revocation or policy service; successful extraction grants no business
access. An uncertain/failed policy lookup must not turn into an allow.

### Username and roles in the source checkout

`Principal::from_verified` sets `username()` to the verified subject and starts
with empty `roles()`. A trusted resolver can use
`principal.with_attributes(username, &roles)?` to replace both attributes from
verified data. This checks shape only. Keep using issuer and subject for account
lookup because display names can change or be shared.

The optional [OIDC](auth-oidc.md) and [OAuth 2.0](auth-oauth2.md) providers
accept `yetlet::auth::ClaimMapping` through their mapping constructors. Existing
constructors keep the defaults. The examples use `ClaimMappingConfig` to
select either a literal name or a JSON Pointer for each attribute in one
verified snapshot. Choose just one form per attribute. Literal keys keep
dots and slashes exactly as written.

- `username_claim` defaults to `"sub"`. A missing or invalid custom username
  rejects authentication.
- Omit both role selectors to disable role mapping. A missing selected claim or an
  empty array gives no roles. A string gives one role, even if it contains
  commas or spaces. An array must contain only valid strings. Null or a
  malformed element rejects authentication.
- Selectors, usernames and roles must be nonblank and control-free, with at
  most 255 UTF-8 bytes each. Invalid selectors fail setup. At most 128 roles
  and 16 KiB of role text are allowed before exact duplicates are removed.
  The first occurrence of each role keeps its position.

For nested data, set `username_claim_pointer = "/profile/display"` or
`roles_claim_pointer = "/realm_access/roles"`. For an individual client use
`/resource_access/reports-api/roles`. These are nonempty [JSON Pointers](https://www.rfc-editor.org/rfc/rfc6901)
starting with `/`. Escape a literal slash as `~1` and a tilde as `~0`.
Use `/teams/0/name` for the first array entry. Empty member names are valid.
A missing member or out-of-range index yields no value. Bad escapes,
noncanonical array indices and traversal through scalars are errors.

Use `claims.get_pointer("/profile/display")?` for an optional JSON value or
`claims.get_as_pointer::<Vec<String>>("/realm_access/roles")?` for a typed
array. A present JSON null is distinct from a missing path. The requested
type must accept that value. Duplicate object keys invalidate a response,
including within nested objects. Existing `get` and `get_as` read literal keys.

`claims.observed_at()` is the local wall-clock time of verification.
`principal.claims_updated_at()` returns that observation for mapped attributes
and `None` for locally constructed or manually replaced attributes. Reusing a
snapshot preserves its time. A new observation can contain unchanged values.
The timestamp cannot establish token lifetime, provider update time or access.

Use `principal.has_role("report-reader")` for one exact, case-sensitive match,
`principal.has_any_role(&["report-reader", "report-editor"])` for either or
`principal.has_all_roles(&["reviewer", "publisher"])` for both. Both list
checks return false for an empty requirement. Use the borrowed `roles()` slice
when policy needs to inspect the values. The application decides what a match
permits and when a fresh local permission check is required. Keep role lists
and raw claims out of logs and browser state.

### Boundaries

The native integration tests use a synthetic resolver, not a production login protocol. Distributed Session
bridging, real OIDC, cookie changes, account storage, refresh/revocation services
and provider-specific operational qualification are outside the standalone
`auth` feature. A separately reviewed optional Memory Session/Cookie bridge
was selected without changing the native authentication foundation. Existing Session APIs and
no-JS form support are preserved; asynchronous Redis bridging remains unselected. The `auth` feature exposes this native module in the consolidated SDK;
native APIs remain absent on wasm32.
Baseline apps do not depend on it, initialize its state or execute its layer.

### Optional Memory Session bridge

Enable `features = ["auth-session"]` explicitly. Compose existing Session middleware
**outside** `authenticate`: the Session extension must exist before resolution.
The `session::memory` helper reads the server-owned reference synchronously and
calls your identity mapping; no Session ID or Principal is automatically stored
in browser state. Unknown/expired cookies may already have become new anonymous
records according to Memory's existing contract. An in-flight retired record
uses your selected failure response; provider unavailability is always 503 and
a missing Session layer is 500, including on optional routes.

```rust
# #[cfg(feature = "auth-session")]
# fn example() {
use axum::{http::{StatusCode, request::Parts}, response::{IntoResponse, Redirect}};
use yetlet::auth::{Principal, ResolveFuture, session};
#[derive(Clone, Default)]
struct IdentityRef { account: Option<String> }
fn resolve<'a>(parts: &'a mut Parts, enabled: &'a bool) -> ResolveFuture<'a> {
    Box::pin(async move {
        session::memory::<IdentityRef>(parts, |record| {
            let Some(subject) = record.account else { return Ok(None) };
            if !*enabled || subject != "account-one" {
                return Err(StatusCode::FORBIDDEN.into_response());
            }
            // This reference came from protected server-owned Session state.
            // A real app performs current authoritative account mapping here.
            Ok(Some(Principal::from_verified("urn:app:accounts", &subject, "memory", None).unwrap()))
        }, || Redirect::to("/login").into_response())
    })
}
# }
```

Login verification, CSRF before mutations, replace-and-rotate on login and
revocation on logout stay explicit. Authorize resources independently and
recheck current Session/account policy at sensitive business commit boundaries.
The qualified HTTP fixture uses live process-local account policy and serializes
logout/writes; it supplies no cluster-wide revocation or production IdP guarantee.
No async rewrite or Redis dependency is added to the foundation.

## API reference

See [Auth source/rustdoc](../src/auth/mod.rs), the [Memory helper](../src/auth/session.rs) and
the [current API reference](https://github.com/bohewu/yetlet/blob/master/docs/API-REFERENCE.md). Rustdoc setup context
lines beginning with `# ` support example compilation; embed the actual wiring
in your own fallible setup function instead of copying them as Rust statements.

<details>
<summary>Historical delivery context and evidence</summary>

Unpublished, experimental, explicitly selected **native** identity foundation.
It implements the reviewed authentication contract
at a bounded native-only implementation scope. It verifies no
credentials itself and installs no default Session, Cookie, OIDC or Bearer provider.
The separately enabled `auth-session` feature adds a bridge to existing Memory Session;
the Memory bridge is separately verified at its native scope.

</details>
