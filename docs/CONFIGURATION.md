# Opt-in typed native application configuration

Load application-owned typed settings explicitly at native startup. The optional
loader preserves finite source precedence and keeps secrets out of browser state.

**Experimental SDK integration.** These modules are distributed in SDK
`1.0.0-rc.9`; use the documented features/target and source matching the
version you consume. [Release readiness](RELEASE-READINESS.md) records distribution
and its qualification limits.

For the complete startup flow, see
[Settings, typed options and application logging](SETTINGS-OPTIONS-LOGGING.md):
validate application settings, map narrow options and initialize host diagnostics.


## Prerequisites

Use the pinned Rust/Cargo toolchain and the optional `yetlet/config` module from this
checkout. The example needs its manifest-relative base/profile files and a
nonempty synthetic token. Run from the repository root. The three profile
commands below are alternatives; `--offline` assumes a populated Cargo cache.
Omit `--offline` only if allowing Cargo to fetch locked dependencies.

## Minimal integration

### Run without starting a listener

From the repository root, use synthetic placeholders with each finite profile:

```sh
YTCONFIG_ENVIRONMENT=Development YTCONFIG_SERVICE__TOKEN=000123-placeholder \
  cargo run --offline --locked -p yetlet --features config --example typed -- --check
YTCONFIG_ENVIRONMENT=Staging YTCONFIG_SERVICE__TOKEN=000123-placeholder \
  cargo run --offline --locked -p yetlet --features config --example typed -- --check
YTCONFIG_ENVIRONMENT=Production YTCONFIG_SERVICE__TOKEN=000123-placeholder \
  cargo run --offline --locked -p yetlet --features config --example typed -- --check
```

Each exits before binding and prints only the fixed summary
`Configuration valid; listener not started.` Remove `--check` only when you
intend to run the foreground example on the configured loopback address.
PowerShell callers can set the same process-local environment keys with `$env:`;
there is no Windows execution receipt for this workspace yet.

## Expected result

The selected profile command prints only `Configuration valid; listener not started.`
and exits before binding. Ordinary sources are loaded and validated; no provider
is called unless the explicit `secret-provider` path is selected. Removing
`--check` starts the existing foreground example on its configured loopback address.

## Configuration and errors

### Choose an application-owned settings type

The configuration/settings **loader** is `yetlet::config::Loader`; it is an opt-in
startup loader, not a `SettingsProvider` service or trait. `SecretProvider` names
the separate optional secret-lookup interface. The [naming guide](NAMING.md)
records canonical Rust names and deliberate external settings boundaries.

The opt-in [configuration module](../crates/yetlet/Cargo.toml) loads
ordinary Serde settings once at startup. It adds no DI container, framework-wide
configuration interface, provider registry, middleware or per-request IO.
Applications opt in with an explicit path dependency; callers control when to
load, validate and construct native Axum state.

The [runnable typed example](../crates/yetlet/examples/config/typed.rs) derives
`Deserialize` and `Debug` on app-owned settings, uses `#[serde(deny_unknown_fields)]`
on every settings struct, and stores its synthetic token in
`secrecy::SecretString`. Its explicit `validate()` runs **before binding a
listener**, rejects an empty/whitespace-only required token and invalid
application values, and returns only a fixed error message. Secret presence and
business validation belong to the application: the generic loader cannot know
whether an empty string is required or optional. Base TOML contains `token = ""`
to declare the string key/type; the application requires a later source to fill it.

State wiring uses the existing API:

```rust
App::new()
    .get("/", home)
    .with_state(Arc::new(settings))
    .into_router()
```

The handler extracts `State<Arc<Settings>>` and explicitly selects only
`service.public_message` for escaped SSR. Settings have no Serialize derive.
Secrets must never be serialized into SSR, hydration, browser/WASM, JSON,
telemetry or diagnostics. `ExposeSecret` access is an explicit application
responsibility; this configuration example implements no authentication.

`Loader::load()` snapshots the process environment. For explicit supplied
overrides, `load_with_env(snapshot)` still reads base/profile TOML and then applies
the supplied environment snapshot; it does not load from environment alone.
With the optional `secret-provider` feature, the explicit variant is
`load_with_env_and_secrets`. Former Rust entry points were removed by the
owner-selected pre-public migration; use the canonical names above.
`Error::Key` covers malformed, unknown, reserved or duplicate keys where the
loader validates source keys. Duplicate TOML syntax remains `Error::Toml`, and
application-schema deserialization failures remain `Error::Settings`.

