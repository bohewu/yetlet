//! Composable application lifetimes, UI values and optional integrations.
//!
//! Built-in [`HostGroup`], [`Host`] and [`ResourceGroup`] use the std-only
//! [`composition`] engine. They create no executor, thread pool or process.
//! Custom and local Hosts do not need an integration feature.
//!
//! The default feature set is empty. Enable `view` for owned HTML/DOM values;
//! components are ordinary functions returning a `View`. Construction does not
//! escape or validate content: each renderer applies its own output policy.
//! Enable `html` for pure HTML serialization; it enables `view` without a Web
//! runtime, browser bindings, provider or middleware.
//!
//! # First View
//!
//! Enable the `html` feature explicitly:
//!
//! ```
//! # #[cfg(feature = "html")]
//! # fn main() -> Result<(), yetlet::html::RenderError> {
//! use yetlet::{Element, View};
//!
//! let page: View = Element::new("p")
//!     .child(View::text("Hello, <Yetlet>!"))
//!     .into();
//! let html = yetlet::html::render_to_string(&page)?;
//! assert_eq!(html, "<p>Hello, &lt;Yetlet&gt;!</p>");
//! # Ok(())
//! # }
//! # #[cfg(not(feature = "html"))]
//! # fn main() {}
//! ```
//!
//! # Choose features explicitly
//!
//! | Feature | Entry point and responsibility |
//! |---|---|
//! | `view` | `view`: owned HTML/DOM trees, typed tags and binding metadata; no renderer or runtime |
//! | `sfc` | Experimental native build-script compiler for source-checkout single-file components |
//! | `html` | Enables `view`; `html` serializes escaped fragments; HTTP document/header ownership stays separate |
//! | `web` | `web`: native HTTP serving, routing and Tower interoperability; add `html` for pages/SSR |
//! | `session`, `auth`, `auth-session` | Separate native Session/identity APIs and an explicit Memory Session bridge; business authorization stays application-owned |
//! | `auth-oidc` | Native OIDC relying party, Memory Session integration and application-owned login flows |
//! | `auth-oauth2` | Native OAuth 2.0 clients and Bearer validation without requiring OIDC or Session |
//! | `session-redis`, `session-redis-tls` | Optional native asynchronous remote Session provider and checked TLS transport |
//! | `request-id`, `rate-limit` | Explicit native request correlation and per-process admission |
//! | `config`, `secrets`, `secret-provider` | Optional native startup loading, secret lookup and their bridge |
//! | `config-revision` | Portable `config::revision` values for typed intent and preview, also included by native `config` |
//! | `signing` | Optional native signing/verifying API with caller-owned trust and OpenSSL prerequisites |
//! | `actions` | Transport-neutral commands/executors with implementation-owned errors; no serialization dependency |
//! | `actions-http` | Enables `actions`; shared HTTP action errors and serializable wire envelopes |
//! | `audit` | Structured event values on native and Wasm targets with application-owned history |
//! | `distributed-tracing` | Experimental native traceparent selection and span correlation with application-owned tracing |
//! | `health` | Experimental native readiness evaluation with application-owned admission and dependency checks |
//! | `https-read` | Native `https_read` offers bounded HTTPS GETs to a fixed private address |
//! | `jobs` | Portable typed job submission and replaceable storage contract |
//! | `jobs-postgres` | Enables `jobs` and its native PostgreSQL adapter |
//! | `jobs-runner` | Enables `jobs` and a native blocking runner with typed handlers |
//! | `jobs-schedule` | Enables `jobs` and application-driven daily scheduling with bundled time zones |
//! | `jobs-sqlite` | Enables `jobs` and its native SQLite adapter |
//! | `logging` | Experimental native structured logging with application-owned tracing |
//! | `management` | Experimental `management::v1` provider replies for authorized, read-only management data |
//! | `management-node` | Enables `management-client` and checked readback in `management::v1::managed_node` |
//! | `management-operations` | Enables `management-client` and checked operation envelopes in `management::v1::operations` |
//! | `management-client` | Enables `management` and checked read decoders in `management::v1::client` |
//! | `metrics` | Experimental native application-owned metrics with bounded Prometheus text collection |
//! | `resilience` | Native bounded async retry on the application's Tokio runtime |
//! | `command-bridge` | Native bounded command admission and immutable snapshots; independent of HTTP and action executors |
//! | `udp` | Native nonblocking datagrams and managed UDP Hosts; no async runtime |
//! | `native-winit` | Caller-thread Winit Host with multiple windows under one root event loop; no renderer |
//! | `renderer-wgpu` | Independent native Vulkan Surface renderer; no Winit, Web or View dependency |
//! | `reactive` | Synchronous local state graph |
//! | Default Core | `HostGroup` / `Host` / `ResourceGroup`; advanced `composition` ownership, readiness and original completion; no optional dependencies |
//!
//! Cargo features make APIs available; application startup installs middleware,
//! providers and typed state. Native capability modules are absent on `wasm32`.
//! The separate `yetlet-browser` package supplies opt-in DOM/action/GPU adapters
//! whose DOM features select the same View types. This package has no reverse
//! dependency on browser integrations.
//!
//! # Guides and compatibility
//!
//! Read the [first-app guide](https://github.com/bohewu/yetlet/blob/master/docs/FIRST-APP.md),
//! [View guide](https://github.com/bohewu/yetlet/blob/master/docs/VIEW-COMPONENTS.md)
//! and [API map](https://github.com/bohewu/yetlet/blob/master/docs/API-REFERENCE.md)
//! at the revision you consume. Those links follow repository development;
//! released documentation and checkout documentation can differ. The SDK 1.0
//! compatibility scope covers the documented Core, View, HTML and Reactive APIs
//! on Linux x86-64 and Wasm in Chrome on Linux, and Web on Linux x86-64.
//! Other opt-ins fall outside this compatibility scope. Applications own
//! authentication and authorization separately from rendering.
#[cfg(feature = "view")]
pub mod view;
#[cfg(feature = "view")]
pub use view::{Attribute, Element, View};
#[cfg(feature = "actions")]
pub mod actions;
#[cfg(feature = "actions-http")]
pub mod actions_http;
#[cfg(feature = "audit")]
pub mod audit;
#[cfg(all(feature = "auth", not(target_arch = "wasm32")))]
pub mod auth;
#[cfg(all(feature = "command-bridge", not(target_arch = "wasm32")))]
pub mod command_bridge;
pub mod composition;
pub use composition::{Host, HostGroup, ResourceGroup};
#[cfg(all(feature = "config", not(target_arch = "wasm32")))]
pub mod config;
#[cfg(all(
    feature = "config-revision",
    any(target_arch = "wasm32", not(feature = "config"))
))]
#[path = "config/revision_only.rs"]
pub mod config;
#[cfg(all(feature = "distributed-tracing", not(target_arch = "wasm32")))]
pub mod distributed_tracing;
#[cfg(all(feature = "health", not(target_arch = "wasm32")))]
pub mod health;
#[cfg(feature = "html")]
pub mod html;
#[cfg(all(feature = "https-read", not(target_arch = "wasm32")))]
pub mod https_read;
#[cfg(feature = "jobs")]
pub mod jobs;
#[cfg(all(feature = "logging", not(target_arch = "wasm32")))]
pub mod logging;
#[cfg(feature = "management")]
pub mod management;
#[cfg(all(feature = "metrics", not(target_arch = "wasm32")))]
pub mod metrics;
#[cfg(all(feature = "native-winit", not(target_arch = "wasm32")))]
pub mod native_winit;
#[cfg(all(feature = "rate-limit", not(target_arch = "wasm32")))]
pub mod rate_limit;
#[cfg(feature = "reactive")]
pub mod reactive;
#[cfg(all(feature = "renderer-wgpu", not(target_arch = "wasm32")))]
pub mod renderer_wgpu;
#[cfg(all(feature = "request-id", not(target_arch = "wasm32")))]
pub mod request_id;
#[cfg(all(feature = "resilience", not(target_arch = "wasm32")))]
pub mod resilience;
#[cfg(all(feature = "secrets", not(target_arch = "wasm32")))]
pub mod secrets;
#[cfg(all(feature = "session", not(target_arch = "wasm32")))]
pub mod session;
#[cfg(all(feature = "session-redis", not(target_arch = "wasm32")))]
pub mod session_redis;
#[cfg(all(feature = "sfc", not(target_arch = "wasm32")))]
pub mod sfc;
#[cfg(all(feature = "signing", not(target_arch = "wasm32")))]
pub mod signing;
#[cfg(all(feature = "udp", not(target_arch = "wasm32")))]
pub mod udp;
#[cfg(all(feature = "web", not(target_arch = "wasm32")))]
pub mod web;

#[cfg(all(feature = "acme", not(target_arch = "wasm32")))]
pub mod acme;
