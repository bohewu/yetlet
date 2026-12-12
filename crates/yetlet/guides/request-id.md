# yetlet::request_id

**Experimental SDK module.** Requires Rust 1.99 or newer. The example below
uses `yetlet::web`. SDK alpha.8 used `server-axum` for this integration.

`yetlet::request_id` adds explicitly installed process-local numeric request correlation to an Axum/Yetlet app. In this checkout, `request-id` enables `web` without enabling View or HTML, and has no browser dependency. An app that does not select it allocates no provider counter.

## Install a scoped provider

This example is copied verbatim from the existing `RequestIds::scoped` rustdoc:

```rust
use yetlet::web::{App, extract::Extension};
use yetlet::request_id::{RequestId, RequestIds};
async fn item(Extension(id): Extension<RequestId>) -> String { id.0.to_string() }
let app: axum::Router = App::new().group("/api", |api| {
    api.get("/item", item).configure(|api| RequestIds::new().scoped(api))
}).into_router();
```

`scoped` applies only to already registered routes in the group. For a pre-routing boundary covering the completed app, use `RequestIds::global(app)` as the final router construction step; adding routes to the returned outer fallback router bypasses that boundary.

The complete [REST application](https://github.com/bohewu/yetlet/blob/master/examples/rest-api/src/lib.rs) shows correlation beside ordinary handlers. From the repository root:

```bash
cargo run --locked -p yetlet-rest-api
```

Follow [REST's route guide](https://github.com/bohewu/yetlet/blob/master/examples/rest-api/README.md) and inspect the `x-yetlet-request-id` response header.

## Lifetime and limits

Clones share one atomic counter. Independently constructed providers have separate counters.
On successful allocation the middleware replaces any existing `RequestId(pub u64)`
request extension with the server-generated ID. Handlers read it through
`Extension<RequestId>`. On the way back the middleware sets the
`x-yetlet-request-id` response header, replacing any value set by the handler.
It leaves incoming headers intact, including `x-yetlet-request-id` and
`X-Request-ID`. It reads no body and holds no lock across `await`.

`try_new(first)` rejects zero and `u64::MAX` with `InvalidStart`. Allocation refuses overflow and returns HTTP 503 when capacity is exhausted. IDs are not globally unique, persistent, secret or authentication tokens; distribution, trace propagation and logging policy belong to the app. Process restart resets ordinary provider state. See [extension composition](https://github.com/bohewu/yetlet/blob/master/docs/EXTENSIONS.md).

## Forwarding opaque gateway IDs

Keep `X-Request-ID` forwarding in application-owned Axum/Tower middleware.
Strip caller IDs at public ingress. Only accept an ID through an ingress the
application independently trusts. Neither `Host` nor any other request header
establishes that trust. Outbound TLS verifies the upstream server only.

In a disposable YT-308 experiment based on the
[HTTPS forwarding sample](https://github.com/bohewu/yetlet/blob/master/examples/https-forwarding/README.md),
separately configured loopback listeners simulated public and trusted ingress
without authenticating a gateway. An Axum `from_fn` layer removed the raw header
and passed accepted values through a separate typed extension. The handler
explicitly copied the value into a fresh request to the configured HTTPS origin.

The test policy accepted one value of 1–64 ASCII letters, digits, dots,
underscores or hyphens. The origin received `Ab_09.z-0007` and a 64-byte value
byte-for-byte through the trusted path and neither through the public path.
Missing, duplicate, empty, space-containing and 65-byte inputs all yielded
requests without the header.

In [tower-http 0.6.11](https://github.com/tower-rs/tower-http/blob/tower-http-0.6.11/tower-http/src/request_id.rs#L163-L167),
`SetRequestId` preserves an existing request header and `PropagateRequestId`
handles the response. The application still selects trusted ingress and
outbound destinations. This experiment required no SDK change. The numeric
provider remains opt-in and the checked-in sample omits caller IDs.

## License and compatibility

Dual-licensed under [MIT](https://github.com/bohewu/yetlet/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/bohewu/yetlet/blob/master/LICENSE-APACHE). APIs remain Experimental; publication does not establish production qualification or API stability. See [compatibility](https://github.com/bohewu/yetlet/blob/master/docs/COMPATIBILITY.md), [API classifications](https://github.com/bohewu/yetlet/blob/master/docs/API-CONTRACTS.md) and [developer guides](https://github.com/bohewu/yetlet/blob/master/docs/README.md). Links to companion packages and records assume this checkout; they do not imply public hosting or distribution.