### Sources and deterministic precedence

Low to high, the loader uses exactly:

1. App-provided TOML defaults through `Loader::defaults`, **or** `base.toml` in an
   explicit application directory (not both).
2. Exactly one `development.toml`, `staging.toml` or `production.toml` in that
   directory, selected by `<PREFIX>_ENVIRONMENT` from the OS snapshot.
3. Exactly one explicitly enabled development secret file through
   `development_secrets(path, SecretFormat::Dotenv | SecretFormat::Toml)`.
4. Real prefixed OS environment overrides.

The selector accepts only `Development`, `Staging`, `Production` (case-sensitive).
Absent selection defaults to **Production**. It is resolved and validated before
any file access, cannot come from a dev file, and never becomes a path component.
Staging and Production never inspect/read a configured dev-secret path. No
current-directory ancestor search, implicit HOME discovery, OS environment
mutation, network request, watcher or reload occurs. Explicit relative paths
resolve against the caller's working directory; prefer an app-owned absolute
path for predictable startup, as the example does with `CARGO_MANIFEST_DIR`.

Every selected file is required. Missing, unreadable, invalid UTF-8, malformed,
oversized or nonregular files fail; permission and parse errors are never
silently treated as an absent optional source. Base/selected profile TOML is
application configuration; do not put deployment credentials in checked-in files.

Base TOML declares the available keys and value kinds. Higher TOML layers may
only replace existing keys of the same kind; tables merge recursively. Unknown
keys and table/scalar collisions fail even when Serde would otherwise ignore
them. Arrays may be replaced by TOML layers and are checked by app Serde types;
OS/dotenv overrides support only string, integer, boolean and finite float
leaves. An override's kind comes from the base value: a token declared as a
string remains exactly `000123`, `true`, or any other supplied string. The
adapter never guesses its type from its content. Boolean overrides accept
`true` or `false`; integer/range errors and typed deserialization errors fail.

Prefixes use uppercase ASCII letters/digits/single underscores, start with a
letter, have no trailing underscore, and are at most 64 bytes. TOML keys use
lowercase ASCII letters/digits/single underscores, start with a letter and have
no trailing underscore. Double underscores are reserved for nesting. For
prefix `YTCONFIG`, `YTCONFIG_SERVER__BIND` overrides `server.bind`, while
`YTCONFIG_SERVICE__TOKEN` overrides `service.token`. Related OS keys must use
canonical uppercase spelling. Unknown/malformed keys, non-Unicode related
keys/values, duplicate snapshot keys, duplicate dotenv keys and collisions fail.
Unrelated OS variables are ignored; unrelated dotenv keys fail. The top-level
`environment` key is reserved and rejected in TOML. Keys must be at most 256
bytes and OS values at most 64 KiB.

### Development secrets and ownership

Development secrets are disabled unless the caller explicitly selects a path.
An ignored `.env.local` is a local convenience, **not an encrypted vault**. There
is no secret write/import command. The committed
[dotenv example](../crates/yetlet/examples/config/settings/.env.example)
contains synthetic placeholders only. The commands below require the pinned
Rust 1.99 toolchain and the dependencies from the root workspace lockfile.
Before the first offline build, explicitly fetch those public dependencies into
a writable Cargo cache (this command uses the network):

```sh
cargo fetch --locked -p yetlet --features config
```

A restricted environment may instead use an explicitly selected, user-owned
`CARGO_HOME`; use that same cache for the subsequent commands. The loader itself
does not fetch dependencies or access the network. To exercise the explicit
development file without creating a secret file:

```sh
YTCONFIG_ENVIRONMENT=Development cargo run --offline --locked \
  -p yetlet --features config --example typed -- \
  --check --dev-secrets crates/yetlet/examples/config/settings/.env.example
```

Dotenv parsing uses `dotenvy::from_read_iter`, never its process-environment
loading APIs. Dotenvy ordinarily expands `$NAME`/`${NAME}` against ambient OS
variables and preceding entries. This adapter rejects **all dollar signs before
parsing**, including quoted/escaped dollar signs, so there is no expansion or
shell sourcing/command execution. Use the explicit TOML secret-file option for
literal dollar-containing values. Quotes/escapes/comments otherwise follow
pinned dotenvy parsing. Duplicate keys are rejected rather than last-wins.

