# yetlet::html

Requires Rust 1.99 or newer. Included in
`yetlet` SDK `1.0.0-rc.10`; this guide describes the selected package contents.
Read source/rustdoc at the revision you consume; package selection does not
establish registry availability or production qualification.

`yetlet::html` serializes a `yetlet::view::View` into escaped HTML. It uses the
shared View module and installs no HTTP server or browser runtime.

Select `features = ["html"]` explicitly on the Yetlet dependency. This selection
works with both published SDK alpha.8 and the current checkout. The checkout has
an empty default feature set, and `html` enables `view`; published alpha.8 retains
its original HTML default. Selecting `view` alone does not enable serialization.

## Render a View

Call `render_to_string(&view)` to receive `Result<String, RenderError>`. Text and attribute values are escaped; `escape_text` is also available for text escaping. Build the View using `Element` and `View` from `yetlet::view`. The complete [Hello World handler](https://github.com/bohewu/yetlet/blob/master/examples/hello-world/src/lib.rs) uses this path through the server adapter. From the repository root:

```bash
cargo run --locked -p yetlet-hello-world
```

Open `http://127.0.0.1:3003/hello/World`. In this checkout, use
`yetlet::web::Page` with `web,html` when you need a complete HTTP document with
strict CSP. Published alpha.8 retains `yetlet::server_axum::Page` and its
`server-axum` feature. This serializer itself returns a fragment and owns neither
response headers nor document metadata.

## Policy and errors

The reviewed HTML/DOM control expansion adds duplicate-name and selected control-child errors to the pre-public `RenderError` contract. Supply each attribute once, do not nest forms inside a View, and use text children for textarea/option. The serializer normalizes textarea CRLF/CR to LF and preserves an initial newline after HTML parsing; callers must remove any former manually prepended newline sentinel. Live values, selectedness and reset are browser/application behavior, not a serializer binding runtime.

`RenderError` distinguishes invalid tag/attribute names, forbidden attributes, unsafe URL schemes and children on void elements. Names follow the lowercase identifier policy; `script`, `style`, `iframe`, `object` and `embed` tags are rejected. Attributes beginning with `on`, plus `style` and `srcdoc`, are forbidden. Selected URL attributes reject script/data schemes conservatively, including whitespace/control obfuscation. There is no raw HTML escape hatch.

The serializer borrows a View for the call and returns an owned String; no mount or disposal lifetime exists. It buffers the complete fragment rather than streaming. Escaping is not a complete URL-policy engine or an accessibility checker: callers still choose semantic markup and application URL policy. The HTML and DOM subsets differ, so successful HTML serialization does not prove browser mount compatibility.

An application-owned incremental SSR research prototype is a separate app-owned prototype; it does not add streaming or suspense to this crate.

## License and compatibility

Dual-licensed under [MIT](https://github.com/bohewu/yetlet/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/bohewu/yetlet/blob/master/LICENSE-APACHE). The documented API follows the [1.0 compatibility scope](https://github.com/bohewu/yetlet/blob/master/docs/RELEASE-READINESS.md#approved-10-compatibility-scope). See [compatibility](https://github.com/bohewu/yetlet/blob/master/docs/COMPATIBILITY.md), [API classifications](https://github.com/bohewu/yetlet/blob/master/docs/API-CONTRACTS.md) and [developer guides](https://github.com/bohewu/yetlet/blob/master/docs/README.md). Links to companion packages and records assume this checkout; they do not imply public hosting or distribution.
