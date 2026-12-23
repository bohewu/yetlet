# YT-321 — Native HTTPS reads for private endpoints

**Checkout implementation.** Independent design review approved this API
and the shared transport boundary before implementation.
The SDK baseline is `964812a8e52b9d17a9e9bc7a685a9476d0c34a09` (rc.9
checkout). No publication, Console adoption or production qualification is
implied.

## Why share this code

The [consumer design](YT-321-MANAGEMENT-CLIENT-DESIGN.md) deferred HTTPS
pending evidence of reuse. One consumer, Yetlet Console 0.1.0 at
`badae820cdf4d89e6da581954f143d6342f32ef7`, has two distinct read protocols.

| Console source | Existing behavior |
|---|---|
| `src/read.rs:34–110` | Applications builds an authenticated JSON GET, sets Host and a timeout, submits it, inspects the head and collects a bounded body. |
| `src/deployment/client.rs:56–106` | Agent status repeats those steps in the GET branch and code shared with the action PUT. |
| `src/transport.rs` | Both already share origin checks, CA loading, TLS client construction and credential file handling. Count these only once. |

The shared unit is one authenticated private GET through bounded completion.
Keep each protocol's response checks in its caller. The trial must measure
the savings, including code that must remain for PUT. This is evidence of
two uses within a single application.

## Public API in this checkout

Following [ADR 0014](adr/0014-layered-host-resource-lifecycle.md), add
`yetlet::https_read` behind default-off `https-read` and
`cfg(not(target_arch = "wasm32"))`. Use the [existing crate](../crates/yetlet/Cargo.toml)
and its native optional Tokio (net, rt, time), Rustls (ring, std, TLS 1.2),
Hyper (client, HTTP/1), hyper-util (Tokio, client-legacy, HTTP/1) and
hyper-rustls dependencies. Add native optional `http-body-util` for the
empty request and frame reads. Move Hyper's unconditional `server` selection
on the optional dependency to `web-tls`. Select no Web, server, ACME,
management, JSON or Browser feature from `https-read`. On wasm32 the feature
alone adds no module or transport dependencies. Use the caller's Tokio runtime
with I/O and time enabled.

The types below use `std::net::SocketAddr`, `std::time::Duration`,
`rustls::RootCertStore` (0.23) and `http` 1.x header types via `hyper::http`.

```rust
pub struct Client { /* private */ }
pub struct Response { /* private */ }
pub enum Error {
    InvalidInput, Tls, Unreachable, Timeout, TooLarge, Body,
}
impl Client {
    pub fn new(address: SocketAddr, roots: RootCertStore) -> Result<Self, Error>;
    pub async fn get(&self, path: &str, authorization: &HeaderValue,
                     timeout: Duration, limit: usize) -> Result<Response, Error>;
}
impl Response {
    pub fn status(&self) -> u16;
    pub fn headers(&self) -> &HeaderMap;
    pub async fn body(self) -> Result<Vec<u8>, Error>;
}
```

- The application independently approves the endpoint and trust bundle.
  `new` accepts only a nonzero port on private or loopback IPv4 or unique-local
  or loopback IPv6 without scope or flow information, and nonempty roots.
  Use only these roots, ring safe protocol defaults (TLS 1.2/1.3), normal
  certificate and exact IP SAN verification, and no client certificate.
  The fixed socket supplies the HTTPS authority and Host including the port
  and brackets for IPv6. Never resolve a hostname or take a destination from
  a response.
- Accept only an origin-relative path beginning with one slash, with nonempty
  segments made of ASCII letters, digits, dot, underscore or hyphen. Reject
  dot segments (`.`, `..`), escapes, query, fragment, userinfo and absolute
  or network-path URLs. Callers choose approved routes and validate IDs.
  Send one direct HTTP/1.1 GET with an empty body, `Accept: application/json`
  and one opaque, nonempty Authorization value cloned and marked sensitive.
  No ambient credentials, proxies, redirects, automatic retries or idle pool.
