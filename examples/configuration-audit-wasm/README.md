# Configuration and Audit — local Wasm preferences

This source-checkout sample combines Yetlet's portable
`config-revision` and `audit` features in one application. It uses only
the local `yetlet` SDK with default features disabled. The page uses
standard browser WebAssembly and external JavaScript; the SDK itself
does not require a binding generator or a Browser adapter.

## Run

Install Rust 1.99+ with the `wasm32-unknown-unknown` target and Python 3.
From the repository root, build the standalone sample and serve its directory
on loopback:

```sh
cargo build --locked --manifest-path examples/configuration-audit-wasm/Cargo.toml --target wasm32-unknown-unknown --target-dir examples/configuration-audit-wasm/target
python3 -m http.server 8018 --bind 127.0.0.1 --directory examples/configuration-audit-wasm
```

Open <http://127.0.0.1:8018/> in a supported browser. The static server is
for local development. Stop it with Ctrl+C when finished.

1. Select 20 px and click **Preview**. The pending comparison shows 16 px
   to 20 px at revision 1, while the active preference remains 16 px.
2. Click **Apply preview**. The active preference becomes 20 px at
   revision 2 and the last audit event records the committed local change.
3. Select 22 px and preview it. Click **Simulate another edit**; the store
   advances to revision 3 and records the intervening edit. Click
   **Apply preview**. The stale revision is rejected without changing the
   current size, revision or last committed event.
4. Preview again and apply to commit against the current revision. Preview
   and apply the already committed size to observe a no-op.

The page presents the app-owned revision, pending typed comparison and
explicit projection of the latest structured audit event. The application
owns both the setting and the audit value inside one in-memory local
operation. The fixed scope identifies one logical store inside each isolated
Wasm instance. It has no meaning across tabs or reloads. The caller supplies
the timestamp and the application records only local committed effects.
There is no durable history or server authorization in this sample.
A real server must establish authority and recheck the authoritative
revision in its persistence transaction.

## Verification

```sh
cargo test --locked --manifest-path examples/configuration-audit-wasm/Cargo.toml
cargo clippy --locked --manifest-path examples/configuration-audit-wasm/Cargo.toml --target wasm32-unknown-unknown -- -D warnings
cargo tree --locked --manifest-path examples/configuration-audit-wasm/Cargo.toml --target wasm32-unknown-unknown -e normal
```

See the [portable revision design and acceptance record](../../docs/YT-318-SCOPED-REVISION-API-DESIGN.md)
and [structured event guide](../../crates/yetlet/guides/audit.md).
The SDK API and this example are source-only until separately published.
