# Yetlet CLI Contract

Date: 2026-10-18 (Asia/Taipei). Task: YT-102, accepted CLI contract and authorized local implementation slice.

- **Present distribution:** the [CLI guide](CLI-GUIDE.md#current-command-and-capability-inventory)
  describes current public CLI behavior; the independent [CLI 0.4.3 release](CLI-043-HOSTED-RECORD.md)
  and [SDK rc.8 release](SDK-RC8-HOSTED-RECORD.md) establish verified distribution.
- **Original contract design:** this settings-first grammar superseded the earlier
  `dev` naming and opt-in flags, with `new --vite` implying Settings while
  plain Native remains simple. The original source-only grammar and acceptance
  tests are recoverable in fixed local Git `ed7a082b1f9f72430f06866f7d550b0ed9ecbae9`.
  The retained [YT-102 audit](QUALIFICATION-MATRIX.md#historical-cli-contract-process-and-sdk-resolver-evidence) documents
  the original linked-dotenv F-01 mismatch; later accepted fixes are not a
  retroactive PASS for that earlier inspection.
- **Source-qualified operating limits:** the [native Windows Rust/Vite proof](QUALIFICATION-MATRIX.md#historical-windows-native-browser-and-cli-evidence),
  [Linux completion and cleanup proof](QUALIFICATION-MATRIX.md#historical-cli-contract-process-and-sdk-resolver-evidence),
  [rolling asset qualification](ASSETS.md#historical-single-host-rolling-asset-qualification)
  and [current generator matrix](CLI-GUIDE.md#current-generator-source-matrix)
  remain bounded by actual source, toolchain, host, process owner, strict CSP,
  frozen locks and application/deployment-owned resources. No broad native
  platform, browser, HA or production promise follows.

## Historical static export protocol and guardrails

The original **YT-222** static exporter contract was proposed before its
independently qualified implementation. Its example
`yetlet build --static --export-bin site-export --output ... --base-path /yetlet/`
was *not executable at that original design checkpoint*. The
[current CLI static build guide](CLI-GUIDE.md#static-html-build)
and [published CLI version authority](CLI-040-HOSTED-RECORD.md)
take precedence; the historic protocol and original negative cases
remain retrievable in **local Git**
`8b3e13004a58380accf16ea440707f84e6271871`.

Static export is **explicit**, not an automatic mode of
`run`/`watch`/`new`; an app-owned trusted exporter produces
a private `export.json` schema-1 descriptor, fragments and finite
prepared local assets. The protected pipeline runs an exact selected
Cargo binary via `cargo run --frozen`, with no arbitrary shell,
user argv forwarding or implicit dependency/tool installation.
A valid descriptor has one root page, an optional unique 404 page,
canonical route mapping and local page/asset names; the writer
constructs escaped head/title, fixed restrictive **meta CSP** and
approved stylesheet/module references around trusted application
fragments. This is **not** sanitization of arbitrary third-party HTML.
Meta CSP is not an HTTP response-header framing policy
(`frame-ancestors` requires a host header); generated pages still
need appropriate hosting, MIME and security configuration.

Historical bounded budgets were **256 pages**, **1,024 assets**,
**1MiB** descriptor, **2MiB** per fragment, **16MiB** per asset and
**64MiB** total; these are local implementation limits, not capacity
or production-hosting claims. Output is a **previously absent**
protected destination. Validate source/input/lock, output
non-intersection and symlink/reparse ownership before any public
write; supervise the owned generator with bounded cancellation and
child cleanup. Retain source/lock/export/asset SHA and private
receipts **outside** the public site, then publish a complete owned
tree via no-replace. A failed child, changed source, invalid
descriptor, partially written receipt, output conflict or uncertain
cleanup is an explicit **failure**, not permission to overwrite,
silently clean an unrelated path, assume rollback or reuse a
last-good artifact as the current one. The selected exporter is
trusted native application code, **not a sandbox**; exported
content and secrets remain the app author's responsibility.
Experimental Wasm islands must use already prepared same-origin
module/Wasm assets, progressive HTML fallback and no inline
scripts/automatic npm or frontend build. Current deployment and
old-asset retention are separate.

## Application-owned Rust Style registration and CSS publication

The original **YT-237** contract selected explicit
`styles::stylesheet()` root registration of actual style modules,
shared class-name constants usable in both views and the CSS
generator, and deterministic output from the **registered
composition**, not auto-discovery of files/modules or execution of
every View. Conditions intentionally register selectors that may
not be rendered on the current route; the root/aggregator determines
membership. A module source added without registration is **not**
silently discovered. The typed builder is application-owned/tool
composition, not a mandatory Yetlet Core CSS registry, DI or
cross-target renderer trait.

A protected app-relative generated CSS destination requires ownership
and source binding. Reject absolute/traversal paths, symlink/reparse
ancestors, unowned/stale hand edits and source/config/lock/served
private roots. Generate into private staging with finite byte bounds;
validate generator success, content and hash; only then atomically
publish CSS and its separate metadata. A crash between CSS replacement
and metadata acceptance leaves **unaccepted/unreconciled** output,
not a provably valid last-good build. Development failure may retain
old bytes for diagnosis but must label them stale, never fresh.
Cancelling an owned generator reaps the exact child, not an unrelated
application. In standalone mode reference verified content-addressed
CSS only after the complete asset/build graph is accepted; Vite
instead consumes a stable generated source under its validated
frontend root, without dual-hashing the same output. Hosted
rollback/old CSS availability and caches remain deployment-owned.

The YT-238 owner-selected default-wired prototype had independent
acceptance; YT-239 later implemented native Rust CLI
`native-style`/`browser-style` selections, private flat
`stylegen/` manifest/lock, populated sample root, style output
and Vite/Tailwind composition in a **separately source-qualified**
implementation. Ordinary CSS stays the default; initial Python
publisher was experiment-only and is **not** a generated-app runtime
dependency. That source-stage retained two cloud-lock failures,
Windows and real-browser gaps; it did not itself publish a CLI
release. Later actual package availability is determined by
[CLI release records](CLI-040-HOSTED-RECORD.md) and
[CLI Guide](CLI-GUIDE.md#application-owned-rust-css), not by
old design-stage claims.

## Accepted SDK resolution extension — 2026-11-10

The [YT-247 contract](CLI-GUIDE.md#sdk-resolution-yt-247) and
[ADR 0010](adr/0010-dynamic-sdk-version-resolution.md) define a separate
SDK resolver, exact version/offline options and successful-new app lock creation.
The Owner authorized the [Phase B source implementation](QUALIFICATION-MATRIX.md#historical-cli-contract-process-and-sdk-resolver-evidence).
It supersedes source-only new and deferred app-lock descriptions below for this
checkout: successful new resolves a compatible registry SDK, writes exact pins,
generates an app Cargo.lock and records provenance before publication. Build,
run and watch retain their frozen lock behavior. These capabilities first shipped in
[CLI 0.3.0](CLI-030-HOSTED-RECORD.md); that checkpoint's Reader Edition had
the older SDK alpha.6 / CLI 0.2.0 pair. The **current selected Reader Edition**
is SDK `1.0.0-rc.8` / CLI `0.4.3` (see `site/pages.toml`), and the
[CLI 0.4.0 publication](CLI-040-HOSTED-RECORD.md) additionally qualifies the
finite generated-startup policy. Earlier releases keep their exact source-
bound behavior; the CLI's own source snapshot does not float with app SDK.

CLI `0.4.2` introduced [feature-module SDK profiles](CLI-GUIDE.md#published-feature-module-profiles)
without changing the resolver policy or historical checksum capabilities. The
selected metadata determines required features, canonical generated imports and
truthful startup labels. New profile failures retain the selected SDK identity;
legacy templates remain available for legacy metadata. The
[YT-293 checkpoint](M28-HOST-RESOURCE-LIFECYCLE-DESIGN.md#21-yt-293--cli-consumers-and-minimal-sdk-feature-selection)
records the original source compilation. The [public SDK consumer](ALPHA9-HOSTED-RECORD.md#owner-approved-publication-and-registry-consumer--2026-11-23) verifies the published pair.

## Historical CLI source qualification and process constraints

The original [CLI Contract audit](QUALIFICATION-MATRIX.md#historical-cli-contract-process-and-sdk-resolver-evidence)
identified a **linked-dotenv frontend-root escape (F-01)** that earlier source
PASS checks did not close. That dated finding is not an assertion that the
present implementation still has the defect, nor a claim that the audit passed
all criteria. For the actual current command/settings and frontend boundary,
follow this contract and the [CLI Guide](CLI-GUIDE.md), not an obsolete
ticket-specific execution record.

The selected Linux natural-completion fast path skips the fixed grace only
when the leader's exit is observed via `waitid(WNOWAIT)`, cancellation is
absent, and the owned process tree has no additional adopted/tracked children.
Uncertain or still-living descendants, zombies, other direct children and
cancellation require bounded waiting, escalation and ownership-verified cleanup.
The historical Linux warm measurements and later native Windows console status,
descendant cleanup and warm-build comparison remain separate in the
[qualification matrix](QUALIFICATION-MATRIX.md#historical-cli-contract-process-and-sdk-resolver-evidence);
none is a cross-platform timing promise or proof of Windows browser HMR.

The original Phase B SDK Resolver separated registry metadata caching,
compatibility selection and Cargo's own dependency cache, produced exact app
manifests/locks plus a source/freshness receipt, and required create-only
publication from private staging. Its `sdk-compat-v1` alpha.6/alpha.7 policy
and CLI0.2.0 build/snapshot are **historical**. The
[retained resolver contract](CLI-GUIDE.md#sdk-resolution-yt-247)
and [ADR 0010](adr/0010-dynamic-sdk-version-resolution.md) govern current
`sdk-latest-v2` selection; the released CLI0.4.0 is a separate package identity.
Original real binary refusal on unsafe tool paths, Windows source defects
and their correction/independent review cannot be turned into clean initial
runs or expanded platform support.

## 1. Historical starting implementation and authority

Inspected checkout: `$REPO`, branch `feat/yt090-configuration`, HEAD `a883469862c5be3d88b7fe22262e10be8b53b92a` plus its dirty tree. HEAD alone is not the source identity; preserved hashes are recorded separately.

| Starting surface before this implementation | Historical behavior |
|---|---|
| Discovery | Root help only; no scoped help or CLI version query. |
| `new` | NAME before options; required local `--framework-path`; existing `--dir`, `--cloud`, `--with-config`, `--with-tailwind`, `--assets vite`, `--with-vite-dev`. Creates files without lock/dependency setup or child startup. |
| `doctor` | Rust/Cargo probes, optional framework check, new-platform capability; unversioned JSON, no explicit probe deadline/output bound. |
| `build` / `dev` | Explicit manifest, protected standalone app and lock; one foreground frozen Cargo build/run. No frontend automation. |
| Generators | Configuration only, exact qualified generated-source/lock inspection, source revalidation and native no-overwrite publication. YT-101's local-source matrix remains bounded. |
| Settings | `yetlet::config` merges base/profile/explicit Development secrets/OS overrides into caller-owned typed settings. Existing generated Settings has server/service only. CLI/Vite settings are not implemented. |

Explicit user direction and safety invariants take priority over earlier proposed names. Historical verification remains valid only for its recorded source/scope. Yetlet is independent, small, Rust-native and HTML-first; it does not target another framework's API or DX parity. [ADRs 0001](adr/0001-separation-of-concerns.md), [0005](adr/0005-opt-in-capability-modules.md) and [0006](adr/0006-handler-first-mvc-optional.md) remain: no mandatory Controller, DI, frontend runtime, provider registry or new project system. This CLI/tooling revision does not change those framework decisions.

## 2. CLI chooses actions; settings choose persistent behavior

The user-selected rule is: keep creation/execution commands short; put persistent tool choices, paths and automatic behavior in the existing settings system. Retain an option only for a common immediate choice, output formatting or explicit target/destination. Do not create a flag for every settings key, add a general `--set` language, or duplicate Cargo test/fmt/lint/setup/deploy commands.

Implemented working-tree command syntax:

```text
yetlet --help | -h
yetlet --version | -V
yetlet new NAME [--parent DIRECTORY] [--template native|browser|native-style|browser-style] [--vite] [--tailwind] [--service] [--settings]
yetlet doctor [--json]
yetlet inspect [--manifest-path PATH] [--json]
yetlet run [--manifest-path PATH]
yetlet watch [--manifest-path PATH]
yetlet build [--manifest-path PATH] [--release]
yetlet key status [KEY] [--provider NAME] [--manifest-path PATH]
yetlet key rotate [KEY] [--provider NAME] [--manifest-path PATH] [--yes] [--from PATH]
yetlet generate docker [--manifest-path PATH] --output DIRECTORY
yetlet generate compose [--manifest-path PATH] --output DIRECTORY --image IMAGE
yetlet generate k8s [--manifest-path PATH] --output DIRECTORY --image IMAGE
```

| Surface | Selected responsibility |
|---|---|
| `new` options | One-time choices about files/code to generate. `--vite` and `--tailwind` are simple switches. `--service` retains the bind/health/shutdown scaffold; `--settings` retains app-runtime typed-settings scaffolding. These do not start processes. |
| `new --template native\|browser` | Select a finite built-in starter before settings exist; persist its execution target. Omission keeps the native default. |
| `--parent` / `--manifest-path` | Choose creation destination/project; useful before a new project has settings or when executing from elsewhere. |
| `--release` | Common per-build Cargo profile selection; independent of application environment. |
| `--output` / `--image` | Explicit generator destination and per-artifact image identity; keep existing bounded validation. |
| `--json`, help/version | Machine/report/discovery formatting. |
| Rust watch, Vite root, automatic startup/build, K8s replicas | Persistent settings, not more CLI options. `--replicas` moves to settings. |
| `watch` | Common execution shortcut: share `run` and enable Rust watch for this invocation, without changing settings files. |
| `key status` / `key rotate` | Explicit opt-in local signing administration added by YT-093. Settings select named providers/keys; status is public-only and read-only. Confirmed rotation updates only the selected key in the selected profile, preserving unrelated content and old verification material. |

`dev` is renamed to `run`: it executes the selected project. No second `dev` synonym, `--vite MODE`, `--assets`, `--dev-bridge`, runtime `--vite`, root/auto-start/auto-build flags, or framework-source flag is selected. No old-name aliases or deprecation window are required for this unpublished preview; fixed migration hints are allowed. Existing generated apps/instructions are never rewritten automatically.

Examples use the selected contract:

```text
yetlet new demo
yetlet new webapp --vite --tailwind
yetlet run
yetlet build --release
yetlet generate k8s --output /work/out/service-k8s --image localhost:5000/team/service:v1
```

The generator example requires a separately qualified source representation.
Current service/settings/Vite scaffolds use explicit compatible local Cargo
path overrides and a separately prepared lock; registry-only delivery remains
outside this acceptance. See the linked compatibility record.

### Read-only project inspection — YT-111

Selected contract (2026-10-22): `yetlet inspect [--manifest-path PATH] [--json]`.
A separate command keeps the environment-only doctor schema 1 and its byte
shape unchanged. Extending doctor would mix project selection/settings failures
with environment probes; inspection needs neither those probes nor a second
settings mechanism. The existing protected standalone manifest/lock selection
and public Loader are reused, with exactly cwd/Cargo.toml as the default.

Inspection explains settings-derived intentions for existing `build`, `run` and
`watch`. It reports the finite selected environment (Production by default),
native/browser target, configured Rust watch, Vite enabled/relative root and
auto_build/auto_start, plus each command's supported status and selected Rust,
Rust-watch and Vite stages with fixed reasons. Native build never watches;
native watch forces watch only after settings validation. Browser build/run
select frontend build/static preview; browser watch selects the YT-112 loop
only when both auto_start and auto_build are true. Its Rust-watch stage means
serialized WASM generation owned by the frontend, with no native Cargo run.

JSON is one newline-terminated object with its own `schema_version: 1` and
`scope: "project-execution-plan"`, `environment`, `target`, `rust_watch`,
`vite` (`enabled`, `root`, `auto_build`, `auto_start`), `commands` (`build`,
`run`, `watch`, each with `supported`, `rust`, `rust_watch`, `vite`), and a
fixed `limitations` string. Each stage has `selected` and `reason`. Root is
the validated relative setting, never a resolved absolute path. JSON uses
ASCII escapes; human root text uses Rust character escapes to prevent terminal
control injection. Human output carries the same choices and limitations.

Exit 0 means the plan was explained, including unsupported/skipped stages;
it does not mean tools, assets, TLS files, secrets, runtime startup or readiness
were verified. Inspection never starts children, writes output/settings,
contacts the network, reads Development secrets or calls SecretProvider. It
does not inspect frontend directories, package scripts or assets. Errors use
exit 1, empty stdout and `CLI_PROJECT inspect:` on stderr with the existing
safe manifest/source/profile/values messages and ordering. `--json` does not
change failures into a new error schema. Grammar errors retain exit 2 and
exclusive scoped help, with no supplied values echoed.

### Explicit key administration — YT-093

The owner included key CLI administration in the first signing slice and required
automatic settings updates after explicit rotation approval. The
[signing contract](SECRET-PROVIDERS.md#local-signing-and-replaceable-provider-contract--yt-093) defines multiple named local keys,
immutable versions, PEM/PFX profiles, trust, retirement/revocation and the exact
profile-write boundary. This is an explicit operator action, independent of
`new`, `run`, `watch`, frontend startup and normal application signing.

Provider/key defaults, paths and modes live in the existing top-level `signing`
settings section. `--provider` selects a configured alias for this invocation;
`KEY` selects a logical key. `--from` names an explicitly prepared replacement
PFX. `--yes` is explicit noninteractive approval, never implicit consent. Ordinary
rotation requires terminal confirmation; all private-key passwords come from the
configured process environment source. No cloud SDK, arbitrary endpoint,
`yetlet sign`, general settings editor or provider registry is introduced.

Rotation preserves old public/private material and does not revoke/delete it.
The app adopts updated settings on its next load; the first version requires a
restart and does not claim live reload. See the
[verification record](QUALIFICATION-MATRIX.md#local-signing-key-cli-and-azure-evidence--2026-10-18) for platform evidence,
including the separately retained Windows Cargo-supervision limitation.

## 3. One settings mechanism

Reuse [yetlet-config](CONFIGURATION.md) and its existing base/profile/typed-value/OS-override rules. **CLI and Vite behavior do not live in Cargo metadata.** Cargo.toml retains its package/dependency responsibility; existing historical generator markers are not a new configuration system.

The target adds public tool settings to the same `base.toml` and selected `development.toml`, `staging.toml` or `production.toml`. No new CLI-specific file format, schema-version layer, global search path or provider framework is selected.

Example public base declarations; selected profiles override existing declared keys:

```toml
[cli.rust]
watch = false

[cli.vite]
enabled = true
root = "frontend/"
auto_start = true
auto_build = true

[cli.generate.k8s]
replicas = 1
```

All new scaffolds declare this public CLI namespace, including `cli.rust.watch = false`. The Rust watch setting is independent of Vite and the runtime `--settings` opt-in. An absent `cli.rust` section defaults to disabled for existing apps; a present section must contain a boolean `watch` and rejects unknown keys. Without `--vite`, the default is `enabled = false`, `auto_start = false`, `auto_build = false`; root remains `frontend/`. `new --vite` selects the complete Vite build/development scaffold, implies the runtime `--settings` module, and writes the three true values shown above. Operators can change them through normal settings. `--settings` still controls whether app-runtime typed settings/code/dependencies are generated; CLI public settings alone do not add a runtime configuration dependency to a plain SSR app.

Keys use the existing loader's snake_case rules: `auto_start` and `auto_build`, not the earlier conversational hyphenated spelling. Current key/type/unknown-field failures remain errors. The shared source precedence, low to high, is:

1. Declared `base.toml` values, or caller-provided defaults where explicitly applicable.
2. Exactly one environment overlay, selected by `APP_ENVIRONMENT` (`Development`, `Staging`, `Production`; existing default Production).
3. An explicitly enabled Development secret source for the **backend application only**.
4. Real scoped OS environment overrides.

For CLI public settings, step 3 is deliberately not enabled: no `YETLET_DEV_SECRETS` file is opened to decide tool behavior. Environment names follow the existing APP-prefix mapping:

| Environment variable | Public setting |
|---|---|
| `APP_CLI__RUST__WATCH` | `cli.rust.watch` |
| `APP_CLI__VITE__ENABLED` | `cli.vite.enabled` |
| `APP_CLI__VITE__ROOT` | `cli.vite.root` |
| `APP_CLI__VITE__AUTO_START` | `cli.vite.auto_start` |
| `APP_CLI__VITE__AUTO_BUILD` | `cli.vite.auto_build` |
| `APP_CLI__GENERATE__K8S__REPLICAS` | `cli.generate.k8s.replicas` |
| `APP_SERVER__TLS__ENABLED` | `server.tls.enabled` |
| `APP_SERVER__TLS__CERTIFICATE` | `server.tls.certificate` |
| `APP_SERVER__TLS__PRIVATE_KEY` | `server.tls.private_key` |

The earlier proposed `YETLET_VITE_AUTO_START`/`YETLET_VITE_AUTO_BUILD` names and `[package.metadata.yetlet.vite]` proposal are superseded, not implemented compatibility promises. Do not silently parse `${VARIABLE}` expressions in TOML or add shell expansion. `APP_ENVIRONMENT` remains the shared file selector; neither `run` nor `--release` secretly changes it.

### Shared loader integration

Loader deserializes the whole merged root and has no section-projection API. The CLI reuses `Loader::load_with_env::<serde_json::Value>()` with APP_ENVIRONMENT, related APP_CLI variables and the public APP_SERVER__TLS namespace, leaves Development secrets disabled, then strictly deserializes the cli and optional server.tls tables. The shared parser owns merge/key/type/profile semantics. CLI public files receive native protected-path preflight. Selected generated runtime Settings explicitly contains the known strict CLI namespace; global unknown-field validation remains enabled. Legacy internal scaffold APIs retain their exact previous representation for generator qualification. The [naming guide](NAMING.md) records intentional pre-public Rust support API migrations separately from unchanged argv and external settings keys.

New project settings files are required inputs once selected. For legacy standalone apps with no CLI namespace, retain disabled-watch/disabled-Vite/default-generator behavior; do not infer tools from filenames/dependencies. Explicit CLI overrides require declared CLI keys. Missing required profile files, partial configuration, malformed sources and invalid values never trigger a silent fallback. No automatic edit of an old application's settings/Rust types occurs.

## 4. Project, paths and frontend layout

`run`, `build` and generators use explicit `--manifest-path` when supplied, otherwise exactly cwd/Cargo.toml. Preserve standalone `[package]` plus own `[workspace]`, existing lock and protected native path/size checks. Missing/virtual/inherited/multi-package workspaces fail; no ancestor search, sibling selection or guessing.

CLI path arguments resolve against the captured invocation cwd. `new --parent P NAME` creates P/NAME; P defaults to cwd and must already exist/protected. Generator `--output D` names the complete new destination D under an existing protected parent. No merge, overwrite or force option. Existing NAME/reserved-name checks remain, with unchanged narrower K8s DNS-label validation.

CLI public settings default to the selected app root. An explicit absolute `YETLET_CONFIG_ROOT` can select the common public settings directory using its existing absolute/no-parent-traversal contract. Backend runtime retains its existing app-owned root/default and explicit-secret behavior. `cli.vite.root` resolves relative to the selected app's Cargo.toml directory, not invocation cwd or a relocated settings directory. Use safe native reads/identity checks and reject traversal, links/reparse escapes and untrusted paths before effects.

Default Vite layout, selected by `new --vite`:

```text
app/
  Cargo.toml
  base.toml
  development.toml
  staging.toml
  production.toml
  src/
  frontend/
    package.json
    vite.config.mjs
    .env.example
    dist/                 # produced by an explicit selected build
```

`root` may select another protected project-relative directory; run/build/frontend dotenv loading use the same resolved root. Frontend dotenv loading is confined to that directory's `.env*` convention, with no repository-root/ancestor discovery and no backend settings/secret-file loading. CLI/backend settings retain their explicit Development-secret rules; do not add backend automatic `.env` discovery. Frontend `VITE_*` values/imports are public. Child environments must keep backend APP credentials and Development secret selectors out of Vite; directory separation alone does not isolate inherited OS variables.

The former Vite scaffold was flat with separate opt-ins and disabled dotenv discovery. Complete Vite scaffolding, the nested root and confined frontend dotenv behavior are intentional generated-output/file-access changes. Retained legacy library fixtures do not qualify the new representation. Keep build-time versioned assets, no runtime Node in production, strict production CSP and no implicit installs.

### Framework package sources

A release-facing `new` emits the CLI release's qualified crate/version declarations without querying a registry or selecting a developer checkout. Actual usable registry-backed templates require YT-096/YT-020 qualification; no released version is asserted. Local crate overrides remain Cargo path/patch declarations with compatible versions and a separately refreshed app lock. These are dependency settings, not CLI/Vite execution configuration. The executable no longer accepts `--framework-path`; no source-directory guessing, hidden source environment variable or custom resolver is added.

## 5. Execution follows the selected settings

### Opt-in browser-only target — YT-104

The [browser starter contract](https://github.com/bohewu/yetlet/blob/ed7a082b1f9f72430f06866f7d550b0ed9ecbae9/docs/YT-104-BROWSER-STARTER.md) adds public
`cli.target = "browser"`; absent target keeps `native`. Existing commands and
the shared Loader are reused. `yetlet new tasks --template browser
--tailwind` selects the finite browser starter and persists that execution target.
`--template native|browser` is a creation-only choice, defaulting to `native`;
`new` does not use `APP_CLI__TARGET` or parent settings to select a template.
Unknown, missing or duplicate template values and browser with `--service` are
usage errors before publication. Vite/public CLI settings are included. During
execution `APP_CLI__TARGET` retains normal declared-key/profile precedence.

Browser `build` supervises only the npm/WASM/Vite production build and browser
`run` previews prepared static output, without a native server or dev bridge.
Both honor their existing automatic-stage booleans: disabled stages visibly
skip with exit 0 and no child. The native `cli.rust.watch` setting and native
TLS remain disabled for browser targets.

### Explicit browser development loop — YT-112

`yetlet watch` now selects the browser-only Vite development loop when both
`cli.vite.auto_start` and `auto_build` are true. Either false visibly skips the
whole loop with exit 0 and no children. Unlike browser `run`, no prebuilt dist
is required. The existing protected app/lock/settings/frontend/dotenv checks
precede child startup. A CLI-owned environment selector chooses development
inside the browser npm dev script; inherited selectors cannot change `run`.

Vite watches app `src/`, `Cargo.toml`, `Cargo.lock` and `build.rs`;
external dependency roots are not discovered. The published CLI 0.4.3 pins
Vite 8.3.4, and the current checkout templates pin the security update 8.3.7
for a future CLI release. An initial optimized frozen/offline
Rust/WASM build and exact wasm-bindgen 0.2.129 produce a private complete pair.
Edits debounce and serialize/coalesce builds; failures wait for edits. Successful
publication invalidates modules and fully reloads the page, resetting Rust state.
Vite owns TS/JS/CSS updates; the task entry never self-accepts a live Rust remount.
Failed generation leaves the last good immutable JS/WASM pair available; before
any success HTTP returns an explicit 503. Correction publishes on the next edit.

Only the strict 127.0.0.1:5173 origin and its WebSocket are admitted. Frontend
sources are confined, including symlink resolution; Cargo/TOML, dotenv, config,
secret paths, raw queries and arbitrary filesystem modules stay denied. A random
request-local style nonce supports Vite CSS HMR without unsafe-inline or general
unsafe-eval. Production CSP and deployable dist remain separate. The existing
frontend supervisor owns Vite and all compiler descendants; cancellation aborts
the active build, closes the listener and removes owned temporary generations.
No installs, native backend, state restoration or production HMR are introduced.

The original YT-112 implementation checkpoint was **In progress** pending
browser and lifecycle proof; the later corrected Linux watch/browser run and
independent follow-up Reviewer passed within its limited source/host scope.
The original implementation and failed runtime checks are recoverable at
fixed local Git `ed7a082b1f9f72430f06866f7d550b0ed9ecbae9`.
The following table records the dated CLI contract implementation boundary;
its earlier `new` statement without SDK lock generation is **superseded** by
the published CLI 0.4.0 resolver, exact pins/lock/receipt and startup policy in
the [current guide](CLI-GUIDE.md#sdk-resolution-yt-247).

| Command | Result/effects and success boundary |
|---|---|
| `new` | Validate and atomically publish one owned scaffold tree; no lock generation, dependency resolution/install/download, child startup or listener. |
| `doctor` | Bounded environment report only; no app/CLI settings or framework-source input, builds, package scripts, install or listener. |
| `run` | Validate app/settings first. Select Rust watch only when `cli.rust.watch = true`. With Vite disabled or `auto_start = false`, supervise only Rust and the optional watcher. With Vite enabled and `auto_start = true`, also supervise the frontend dev server from the configured root. No frontend production build is implicit. |
| `watch` | Validate the same app/settings as `run`, then enable Rust watch for this invocation even when the setting is false or absent. Vite selection still uses `enabled && auto_start`; settings files are unchanged. |
| `build` | Validate app/settings first. With Vite disabled or `auto_build = false`, compile Rust only and state that frontend build was skipped. With Vite enabled and `auto_build = true`, complete the frontend production build first, then frozen Cargo build. Frontend failure stops before Rust compilation. Success identifies completed/skipped stages, not invented asset freshness. `cli.rust.watch` has no execution effect and Watchexec is not required. |
| `generate docker/compose/k8s` | Qualified source/lock inspection and revalidation, then protected no-replace configuration publication. No tool execution, source export, image build/pull, credentials lookup or deployment. K8s replicas come from settings (default 1, integer 1–100). |

Presence/enabled status declares integration; it does not override `auto_start` or `auto_build`. The two switches are independent. A skipped frontend build requires separately prepared assets wherever the app needs them; no success claim about missing/stale assets. Auto-start likewise retains the current bridge's initial production dist prerequisite. Dependencies and tools are prepared separately; no npm install/ci, Rust install, lock refresh or network fallback is hidden in either action. Package scripts/build/app code still have their own effects; frozen toolchain resolution is not a sandbox.

The selected frontend operations are the generated package's documented build/dev scripts, with literal argv and fixed action selection. No configurable arbitrary command strings or unknown-argument forwarding. Keep the bounded read-only root-page bridge, loopback/strict-port/CSP/nonce/no-auth/no-cookie/no-POST boundaries until a separate accepted extension changes them. No general proxy, browser launch or production HMR is implied. Rust restart requires the explicit watch setting below.

The generated Vite entry/shared/lazy modules now retain their interaction counter
and DOM across accepted development HMR updates, with disposal of old listeners.
User-defined JavaScript and TypeScript files may use normal frontend-relative
imports and subdirectories without registration. Physical root confinement and
private/tooling-file refusals remain. The CLI owns configured run/stop/build;
Vite owns HMR. [Implementation and integration evidence](https://github.com/bohewu/yetlet/blob/ed7a082b1f9f72430f06866f7d550b0ed9ecbae9/docs/YT-102-STATEFUL-HMR-IMPLEMENTATION.md)
records the state boundary, tested edits/restores and remaining scope.

With Rust watch disabled, the pair supervisor uses bounded frontend readiness, native signal ownership, stage attribution and cleanup of both owned trees. Current native Linux tests cover failure, cancellation, descendants and PTY restoration; [native Windows GNU evidence](QUALIFICATION-MATRIX.md#historical-windows-native-browser-and-cli-evidence) covers six selected real Vite/Rust cases for startup, failure, C/BREAK, port collision and disabled auto-start. In that non-watch mode, child failure must stop/reap the other owned tree; cleanup uncertainty is failure. Native Windows console/headless limits remain explicit; compile-only evidence cannot prove lifecycle support. Manual frontend startup and the current two-terminal fallback remain usable when automatic startup is disabled. Windows cross-compilation alone does not satisfy the native qualification gate.

### Development HTTPS

Settings-enabled selected scaffolds, including Vite applications, declare
`[server.tls]` with `enabled = false`, `certificate = ""` and `private_key = ""`.
The existing Development profile and scoped environment overrides select TLS.
Certificate/key paths are protected application-relative files outside frontend
sources; `.dev/` is ignored in generated projects. The CLI never installs or
invokes mkcert, generates a key, or changes certificate trust.

`run` and `watch` select the generated optional `yetlet-dev-tls` Cargo feature
when TLS is enabled. Direct Rust execution serves HTTPS with axum-server/rustls.
With automatic Vite startup, Vite owns HTTPS/WSS on `127.0.0.1:5173`, while the
CLI fixes the backend to private HTTP `127.0.0.1:3000`. Existing bridge scope,
Origin/CSP/path checks and process ownership remain in force. `build` selects
compilation without reading certificate/key files; frontend build environments
do not receive development TLS paths. Runtime TLS settings require Development;
missing or invalid material fails rather than falling back to HTTP.

See [setup and verification](DEVELOPMENT.md#opt-in-local-https-preparation-and-lifecycle). Default HTTP, existing
secrets, Core/browser dependencies and the minimal plain scaffold stay unchanged.

### Opt-in Rust watch

Invoke `yetlet watch` to enable Rust watch for this invocation. It shares the `run` pipeline and overrides a false or absent watch setting after normal strict settings validation, without modifying settings files. Alternatively, set `[cli.rust] watch = true` in the selected public settings, or use `APP_CLI__RUST__WATCH=true` after declaring the key in base.toml, then invoke `yetlet run`. Prepare Watchexec separately on PATH; integration targets Watchexec 2.8.0 and does not install it. No runtime flag, Cargo metadata or watch-list settings are introduced. `yetlet build` ignores watch execution and does not require Watchexec.

Watchexec emits JSON file events only. The parent CLI owns the initial frozen/offline Cargo run and each later Rust generation, separately from the watcher and optional Vite tree. A relevant event stops and reaps the old Rust tree before starting its replacement. A compile error or Rust runtime exit is reported and leaves watch waiting for the next change. Rust restarts retain the same Vite process. User cancellation, Vite exit or watcher death ends the session and cleans up all owned trees; cleanup uncertainty remains failure.

Watch scope is the selected app root and includes Rust `*.rs` files (including
`build.rs`), `Cargo.toml` and `Cargo.lock`. CLI `0.4.3` also watches authored
`*.yetlet` single-file components. A corrected component save after a compile
error starts a new generation in the same watch session.

Watch excludes the configured frontend root, `target`, `node_modules`, `dist`,
the `.yetlet/` metadata directory and `CARGO_TARGET_DIR` when under the app root.
It does not follow symlinks or watch local dependencies outside the app root.
Set `CARGO_TARGET_DIR` to exclude a custom in-root target directory, or keep the
directory outside the watched root.

CLI policy settings are loaded once per run; restart the CLI to change that policy. Each fresh backend process reads its own runtime settings. Rust restart does not promise browser refresh, preservation of in-process state or graceful request draining. Native watch lifecycle evidence is recorded separately from the historical Vite-pair verification; the earlier pair results do not qualify this added mode.

Generators retain the recorded YT-101 unedited local-source representation and
extend exact inspection to current `new --service`, optional settings, and Vite
plain/plugin scaffolds. Vite implies settings. Current pinned dependency
declarations need explicit compatible absolute local Cargo paths and a separately
prepared lock; no registry resolver or framework-source option is added. All
public CLI profiles are strictly validated; runtime public tables remain exact
and token declarations empty. The Production public Vite root selects the
verified built graph, independently of valid Development/Staging roots. Docker's
additive `app-src-source-paths` inventory maps canonical exported files back to
their actual project-relative inputs. The existing explicit absolute
YETLET_ASSET_ROOT selects the runtime image graph. Generation never starts watch,
Vite or a frontend build. Legacy dev bridge, standalone Tailwind, edited/general
apps and unknown dependencies/layouts remain refused. Runtime token handling,
sanitized three-context exports, bounded public inputs and no-overwrite remain
unchanged. Actual evidence and remaining qualification are in the
[compatibility record](https://github.com/bohewu/yetlet/blob/ed7a082b1f9f72430f06866f7d550b0ed9ecbae9/docs/YT-102-GENERATOR-COMPATIBILITY.md).

## 6. Grammar, diagnostics and process contract

Options follow their complete command path; NAME may occur anywhere within new's options. Value options accept separated/equal forms; booleans are presence-only. Unknown/duplicate/misplaced options, unsupported values, empty/blank values and extra positionals are usage errors before effects. No short names beyond help/version, abbreviation, arbitrary lists, implicit CLI flags from environment or `--` argument forwarding. Native paths/spaces/Unicode remain literal with no lossy conversion, shell/glob/tilde expansion or unsafe canonicalization.

Root, every command, generate namespace and all generator leaves have exclusive `--help`/`-h`; no ordinary operands/options accompany help. Root-only exclusive `--version`/`-V` emits build-time CLI identity, not a clean-source claim. Empty root arguments show help. Bare generate is scoped usage error. Help/version require no project/settings/toolchain reads, probe, write or child startup, including unsupported OSes.

Human success/help/version/doctor reports use stdout; safe scoped CLI errors and usage go to stderr. Build/run retain native child diagnostics/streams, which are not JSON or guaranteed secret-redacted. No CLI message echoes raw configuration, environment values, secrets or arbitrary argv. Include origin/stage and stable codes such as `CLI_USAGE`, `CLI_PROJECT`, `CLI_SOURCE_UNSUPPORTED`, `CLI_PUBLISH`, `CLI_SPAWN`, `CLI_CHILD_EXIT`, `CLI_CANCELLED`, `CLI_CLEANUP`. A child exit gets a neutral summary; lock/cache advice requires direct preflight evidence, not any nonzero child.

CLI-owned status remains 0 success/help, 1 preflight/generation/report failure, 2 usage, 125 spawn/supervision/cleanup failure. Native Cargo/application exits and OS cancellation keep their identity after verified cleanup; these may overlap CLI-owned numeric values. No universal POSIX/Windows code mapping, guessed cause, automatic repair/retry or process-name-based kills. Preserve Linux process groups/subreaping/signal re-raise and Windows suspended creation/Job assignment/native console behavior; deliberately escaped daemons remain unsupported.

On Windows, executable selection failures also emit `CLI_PROCESS stage=executable`
with a fixed error kind, optional numeric OS code and protected-tool guidance.
Selected paths, arguments, environment values and arbitrary OS error text are not
included. This diagnostic preserves exit 125 and the existing trusted-owner,
untrusted-write and no-reparse executable checks.
The [Windows exit-125 follow-up](QUALIFICATION-MATRIX.md#windows-exit-125-diagnosis-and-native-results) records the
selected Runner's Cargo ACL refusal and native MSVC build/run/Ctrl-C cleanup
with protected task-local tools.

Doctor stays environment-only: Rust/Cargo 1.99+ identity and compiled new-filesystem capability. Report app/framework/settings/assets/generator/console/execution readiness as not checked; no Node probe requirement. Version probes are fixed trusted local Rust/Cargo commands with no shell, null stdin, installer/update/online-resolution disabled. Bound each to 3 seconds/64 KiB combined output, drain both streams, terminate/reap within an additional 2-second cleanup budget; failed/uncertain cleanup cannot pass. Render validated identities and fixed failure reasons. On Linux and Windows, doctor distinguishes a missing executable from the first confirmed trust refusal. Human and JSON messages identify the rejected executable or path component, give the policy reason and tell the user how to select a protected toolchain. Doctor quotes the path, escapes its encoded bytes, limits the escaped path to 256 characters and marks truncation. Windows uses its existing fixed-NTFS, no-reparse, executable owner and DACL checks. Other lookup or I/O failures omit the path. Raw probe output stays private.

Doctor-only `--json` emits one UTF-8 object/newline on a valid request, including probe failures; no progress/raw logs. Usage failures leave stdout empty with safe stderr (exit 2). Report-construction failure leaves stdout empty (exit 1, or 125 for cleanup failure). Schema 1 requires `schema_version`, `cli_version`, `scope="environment"`, `completed`, `ok`, and `diagnostics`; each diagnostic requires `code`, `origin`, `capability`, `status`, `message`. Stable codes include `DOCTOR_RUSTC_VERSION`, `DOCTOR_CARGO_VERSION`, `DOCTOR_FRAMEWORK`, `DOCTOR_NEW_PLATFORM`, `DOCTOR_APP_READINESS`, `DOCTOR_ASSETS`, `DOCTOR_BUILD_DEV`, `DOCTOR_CONSOLE`, `DOCTOR_GENERATOR`; retained code spelling does not preserve the removed dev command.

Statuses are pass, fail, unsupported, not-selected, not-checked. Required environment checks must pass for ok; uncovered capabilities never count as PASS. Completed means the scoped attempt finished, not complete app qualification. Consumers match codes, ignore additive fields/codes, and refuse unknown schema/status semantics. Removed/type/meaning/success changes require a schema increment; today's unversioned JSON is intentionally replaced. Human messages/array order are not machine identity.

## 7. Intentional migration

Rows describe the intentional migration. Current evidence and uncovered qualification are recorded separately in the implementation record. No aliases are selected; migrate current instructions, templates, fixtures and real callers together. Historical PASS and original failures remain unchanged. New generated content/layout/settings and execution effects are explicitly distinguished from renaming.

| Previous spelling/behavior | Selected target | Change and reason | Affected surfaces / future proof |
|---|---|---|---|
| `--cloud` | `new --service` | Scaffold spelling; preserve bind/health/shutdown scope | Parser/help, cloud templates/tests, generator fixtures; payload/safety equivalence for naming slice |
| `--with-config` | `new --settings` | App-runtime settings opt-in; CLI public settings are separate in responsibility, same files/mechanism | Config template/types/tests, shared settings adapter; exact new namespace/type behavior |
| `--with-tailwind` | `new --tailwind` | Creation convenience; standalone or official Vite plugin | Tailwind/Vite tests, instructions; no hidden install/build |
| `--assets vite`, `--with-vite-dev`, proposed `--vite build/dev` / `--dev-bridge` | Boolean `new --vite`; settings decide later actions | Intentional complete scaffold/layout/settings change, not same-output alias | Parser/template/asset/dev tests, qualified source fixtures; full Vite output and disabled settings cases |
| `dev` | `run` | Rename execute action; separately gated optional frontend supervision changes effects | Main/parser/app/process tests/docs; Rust-only equivalence and real two-tree lifecycle separately |
| Rust-only build | Conditional `cli.vite.auto_build` integration | Explicit new frontend execution effect, independent of auto_start | Frontend failure/skip/order/env/cleanup tests; no false complete-build result |
| Proposed Cargo Vite metadata and YETLET_VITE_AUTO_* names | `[cli.vite]` in existing settings; APP_CLI__VITE__... | Supersede unimplemented parallel settings proposal | Shared loader/types/files/ENV mapping; no metadata fallback or second parser |
| Flat Vite files; disabled frontend dotenv discovery | Configurable root, default frontend/; confined frontend .env* | Output/path/file-access change | New root/native path tests; no repo-root dotenv or backend-secret leakage |
| `--replicas` | `cli.generate.k8s.replicas` | Persistent generator choice; default/range retained | K8s/settings fixtures and boundary counts; no cluster action |
| `--framework-path` | No target source flag; qualified release versions and Cargo-owned local dependency overrides | Option removal and later dependency/source representation change | Scaffold/doctor/package/lock/export tests; release/generator qualification, no hidden lookup |
| `--dir` | `--parent` | Same parent/default meaning | Creation tests; no-overwrite/race/traversal/owned cleanup preservation |
| Required manifest | Explicit override, otherwise cwd/Cargo.toml | Small project-selection default change | All execution/generator parser/preflight tests; no ancestor/workspace guessing |
| Existing release/output/image/json | Retain narrow operation/format roles | No deployment/network/source-safety expansion | Existing image/count/publication/native exit restrictions and updated consumers |
| Root-only help/no version, separated values/NAME-first | Scoped discovery/version and uniform grammar | Deliberate parser compatibility breaks | No-project/no-tool/no-effect discovery and literal/equal/duplicate/unknown tests |
| Unconditional cache hint/unversioned doctor | Neutral native attribution/versioned scoped report | Diagnostic/schema change | Exit 23/native signals, redaction/bounds/schema/stream tests |

## 8. Required behavior and qualification

| ID | Required result; see implementation record for actual evidence |
|---|---|
| AC-01 | Scoped exclusive help/version work without settings/project/tools/effects; usage is scoped and safe. |
| AC-02 | Boolean creation switches, literal/equal value options and NAME placement normalize deterministically; removed/unknown/duplicate/empty/misplaced arguments refuse before effects. |
| AC-03 | Explicit/default manifest, common public settings root and project-relative Vite root have the documented bases; unsupported workspaces, partial/malformed settings and unsafe paths fail. |
| AC-04 | Plain SSR has no Node requirement; old apps without CLI settings retain disabled behavior. New base/profile declarations and strict app/CLI types accommodate cli without disabling unknown-field/type validation. |
| AC-05 | Boolean --vite generates complete configured frontend/ output; no creation-time tools/installs. Dist, CSP/root-only bridge and package scripts retain qualified limits; old output/metadata/layout acceptance is not reused. |
| AC-06 | Generators retain current source/lock/config/asset/export/refusal boundaries. New settings/layout/release representations require separate acceptance; replicas setting defaults/range are exact. |
| AC-07 | Doctor scope/schema/status/streams/bounds/redaction are implemented with no app or Node-readiness PASS; real OS probe cleanup failures remain failures. |
| AC-08 | run selects Vite through auto_start and Rust watch through cli.rust.watch; watch shares run and enables Rust watch for this invocation after strict settings validation, with unchanged Vite selection; build selects Vite through auto_build and never starts watch. Independent flags/env/profile combinations include disabled/skipped branches, no installs, ordered frontend-before-Rust builds and stop-on-frontend-failure. |
| AC-09 | Real Linux and Windows evidence proves owned Rust/frontend startup, native status/cancellation and cleanup of both trees; attached-console/headless limits remain honest. |
| AC-10 | Current usage/evidence remain source-scoped; target features are not called implemented. No sandbox, release, general proxy/auth or production qualification claim. |
| AC-11 | No CLI framework-source flag or execution metadata config; dependency versions/local overrides remain Cargo-owned with explicit lock and release gates. |
| AC-12 | No mandatory Vite mode or repeated runtime tool options; the retained option set matches the creation/execution policy and emits actionable migration hints. |
| AC-13 | Shared Loader merge/key/type/profile semantics, APP_CLI overrides and CLI-only typed projection work without loading backend Development secrets or exposing APP credentials to Vite. Earlier hyphenated/unimplemented names are not silently accepted. |
| AC-14 | Custom/default frontend root confines frontend .env* and subprocess cwd; no repo-root/ancestor dotenv scan, symlink escape or backend secret forwarding. |

## 9. Remaining work

The user explicitly authorized this CLI implementation and independent review. This authorization supersedes the former documentation-only next-step proposal. Current source-matched evidence is in [YT-102 implementation](https://github.com/bohewu/yetlet/blob/ed7a082b1f9f72430f06866f7d550b0ed9ecbae9/docs/YT-102-CLI-IMPLEMENTATION.md); prior design reviews remain historical evidence.

Selected native Windows GNU startup/cancellation/cleanup has [direct bounded evidence](QUALIFICATION-MATRIX.md#historical-windows-native-browser-and-cli-evidence). The current generator local-source extension has its own [compatibility evidence](https://github.com/bohewu/yetlet/blob/ed7a082b1f9f72430f06866f7d550b0ed9ecbae9/docs/YT-102-GENERATOR-COMPATIBILITY.md) and [native Windows GNU verification](https://github.com/bohewu/yetlet/blob/ed7a082b1f9f72430f06866f7d550b0ed9ecbae9/docs/YT-102-WINDOWS-GENERATOR-VERIFICATION.md) for the four current service profiles; additional platform/runtime qualification, registry-only source/export representations, usable registry templates and release qualification remain open. Rust watch/recompile/restart is an explicit settings-controlled mode with the boundaries above; arbitrary proxy/auth/actions/multi-page bridging and alternative provider registries stay deferred. YT-102's subsequent [journey audit](https://github.com/bohewu/yetlet/blob/ed7a082b1f9f72430f06866f7d550b0ed9ecbae9/docs/YT-102-DX-AUDIT.md) records measured empty-target/warm/change-feedback costs, a prioritized DX roadmap and extension boundaries. Independent Reviewer PASS completes YT-102 at research-only scope; no proposed improvement is implemented by that report. YT-103 rolling asset retention and M20/YT-020 release remain separate. No commit, publication or deployment is implied.

## Optional application-owned CSS integration — YT-239 working tree

The style variants extend the existing `--template` selection with `native-style`
and `browser-style`; ordinary native/browser choices retain their behavior.
There is no styles flag. The optional strict `[cli.styles]` section contains
`enabled`, `manifest`, `bin`, `output` and uses the existing Loader, profile and
APP_CLI precedence. Absent/disabled style configuration performs no generator work.
The generated native runtime projection remains strict. Inspect adds a nullable
public `styles` selection and a selected/skipped style stage per command.

The finite std-only private package is `stylegen/Cargo.toml` with its own lock and
one explicit `main.rs` bin. Dedicated outputs are standalone
`assets/generated/app.generated.css` or Vite
`<cli.vite.root>/style-output/app.generated.css`, anchored to the selected app.
The host compiler/toolchain, frozen bounded execution, owned cancellation,
protected publication and app-owned consumer contract are described in the
[current CLI Style guide](CLI-GUIDE.md#optional-application-owned-rust-css-yt-239-working-tree)
and the [retained registration contract](CLI-CONTRACT.md#application-owned-rust-style-registration-and-css-publication).
[Original YT-239 source implementation and review](https://github.com/bohewu/yetlet/blob/e49657922bcdfe238cd1f79061178a32a4622a01/docs/YT-239-STYLE-INTEGRATION.md#independent-review-and-completion)
passed independent review at its dated Linux/source scope; it does not qualify
all subsequent Windows/runtime releases. Current CLI 0.3.0–0.4.0 publication
and platform boundaries are recorded separately in the [release matrix](CLI-GUIDE.md#style-release-and-platform-evidence).
The official generated CLI path requires no Python; no Core/server/renderer
API or public style crate is added.

Private `owner.pending.json` and `production.pending.json` retain prior accepted
metadata during publication. Producers and the generated native loader refuse
unfinished intents on ordinary retry/startup, including matching record/CSS hashes.
All fallible writes/checks precede the marker-removal acceptance commit point.
Prepublication failures can recover without replacing accepted data; uncertainty
after replacement requires preserved evidence and explicit operator rollback or
verified rollforward before clearing the marker. Unknown temporaries are preserved.

## Repository xtask and public CLI separation

M12 migrated internal repository automation before the independent public CLI.
Use [Development](DEVELOPMENT.md#rust-tooling-migration-contracts-and-historical-inventory)
and [xtask usage](../xtask/README.md) for repository command/argv/cwd/environment,
exit/signal/process and fixture contracts; those are not additional published
CLI commands or promises. The CLI 0.4.0 and SDK alpha.8 releases retain their
own immutable release inputs and qualification. Original52-file/three-workflow
migration evidence is historical, with source graph/runtime/platform limitations
in the [qualification matrix](QUALIFICATION-MATRIX.md#m12-migration-acceptance-and-unexecuted-paths).

## Source-specific diagnostics and naming acceptance

The 2026-10-18 exit125 follow-up isolated Cargo executable trust refusal before
child creation/Job assignment. Protected byte-identical Cargo changed the same
MSVC signing build125 to0. Fixed CLI_PROCESS stage=executable diagnostics retain
kind/optional native code and omit raw path/argv/env/error text. Native console
C/Break and protected-tool build/run evidence have their own
[source-bound result matrix](QUALIFICATION-MATRIX.md#windows-exit-125-diagnosis-and-native-results).
Later GNU Vite results and the published CLI 0.4.0 keep separate identities.

N01–N08's2026-10-22 naming acceptance preserved argv/settings/runtime behavior
and intentionally renamed Rust support fields. It first exposed the pre-existing
generator_selected101 unsupported config-layout failure. Initial review failed
P2 on overstated legacy-settings acceptance, followed by corrected documentation
and focused PASS. The separately selected source-closure repair and current
[generator matrix](CLI-GUIDE.md#current-generator-source-matrix) supply later
acceptance. The [dated audit results](QUALIFICATION-MATRIX.md#naming-audit-results-and-generator-failure)
retain original failures and focused counts. Browser DX selected documentation,
with local graph/listener ownership, matching bindgen, frozen builds and
frontend/dist output under the [browser guide](BROWSER-APP.md).
