# yetlet::config

Experimental module included in `yetlet` SDK `1.0.0-rc.9`. Requires Rust 1.99+.
The published startup loader requires the native `config` feature. Native
APIs are absent from browser Wasm. The source checkout also offers the
portable revision value API described below. Publication does not establish
production qualification.

The commands below use the current checkout: the HTTP/SSR composition example
explicitly selects `web,html`. Published alpha.8 retains `server-axum` for that
example. The independent `config` feature enables neither Web nor HTML.

## Prerequisites

Use source/rustdoc matching your selected SDK version. Select a
trusted application-owned configuration directory and environment prefix.
The package remains a module of the shared SDK; Settings loading is optional
for Yetlet applications.

## Minimal integration

```rust
use yetlet::config::{Environment, Loader};

let loader = Loader::new("/explicit/app/settings", "MYAPP");
assert_eq!(Environment::default(), Environment::Production);
assert_eq!(format!("{loader:?}"), "Loader { .. }");
```

This constructs a loader; it does not read files, bind a listener, install
middleware or load secrets. Call the documented typed loading methods at
application startup with your settings type and selected inputs.

## Expected result, configuration and errors

Startup loading uses bounded source precedence and typed validation. Missing,
invalid or unavailable protected values fail without a less-trusted fallback.
Select `secret-provider` only when explicitly injecting `yetlet::secrets` and
typed `SecretBinding` fields. The normal default path calls no provider.
There is no automatic reload or provider registry. Applications offering reload
own serialization of load, validation and whole-snapshot publication.

The listener-free `secrets_state` example owns the Settings/SecretProvider
composition. From the repository root, use a synthetic value:

```sh
(
  export YTSECRETS_SERVICE__TOKEN=example
  cargo run --offline --locked -p yetlet --features config \
    --example config-secrets-state --features secret-provider,web,html
)
```

Expected output: `Example request status: 200 OK`. This example moved from
`yetlet::secrets`; the provider package no longer depends on Config in tests.
The public Settings/provider APIs are unchanged; the checkout example explicitly
selects its optional Web and HTML capabilities.
Its focused test target is `cargo test --offline --locked --manifest-path
crates/yetlet/Cargo.toml --example config-secrets-state --features secret-provider,web,html`.

`Error` exposes bounded categories, including `Error::Key` for key selection,
without raw parser/IO diagnostics or secret values. Read the OS-specific file
ownership/permission limits before choosing a deployment configuration. Do not
serialize settings secrets or native handles into browser state.

### Revisioned intent and preview (checkout-only)

The current checkout provides
`yetlet::config::revision::{ScopedRevision, TypedIntent, Preview, RevisionError}`.
The existing native `config` feature continues exposing these values alongside
the Loader. The independent default-off, dependency-free `config-revision`
feature provides the same value API on native and Wasm targets without selecting
Loader or Secrets. This additive source API is separate from the published rc.9
loader contract.
The application issues an opaque canonical lowercase hexadecimal 128-bit
scope and positive `i64` generation. A typed intent owns the validated
proposed value and its expected revision. Preview checks the revision before
calling the application-selected pure comparison, and exposes the bound
intent and projection by reference. No automatic serialization, persistence,
approval, scope issuance or apply is provided. Recheck the expected revision
inside the app-owned authorization and conditional transaction boundary;
only the storage owner can confirm a write or handle uncertain outcomes.
Use rustdoc from the matching checkout for signatures and examples. The
[configuration and audit Wasm sample](../../../examples/configuration-audit-wasm/README.md)
uses the portable revision API with the independent Audit feature.

## API reference and license

Rustdoc/source at the same revision owns signatures and feature availability.
The repository [configuration guide](https://github.com/bohewu/yetlet/blob/master/docs/CONFIGURATION.md)
and [protected-field guide](https://github.com/bohewu/yetlet/blob/master/docs/SETTINGS-SECRET-PROVIDER.md)
provide fuller integration context when repository access is available; those
branch links are navigation, not version-pinned qualification evidence.
Dual licensed under [MIT](https://github.com/bohewu/yetlet/blob/master/crates/yetlet-config/LICENSE-MIT) or [Apache-2.0](https://github.com/bohewu/yetlet/blob/master/crates/yetlet-config/LICENSE-APACHE).
