# YT-318 — Scoped revision and typed intent/preview API

**Source baseline:** `0c048e139ebf830792a2c1e089e5806309462cef` on
`parallel/application-services`. **Status:** concrete first-stage design,
independent design review passed. Implementation, adoption verification and
independent implementation review passed. The owner authorized implementation after
independent design acceptance and adoption by both existing cases.

The independent design reviewer accepted the concrete API at SHA-256
`a17c45954af3baf1b83315947483cffd2868df22c076961529ba884e9381ab9a`
on the baseline source, with zero issues and zero required followups, and
admitted the first-stage implementation and both application adoptions.
This status and receipt follow the design review; the selected contract is
unchanged.

## Evidence and admitted scope

The [application case evaluation](YT-317-318-APPLICATION-CASES.md) qualified
two independent configuration consumers and established concrete reuse demand
for a pure scoped-revision value and revision-bound typed proposal/preview.
The [Issue Tracker intake configuration](../examples/production-starter/src/intake_configuration.rs)
and [Modular Shop checkout configuration](../examples/modular-shop/src/checkout_configuration.rs)
each duplicate scope validation, canonical positive generation parsing,
generation comparison, exhaustion handling, and construction of a proposed
typed policy against the revision of a snapshot. Each checks the base under
its own SQLite Immediate transaction, compares its own domain values and
appends required audit history when the mutation commits. Their public
projections, input rules and legacy local wire delimiters differ.

This design selects a native, pure value API in the existing optional
`yetlet::config::revision` module behind `config`. It needs only the standard
library, no additional dependency or feature. The existing `Loader`,
`config::Error`, explicit secret provider/binding and feature gating remain
compatible. Shop's app-only `checkout-configuration` feature will select
`yetlet/config` for the shared helper; Starter already selects Config.

The framework will carry the expected revision and proposed typed value,
perform equality/conflict checks, compute a candidate next generation and
bind caller-projected changes to the unchanged intent. Applications supply
typed values, revision scope and authority, issue revisions, authorize all
operations, select validation and comparison, decide no-op policy, and own
atomic compare/write, persistence, commit confirmation, audit and readback.
The APIs expose no persistence adapter, transaction, mutation, resource
adoption, approval registry, general validation trait or external sink.

## Concrete public API

The first-stage scope format deliberately matches both demonstrated stores:
a canonical 32-character lowercase hexadecimal representation of an opaque
application-assigned 128-bit scope identity and a positive `i64` generation.
This is a finite, monotonic generation profile supported by the two cases,
not a universal representation of arbitrary content hashes or distributed
store revisions. The application must allocate a distinct scope for each
logical object/authority/epoch that needs independent comparison. It must
never derive authority from a scope or generation, use a secret as scope, or
reuse an old generation for a new accepted effect. Copy/restore/recreation
requires application-owned namespace policy and discarding stale plans.

The scope and generation are private, validated and accessible only through
explicit getters. Wire encoding belongs to the consumer: Starter retains
`scope:generation`, Shop retains `scope/generation`. Stored event correlation,
CLI tokens and history from either consumer stay compatible. The SDK does not
select a separator, issue a scope, access a clock or create an identifier.

```rust
// Proposed signatures in yetlet::config::revision
pub struct ScopedRevision { /* private */ }

pub enum RevisionError {
    InvalidScope,
    InvalidGeneration,
    ScopeMismatch,
    Stale,
    Exhausted,
}

impl ScopedRevision {
    pub fn new(scope: &str, generation: i64) -> Result<Self, RevisionError>;
    pub fn parse_parts(scope: &str, generation: &str) -> Result<Self, RevisionError>;
    pub fn scope(&self) -> &str;
    pub fn generation(&self) -> i64;
    pub fn checked_next(&self) -> Result<Self, RevisionError>;
    pub fn check_current(&self, current: &Self) -> Result<(), RevisionError>;
}

pub struct TypedIntent<T> { /* private */ }

impl<T> TypedIntent<T> {
    pub fn new(base_revision: ScopedRevision, proposed: T) -> Self;
    pub fn base_revision(&self) -> &ScopedRevision;
    pub fn proposed(&self) -> &T;
    pub fn check_current(&self, current: &ScopedRevision) -> Result<(), RevisionError>;
    pub fn preview<C>(
        self,
        current_revision: &ScopedRevision,
        current: &T,
        compare: impl FnOnce(&T, &T) -> C,
    ) -> Result<Preview<T, C>, RevisionError>;
}

pub struct Preview<T, C> { /* private */ }

impl<T, C> Preview<T, C> {
    pub fn intent(&self) -> &TypedIntent<T>;
    pub fn changes(&self) -> &C;
}
```