An application may explicitly supply a protected user-private file, for example
a path under `$HOME/.config/myapp/development.toml` or a Windows user-owned path built
with `PathBuf`, using `SecretFormat::Toml`. There is no automatic lookup there.
The operator must own/protect the file and **all parent directories**, keep the
path outside VCS/backups shared with others, and set appropriate file/directory
permissions (for example Unix 0600/0700) or Windows ACLs. The loader does not set,
audit or guarantee permissions, ACLs, encryption, keychain storage or ownership.

Reads are bounded to 64 KiB per file, including a one-byte over-limit check if
the file grows. Nonregular final inputs are rejected. Unix opens use
`O_NOFOLLOW | O_NONBLOCK`; Windows opens use `FILE_FLAG_OPEN_REPARSE_POINT` and
reject final reparse points. Final symlinks are rejected for every input.
Intermediate path components must remain operator-controlled; this is not a
hostile-filesystem/TOCTOU certification. Windows runtime execution and ACL
behavior are **Not verified** here; portable path joining and explicit paths are
covered by source/tests on Linux. Other native targets have only the portable
metadata checks, without a certified atomic no-follow guarantee.

Adapter errors/Debug contain fixed categories only, no input/key/value/path or
upstream source chain. Loader Debug omits all fields; SecretString redacts the
example token's Debug. Application-defined Debug/errors can still expose other
fields; the application must decide which values are sensitive. No claim is
made that all temporary strings, parser allocations or environment snapshots
are zeroized. No actual private secret is needed for these examples/tests.

### Dependency and scope boundary

The separately selected [secret-provider follow-up](SECRET-PROVIDERS.md)
offers an opt-in asynchronous string lookup interface. Applications load the
same typed settings, then explicitly map selected secret fields into an
`SettingsSecrets` snapshot provider, with explicit whole-snapshot replacement
for later application adoption. The loader's formats, precedence and
Development-only secret rules remain unchanged. Ordinary `load` does not call a
provider. The separately opt-in `secret-provider` feature adds explicit
`load_with_secrets` and typed `SecretBinding` selectors for startup resolution
directly into chosen `SecretString` fields. See the
[integration contract and checks](SETTINGS-SECRET-PROVIDER.md).