- Start one checked monotonic deadline before network work. Reject zero or
  unrepresentable timeouts and zero limits. Use the same absolute deadline
  for connect, TLS, response head and all body reads, including caller delay
  between stages. Return every parsed final status and original header
  multimap immediately, including errors and redirects. **Never wait for the
  body or check its length, content type or protocol before exposing a denial.**
  A caller can drop the response without consuming it.
- `body` consumes the response once. Check expiry on entry and through
  completion, even for ready data. Count all data bytes including whitespace
  after HTTP framing, with no automatic content decompression. Check each
  frame against remaining space before appending, without allocating from
  untrusted lengths. Accept exactly the limit at clean completion. Reject
  excess even without Content-Length. Never return a partial body.
- Report invalid configuration or request as `InvalidInput`, Rustls verification
  and TLS errors as `Tls` (including errors nested in I/O), other pre-head
  connection or exchange failures as `Unreachable`, deadline expiry as
  `Timeout`, excess data as `TooLarge` and broken or truncated bodies as
  `Body`. Provide sanitized Debug, Display and std::error::Error for errors.
  Never log or echo credentials, headers or payloads. HTTP statuses remain
  separate from transport errors.

## Console integration

Keep enrollment, CA file checks and parsing (1 MiB maximum), credential file
permissions, separation and rotation in Console. Preserve approved literal
HTTPS origins and dedicated sensitive Bearer values. Retain admission,
authorization, cache, scheduling, backoff, persistence and UI policy there.

1. **Applications.** After admission record a monotonic start immediately
   before `get` on the [management routes](../crates/yetlet/guides/management.md)
   with 5 seconds and 262,144 bytes. On return first inspect `status()`.
   On 401 or 403 synchronously call `invalidate_if(|_| true)` before any
   further validation or await. A later timeout can map to Unreachable,
   which normally permits retained data, but the old sample is already gone.
   Require exactly one Content-Type equal to `application/json` and one
   Cache-Control equal to `no-store`. Capture the existing whole-second
   Retry-After hint for validated 429/503 only. Map TLS separately, timeout
   and connection failures to Unreachable, and input, size and body failures
   to Invalid. Preserve typed success and error checks, tuple, run and scope
   invalidation, viewer checks and full elapsed age through cache residence.
2. **Deployments status.** Use the reader credential and `Binding::path()`
   with 10 seconds and 4,096 bytes. Require exactly HTTP 200 and one
   Content-Type equal to `application/json`. Keep `Status::decode` against
   the expected binding. Leave PUT, its client, action credential, intent and
   acknowledgement matching in Console.

Keep Console's current v1 decoder during the transport trial. SDK consumers
can separately enable `management-client` and pass status, bytes and expected
tuple or identity to the [checked v1 functions](../crates/yetlet/src/management/v1/client/mod.rs).
No second decoder or route wrapper is needed. A decoder migration would also
need to assess Console's acceptance of bare extension IDs.

## Acceptance after design review

- Exercise controlled loopback TLS with synthetic roots and credentials only.
  Check exact requests, untrusted CA and wrong IP rejection before sending
  authorization, invalid origins and paths, no redirect or retry, duplicate
  headers, exact and over-limit streamed bodies, truncation and a delayed
  head plus body exceeding one total deadline.
- Use the archived Console source and its published rc.8 lock as baseline.
  The existing 30 library tests passed. They cover Applications reads and
  status decoding, so add focused loopback coverage that actually calls
  `Client::status` on both versions. Change the SDK dependency only in the
  trial copy. Exercise both readers, including wrong binding, status and
  header failures, limits and timeouts. Prime the Applications cache and
  verify immediate revocation on 401/403 with invalid headers, malformed,
  oversized, truncated or stalled bodies, including while a body is pending.
  Preserve the original tests. Record source and lock identities, commands,
  outcomes and trial patch. Compare removed GET mechanics with added glue and
  report retained write code separately. Leave Console main and its pin intact.