### Contract

- `ScopedRevision::new` rejects an incorrect scope length, non-ASCII or
  non-lowercase-hex characters, and generation less than one. `parse_parts`
  also requires a canonical positive decimal generation (no sign, whitespace,
  leading zero, overflow or excessive length); validation does not allocate
  unbounded input or retain invalid values.
- `check_current` treats `self` as expected, returns `ScopeMismatch` when
  scopes differ and `Stale` when their generations differ, and accepts only
  full equality. An application may map both conflict kinds to its one public
  conflict result. A structurally valid revision is not freshness evidence
  until checked against the app's authoritative snapshot. `checked_next`
  returns a candidate same-scope increment or `Exhausted` at `i64::MAX`;
  computing a revision has no commit/issuance implication.
- `TypedIntent` owns an already application-validated complete proposed value
  and base revision, with no mutable getters. Construct a new intent when a
  proposal changes. The SDK does not validate the proposal's business rules or
  resolve any alternate source. The value must have stable value semantics;
  arbitrary Rust values with interior mutability or shared mutable handles
  cannot be made immutable by a generic wrapper. Applications must select
  stable, appropriately protected typed intent values.
- `preview` consumes the intent, checks its base against the supplied current
  revision, and only then calls `compare(current, proposed)` once. It retains
  the exact owned intent and returned projection together. The caller supplies
  values/revision from the same coherent snapshot and a side-effect-free,
  deterministic, allowlisted comparison. The SDK performs no IO and cannot
  enforce purity, authorization or redaction of arbitrary application callbacks.
  A mismatched scope or generation never invokes the callback.
- `Preview::intent()` and `changes()` borrow the bound intent and comparison
  result. An application may use the borrowed intent after its approval
  decision. In the two local CLI cases, `apply` explicitly repeats the revision
  and exact typed values and constructs a new intent. The preview is not a
  signed approval, a persisted draft or proof that an operator saw it. No API
  grants write authority or makes a freshness check atomic by itself.
- `ScopedRevision` supports `Clone`, `Eq` and `PartialEq`. All three data
  wrappers have fixed redacted `Debug` implementations independent of their
  generic payload types, with no automatic `Serialize`, `Deserialize`, `Display`
  or payload access beyond explicit getters. `RevisionError` is a copyable,
  comparable finite error with fixed safe `Display` and no source chain or
  input bytes. A comparison result may contain sensitive data if the app
  selected it; callers must explicitly project safe output. No generalized
  automatic value serialization, field reflection, redaction or diff algorithm
  is selected.

## Adoption and compatibility

In both cases, the existing app parser splits the legacy revision token and
calls `parse_parts`, and app-owned SQL snapshot loading calls `new` on the
stored scope/generation. The applications format the same old tokens with
the SDK getters, including historical audit readback. Preview wraps a parsed
complete typed policy in `TypedIntent`, invokes the app's existing `changes`
or `compare` projection, and renders exactly the same CLI response fields.
The apply command constructs an intent from the requested revision and typed
policy, enters the existing app transaction, authorizes/revalidates per that
application's policy, calls `check_current`, applies the app's no-op decision,
computes the next generation and uses the same conditional SQL update and
required audit append. The app alone confirms commit or handles uncertain
results and post-commit adoption. No database migrations, SQL schema changes,
CLI wire changes, event structure changes or new network endpoints are needed.

Default application behavior and feature-independent storage remain unchanged.
Use the existing native target gate for Config; explicitly selecting `config`
in a Wasm build does not export the native module. No changes to Browser, Core,
Web, View, whole settings serialization, config/secrets errors, package/version
selection or optional secret provider are required. No publication is selected.

## First-stage acceptance

| ID | Verification |
| --- | --- |
| SR01 | Public value tests cover canonical scope and generation constructors, malformed/oversized input, nonpositive values, `i64::MAX`, checked increment, same revision, scope mismatch and stale generation. Fixed debug/error output does not retain scope or invalid input. |
| SR02 | A typed proposal retains its base and values; successful preview invokes the caller's comparison exactly once, retains the same intent and selected projection, and a stale/cross-scope preview does not invoke it. `check_current` supports a later transaction-bound recheck. Secret-bearing synthetic typed values and comparison payloads do not appear in wrapper Debug. |
| SR03 | Both existing application CLI preview/apply and audit readback paths actually use the shared API. Keep delimiter, JSON keys/values, typed validation, status/no-op, stale, exhaustion, cross-store, ABA, atomic audit rollback, migration/reopen, idempotent checkout and normal SSR/API behavior. Focused compatibility tests assert original wire scopes/delimiters and generations; retain existing data/readback tests. |
| SR04 | Run targeted locked config and secret-provider compatibility tests and new revision tests. Run both app default and selected/all-feature suites, strict scoped Clippy and formatting, docs and sample checks. Capture before/after locked normal and feature graphs plus native config and Wasm Core/Browser checks. The new API is source-only until a separately qualified publication. |
| SR05 | Independent design review before implementation and independent implementation/adoption review after verification. Keep global ROADMAP, BACKLOG and CAPABILITIES integration-owned. Stage reviewed changes, run strict/builtin Commit Guard, commit locally, and update integration handoff. |