The separately selected [development HTTPS follow-up](DEVELOPMENT.md#opt-in-local-https-preparation-and-lifecycle)
adds public `server.tls` declarations to settings-enabled CLI scaffolds. It reuses
this loader and the existing secret rules; optional application TLS dependencies
remain outside the configuration crate and Core/browser defaults. This is a
later development capability, separate from the original YT-090 boundary below.

The adapter pins `toml = 0.9.12` with only std/parse/serde and
dotenvy 0.15.7; libc 0.2.186 is Unix-only for the no-follow/nonblocking file open.
Secrecy 0.10.3, Axum/Tokio/Tower and Yetlet's native SSR crates are example/test
dependencies only. In this source checkout, the adapter requires Serde 1.0.228
or a compatible version. The root `Cargo.lock` resolves Serde to 1.0.228.
Cargo fetched and inspected `config` 0.15.27, but its deserializer permits
implicit scalar coercion. The smaller direct TOML adapter preserves strict Serde
scalar types and implements only bounded loading, known-key merging and typed
overrides; it does not implement a format parser or general provider system.

<details>
<summary>Original YT-090/097 delivery checkpoint — historical, not current CLI usage</summary>

Current CLI vocabulary is `--settings`; see the current CLI guide linked above.
The following earlier checkpoint retains its original option spelling and status.

External vaults, encrypted secret storage, certificates, hot reload, Tailwind
(YT-091), DI, signing, production starters/admin, formal release and CI/CD are
deferred. The separate [YT-097 CLI opt-in](https://github.com/bohewu/yetlet/blob/b610acc7e098020b6b59dfa0d1ab2b75b059e656/docs/YT-097-VERIFICATION.md) now generates
application-owned settings when `new --with-config` is explicitly selected,
including a separate cloud application. Its changed source awaits independent
review and Windows execution; the earlier YT-090 review does not cover it.
Existing no-config CLI output and Docker/Compose/Kubernetes acceptance are unchanged. YT-020 stays Blocked. The separate
independent read-only Reviewer passed the bounded YT-090 implementation; that
acceptance does not activate publication, production qualification or any later task.

</details>

## API reference

Use [Loader source/rustdoc](../crates/yetlet/src/config/mod.rs),
[typed example source](../crates/yetlet/examples/config/typed.rs),
[Settings from SecretProvider](SETTINGS-SECRET-PROVIDER.md) and
the [current API reference](API-REFERENCE.md). External settings keys and source
precedence remain the current contracts; later evidence does not turn an old
source-bound platform receipt into a new run.

<details>
<summary>Historical delivery context and evidence</summary>

**YT-090 / M16:** Done at the experimental, unpublished, Linux-tested scope after
independent Reviewer PASS. This is an explicitly selected application dependency, outside
the original nine public candidates. Its runtime APIs do not change core, default SSR or browser dependencies.
The separate YT-097 CLI opt-in is Done at its recorded scope; current CLI
settings/template and generator limits are maintained in the
[CLI guide](CLI-GUIDE.md#current-generator-source-matrix). See the
[scope and verification record](https://github.com/bohewu/yetlet/blob/b610acc7e098020b6b59dfa0d1ab2b75b059e656/docs/YT-090-VERIFICATION.md).

</details>

### Development TLS and explicit snapshot adoption

For settings-enabled CLI scaffolds, TLS defaults to disabled with empty
certificate/private_key paths. Enable it only in Development, using protected
app-relative files outside frontend sources. Follow the
[mkcert preparation and CLI lifecycle](DEVELOPMENT.md#opt-in-local-https-preparation-and-lifecycle).
This public configuration selects optional app TLS dependencies. Certificate
contents and CA authority never become public settings or browser state.

A separately selected SettingsSecrets adapter adopts a complete application
selection through `replace`. Every reload writer takes the same application gate
before load, validation, selection and publication. Failed load/validation
retains the healthy snapshot. Previously returned values and credential-bearing
clients require their own adoption lifecycle. The
[reload contract](SECRET-PROVIDERS.md#minimal-local-reload-contract) and
[MSVC evidence](QUALIFICATION-MATRIX.md#secret-provider-native-and-review-evidence)
cover that specific composition. The original typed-loader checkpoint's
unverified Windows ACL claims above retain their original scope.

## Checkout-only revisioned configuration proposals (YT-318)

The current checkout provides the pure helper `yetlet::config::revision`
through existing native `config` and the independent default-off,
dependency-free `config-revision` feature for native and Wasm. It is source-only
relative to the published rc.9 Config contract. Startup `Loader` and
`SecretBinding` behavior and native-only gates are unchanged.

```rust
use yetlet::config::revision::{ScopedRevision, TypedIntent};

let base = ScopedRevision::new("0123456789abcdef0123456789abcdef", 1).unwrap();
let intent = TypedIntent::new(base.clone(), 8_u32);
let preview = intent.preview(&base, &3, |before, after| (*before, *after)).unwrap();
assert_eq!(*preview.changes(), (3, 8));
```

Choose an application-issued canonical 128-bit hexadecimal scope for each
logical configuration object and authority epoch, with a positive signed
64-bit generation. Read the current coherent typed snapshot and revision under
the application's own policy. `parse_parts` accepts the same canonical scope
and positive decimal generation from app-owned token encoding. Compare the
expected revision inside the authoritative transaction and advance the
generation only according to the application's confirmed-write policy.
`checked_next` computes a candidate; it issues no revision and commits no work.

`TypedIntent` keeps the complete app-validated proposed value bound to its
expected revision. `preview` checks that revision before invoking the supplied
comparison. The application chooses stable values, a pure deterministic and
redacted projection, current authorization, no-op policy, commit boundary,
storage and recovery. `Preview` binds the typed intent and the selected
projection; it is not stored approval or proof of authority. It does not
automatically serialize or render the proposed setting. The SDK exposes safe
finite `RevisionError` categories and redacted wrapper Debug; never expose
scope secrets, full protected configuration or arbitrary projections.

The two native consumers are [Issue Tracker intake](../examples/production-starter/README.md#opt-in-issue-intake-configuration-and-audit-yt-318--yt-317)
and [Modular Shop checkout](../examples/modular-shop/README.md#optional-checkout-configuration-and-audit-yt-318--yt-317).
Both retain their existing application transactions and structured audit
history, and share the pure helper without changing legacy token encodings.
The [Wasm preferences sample](../examples/configuration-audit-wasm/README.md)
uses `config-revision,audit` for explicit local preview, apply, conflict handling
and structured event readback. Its state and authority are confined to the
local Wasm instance.
See the [reviewed API design](YT-318-SCOPED-REVISION-API-DESIGN.md) for its
exact scope and checkout acceptance evidence.