- Compare all twelve locked normal/feature trees against the baseline for
  native and Wasm Core, provider and pure client, three Browser selections
  and native Web, web-tls and ACME. Explain any direct feature edge changes
  and verify unchanged effective selections. Check native adapter alone and
  with the pure client, its Wasm exclusion, existing management tests, scoped
  formatting, Clippy and documentation. Record actual results and limitations
  before independent final review. No live provider, browser execution, CSP
  or release claim follows from these checks.

## SDK verification

The [native implementation](../crates/yetlet/src/https_read.rs) and
[loopback tests](../crates/yetlet/tests/https_read.rs) were checked on
Ubuntu 26.04.1 LTS x86_64 with Rust and Cargo 1.99.0. The seven tests passed
with synthetic certificates and authorization. They cover request shape,
invalid inputs, untrusted CA and wrong IP, redirect and denial heads before
body completion, duplicate headers, no retry after a failed exchange,
streamed limits, truncation and deadline expiry during and between stages.
All nine provider tests passed under both provider and client selections,
as did all twelve existing client tests.

All twelve baseline selections compiled. Ten locked normal/feature trees
matched byte for byte. The Web TLS and ACME trees each lost only a duplicate
direct `hyper/server` edge after moving that selection to `web-tls`.
Both still enable Hyper server support. The lockfile is unchanged. Native
`https-read` compiled alone and with `management-client`. Its standalone
tree includes no Hyper server, Web, management, JSON or Browser dependency.
On `wasm32-unknown-unknown` the standalone selection compiled with a tree
identical to Core. Strict Clippy passed for both native selections (library
and tests) and the standalone Wasm library. Workspace formatting passed.

Local commands, logs, tree comparisons and source hashes are under
`artifacts/verification/yt321-https-adapter-20261223`. The initial test
fixture borrowed a temporary header across joined futures. Giving the
synthetic value static storage fixed the fixture before the passing run.
These checks cover the SDK only. The Console trial is a separate checkpoint.

## Console trial checkpoint

On the same Ubuntu x86_64 toolchain, an archived copy of the Console revision
above passed its 30 original library tests with the published rc.8 pin.
Six additional loopback tests passed with that pin and again with the local
rc.9 SDK, retaining `web-tls` and `html` and adding `https-read`. Only the
Yetlet package entry changed in the trial lockfile. The candidate passed all
36 library, seven Agent and seven Console tests, formatting and strict
all-target Clippy. The original Console checkout, manifest and lock were
unchanged.

Both readers sent the expected path, Host, JSON Accept and dedicated reader
authorization. Tests accepted exactly 262,144 and 4,096 bytes respectively
and rejected one additional byte. With a two-second delay before the head
and a stalled body, the reads expired at the original five- and ten-second
deadlines. Both 401 and 403 removed the primed sample while the body was
still pending and it stayed absent after timeout. Invalid headers, malformed,
oversized and truncated denial bodies also left no sample. Checks covered
validated retry hints, strict headers, CA and IP rejection, exact status 200
for deployment reads and mismatch of the expected application binding.

The four production Rust files went from 690 to 673 lines (88 added, 105
removed). Two direct GET builders became two SDK calls. The Applications
read method fell from 36 to 24 lines, with a 14-line transport error mapping
replacing 17 lines of connection error inspection. Status now takes 13 lines
including its head and binding checks. The original status branch shared
response handling with PUT, so the remaining 23-line action method and
16-line TLS client builder still belong to Console. The two methods share
the same 11-line deployment head check. Both Hyper client dependencies
remain. This demonstrates reuse across two protocols in one application,
with modest savings in Console code.

The local evidence directory above contains `console-source.tar`,
`console-fixtures.patch` for rc.8 and `console-migration.patch` for the
candidate. Both patches start from the archive. `console-commands.log`,
`console-before-final.log`, `console-after.log` and their source hashes
identify the successful trials. Earlier quota and test fixture failures are
retained. No live provider, deployment operation, browser, CSP or production
qualification was attempted.