## Audit follow-up boundary

Both existing consumers require their own SQL history append inside the same
transaction as the configuration mutation. A replaceable external writer
would introduce a different durable acknowledgment and recovery contract;
JSON readback is an observation of local committed history. No demonstrated
alternative sink, queue, outbox or external delivery need justifies such a
contract in this first stage. Actor/action/target/outcome/correlation remain
structured app-owned audit metadata. Revisit that design when an actual
consumer demonstrates a shared, independently useful delivery boundary.

## Checkout implementation and verification checkpoint

The [revision module](../crates/yetlet/src/config/revision.rs) implements the
reviewed signatures under the existing native Config feature. The module adds
no dependencies. A separate `RevisionError` keeps the existing loader errors
and secret provider APIs intact. Its [public tests](../crates/yetlet/tests/config_revision.rs)
exercise canonical construction and malformed inputs, checked increment and
exhaustion, same/scope/stale checks, callback skipping, complete owned typed
intent and projection binding, later revision recheck and fixed redacted Debug.
The rustdoc example also compiled and executed.

Both real consumers now use `ScopedRevision::parse_parts` for local command
tokens and `ScopedRevision::new` for stored snapshots/history readback,
`TypedIntent::new` and `preview` for comparison, and intent revision checks
and `checked_next` inside the application's existing Immediate transaction.
Starter retains its colon-delimited token and domain-specific `Change` enum;
Shop retains its slash-delimited token, numeric-limit comparison and JSON
projection. Each preserves its schema and migration SQL, the conditional
update, required same-transaction history insert, error mapping and commit
confirmation. The app-only Shop feature selects `yetlet/config`; its default
feature graph does not select Config. Starter already used Config. The
adopters replace duplicate local revision operations without introducing a
shared storage/authorization interface.

Verification ran on Linux x86_64 with Cargo 1.99.0. The stable task-specific
application/workspace Cargo caches and temporary directory were selected on
the verification volume, separate from the ignored verification logs.

| Scope | Result |
| --- | --- |
| Locked native Config-only `config_revision`, `config_loading`, `config_public_naming` tests | PASS, 25 tests (5 new public revision tests) |
| Locked Config + SecretProvider `config_revision`, `config_loading`, `config_public_naming`, `secrets_provider` tests | PASS, 36 tests |
| Locked Config revision rustdoc example | PASS, 1 doctest |
| Starter default/all-feature all-target test suites | PASS, 28 / 32 tests |
| Shop default/all-feature all-target test suites | PASS, 13 / 24 tests |
| Strict Clippy (`-D warnings`) | PASS, SDK library and scoped Config/secret-provider tests; both app all-feature/all-target checks |
| Native checks | PASS, default-off Core, Config, Config + SecretProvider (3 checks) |
| Wasm checks | PASS, default-off Core, explicit Config on Wasm, minimal Browser, default DOM Browser (4 checks) |
| Isolation graphs | 14 locked before/after normal and feature graphs match byte-for-byte across native Core/Config/Config+SecretProvider/Browser minimum and Wasm Core/explicit Config/Browser minimum. Current default Wasm Browser graph does not select Config, and Shop inverse feature graphs confirm Config only in the selected checkout configuration case. |
| Formatting, whitespace, `cargo xtask check docs`, `cargo xtask check samples` | PASS; 29 required documents, 319 backlog items, 17 catalog samples |

The first Starter all-feature suite encountered the previously observed
intermittent 503 in `declared_normal_load_four_simultaneous_operations_has_no_rejections`.
The focused existing test passed, followed by a passing full serial suite
without source changes. Both the original nonzero result and subsequent
receipts are retained. The cause of this intermittent response remains
unconfirmed; the case verification does not extend capacity qualification.

The two application cases preserve their schema and existing legacy revision
wire delimiters. Tests assert canonical first and advanced token formatting,
reject noncanonical generation text, and verify their actual operator binary,
normal authenticated/SSR business behavior, audit readback, stale and
cross-store rejection, competing edits, ABA prevention, exhaustion, no-op,
rollback and existing migrations and idempotency semantics.

