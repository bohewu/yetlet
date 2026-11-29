# Build your first Yetlet app

Create a standalone native SSR app with the published source-installed CLI and
`yetlet` SDK `1.0.0-rc.2`. This Linux/POSIX walkthrough uses the existing
scaffold; the app needs no local SDK source or Cargo path overrides. APIs remain
Experimental. CLI `0.4.2` and SDK `1.0.0-rc.2` have independent versions.

For an app whose UI and state run in the browser without a native HTTP backend,
choose the separate [browser-only WASM walkthrough](BROWSER-APP.md).

## Prerequisites

- Use the same POSIX terminal for all stages; no repository clone is needed.
  Have Rust/Cargo 1.99.0 installed, a native C/link toolchain and the
  OpenSSL development headers/libraries needed to build the CLI's signing
  dependency. The [CLI prerequisite table](CLI-GUIDE.md#first-use-prerequisites)
  owns tool details and custom OpenSSL setup. This first app does not select
  signing or inherit the CLI's OpenSSL dependency.
- Use an owned local application parent with
  no group/world write access. Choose unused directory/application names. The
  CLI refuses overwrite and unsafe paths; do not disable those checks.
- Prepare network access for SDK metadata and initial Cargo lock resolution,
  then explicitly fetch app dependencies. `new` resolves the requested SDK and
  creates the app lock; later build/run use frozen inputs. The CLI does not
  install tools. No Node.js, WASM target,
  browser build, database, service token or cloud account is needed here.
- Use a terminal without unrelated `APP_CLI__*` or settings-root overrides.
  The plain native scaffold defaults to Production CLI settings, Vite off and
  Rust watch off. Keep loopback port 7878 available for the app.
  Windows x64 MSVC has a separate
  [PowerShell first-app and Native Watch walkthrough](CLI-GUIDE.md#windows-x64-msvc-first-app-and-native-watch);
  these POSIX commands are not Windows commands.

Stop at the first error. All paths below are explicit; no ancestor search,
existing-project overwrite is assumed. The installation below places the CLI
in Cargo's user install directory.

## Minimal integration

### 1. Install the CLI

Install the independently published CLI from crates.io:

```sh
cargo +1.99.0 install yetlet-cli --version 0.4.2 --locked
yetlet --version
```

This downloads the CLI source archive from crates.io and compiles the `yetlet`
executable. Expected version output is exactly `yetlet 0.4.2`. This is a native
source installation, so the prerequisites above apply. Maintainers evaluating a
checkout can use the separate [source-install instructions](CLI-GUIDE.md#build-locally-and-create-an-application).

Cargo places `yetlet` under its install root's `bin` directory (normally
`~/.cargo/bin`). Ensure it is on PATH, then check the installed command:

```sh
yetlet --version
yetlet --help
yetlet_rust_bin="$(dirname "$(rustup which --toolchain 1.99.0 cargo)")"
env PATH="$yetlet_rust_bin:$PATH" yetlet doctor --json
```

For an isolated prefix, add `--root /absolute/owned/cli-prefix` to the install
command and invoke `/absolute/owned/cli-prefix/bin/yetlet`. The CLI version is independent of SDK `1.0.0-rc.2`. CLI 0.4.2 itself
builds against SDK alpha.8 and resolves the application's SDK separately.
`--locked` allows downloading locked dependencies. A version or doctor result
identifies a tool/environment, not application readiness. For a Rustup setup,
`rustup which` selects the actual already-installed toolchain directory. The
CLI checks executable and ancestor ownership/permissions; group/world-writable
tool installations are refused. With another Rust installation, select its real
protected Cargo/rustc directory instead. This does not install tools or relax
CLI checks. Doctor does not synchronize/install Rustup toolchains.

### 2. Create the plain native app

Choose an unused parent for this walkthrough; the command deliberately omits
`-p` so an existing parent does not get silently reused. If it already exists,
stop and choose another owned location, or deliberately select a known protected
parent and skip its creation.

```sh
yetlet_parent="$HOME/yetlet-first-apps"
mkdir -m 700 "$yetlet_parent"
env PATH="$yetlet_rust_bin:$PATH" yetlet new firstapp --parent "$yetlet_parent" --sdk-version 1.0.0-rc.2
yetlet_app="$yetlet_parent/firstapp"
```

Plain `new` selects the existing native template. It writes `Cargo.toml`,
`src/main.rs`, README, gitignore, public base/profile TOMLs, Cargo.lock and
`.yetlet/sdk-resolution.json`. It installs no tools and starts no application
server. The app declares its own
standalone `[workspace]`; it is not added to Yetlet's workspace.

With SDK `1.0.0-rc.2`, the generated `src/main.rs` imports `yetlet::web`,
registers both routes and calls `.serve().await`. The receipt records
`"startup_profile": "web-app-serve"`.
[Application startup API](API-REFERENCE.md#published-application-startup)

The explicit SDK selection keeps this walkthrough on its reviewed reader
edition as newer SDK releases arrive. Omitting it selects the latest available
non-yanked SDK by SemVer, including prereleases. `--offline` uses
only local resolver metadata and Cargo index/cache; missing inputs fail clearly
without contacting the registry. See the [resolver CLI contract](CLI-GUIDE.md#sdk-resolution-yt-247).

The public TOMLs configure CLI behavior. They do not mean the app has selected
the optional runtime Settings loader. This path needs no `--settings`,
`--service`, `--vite` or `--tailwind` option.

### 3. Prepare the app lock/cache, then build and run

The generated manifest already selects `yetlet = "=1.0.0-rc.2"` from crates.io
with defaults disabled and features `web` and `html`. Keep that feature selection. No manifest
editing, SDK checkout, `[patch]` or path override is required. Work in the new
app directory, outside the Yetlet checkout:

```sh
cd "$yetlet_app"
(
    export PATH="$yetlet_rust_bin:$PATH"
    cargo fetch --locked
    yetlet build
    yetlet run
)
```

The fetch command prepares dependencies using the lock already created by `new`.
Keep that Cargo.lock and the resolution receipt; do not regenerate the lock or
copy Yetlet's, the CLI's or xtask's lock for this walkthrough. CLI
build/run use frozen Cargo: they cannot repair a stale lock or download a missing
dependency. Frozen execution is not a sandbox for build scripts or application
code. Node/npm is unnecessary for this plain native app.

## Expected result

Open `http://127.0.0.1:7878/` in your browser. The app binds this fixed
loopback address without printing a startup address.

| Route | Existing scaffold behavior |
|---|---|
| `/` | An HTML page displaying `Hello <Yetlet> & Rust!` as escaped text |
| `/hello/Ada` | A complete page displaying `Hello, Ada!` through the native Path extractor |

Both routes return HTTP 200 with Yetlet's escaped rendering and default strict
CSP. This first path loads no JS/WASM. It installs no authentication or business
authorization.

Press Ctrl+C to stop the foreground CLI. To make the app yours, edit the text
passed to `View::text` in its existing `home` handler in `src/main.rs`, then
repeat the build/run commands. Ordinary `run` does not watch files by default.
It uses native frozen `cargo run`, which can compile changed Rust once; it is
not a binary-only launch or a state-preserving reload promise.

Continue with [your first CSS and JavaScript](#add-your-first-css-and-javascript)
to style a form and add a live preview.

## Add your first CSS and JavaScript

Stop the running First App and keep the generated app directory and shell
variables above. Set `yetlet_source` to the absolute path of a local Yetlet
clone containing the [pinned example source](https://github.com/bohewu/yetlet/tree/84753258899585618d1f18f527d12df506062685/examples/first-web-assets/src).
Copy that revision's three files for the published SDK. This replaces the
generated app's starter `src/main.rs`.

```sh
(
    set -e
    yetlet_example_rev=84753258899585618d1f18f527d12df506062685
    git -C "$yetlet_source" cat-file -e "$yetlet_example_rev:examples/first-web-assets/src"
    for file in main.rs app.css app.js; do
        git -C "$yetlet_source" show "$yetlet_example_rev:examples/first-web-assets/src/$file" > "$yetlet_app/src/$file"
    done
    cd "$yetlet_app"
    export PATH="$yetlet_rust_bin:$PATH"
    cargo fetch --locked
    yetlet build
    yetlet run
)
```

Open `http://127.0.0.1:7878/` and type `Hello <Yetlet> & Rust!` into **Message**.
The stylesheet gives the form a green submit button. JavaScript shows a live
preview as you type. Choose **Submit message** to see the submitted text in
the server-rendered result. Disable JavaScript, reload `/`, and submit again
to see the same result through the native form.

The page uses `Page::stylesheet()` and `Page::deferred_script()` to link
CSS and JavaScript at same-origin paths. The app serves both from files
embedded at build time, sends the SDK's
`DEFAULT_CSP`, and uses Yetlet's escaped text rendering for the result.
The generated manifest, lock, and CLI settings carry over from First App.

## Configuration and errors

To choose a different loopback port, replace `.serve()` in `src/main.rs` with
`.serve_on("127.0.0.1:8080")` and open that address after restarting.

CLI profile selection is separate: `APP_ENVIRONMENT` accepts `Development`,
`Staging` or `Production`, default Production. `--release` changes Cargo's build
profile, not the settings environment. Runtime Settings-enabled apps have their
own declared variables and validation; follow their guide when you select them.

| Symptom or point of confusion | Meaning and next step |
|---|---|
| CLI build cannot find OpenSSL headers/libraries | Prepare the native CLI prerequisites or your already-selected OpenSSL prefix using the CLI guide; this is separate from app dependencies |
| `new` refuses the destination | Use an unused app name and an explicitly trusted parent; it does not merge or overwrite projects |
| Cargo cannot resolve the SDK or download a dependency | Confirm the exact published version and registry/network access; explicitly prepare the app lock/cache before frozen CLI commands |
| CLI refuses a missing/stale lock or missing offline dependency | After an intentional dependency edit, explicitly regenerate this app's lock and fetch its locked dependencies before frozen execution; do not copy another workspace's lock |
| Unsafe application/tool path or permissions are rejected | Use owned local protected inputs and the documented CLI filesystem setup; do not weaken checks or change unrelated system directories |
| Port 7878 is occupied | Stop the owned conflicting listener or choose an unused loopback port with `.serve_on(address)` |
| Source edit does not appear while the process keeps running | Stop and build/run again; opt into the separate Watchexec path only after its documented setup |
| `doctor` or `inspect` succeeds but startup fails | Those are bounded environment/plan reports, not dependency, secret, asset or execution qualification; inspect the actual failing stage |

For broader CLI, browser, settings and opt-in HTTP failures, use the
[common-error troubleshooting guide](TROUBLESHOOTING.md).

The [CLI execution table](CLI-GUIDE.md#execution-decision-table)
owns build/run/watch choices. Keep Auth, Session, CSRF, persistence and deployment
policy explicit when expanding the app; this first native scaffold does not
provide those capabilities automatically.

For the next edit, follow [Write Views and reusable components](VIEW-COMPONENTS.md)
to pass data and compose the existing home handler. Use the
[opt-in quick reference](OPT-IN-QUICK-REFERENCE.md) when choosing later capabilities.

## Next: export a static site

Choose static export when the content can be built ahead of time and served as
HTML files. Keep the native SSR app above for request-time handlers. CLI `0.4.2`
supports static export; it does not crawl those handlers or turn the plain
scaffold into an exporter. There is no `yetlet new --static` option.

Start with the [standalone static-site example](../examples/static-site/README.md)
and its explicit `site-export` binary, using the same published SDK
`1.0.0-rc.2`. Its [exporter source](../examples/static-site/src/main.rs)
shows finite public pages/assets and escaped Views. After preparing that
application's own lock/cache, run from its protected directory with the
installed CLI and selected physical Rust toolchain:

```sh
(
    export PATH="$yetlet_rust_bin:$PATH"
    mkdir -m 700 artifacts
    cargo fetch --locked
    yetlet build --static --export-bin site-export \
        --output artifacts/site-v1 --base-path /yetlet/
)
```

Use this command in the static example, not in the first app without an
exporter. If `artifacts` already exists, select an owned protected parent and
an absent output name. The CLI refuses overwrite; a later build needs a new
output directory. Export executes trusted native application code, not a sandbox.

The result is complete HTML with CSS/assets, readable without JavaScript or an
application backend. Upload only `artifacts/site-v1/` when separately choosing a
static host; private `target/yetlet-static/` receipts stay outside it. The host
owns the `/yetlet/` prefix, directory indexes, MIME types and real 404 responses.
Use `--base-path /` for an origin-root site. This command neither serves nor
deploys the output.

HTML-only export needs no Node/Wasm tools. Add `--wasm-islands` only after the
example's separate asset preparation when local browser interaction is wanted;
initial HTML remains readable. Follow the
[static CLI reference](CLI-GUIDE.md#static-html-build) for the
bounded protocol, errors and optional island workflow. Keep secrets, Session
state and private business data out of exported Views and assets.

## API reference

- [Current CLI prerequisites and creation](CLI-GUIDE.md#first-use-prerequisites)
  and [selected scaffold source](../tools/yetlet-cli/src/scaffold.rs).
- [Server guide](../crates/yetlet/guides/server-axum.md),
  [HTTP pipeline](HTTP-PIPELINE.md) and [current API reference](API-REFERENCE.md).
- [Configuration](CONFIGURATION.md) and [opt-in composition](EXTENSIONS.md) when
  selecting additional capabilities.
- [Existing sample catalog](SAMPLES.md), [Todo browser setup](../README.md#choose-your-next-step)
  and [Admin reference](../examples/admin-dashboard/README.md) for later paths.

The [CLI 0.4.2 publication record](CLI-042-HOSTED-RECORD.md#owner-approved-publication-and-installed-consumer--2026-11-23)
records the registry-only installation. The
[SDK rc.2 consumer](SDK-RC2-HOSTED-RECORD.md#owner-approved-publication-and-registry-consumer--2026-11-29)
records Linux native SSR, Service health endpoints and Chrome/Wasm verification.
The earlier isolated CLI 0.4.0 first-app check retains its original scope in the
[historical CLI 0.4.0 record](CLI-040-HOSTED-RECORD.md#owner-approved-publication-and-installed-consumer--2026-11-12).
