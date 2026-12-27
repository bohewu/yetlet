# Yetlet Browser

Opt-in DOM, action transport and GPU integrations. DOM adapters share the single
View type from `yetlet`.
Version `1.0.0-rc.12`; see [GitHub releases](https://github.com/bohewu/yetlet/releases)
for published artifacts.
Use Rust 1.99+, `wasm32-unknown-unknown`, and the matching wasm-bindgen toolchain
when building actual browser assets.

## Minimal integration

When the registry carries both versions, use these exact pins for the Browser DOM default:

```toml
[dependencies]
yetlet = { version = "=1.0.0-rc.12", default-features = false }
yetlet-browser = "=1.0.0-rc.12"
```

For the current checkout, select matching source revisions for both crates:

```toml
[dependencies]
yetlet = { path = "/absolute/yetlet/crates/yetlet", version = "=1.0.0-rc.12", default-features = false }
yetlet-browser = { path = "/absolute/yetlet/crates/yetlet-browser", version = "=1.0.0-rc.12" }
```

Both configurations select the Browser `dom` default and accept the shared View
produced by the typed Tag Builder API in `yetlet`; constructors do not expand
DOM admission or URL/image permissions. Construct a `yetlet::View` once and
pass it to the selected renderer. The dependency is one-way; native applications
need only `yetlet`.

`dom` and `dom-keyed` each enable `yetlet/view`. Browser root
`View`, `Element`, `Attribute` and `view` reexports exist only with either DOM
feature; neither feature enables HTML serialization or native HTTP. SDK alpha.8
exposed these View reexports unconditionally.

The Browser `actions` feature forwards `yetlet/actions-http` for the
shared HTTP errors/envelopes and adds its target-specific Fetch dependencies.
It does not enable native `web`, View, HTML or DOM. The executor implements the
neutral `ActionExecutor` with its associated HTTP error type; local executors
can use their own domain errors. SDK alpha.8 used a combined Action/HTTP contract.

## Optional browser islands example

The [server-paged table sample](https://github.com/bohewu/yetlet/blob/master/examples/sfc-paged-table/README.md)
keeps inventory search and paging server-rendered. On `/wasm`, the sample
loads an optional review tracker on demand and renders it with
`yetlet_browser::dom::mount`. Closing the tracker removes its click listener
and clears its container. The separate `/vue` route uses a precompiled Vue
widget. The sample owns the loader and the separate builds for both routes.
Native forms remain usable when either widget is unavailable.

## Features and guides

| Capability | Feature | Guide |
|---|---|---|
| Subtree DOM mount | `dom` (default) | [DOM](https://github.com/bohewu/yetlet/blob/master/crates/yetlet-browser/guides/dom.md) |
| Keyed children/listeners | `dom-keyed` | [Keyed DOM](https://github.com/bohewu/yetlet/blob/master/crates/yetlet-browser/guides/dom-keyed.md) |
| HTTP Action executor | `actions` (forwards `yetlet/actions-http` in the base SDK) | [Portable contracts and browser transport](https://github.com/bohewu/yetlet/blob/master/crates/yetlet/guides/actions.md) |
| CPU scene model/validation | `wgpu` | [Scene](https://github.com/bohewu/yetlet/blob/master/crates/yetlet-browser/guides/wgpu.md) |
| Actual WebGPU backend | `wgpu-browser` | [Support](https://github.com/bohewu/yetlet/blob/master/crates/yetlet-browser/guides/wgpu-support.md) |

To select only `actions`, `wgpu` or `wgpu-browser`, set `default-features = false`
on the Browser dependency and enable the desired feature explicitly. Those selections do not enable View, DOM or HTML. Keeping default
features also selects DOM, including its View dependency.

DOM bindings, HTTP execution and the GPU backend require wasm32. Native static
validation is separate from actual browser qualification. Linking the package
starts no device, fetch, loop or event listener: the application owns activation,
cleanup, errors and trusted endpoint policy. WebGPU does not accelerate DOM/CSS.
The 1.0 compatibility scope covers the documented DOM and keyed DOM APIs
and behavior on Wasm in Chrome on Linux. Actions, GPU integrations and
production qualification remain Experimental. See the [1.0 compatibility scope](https://github.com/bohewu/yetlet/blob/master/docs/RELEASE-READINESS.md#approved-10-compatibility-scope).