The new native API is confined to the Config module. SDK and app lockfiles,
Core/Browser source and features, and global planning documents are unchanged.
Real browser execution/CSP, Windows runtime, remote delivery, restored backup
freshness and production qualification remain outside this source checkout
scope. No publication or deployment is selected. Initial and accepted log
files and feature trees are retained under the ignored scoped-revision run
directory.

The independent implementation reviewer accepted the SDK and both
application adoptions with zero issues and zero required followups. The
reviewer verified the full 16-file source set against manifest SHA-256
`e007610e55c2a9ff535c478308b26f53e29fa74aae63808198e00a90f6245d3a`,
the actual shared API use, original token/projection/transaction behavior,
the scoped tests and feature/build isolation evidence. This final review
status is receipt bookkeeping following the reviewed snapshot. The admission
and implementation gates are complete for the selected checkout API scope.

## Portable revision and combined Wasm application case

**Continuation baseline:** `4c294ea4ef1cc88125975c327bb977f4338768cf`.
The owner selects a portable revision feature and a third, Wasm application
case that also consumes the portable structured [Audit API](YT-317-STRUCTURED-AUDIT-EVENT-API-DESIGN.md).
The earlier sections retain their native-only design and source-bound receipts.
Independent design review passed with zero issues and zero required followups
on document SHA-256
`f378be097e15a03b900a74565e5e271182ceb1c5d287bcaec38631e5bc7ce6c9`;
the portable feature and standalone sample were admitted before implementation.

### Feature and API compatibility

The pure revision module uses only `std` strings, integers, formatting and
caller-owned values/callbacks. Select a new default-off, dependency-free
`config-revision = []` feature in the existing `yetlet` package. Keep the
existing `config`, `secrets` and `secret-provider` dependency lists and native
gates exactly as they are. Preserve the single revision implementation and
public path `yetlet::config::revision::{ScopedRevision, TypedIntent, Preview,
RevisionError}`.

The native `config` module remains its existing source file and exposes the
existing revision API, Loader, error types, and optional SecretBinding.
When `config-revision` is selected and native `config` is unavailable (on
Wasm or without `config` on native), expose the same revision source file
via a minimal portable `config` module. The two module gates are mutually
exclusive, so selecting both features on native still has the original
single type identity and API. On Wasm, explicitly selecting only the legacy
`config` or `secret-provider` feature retains the existing exclusion of
the native modules. The `config-revision` feature alone imports neither
Serde, TOML, files, environment, secret interfaces, nor Browser. Core and
Browser defaults and native-only capabilities retain their feature selections.

### Independent Wasm consumer

Add a standalone, source-checkout sample at
`examples/configuration-audit-wasm`, analogous to the non-catalogued
browser-only examples. Its only Rust dependency is local Yetlet with
`default-features = false` and `config-revision,audit`. A small browser
page uses the standard WebAssembly API and external JavaScript to operate
an entirely local, typed font-size preference. No SDK bindings generator,
server API, secrets, automatic storage or additional runtime dependencies
are required. A standalone lockfile keeps the root workspace lock and
sample catalog independent.

The application owns an in-memory preference value, its scoped revision,
a pending bound preview and the latest committed audit value. One Wasm
instance has one logical store and a fixed synthetic scope confined to that
instance's lifetime; no intent or freshness guarantee crosses instances or
reloads. A preview validates the selected value and binds an explicit
before/after comparison to the current app revision. Apply consumes the
preview, checks the current revision again, treats unchanged values as a
no-op, calculates the next revision, and constructs a committed-effect
candidate event with a typed transition and the application-supplied time.
The application publishes the new value, revision and event together within
its single local operation after all fallible checks. A second local edit
can advance the revision while retaining the pending preview so the stale
apply is refused. It does not record a failed or no-op mutation as committed
history. A stale preview must be recomputed before applying. Existing Native
adopters and history schemas remain unchanged.

Expose small scalar Wasm commands plus an explicit text readback of the
application's state; the UTF-8 readback buffer is owned in Wasm until the
next readback and copied synchronously by JavaScript. Render using
`textContent` and use only external scripts and styles. Serve the sample
from a loopback static HTTP server with a declared restrictive policy,
including the selected Wasm evaluation directive. No browser event asserts
a server commit or grants authority. Page state is ephemeral and the last
event is local application evidence.

### Continuation acceptance

- The five existing public revision tests compile and link for Wasm with
  only the new feature and pass on native with both the new feature and
  the original Config/SecretProvider selections. Existing native Config,
  Secrets and both case integration checks pass. The Wasm native-only
  import exclusion is checked explicitly.
