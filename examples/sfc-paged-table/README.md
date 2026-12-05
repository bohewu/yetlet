# Server-paged table with single-file components

Search an equipment inventory by item, category, or location. The server
filters a fixed set of twelve records and renders four rows per page in fixture
order. Previous and Next submit the current filter with the selected page.
Clear search returns to the first unfiltered page. The sample works with
JavaScript disabled.

This checkout example opts into the experimental `sfc` feature at build
time. Run it from the repository root with the repository's Rust toolchain.

```sh
cargo run -p yetlet-sfc-paged-table --locked
```

Open <http://127.0.0.1:3013/>. Use Ctrl+C to stop the server. Set
`YETLET_SFC_TABLE_PORT=0` to bind an available loopback port and use the URL
printed at startup.

## Follow the code

- [Inventory.yetlet](src/Inventory.yetlet) owns the table layout, caption,
  native forms and stylesheet. It places the borrowed header and row slices
  directly in `thead > tr` and `tbody`, and the paging buttons inside a `form`.
- [main.rs](src/main.rs) reads the `q` and `page` GET parameters, filters before
  slicing the results, builds ordinary `View` children and returns a Yetlet
  SSR `Page` with its same-origin stylesheet and default CSP.
- [ResultPanel.yetlet](src/ResultPanel.yetlet) provides the server-rendered
  panel markup for both optional trackers.
- [build.rs](build.rs) compiles the single-file components.

The search field accepts up to 80 UTF-16 code units and compares ASCII letters
case insensitively. An out-of-range page number resolves to the closest page.
The fixture is read-only and runs on loopback.

| Method | Path | Behavior |
| --- | --- | --- |
| GET | `/` | Render the inventory with optional `q` and `page` parameters. |
| GET | `/wasm` | Render the same native inventory with two optional review trackers. |
| GET | `/vue` | Render the same inventory with optional Vue review trackers. |
| GET | `/assets/sfc-inventory.css` | Serve the generated stylesheet. |

## Verify locally

```sh
cargo test --locked -p yetlet-sfc-paged-table
```

With JavaScript disabled, search for `camera`. Page 1 begins with Action camera
and ends with Instant camera. Choose **Next page** to see Mirrorless camera,
USB conference camera and Video camera with the same filter. **Clear search**
restores the unfiltered list. At narrow widths, focus the results region and
scroll horizontally to read the remaining columns.

## Optional local Wasm trackers

On `/wasm`, the server also renders the item counts for the current page and
all matching equipment. Each panel can track how many items you have reviewed
in this browser page. Opening a tracker loads the shared Wasm module on demand.
Choose **Mark one reviewed** to change one count locally. **Close tracker**
disposes that instance. Reopening starts a fresh count.

Install the `wasm32-unknown-unknown` Rust target and the same `wasm-bindgen-cli`
version as the [Wasm companion](wasm/Cargo.toml). With Python 3, Cargo and
`wasm-bindgen` on PATH, run these commands from the repository root before
opening <http://127.0.0.1:3013/wasm>.

```sh
python3 examples/sfc-paged-table/build_wasm.py
cargo run -p yetlet-sfc-paged-table --locked
```

The [build script](build_wasm.py) writes the loader, bindings, Wasm binary and
SHA-256 manifest to the sample's ignored `dist/wasm` directory. The server
verifies the digest of the named files at startup and serves their bytes at
same-origin immutable URLs. Restart the sample after rebuilding. Only
`/wasm` with a valid build adds the loader and `'wasm-unsafe-eval'` to its
script policy. Missing assets leave both server-rendered counts and native
search and paging available.

[ResultPanel.yetlet](src/ResultPanel.yetlet) renders the version, instance ID
and bounded public count. The [loader](src/panels.js) validates these fields,
owns each activation generation, and releases the handle on close or page
exit. The [Wasm companion](wasm/src/lib.rs) uses `yetlet_browser::dom::mount`
inside the panel's empty target and removes its click listener on disposal.

## Optional local Vue trackers

Open <http://127.0.0.1:3013/vue> for the same pair of review trackers implemented
with Vue. With Node.js 24, npm and Python 3 installed, run the following from
the repository root and restart the sample.

```sh
npm --prefix examples/sfc-paged-table/vue ci
npm --prefix examples/sfc-paged-table/vue run build
cargo run -p yetlet-sfc-paged-table --locked
```

Vite precompiles [ReviewTracker.vue](vue/ReviewTracker.vue) and extracts its
scoped styles. The sample serves the loader, runtime-only widget module and
stylesheet from the content-versioned `dist/vue` build using Yetlet's default
CSP. Node dependencies and their lockfile belong to this optional example.

Try searching for `camera` and opening **Current page**. Each click on **Mark
one reviewed** updates only that tracker. **All matching equipment** keeps its
server-rendered count until you open its tracker. The [adapter](vue/widget.js)
creates one Vue app per open target and unmounts it on close. Reopening starts
at zero. The table, forms and count labels remain native SSR. Both routes share
the [loader](src/panels.js), which discards a pending activation after its
panel closes and leaves the inventory usable if the widget fails to load.
