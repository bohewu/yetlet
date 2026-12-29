# Yetlet

A small, composable Rust application framework. This guide covers version
`1.0.0-rc.13`. See [GitHub releases](https://github.com/bohewu/yetlet/releases)
for published artifacts.

Core provides application lifetimes. Select View, HTML, Web, native windows, UDP,
rendering or auxiliary services through Cargo features.

## Minimal integration

For HTML rendering, use Rust 1.99+. When the registry carries this version, use this exact pin:

```toml
[dependencies]
yetlet = { version = "=1.0.0-rc.13", default-features = false, features = ["html"] }
```

For the current checkout, enable the same HTML capability explicitly:

```toml
[dependencies]
yetlet = { path = "/absolute/yetlet/crates/yetlet", version = "=1.0.0-rc.13", default-features = false, features = ["html"] }
```

```rust
use yetlet::{Element, View};
let view: View = Element::new("p").child(View::text("Hello <Yetlet>")).into();
assert_eq!(yetlet::html::render_to_string(&view).unwrap(), "<p>Hello &lt;Yetlet&gt;</p>");
```

SDK alpha.8 enabled HTML by default and exposed View unconditionally. This
version has `default = []` with built-in Core composition, `HostGroup`, `Host`
and `ResourceGroup`. Select `view` for the optional View/Element/Attribute, tags
and binding APIs, or `html` for serialization; `html` enables `view`. Core-only
omits View, and View/HTML add no external normal dependencies or HTTP runtime.
Browser integrations are separately owned by
[yetlet-browser](https://github.com/bohewu/yetlet/blob/master/crates/yetlet-browser/README.md), whose DOM features enable the same View type.

## Core and managed Hosts

For Core lifetimes alone, select the package without optional features:

```toml
[dependencies]
yetlet = { version = "=1.0.0-rc.13", default-features = false }
```

`HostGroup` coordinates startup, observed readiness, admission, original
completion and final resource release. Ordinary code adds Hosts with
`HostGroup::new().with_host(...)`; `ResourceGroup` customizes owned or borrowed
resources. No default runtime, pool, process or universal state owner is created.

Enable `web` for an HTTP `App` or `WebHost`; add `html` for page helpers.
`App::into_host()` joins the shared lifecycle. Enable `native-winit` for one
root event loop with multiple windows, `udp` for bounded caller-driven datagrams,
`command-bridge` for bounded commands/snapshots, or `renderer-wgpu` independently
for native GPU rendering. Feature selection exposes APIs; the application must
still select a compatible driver and explicitly drive managed shutdown.

See the [mixed Host consumer](https://github.com/bohewu/yetlet/blob/master/examples/external-consumers/native-hosts/README.md)
and [lifecycle contract](https://github.com/bohewu/yetlet/blob/master/docs/M28-HOST-RESOURCE-LIFECYCLE-DESIGN.md).

## Typed Tag Builder API

The `view` feature includes `yetlet::view::tags` with 101 ordinary HTML constructors
and `TagElement<T>` builders, producing the same owned `Element` / `View` tree.
Typed void tags have no child/text methods; selected setters are scoped to
applicable tags. `.id` and `.class` replace, `.add_class` merges distinct tokens,
and dedicated attribute setters upsert; generic `.attribute` remains append-only.
Renderer validation still applies.

```rust
use yetlet::view::{View, tags::{div, h1, input}};
let view: View = div().id("app").child(h1().text("Hello <Yetlet>"))
    .child(input().placeholder("Search")).into();
assert!(yetlet::html::render_to_string(&view).unwrap().contains("Hello &lt;Yetlet&gt;"));
```

## Single-file components

The experimental `sfc` feature compiles trusted `.yetlet` files from the
application's `build.rs`. Select it on the build dependency and select `html`
on the runtime dependency for SSR. The compiler generates Rust modules with
typed props and external stylesheet and script contents. A `views` prop
accepts a borrowed slice of Rust-built `View` children. A typed
`<slot views="items"/>` places those children directly in the owned View tree
for ordinary renderer validation and escaping.

See the [single-file component guide](https://github.com/bohewu/yetlet/blob/master/docs/VIEW-COMPONENTS.md#single-file-components-in-the-source-checkout)
and the [server-paged table sample](https://github.com/bohewu/yetlet/blob/master/examples/sfc-paged-table/README.md).

## Native application startup

Select `web` and import `yetlet::web::prelude::*` for native
HTTP service configuration. API-only Web does not enable View or HTML; add `html`
for `Page`, page helpers and View-related prelude imports. `App::serve()` listens
for plain HTTP on `127.0.0.1:7878`; `App::serve_on(address)` takes an explicit bind
address. The application owns its Tokio runtime and can use `App::into_router()`
for native Axum listener and lifecycle control.

Published alpha.8 keeps the historical `server-axum` feature and
`yetlet::server_axum` imports. Those names describe the published artifact;
the current checkout uses `web` without an old-path compatibility alias.

Managed HTTPS (`web-tls`) defaults to 1,024 accepted connections per listener
and a 10-second HTTP/1 request-header deadline. Use
`WebTls::with_connection_limits` to tune either setting and budget open file
descriptors across all listeners. See the
[HTTPS connection guide](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/server-axum.md#bound-https-connections).

The `acme` feature includes `AcmeHost::http01_issuer` for applications that
own their HTTPS listener. It hands off verified, persisted HTTP-01 identities,
including valid cached identities, for use alongside manually provisioned
certificates. See the [application-owned HTTPS guide](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/acme-http01.md#serve-manual-and-acme-identities-on-an-application-owned-listener).

With `web-tls`, the managed HTTPS listener can select certificate and key
exchange settings by SNI using `WebTls::fixed_sni_policies` or
`WebTls::reloadable_sni_policies`. Each site can opt in to hybrid key
exchange when `web-tls-post-quantum` is enabled. See the
[per-name TLS policy guide](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/server-axum.md#choose-a-key-exchange-policy-per-dns-name).

## Features and guides

The optional features below include the existing OIDC, OAuth 2.0,
observability, audit, configuration and Management v1 read capabilities.
Version `1.0.0-rc.11` introduced job values and storage, native workers, daily
schedules, Management v1 operation checks and Managed Node readback, and
native retry.

Version `1.0.0-rc.12` includes an optional read-only Jobs Dashboard and
persistent job retries for SQLite and PostgreSQL. The host authorizes
each dashboard request for one dedicated store. Applications choose
retryable failures by job kind and own handler idempotency. Both SDK
packages retain their existing defaults.

Version `1.0.0-rc.13` adds opt-in OpenAPI 3.1 and Swagger UI for native Axum
applications. Applications select documented routes, configure where to serve
the UI and JSON, and enforce access to the documentation and API. The optional
OIDC feature uses `openidconnect` 4.1.1 with `rsa` 0.10.0.

| Capability | Feature | Guide |
|---|---|---|
| Core lifetimes | Built in, no feature opt-in | [Lifecycle design](https://github.com/bohewu/yetlet/blob/master/docs/M28-HOST-RESOURCE-LIFECYCLE-DESIGN.md) |
| Shared HTML/DOM values | `view` | [View](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/core.md) |
| HTML serializer | `html` (enables `view`) | [HTML](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/html.md) |
| Experimental build-time single-file components with typed View slots | `sfc` | [Single-file components](#single-file-components) |
| Neutral commands and caller-selected executor errors | `actions` (no serde) | [Actions](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/actions.md) |
| Portable HTTP action errors/envelopes | `actions-http` (enables `actions` and serde) | [Actions](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/actions.md) |
| Experimental management read replies | `management` (serde) | [Management](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/management.md) |
| Checked Management v1 decoding on native and Wasm | `management-client` | [Management consumer](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/management.md#checked-consumer) |
| Transport-free operation discovery, preview and receipt checks on native and Wasm | `management-operations` | [Operation wire](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/management.md#optional-operation-wire) |
| Transport-free Managed Node v1 readback on native and Wasm | `management-node` | [Managed Node readback](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/management.md#managed-node-v1-readback) |
| Bounded native HTTPS GETs to an approved private endpoint | `https-read` | [HTTPS read adapter](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/management.md#optional-native-transport) |
| Portable typed jobs and synchronous storage contract | `jobs` | [Background jobs](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/jobs.md) |
| Native SQLite job storage | `jobs-sqlite` | [Background jobs](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/jobs.md) |
| Native PostgreSQL job storage | `jobs-postgres` | [PostgreSQL storage](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/jobs.md#postgresql-storage) |
| Read-only job search, counts and retry status | `jobs-dashboard` | [Dashboard](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/jobs.md#optional-read-only-jobs-dashboard) |
| Persistent per-kind retry with a stable Job ID | `jobs-retry` | [Job retry](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/jobs.md#optional-persistent-job-retry) |
| Native blocking job runner with typed handlers | `jobs-runner` | [Native runner](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/jobs.md#optional-native-runner) |
| Application-driven daily scheduling with bundled IANA zones | `jobs-schedule` | [Daily scheduling](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/jobs.md#daily-recurring-schedules) |
| Native bounded async retry on application-owned Tokio | `resilience` | [Resilience](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/resilience.md) |
| Local reactive graph | `reactive` | [Reactive](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/reactive.md) |
| Native HTTP/Router/Tower integration | `web`; add `html` for SSR | [Server](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/server-axum.md) |
| Selected OpenAPI 3.1 operations and optional Swagger UI with OAuth 2.0 PKCE | `openapi` / `swagger-ui` | [OpenAPI and Swagger](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/server-axum.md#mount-swagger-ui-with-oauth) |
| Experimental managed HTTPS, SNI and optional startup HTTPS probe | `web-tls` | [HTTPS](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/server-axum.md#per-host-https) |
| Experimental hybrid TLS 1.3 key agreement per managed HTTPS Host | `web-tls-post-quantum` | [Hybrid TLS setup](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/server-axum.md#enable-hybrid-post-quantum-key-agreement) |
| Experimental HTTP/2 and HTTP/1.1 over managed HTTPS | `web-http2` | [HTTP/2 setup](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/server-axum.md#enable-http2-over-https) |
| Experimental multi-domain HTTP-01 certificate management | `acme` | [ACME](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/acme-http01.md) |
| Native windows and root event loop | `native-winit` | [Mixed Hosts](https://github.com/bohewu/yetlet/blob/master/examples/external-consumers/native-hosts/README.md) |
| Caller-driven datagrams | `udp` | [Mixed Hosts](https://github.com/bohewu/yetlet/blob/master/examples/external-consumers/native-hosts/README.md) |
| Bounded commands and snapshots | `command-bridge` | [Lifecycle](https://github.com/bohewu/yetlet/blob/master/docs/M28-HOST-RESOURCE-LIFECYCLE-DESIGN.md) |
| Independent native GPU renderer | `renderer-wgpu` | [Renderer](https://github.com/bohewu/yetlet/blob/master/docs/M28-F2-WGPU-RENDERER.md) |
| Request correlation | `request-id` | [Request ID](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/request-id.md) |
| Memory Session | `session` | [Session](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/session.md) |
| Authentication / Memory bridge | `auth` / `auth-session` | [Auth](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/auth.md) |
| Native OIDC relying party, verified identity and application-owned callback flows | `auth-oidc` | [OIDC guide and examples](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/auth-oidc.md) |
| Native OAuth 2.0 code, device and service clients and Bearer validation | `auth-oauth2` | [OAuth 2.0 guide and examples](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/auth-oauth2.md) |
| Async Redis/Valkey protocol Session / TLS | `session-redis` / `session-redis-tls` | [Provider](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/session-redis.md) |
| Typed settings / provider injection | `config` / `secret-provider` | [Config](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/config.md) |
| Portable scoped revisions, typed intent and preview | `config-revision` | [Revision guide](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/config.md#revisioned-intent-and-preview) |
| Portable structured audit events with application-owned history | `audit` | [Audit guide](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/audit.md) |
| Native structured diagnostic logging | `logging` | [Logging guide](https://github.com/bohewu/yetlet/blob/master/docs/LOGGING.md) |
| Native finite-domain metrics and Prometheus text snapshots | `metrics` | [Metrics guide](https://github.com/bohewu/yetlet/blob/master/docs/METRICS.md) |
| Native readiness evaluation with application-owned checks | `health` | [Health guide](https://github.com/bohewu/yetlet/blob/master/docs/HEALTH.md) |
| Native trace context selection and span correlation | `distributed-tracing` | [Tracing guide](https://github.com/bohewu/yetlet/blob/master/docs/TRACING.md) |
| Secret lookup | `secrets` | [Secrets](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/secrets.md) |
| Application signing | `signing` | [Signing](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/signing.md) |
| Per-process rate limiting | `rate-limit` | [Rate limiting](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/rate-limit.md) |

Feature selection compiles an API; startup registration and typed application
options decide activation. Settings loading remains optional. Native modules
and their networking/storage/crypto dependencies are absent on wasm32, even with
all features selected; shared serialization may still compile. No provider,
subscriber, cache, DI container or automatic retry is installed by importing it.

Applications select and configure the job store, worker lifecycle and
schedule checkpoints. Leases fence settlement in the store and recovery
permits duplicate delivery, so handlers still own external idempotency.
Management checks leave transport, authorization and execution to the
application. A durable receipt alone does not establish live application.
Retry requires caller classification and safe repetition of the operation.

The 1.0 compatibility scope covers the documented Core, View, HTML, Web
and Reactive APIs and behavior on the selected targets. See the
[1.0 compatibility scope](https://github.com/bohewu/yetlet/blob/master/docs/RELEASE-READINESS.md#approved-10-compatibility-scope)
for the exact feature and platform boundaries. Ordinary CSS is application-owned;
there is no public Style crate or required CSS generator.