- The sample builds and exercises real SDK values in native tests and an
  actual Wasm runtime: preview and apply, typed audit readback,
  unchanged/invalid inputs, intervening edit and stale rejection with
  unchanged current value/revision/last committed event. Test the affected
  browser behavior where supported, stating browser/CSP limits separately.
- Locked pre/post normal/feature graphs for existing selections stay the
  same. Portable revision and combined revision/audit have no additional
  dependencies on either target; the sample closure contains only the
  sample and Yetlet. Browser defaults omit the new feature and Audit.
- Independent design review precedes implementation. Independent
  implementation review, strict/builtin Commit Guard, local commit and
  integration Handoff follow verification. Global planning files remain
  integration-owned. SDK publication is outside the source-only sample.

### Portable implementation and verification checkpoint

The existing native module retains its source and public path. The
`config-revision` opt-in selects the portable module only when the native
`config` module is unavailable; both load the same revision source. The
existing public test target now compiles with either gate. Native Config,
native Secrets and their bridge manifests retain their exact dependency
lists. The sample has a separate minimal lockfile and two packages in its
normal dependency closure (the sample and the existing Yetlet SDK).
The native application cases, startup Loader, SecretBinding and all
previous SQL migration and lockfiles are unchanged.

Qualification ran on Linux x86_64, Cargo 1.99.0, Node 24.22.1 and
Chrome 159.0.8154.112, against the implementation checkout following the
continuation baseline.

| Verification | Result |
| --- | --- |
| Native portable revision / rustdoc | PASS, 5 tests / 1 doctest |
| Native legacy Config only / Config + SecretProvider | PASS, 25 / 36 tests |
| Native Config + ConfigRevision + SecretProvider | PASS, 5 revision tests; no duplicate module/type |
| Native portable Revision + Audit | PASS, 11 tests |
| Wasm revision public test build | PASS, 5 tests compiled and linked |
| Wasm legacy native modules | PASS, expected compile failures for legacy-only Config revision import; combined Config + SecretProvider + ConfigRevision link/import of portable revision succeeds, Loader, SecretBinding and Secrets imports fail as expected |
| Two native adoption cases | PASS, 3 Starter intake and 3 Shop checkout configuration integration tests |
| Standalone sample native tests | PASS, 3 tests covering preview/apply, exact event history, stale, invalid, no-op and re-preview |
| Standalone sample runtime on Wasm | PASS, actual SDK values, zero host imports in Node; preview, local commit, event readback, stale refusal, unchanged/invalid inputs and next revision |
| Real browser normal actions | PASS, Chrome headless using the standalone static page and actual Wasm binary; preview, apply, visible font-size change, stale rejection, no-op and re-preview; zero normal security log entries or uncaught exceptions |
| Browser CSP enforcement | PASS, deliberate inline script blocked by declared policy in Chrome; normal Wasm execution allowed |
| SDK strict lint | PASS, native portable and existing native Config/Secrets focused targets and Wasm portable library/tests |
| Sample strict lint / JS syntax | PASS, native all-targets, Wasm, external module syntax |
| Locked Core/Browser compile | PASS, native Core, Wasm Core, minimum/default Wasm Browser, explicit Browser Revision + Audit |
| Dependency isolation | PASS, 18 pre/post existing feature/normal graph pairs identical; revision-only and revision + Audit normal graphs equal Core on both targets; standalone sample normal closure contains only sample and Yetlet; default/minimum Browser omit Revision and Audit, explicitly selected Browser includes both |
| Format, whitespace, docs and sample catalog | PASS, 29 required documents, 319 backlog items, 17 existing catalog apps |

The browser and loopback static server used for the focused test terminated
and the owned temporary browser profile was removed. The served Wasm binary
SHA-256 was
`524a3baf842ae477c8ec1382e7cbda3d603944fc745902c415a31cdde52433f2`.
The complete five-test Wasm executable was linked; the separate working
sample executed the portable configuration/audit workflow in Node and an
actual browser. No Windows runtime, durable browser storage, remote approval
or commit authority, production qualification or publication is asserted.
Independent implementation review passed with zero issues and zero required
followups. The reviewer verified all 17 changed file hashes against manifest
SHA-256
`cf8a971e78c425953cff5ea6d20daba14c71e86c4dbd0adff27c25159e0a2471`,
independently reran the sample's Wasm consumer, and accepted the scope and
recorded Chrome/CSP evidence. This review receipt follows the reviewed
source. Guarded local commit and integration handoff follow.
