# yetlet::web

Build native JSON endpoints and optional HTML pages with a small facade over
Axum/Tower. The Web capability does not install browser, Session or configuration
services.

Select `web` for native HTTP and add `html` for SSR. SDK alpha.8 uses the
`server-axum` feature and `yetlet::server_axum` imports. For that API, follow the
[first-app guide](https://github.com/bohewu/yetlet/blob/master/docs/FIRST-APP.md)
at their selected published revision.


## Prerequisites

Use this checkout with Rust/Cargo 1.99.0 and prepared locked dependencies, or allow
Cargo to fetch them. Run the example below from the repository root. No Node.js,
WASM target or optional provider is required for this path.

## Minimal integration

### Choose the required capability

| Cargo features | Available surface |
|---|---|
| `web` | `App`, managed `WebHost`, native extractors/responses, RequestContext, Router/Tower integration and advanced `HttpWorker`; no View or HTML |
| `web-tls` | Experimental managed HTTPS with fixed or reloadable SNI certificates and optional startup probes |
| `web-tls-post-quantum` | Experimental hybrid TLS 1.3 key agreement ([per-host opt-in](#enable-hybrid-post-quantum-key-agreement)) |
| `web-http2` | Experimental managed HTTPS with HTTP/2 and HTTP/1.1 ([setup](#enable-http2-over-https)) |
| `acme` | Experimental HTTP-01 provisioning and renewal for one or more names ([guide](acme-http01.md)) |
| `html` | Pure HTML serialization with View; no HTTP serving |
| `web,html` | Web plus `Page`, `App::page`, document/render helpers and View-related prelude imports |

Yetlet `1.0.0-rc.2` supports fixed and reloadable single-identity TLS,
single-site ACME HTTP-01, and `Page` asset helpers. SNI, HTTPS startup probes,
HTTP/2, multi-domain ACME, HSTS, and `Page::with_csp` require version
`1.0.0-rc.3` or later.

An API-only application can use the Web prelude or explicit imports without
enabling HTML:

```rust
use yetlet::web::{App, response::Json};

async fn status() -> Json<&'static str> {
    Json("ready")
}

let app: App = App::new().get("/api/status", status);
```

Construction does not bind or start a runtime. Call `app.serve().await` from the
application's Tokio runtime when ready to serve it.

Since SDK `1.0.0-rc.1`, `web` alone provides `yetlet::web::DEFAULT_CSP`
and its prelude export for custom responses. SDK alpha.9 required both
`web` and `html` for these exports.

### Start a native page and JSON API

From the repository root, run the existing complete example:

```bash
cargo run --locked -p yetlet --features web,html --example server-axum-minimal
```

The checkout example uses this package's `App::serve()` and opts into the curated
`yetlet::web::prelude` for imports such as `App`, `View` and `Json`.
`App::serve()` binds exactly to `127.0.0.1:7878` for local plain HTTP, serving
`/` and `/api/status`. Use `App::serve_on(address)` to choose an explicit bind
address. All-interface addresses expose the listener on other network interfaces.
Both methods run on the application's Tokio runtime and return bind errors.

Use `into_router()` and native Tokio/Axum for listener ownership, direct TLS or
application-owned shutdown with `with_graceful_shutdown`. This checkout
explicit-listener example requires `web,html`.

```rust
use yetlet::view::View;
use yetlet::web::{App, response::Json};

async fn home() -> View {
    View::text("Hello from Yetlet")
}
async fn status() -> Json<&'static str> {
    Json("ready")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app: axum::Router = App::new()
        .page("/", "Yetlet", home)
        .group("/api", |api| api.get("/status", status))
        .into_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

## Expected result

The explicit-listener code above serves HTML at `http://127.0.0.1:3000/` and JSON
at `/api/status`. The checkout command uses `http://127.0.0.1:7878/`.
`Page` produces escaped complete documents with the default strict CSP. Ctrl+C
stops the foreground listener; a Router setup alone does not bind a listener.

## Document selected API handlers

The native Web `openapi` feature is available starting with SDK `1.0.0-rc.13`. With Axum 0.8 and
utoipa 6 in your application, annotate selected handlers with
`#[utoipa::path(...)]`. Import `yetlet::web::openapi::{OpenApiRouter, routes}`
and register a handler with `OpenApiRouter::new().routes(routes!(handler))`. Use
`split_for_parts()` to get the Axum router and the OpenAPI 3.1 document.
Plain Axum routes can coexist and stay outside the document. Serialize the
document with `to_pretty_json()` to export it, or explicitly mount
`json_router(document)` to serve `openapi.json` under a prefix.

### Mount Swagger UI with OAuth

Enable `swagger-ui` and mount the OpenAPI document explicitly. The application
supplies its public OAuth client ID and the browser-visible origin. In this
example, `document` is the OpenAPI document returned by `split_for_parts()`.

```rust
use yetlet::web::openapi::SwaggerUi;

let docs = SwaggerUi::new()
    .oauth2_pkce("books-swagger")
    .default_scopes(["books.read"])
    .try_it_out(true)
    .mount("/developer/docs", document)?;
let callback = docs.callback_url("https://api.example.test")?;
let docs_router = docs.into_router();
```

The mount serves the UI at `/developer/docs/index.html`, its OpenAPI document
at `/developer/docs/openapi.json`, and the OAuth callback at
`/developer/docs/oauth2-redirect.html`. Register the exact `callback` value,
`https://api.example.test/developer/docs/oauth2-redirect.html`, with the IdP.
Supply the public scheme, host and port as seen by the browser, including any
non-default port. Use the origin from application configuration even behind a
reverse proxy. `callback_url` uses the supplied origin and mount prefix, and
the browser resolves the callback from the URL of the mounted UI. Set the
proxy's public path to match the configured prefix. With OAuth omitted,
`callback_url` returns `None` and the callback route is absent.

Apply the application's access middleware to `docs_router` before merging it
into the API router. The router already includes the prefix, and a middleware
layer applied here covers the UI, JSON, assets, bootstrap configuration and
OAuth callback together. The application owns the mount, listener and access
policy. Use `SwaggerUi::router()` and `json_router(document)` if you need to
assemble the routes manually.

Configure the OAuth Authorization Code flow URLs and available scopes in the
OpenAPI document. Use an IdP public client registered for Authorization Code
with S256 PKCE and supply only its public ID to `oauth2_pkce`. Default scopes
preselect advertised scopes in the authorization dialog. `try_it_out(true)`
allows interactive API requests. The IdP controls granted scopes, and the
application authorizes every API request. Swagger UI keeps access tokens in
memory. For an approved cross-origin token endpoint, configure the IdP's CORS
policy for the UI origin and allow the endpoint in the index response's CSP
`connect-src`. Keep the callback's strict CSP. The [REST sample](https://github.com/bohewu/yetlet/blob/master/examples/rest-api/README.md#run-swagger-ui-with-local-keycloak)
shows application sign-in and API authorization with a local Keycloak issuer.

## Per-host HTTPS

Select `web-tls` to serve HTTPS through a managed `WebHost` on either Web
driver. Each Host defaults to plain HTTP. Pass a leaf-first PEM certificate
chain and its matching unencrypted PEM private key to configure a fixed
identity or obtain a reload handle. The application supplies the PEM bytes.

```rust
use yetlet::web::{App, WebError, WebHost, WebTls, WebTlsReloader};

fn hosts(chain: &[u8], key: &[u8]) -> Result<(WebHost, WebHost, WebTlsReloader), WebError> {
    let fixed = App::new().into_host().with_name("fixed").with_address("127.0.0.1:8443")
        .with_tls(WebTls::fixed(chain, key)?);
    let (tls, reloader) = WebTls::reloadable(chain, key)?;
    let rotating = App::new().into_host().with_name("rotating").with_address("127.0.0.1:9443")
        .with_tls(tls);
    Ok((fixed, rotating, reloader))
}
```

Install the Hosts in a `HostGroup`. When new material is available, call
`reloader.reload(new_chain, new_key)?`. A successful call publishes both for
newly accepted connections on that Host. Established connections, including
open SSE responses, continue using their original TLS session. An invalid
PEM or mismatched key returns an error and preserves the previous identity.
Clients verify the certificate chain and hostname against their own trust roots.

TLS Hosts default to listener initialization for readiness. Use
`with_https_probe` to also verify a route before the group opens admission.

```rust
use yetlet::web::{App, HttpsProbe, WebError, WebHost, WebTls};
use yetlet::web::http::{Method, StatusCode};

fn secure_host(tls: WebTls, ca_pem: &[u8]) -> Result<WebHost, WebError> {
    let probe = HttpsProbe::new(
        Method::GET, "/ready", StatusCode::NO_CONTENT, "app.example.test", ca_pem,
    )?;
    Ok(App::new()
        .get("/ready", || async { StatusCode::NO_CONTENT })
        .into_host()
        .with_tls(tls)
        .with_https_probe(probe))
}
```

Supply the trust roots as a PEM bundle and use a DNS name covered by the
certificate. The probe connects to the Host's bound endpoint without DNS
resolution, sends that name as SNI, and sets the HTTP `Host` to the name and
actual bound port. It verifies trust and name, then checks the exact status
over HTTP/1.1, including on a listener with HTTP/2 enabled. The method,
path-and-query, SNI and authority scope the startup admission exception.
`with_timeout` sets a single budget for connecting, handshaking and checking
the status. This runs at startup. Use a separate open-admission check for
ongoing monitoring or certificate rotation.

Use `HttpProbe` with plain HTTP and `HttpsProbe` with TLS. A transport
mismatch fails `HostGroup::build()` before the listener binds. If both
probe builders are called, the last one selects the startup check.

### Bound HTTPS connections

SDK `1.0.0-rc.13` includes a default ceiling of 1,024 accepted connections per
managed HTTPS listener and a 10-second HTTP/1 request-header deadline. The
ceiling covers TLS handshakes, established connections and upgraded
connections. The listener waits for an available slot before accepting another
socket.

Pass a configured TLS value to `WebHost::with_tls` to adjust both settings.

```rust
let tls = WebTls::fixed(chain, key)?
    .with_connection_limits(128, std::time::Duration::from_secs(5))?;
```

The header deadline applies to each HTTP/1 request, including the next request
on a keep-alive connection. It leaves response bodies and active SSE streams
free to continue. HTTP/2 connections share the connection ceiling. Certificate
reloads keep the configured limits.

Budget file descriptors across all listeners. Add their connection ceilings
and leave headroom in the process's open-file limit for the listening sockets,
upstream connections, open files and other application resources. Adjust each
listener's ceiling to fit the deployment's descriptor budget.

### Enable hybrid post-quantum key agreement

Hybrid key agreement requires SDK `1.0.0-rc.4` or later. Enable the default-off
`web-tls-post-quantum` Cargo feature, which includes `web-tls`, then opt in for
each managed Host that needs hybrid key agreement.

```rust
use yetlet::web::{WebError, WebTls};

fn hybrid_tls(chain: &[u8], key: &[u8]) -> Result<WebTls, WebError> {
    WebTls::builder()
        .with_post_quantum_key_exchange()
        .fixed(chain, key)
}
```

Pass the resulting configuration to `WebHost::with_tls`. The builder offers
four build methods matching the direct constructors. Use `fixed`, `reloadable`,
`fixed_sni`, or `reloadable_sni`. The direct constructors and an unmodified
builder continue to use Ring's classical configuration, even in a build with
the feature enabled. Reloading the certificate or SNI map retains the Host's
selected key agreement configuration.

The hybrid configuration adds the AWS-LC `X25519MLKEM768` group for TLS 1.3
as specified in [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html).
Ring continues to handle certificates, signatures and classical groups. TLS 1.3
group selection follows the client's offered group order among mutually
supported groups. A classical-only client can still connect using a shared
classical group.

The managed Host uses its own provider configuration. If your application also
enables `session-redis-tls`, configure its process-wide provider before opening
a Redis or Valkey TLS connection. See [provider selection for Redis and Valkey](session-redis.md#select-a-provider-when-combining-tls-features).

### Enable HTTP/2 over HTTPS

Select `features = ["web-tls"]` on the `yetlet`
dependency for HTTP/1.1. Select `features = ["web-http2"]` for both
HTTP/2 and HTTP/1.1. The feature includes `web-tls` and applies to all
managed HTTPS listeners in the build. Use the same `WebHost::with_tls`
configuration shown above. Each managed HTTPS connection uses the Hyper
HTTP driver selected by TLS ALPN, with `h2` preferred.
Clients offering only `http/1.1` negotiate HTTP/1.1. Clients that omit ALPN
can still send HTTP/1.1 requests. These settings apply to single-certificate
and SNI hosts, including new connections after certificate reload.
With `web-tls` alone, managed TLS uses its existing HTTP/1.1 behavior
without advertising an ALPN protocol.

Use HTTP/1.1 for WebSocket upgrades on managed HTTPS. HTTP/2 extended
CONNECT is disabled.

Managed HTTPS uses Hyper for HTTP/1.1 and optional HTTP/2. Plaintext listeners
use `axum::serve`. If another dependency enables `axum/http2` or
`hyper-util/http2`, Cargo unifies those features and plaintext listeners can
also detect HTTP/2 prior knowledge.

Run the loopback integration tests from the repository root to see both
protocols negotiate against a real listener with temporary certificates.

```sh
cargo test --locked -p yetlet --no-default-features --features web-http2 --test web_host_tls
```

### Serve multiple DNS names on one HTTPS listener

Use `WebTls::fixed_sni` or `WebTls::reloadable_sni` with a
`WebTlsSniIdentity` for each name. TLS uses the client's server name (SNI)
to choose a certificate. Each entry has an exact, case-insensitive DNS name
without a trailing dot and a leaf-first PEM chain with its private key.
The handshake fails when SNI is missing or names an unconfigured site.
Applications handle HTTP authority routing and site authorization in the
Router.

```rust
use yetlet::web::{App, WebError, WebHost, WebTls, WebTlsSniIdentity, WebTlsSniReloader};

fn https_host(
    site_a: WebTlsSniIdentity<'_>,
    site_b: WebTlsSniIdentity<'_>,
) -> Result<(WebHost, WebTlsSniReloader), WebError> {
    let (tls, reloader) = WebTls::reloadable_sni(&[site_a, site_b])?;
    let host = App::new().into_host().with_address("127.0.0.1:8443").with_tls(tls);
    Ok((host, reloader))
}
```

Create the entries with `WebTlsSniIdentity::new(name, chain_pem, key_pem)`.
To replace A's certificate and retain B's, call
`reloader.reload(&[updated_site_a, current_site_b])`. Each call supplies
the complete map. The SDK parses the PEM material, checks names for
duplicates, and checks that every leaf covers the configured name and
matches its key before publishing the map. Clients verify trust and
certificate validity during the handshake. A rejected reload preserves
the entire previous map. The replacement applies to newly accepted TCP
connections, and established connections continue to drain normally.

#### Choose a key exchange policy per DNS name

Use `WebTls::fixed_sni_policies` or
`WebTls::reloadable_sni_policies` when sites need different key exchange
settings. The existing SNI constructors keep one Host-wide setting and
strict SNI matching. With `web-tls` alone, each `WebTlsSniPolicy::new`
uses Ring's classical defaults. This example also enables
`web-tls-post-quantum` and opts in only site A. A offers
`X25519MLKEM768` alongside classical groups, so a classical client can
still negotiate `X25519`. Enabling the feature alone leaves B unchanged.

```rust
use yetlet::web::{WebError, WebTls, WebTlsSniIdentity, WebTlsSniPolicy, WebTlsSniPolicyReloader};

fn site_tls(
    a: WebTlsSniIdentity<'_>,
    b: WebTlsSniIdentity<'_>,
) -> Result<(WebTls, WebTlsSniPolicyReloader), WebError> {
    let a = WebTlsSniPolicy::new(a).with_post_quantum_key_exchange();
    let b = WebTlsSniPolicy::new(b);
    WebTls::reloadable_sni_policies(&[a, b], None)
}
```

For a fixed table, use `WebTls::fixed_sni_policies(&[a, b], None)?`.
With either constructor, `None` rejects missing or unmapped SNI.
`Some("a.example.com")` selects that site's entire policy in those cases
and requires a matching entry in the same table. An exact match wins even
if negotiation then fails. Clients still verify the server certificate's
trust, validity and coverage of the requested name. Connection metadata
reports the actual SNI or its absence. The application must check HTTP
authority and authorize each request.

Call `reloader.reload(&policies, default_sni)` with the complete nonempty
table. The SDK checks DNS names, case-insensitive uniqueness, certificate
coverage, key matches and the optional default before swapping everything
atomically. Omitted entries disappear. A failed reload keeps the previous
table. Each entry has independent TLS resumption state, reset on every
successful replacement even for unchanged entries.

The listener snapshots the table at TCP accept. A delayed ClientHello
uses that snapshot, and established streams continue across rotation.
Only new accepts see the replacement. One 10-second deadline covers
ClientHello, bounded name lookup and handshake completion. All sites share
the listener's 64 pending handshake slots and default 1,024 connection
limit. The default HTTP/1 header timeout remains 10 seconds.

## Execution ownership

`App::serve` and `serve_on` use the caller's Tokio runtime and create no dedicated
thread. Their consuming futures provide ordinary HTTP serving; cancelling one
does not promise graceful drain or framework-managed resource finalization.

### Manage multiple HTTP services

`App::into_host()` and `WebHost::new(router)` produce inert Host descriptions.
They use the built-in HostGroup coordinator for startup, admission, graceful
drain, original completion and final dependency release. Inside the
application's async entry point:

```rust
use yetlet::{HostGroup, web::App};

let public = App::new()
    .get("/api", async || "public")
    .into_host()
    .with_name("public")
    .with_address("127.0.0.1:8080");
let admin = App::new()
    .get("/status", async || "ready")
    .into_host()
    .with_name("admin")
    .with_address("127.0.0.1:8081");

let mut hosts = HostGroup::new()
    .with_host(public)
    .with_host(admin)
    .build()?;
let shutdown = hosts.shutdown_handle();
// Give shutdown to the application's shutdown policy.
if let Err(failure) = hosts.run_async().await {
    eprintln!("Host group failed: {failure}");
}
```

The [finite external consumer](https://github.com/bohewu/yetlet/blob/master/examples/external-consumers/web-hosts/README.md)
shows real requests, address observation and explicit terminal shutdown. Neither
construction nor build binds a listener or starts a thread. A WebHost defaults
to `127.0.0.1:7878`; use distinct addresses or port 0 for multiple services.
Capture `host.handle()` before moving a description into the group.
`WebHandle::local_addr()` reports the actual bound address, including port 0,
and remains historical metadata after stop. `is_ready()` and
`is_admitting()` report different stages; an address alone is not readiness.

### Select a driver only when needed

| Drive / selection | Execution |
|---|---|
| Fresh `hosts.run_async().await` or caller polling | Web uses the application's Tokio runtime, including a current-thread runtime. The application enables I/O and time and keeps that runtime alive through terminal shutdown. |
| Fresh `hosts.run()` | Web creates an owned service thread with its own current-thread Tokio runtime and a dedicated join observer. Core parks the calling thread between progress checks; Core itself creates no runtime, pool or helper thread. |
| `host.with_driver(WebDriver::OwnedThread)` | Explicit service-thread placement, including when the retained group is driven asynchronously. |
| `host.with_driver(WebDriver::CallerRuntime)` | Explicit caller-runtime placement. A blocking drive rejects this combination before any resource acquisition. |

Driver preparation runs for the complete plan before acquisition. The selected
mode is retained; resuming a cancelled async drive keeps its original driver.
Calling blocking `run()` on a still-live Async-selected owner returns
`HostRunError::ModeMismatch` without stopping, replacing or dropping that owner.
There is no automatic fallback. Core types for advanced customization live in
`yetlet::composition`.

The two Web drivers retain the same service implementation and use one Core
lifecycle. OwnedThread uses two dedicated threads per Host: the service thread
and its join observer. The observer waits for the original service Join,
including application thread-local destruction. It runs no Router, callbacks,
wakers or error-payload conversion; the retained caller interprets the raw result.
This keeps application cleanup off both async and blocking group polls. After
the service-body notification, async mode uses yielding timer rechecks and
blocking mode uses parked rechecks until the observer finishes. The caller then
observes only the observer's std-only exit tail. This is ordinary std completion
observation, not a hard latency guarantee. No shared pool is introduced.
Completion requires the original Join, not merely a readiness/completion signal.
The service-exit notification precedes owned-runtime destruction, so waiting for
application blocking work during teardown cannot suppress sibling shutdown.
Original Join still waits for runtime and thread-local cleanup before resources
can be released.

### Readiness and cancellation

Default readiness requires a bound listener and an actually initialized serving
driver. An API-only Router may return 404 at `GET /` and still be ready.
Ordinary admission opens only after every Host is ready. While closed, the
adapter returns 503 without entering the application Router.
If a ready service terminates while another Host is still starting, the group
keeps admission closed, stops the same services and waits for their original
completion. A closure notification does not replace the original failure or
permit early dependency release.

For an explicit startup check, configure
`with_http_probe(HttpProbe::new(method, path, expected_status).with_timeout(budget))`.
The exact method and path-and-query are the only startup admission exception;
the configured status must match before the retained absolute deadline. Resuming
a cancelled drive does not restart that deadline or accept a late buffered
response. Other work stays fenced, and shutdown removes the exception. Probe
failure rolls back the same retained owners.

Drain covers the HTTP requests/connections tracked by Axum's server.
Handler-spawned background tasks and upgraded/application-owned work need their
own managed completion obligations when they must share resource lifetimes.

Keep the built `hosts` outside a cancelled task or scope. Cancelling only
`run_async()` leaves acquisition, service progress, original completion and
cleanup state in that owner. Resume `run_async()`, or call
`shutdown.request_shutdown()` and drive it again to terminal completion.
A deadline or Pending result retains obligations; dropping the owner is not
graceful-completion evidence. Terminal errors are borrowed from the owner so
their original identity and later failures remain inspectable.

### Customize resource management

Custom Hosts return the same `ResourceGroup` used by built-in adapters. Start
with `Host::into_resources()`, append passive values with `with_resource`,
or register explicit acquisition/finalization with `with_managed_resource`.
`map_activity` can wrap the configured WebActivity to map `WebError` into the
application's common error type. Existing managed descriptors must use that
same error type; Core does not require it to be Clone, Send or Sync.
A custom activity's `open_admission` returns `AdmissionOutcome::Opened` or
`Closed`. Return `Closed` when termination has already fenced the gate, then
retain the actual execution outcome for `poll_join`. The group stops opening
later Hosts and rolls back without manufacturing an admission error.

Managed dependencies remain retained through all original Host completions.
After every original Host completion, the reverse final-release pass retires
each activity's dependency-using payloads and drops that activity before
releasing its earlier resources. The external consumer includes a real SQLite
resource example; databases remain an application choice and add no SDK dependency.

### Advanced low-level worker

The existing `yetlet::web::HttpWorker` keeps its separate low-level contract.
`start` retains the loopback ephemeral-port default; `start_on` takes an
explicit address. Its HTTP 200 probe is explicit and synchronous, and the
caller retains the worker through stop, Pending and observation of the original
Join. Its blocking probe/observation methods are not used by managed WebHost.
Dropping its handle cannot prove completion.

## Configuration and errors

### Native interoperability

`App<S>` is a thin facade; `into_router()` returns a native Axum Router. `.page(path, title, handler)` accepts a no-argument async View handler. Parameterized/fallible handlers use `.get`, native `Path`, `Query`, `State` or `Json`, and return `Page` or `Result<Page, E>`. Native JSON, redirects, statuses and headers retain Axum semantics. `configure`/`try_configure` execute ordinary typed setup functions during construction, without Controllers, DI, plugin discovery or a second model binder.

`RequestContext<S>` owns request parts/body and typed request extensions separately from application state. Native middleware remains usable directly; `with_global` wraps a fully assembled Router before routing. Follow [HTTP pipeline ordering/body semantics](https://github.com/bohewu/yetlet/blob/master/docs/HTTP-PIPELINE.md) when composing layers. SQL/storage remain application-owned choices.

With `web-tls`, wrap a completed site Router with
`yetlet::web::middleware::with_hsts(router, Hsts::new(3600))`. Import `Hsts`
from the same module and call `.with_subdomains()` to opt in to subdomain
coverage. The wrapper sets one HSTS header on managed HTTPS responses,
including errors and middleware rejections, and removes it on plaintext.
Use the wrapper after selecting the site when names share a TLS listener.
An explicit lifetime of zero clears a previously stored browser policy.

Since SDK `1.0.0-rc.3`, managed `WebHost` supplies Axum's
`axum::extract::ConnectInfo<std::net::SocketAddr>` over HTTP and HTTPS.
The value is the address and port of the
accepted TCP peer. It still identifies that peer when a request carries a
`Forwarded` header or arrives through a reverse proxy.

Applications using `1.0.0-rc.2` can install the same extractor on a native
Axum listener with
`router.into_make_service_with_connect_info::<std::net::SocketAddr>()`.
For limits based on an authenticated caller, see
[admission by verified identity](https://github.com/bohewu/yetlet/blob/master/docs/HTTP-PIPELINE.md#admission-by-verified-identity).

### Choose production PostgreSQL primary keys

For application business tables, default to
`BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` when one PostgreSQL
database assigns IDs. This works for multiple application replicas sharing
that database. See [PostgreSQL identity columns](https://www.postgresql.org/docs/current/ddl-identity-columns.html).

Use PostgreSQL's native `uuid` type with UUIDv7 when the application or
offline clients need to generate IDs before inserting rows, or when databases
that accept writes independently exchange or merge records. Generate IDs in
the application when needed before insert. For database-generated UUIDv7 IDs,
PostgreSQL 18 and later provide `uuidv7()`. See the [UUID type](https://www.postgresql.org/docs/current/datatype-uuid.html)
and [UUID functions](https://www.postgresql.org/docs/18/functions-uuid.html).

### Add a WebSocket endpoint

Register an HTTP/1.1 upgrade with `App::get` and Axum's native
[`WebSocketUpgrade`](https://docs.rs/axum/0.8/axum/extract/ws/struct.WebSocketUpgrade.html).
For managed HTTPS, follow the [HTTP/1.1 upgrade requirement](#enable-http2-over-https).
Enable `ws` on `axum` and `web` on `yetlet`. This standalone echo server targets
SDK `1.0.0-rc.13` in a Rust 2024 project.

```toml
[dependencies]
axum = { version = "0.8", features = ["ws"] }
tokio = { version = "1", features = ["macros", "net", "rt"] }
yetlet = { version = "=1.0.0-rc.13", default-features = false, features = ["web"] }
```

```rust
use axum::extract::ws::{Message, WebSocketUpgrade};
use yetlet::web::{
    App,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

async fn echo(
    State(expected_origin): State<HeaderValue>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    if origins.next() != Some(&expected_origin) || origins.next().is_some() {
        return StatusCode::FORBIDDEN.into_response();
    }

    upgrade
        .max_frame_size(4096)
        .max_message_size(4096)
        .on_upgrade(|mut socket| async move {
            while let Some(Ok(message)) = socket.recv().await {
                if let Message::Text(text) = message
                    && socket.send(Message::Text(text)).await.is_err()
                {
                    break;
                }
            }
        })
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:7879").await?;
    let origin = HeaderValue::from_static("http://127.0.0.1:7879");
    let router = App::new().get("/ws", echo).with_state(origin).into_router();
    axum::serve(listener, router).await?;
    Ok(())
}
```

Save the program as `src/main.rs` and start it with `cargo run`. A client that
connects to `ws://127.0.0.1:7879/ws` with `Origin: http://127.0.0.1:7879` gets its
text echoed. The server returns HTTP 403 for an upgrade with a missing, different
or repeated `Origin`. Behind a TLS proxy, configure the expected origin of the
public browser document explicitly. Apply application authentication and
authorization before upgrading protected endpoints.

When adding a browser page, set its `Content-Security-Policy` response header
with the socket endpoint in `connect-src`. For the loopback example, use
`connect-src 'self' ws://127.0.0.1:7879` in place of the default `connect-src`
directive and preserve the other directives from `DEFAULT_CSP`. For HTTPS,
connect with `wss://` and list the socket endpoint using that scheme. When
serving the browser document with `Page` and the `html` feature, pass the full
policy to `Page::with_csp` to replace the default policy on that response.

#### Bound and drain application WebSockets

The echo example limits incoming frames and messages. For a long-lived service,
choose limits for the whole connection lifetime. These example budgets are
application choices, separate from Vite's development-only HMR socket.

- **Admission.** Share a semaphore across routes with, for example, 256 slots
  per process. After authorization and before `on_upgrade`, use
  `try_acquire_owned` and return HTTP 503 when full or draining. Move the
  permit into the upgrade callback and keep it with the socket until cleanup.
  An HTTP request limit alone can release its slot as soon as the 101 response
  is returned.
- **Idle and slow peers.** Close after 60 seconds without inbound activity.
  Bound each send to five seconds and let shutdown interrupt pending I/O.
  If a send stalls, drop the connection. For push traffic, cap each outbound
  queue at 32 messages of at most 4 KiB each and disconnect slow consumers
  when full. Avoid spawning a waiting task for every queued send.
- **Shutdown.** Stop accepting upgrades, signal every session and stop its
  producers. Include upgrades still in flight, for example by passing a
  `tokio::sync::watch` receiver into each callback and checking the current
  stop flag on entry. Send a Close frame and allow up to five seconds total
  for the send and peer reply. Drop the socket on expiry. Join session work,
  release its permit and drain the HTTP server before tearing down shared
  resources or the runtime.

Axum's `with_graceful_shutdown` and the managed `WebHost` drain cover tracked
HTTP work. The application must separately track upgraded sessions through
completion and decide when clients may reconnect.

### Documents and errors

`Page::new`, `render_document` and `render_page` use the legacy `zh-Hant` root language. For another language, validate `LanguageTag` and select `DocumentMetadata` with `Page::with_metadata` or the metadata-aware render functions. Document metadata covers the title and language plus fixed charset and viewport; no arbitrary head DSL is installed. Language validation is conservative ASCII shape validation, not a complete BCP 47 registry.

With `web` and `html`, append a stylesheet or deferred classic script with
`page.stylesheet("/assets/app.css").deferred_script("/assets/app.js")`.
The application serves the files. Paths start with `/`, occupy at most 1024
bytes, and use ASCII letters, digits, `-`, `.`, `_` or `~` in each segment.
Empty segments, `.` and `..` produce the generic render-error response.

`page.with_csp(policy)` accepts a
`yetlet::web::http::HeaderValue` and replaces the default Content Security
Policy header on the successful response. The application chooses the full
policy, including sources for any scripts and styles it declares. Render
errors continue to use `DEFAULT_CSP`.

Views are escaped through `yetlet::html`. Successful pages use the strict default CSP unless configured with `Page::with_csp`. The generic HTTP 500 response from `HtmlPageError` uses the strict default. Rust callers can access the original `RenderError` through `HtmlPageError::source()`. Full SSR buffers the document and needs no JS/WASM. Browser assets/loaders are explicitly application-owned build outputs. Application-owned streaming and HTTP deadline research remain app-owned opt-ins, without a core streaming/suspense/deadline API.

## API reference

Use the [source/rustdoc entry](../src/web/mod.rs) and [current API reference](https://github.com/bohewu/yetlet/blob/master/docs/API-REFERENCE.md).
Native upstream routing and extraction contracts remain Axum/Tower-owned.

### License and compatibility

Dual-licensed under [MIT](https://github.com/bohewu/yetlet/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/bohewu/yetlet/blob/master/LICENSE-APACHE).
The documented Web API follows the [1.0 compatibility scope](https://github.com/bohewu/yetlet/blob/master/docs/RELEASE-READINESS.md#approved-10-compatibility-scope). Published alpha.8 retains its original feature/import contract. Read
[compatibility](https://github.com/bohewu/yetlet/blob/master/docs/COMPATIBILITY.md) and the
[current API reference](https://github.com/bohewu/yetlet/blob/master/docs/API-REFERENCE.md) at the matching revision.
The historical evidence below retains its original candidate and scope; it does
not qualify every later checkout or promise production support.

<details>
<summary>Historical delivery context and evidence</summary>

**Experimental `0.9.0-alpha.5`, unpublished.** Requires Rust 1.99 or newer. This is one of Yetlet's sixteen library candidates; use the local checkout rather than assuming a registry release. APIs are pre-public, and bounded prototype verification is not production qualification.

`yetlet::server_axum` adapts Yetlet Views to ordinary Axum/Tower HTTP applications. Dependencies are Axum, Tower, serde, `yetlet::view` and `yetlet::html`; browser runtime, Session and request correlation are not installed.

</details>
