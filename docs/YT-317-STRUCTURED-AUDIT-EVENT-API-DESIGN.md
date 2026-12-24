# YT-317 — Structured audit event API

**Source baseline:** `e3aa4d2ff51bb9c8e13ad1b20f10a28bbf92f8b9` on
`parallel/application-services`. **Status:** concrete first-stage design,
independent design review passed, implementation, verification
and independent implementation review complete. The maintainer authorizes implementation
and adoption by both existing applications following design acceptance.

Independent design review passed on the baseline source at document SHA-256
`9442b7669d32fcc67b66fe340f712b50e02c44bd6716e88217bade7d1ce4bb37`,
with zero issues and zero required followups. The reviewer admitted the exact
first-stage structured event API and both application adoptions. This status
and receipt follow review without changing the selected contract.

The first-stage design and receipt below describe the original native-only
implementation. The [target scope continuation](#target-scope-continuation-native-and-wasm)
records the subsequent owner-selected native and Wasm contract.

## Evidence and selected scope

The [original Audit evaluation](YT-317-AUDIT-DESIGN.md) and the
[independent application cases](YT-317-318-APPLICATION-CASES.md) established
actual same-transaction audit history in two separate application domains.
Both now use the [YT-318 revision helper](YT-318-SCOPED-REVISION-API-DESIGN.md)
to identify a committed configuration revision.

| Consumer | Repeated event semantics | Application-owned differences |
| --- | --- | --- |
| [Issue Tracker intake configuration](../examples/production-starter/src/intake_configuration.rs) | Local operator actor, fixed action, configuration target, committed outcome, scoped revision correlation and SQLite recording time. The write path inserts these fields and the readback path validates them against app-selected expectations. | Colon-delimited correlation, typed before/after intake policy, `occurred_at` JSON field, existing issue database and transaction. |
| [Modular Shop checkout configuration](../examples/modular-shop/src/checkout_configuration.rs) | The same metadata structure, fixed application vocabulary, committed outcome, scoped revision correlation and SQLite recording time. Required history accompanies the mutation. | Slash-delimited correlation, prior/new checkout limits and changed-field JSON projection, `recorded_at` JSON field, shop-owned database and transaction. |

Both duplicate the association of safe event metadata with their domain
payload, the finite outcome code and the stored metadata comparison. They
require a common structural envelope and explicit projection, with distinct
actor/action/target vocabulary, typed payloads and persistence. The evidence
is from controlled working repository consumers; no external adoption is
inferred. A small event value can remove this overlap without owning
transaction execution or forcing app-specific event serialization.

The original first stage selected `yetlet::audit` behind an independent optional native `audit` feature
with an empty dependency list. It uses only the standard library and has no
dependency on Config, Logging, Auth, Session, Web, View or any storage library.
The event is a caller-owned value. It does not provide a sink, callback registry,
event capture, dispatcher, worker, retry, external acknowledgment, IDs or
clock. Default Core, Browser, Config/Secrets and diagnostic logging remain
independent. The SDK package cohort and versions remain unchanged.

## Concrete public API

The first-stage metadata consists of non-secret application-controlled codes
for actor, action and target, a finite disposition, optional correlation and a
store/app-selected recording time in signed Unix seconds. Actor describes a
trusted application-selected actor reference or authority classification. The
current cases use the `local_operator` authority class; the struct neither
establishes identity nor grants an operation permission. Application-defined
namespaces, verified identity mapping and target-disclosure policy remain with
the producer. The action and target codes identify the selected operation and
resource scope. Correlation is an optional chosen bounded opaque reference,
not an actor identity, credential or global ordering guarantee. The caller
selects the clock and records the meaning of its timestamp.

```rust
// Reviewed signatures in yetlet::audit (native feature audit)
pub enum AuditOutcome {
    Committed,
    Rejected,
    Failed,
    Unknown,
}

impl AuditOutcome {
    pub const fn as_str(self) -> &'static str;
    pub fn parse(value: &str) -> Result<Self, AuditError>;
}

pub enum AuditError {
    InvalidActor,
    InvalidAction,
    InvalidTarget,
    InvalidCorrelation,
    InvalidOutcome,
}

pub struct AuditFields<'a> {
    pub actor: &'a str,
    pub action: &'a str,
    pub target: &'a str,
    pub outcome: AuditOutcome,
    pub correlation: Option<&'a str>,
    pub recorded_at_unix_seconds: i64,
}

pub struct AuditEvent<P> { /* owned, private fields and payload */ }

impl<P> AuditEvent<P> {
    pub fn new(fields: AuditFields<'_>, payload: P) -> Result<Self, AuditError>;
    pub fn fields(&self) -> AuditFields<'_>;
    pub fn payload(&self) -> &P;
}
```

### Structural validation and privacy

- `AuditFields` is a borrowed construction input/metadata view, with
  `Clone`, `Copy`, exact `Eq`/`PartialEq` and fixed redacted `Debug`. Struct
  construction of `AuditFields` alone validates nothing. `AuditEvent::new`
  validates metadata and owns bounded copies of the strings and payload.
  `fields()` returns a borrowed view of the validated fields; modifying a
  copied view does not alter its event.
- Actor/action/target codes require 1–64 ASCII bytes from alphanumerics,
  underscore, hyphen and period. Correlation may be absent, or 1–128 ASCII
  bytes from that set plus colon and slash to preserve the two legacy
  correlation encodings. Empty, oversized, whitespace, control and non-ASCII
  values fail with the corresponding finite, input-free error. No trimming,
  normalization, guessing or formatting of invalid input occurs. Check field
  lengths and characters before allocating owned copies. `AuditError` has
  fixed safe `Display`/`Debug`, is comparable/copyable, and retains no source
  or input data.
- `AuditOutcome` has exact `committed`, `rejected`, `failed`, `unknown` codes.
  `Committed` describes a confirmed application effect; `Rejected` a definite
  refusal without that effect; `Failed` a definite failed outcome; `Unknown`
  an outcome the app cannot establish. These distinguish the selected
  historical YT-118 disposition semantics without conflating acceptance or a
  diagnostic response with commit. `parse` rejects other text instead of
  converting it to `Unknown`. The two adopters record only committed effects.
  An event in an uncommitted transaction is a candidate record whose effect
  designation is meaningful only if the transaction commits. Attempt-only or
  multi-phase capture, decision policy and required events remain app-owned;
  the API does not certify any declared disposition.
- These checks constrain shape and size only. They cannot determine whether
  a structurally valid value is a secret or safe to disclose. Producers choose
  minimal allowlisted codes and payloads. Never use raw credentials, sessions,
  unverified identity claims, arbitrary URLs/headers/bodies, secret provider
  names, protected paths, or raw errors as metadata or correlation. The
  app owns a protected, durable event schema and safe readback projection.
- `AuditEvent<P>` owns any explicitly typed app payload (`()` when no payload
  is needed), with borrowed payload access and fixed redacted `Debug` independent
  of `P`. Neither fields nor event automatically implement serialization or
  formatting that dumps metadata/payload. The caller selects the projection
  for output, handles sensitive content and chooses stable values when binding
  an event. No arbitrary attributes, reflection, redaction engine or
  serialization format is selected. The signed timestamp is stored as a
  caller-supplied integer without claiming accuracy, sign restriction, clock
  trust, ordering or freshness.

## Application adoption and transaction semantics

Each adopter defines its own typed transition payload and fixed metadata
constructor returning `AuditEvent`. A trusted local operator invokes the
existing policy apply operation. After checking revision and writing the
conditional domain change inside the existing Immediate transaction, the app
samples the existing SQLite wall-clock source (`SELECT unixepoch()`),
constructs the committed-effect candidate event with its app-generated scoped
revision correlation, and inserts the event's explicit metadata and typed
payload into its original history table, including the app-selected sampled
timestamp. The original database default timestamp column remains unchanged;
sampling just before append uses the same database time source. Construction
or append failure aborts the mutation through the original transaction error
path. The app owns commit and unknown-result handling. The SDK event value
itself provides no acknowledgment and is never an independent side effect.

For history readback, reconstruct the expected `AuditEvent` from the app's
fixed trusted codes, existing scoped revision, stored typed domain payload and
stored timestamp. Parse the persisted outcome and compare the complete borrowed
stored metadata to the expected event fields (exact equality) before emitting
the app-selected JSON projection. A malformed or mismatched row returns the
existing safe storage error. This preserves the app allowlist and validates
correlation against the app's authoritative stored revision rather than
treating structurally valid arbitrary metadata as trusted. The two JSON
projections remain distinct: Starter before/after values and `occurred_at`,
Shop changed fields and `recorded_at`. Their string labels/correlation,
timestamp units, table schema, migration versions, retention/readback limit,
no-op/stale behavior and historical rows remain compatible. No history is
recorded for invalid/stale/no-op applies under their current effect-only
history policy.

The app-only `intake-configuration` and `checkout-configuration` features
select `yetlet/audit`; default examples retain their previous feature and
schema behavior. Neither SDK Config nor Audit depends on the other.
Existing scoped revision checks, authorization, persistence, domain
constraints, rollback and idempotent checkout remain application-owned.
No new network route, authority, store, migration or query surface is needed.

## Why replaceable sink remains deferred

Both cases depend on local durable history and the business mutation sharing
one transaction. An independent destination call may succeed even if the
mutation rolls back, or fail/lose acknowledgment after the mutation commits.
Changing to an external sink would require an application-selected transactional
admission/outbox, delivery acknowledgment and unknown-result reconciliation
contract. The current JSON readback only observes committed history. There is
no demonstrated shared alternate destination requiring that complexity; a
generic sink abstraction would absorb decisions owned by these applications.
This first stage selects only the structured value and its safe fixed contract.

## First-stage acceptance (native baseline)

| ID | Verification |
| --- | --- |
| AE01 | SDK public tests exercise successful metadata and bound typed payload, absent correlation, exact length boundaries and valid code/correlation characters, invalid/oversized/control/non-ASCII fields, canonical outcome parsing/unknown distinction, exact field comparison and redacted wrapper Debug/errors with synthetic private values. No auto serialization or payload trait bound. |
| AE02 | Both real application write paths construct the shared event before their original SQL append inside the transaction, use the event metadata/payload for persistence and preserve the original result/acknowledgment and rollback. Both readback paths construct the expected event, validate stored metadata equality and project existing wire fields explicitly. Existing audit/rollback/stale/no-op/cross-store/redaction, schema upgrade and domain behavior tests remain valid. Focused adoption assertions verify row metadata and timestamp match the readback and retained correlation formatting. |
| AE03 | SDK `audit` is default-off, dependency-free and native-only. Capture locked baseline/post normal/feature graphs for Core, isolated Config/Secrets and Logging, Browser minimum/default Wasm. Verify explicit audit-only native and Wasm builds, Core/Browser minimal/default builds and no SDK dependency/lock changes. App feature graphs select Audit only with the configuration case. |
| AE04 | Run locked audit tests/rustdoc and strict scoped Clippy, both app default and all-feature tests and strict Clippy/format, docs/sample checks. Record actual results and limits. Keep loader, revision, secrets, logging, Browser and CSP behavior untouched; source-only API remains unpublished. |
| AE05 | Independent design review before implementation and independent implementation/adoption review after verification. Stage intended files, strict/builtin Commit Guard, commit locally, update integration handoff. ROADMAP/BACKLOG/CAPABILITIES ownership remains with integration. |

## Implementation and acceptance checkpoint

The SDK implements the reviewed value API in
[`yetlet::audit`](../crates/yetlet/src/audit/mod.rs); the
[source-only guide](../crates/yetlet/guides/audit.md) illustrates explicit
construction and application ownership. Both case features select it, using
distinct app-defined transition types. The original history and configuration
SQL migrations and both lockfiles are unchanged. The readback path compares
stored metadata to each application's expected event before serializing its
explicit projection. The tests verify the persisted metadata and timestamp
match the JSON readback; both legacy row fixtures retain the pre-extraction
format with a known timestamp, then a new committed event is appended at the
next revision. Existing failure, rollback, authorization, conflict, stale,
no-op and business-route tests remain part of the suites.

Linux x86_64, Cargo 1.99.0, native SDK and bundled SQLite in both applications.
All commands below completed successfully on the implementation checkout.

| Verification | Result |
| --- | --- |
| Locked SDK audit-only public test target | PASS, 6 tests |
| Audit rustdoc | PASS, 1 doctest |
| Locked Audit + Config + SecretProvider focused public targets | PASS, 42 tests (audit event, config loading, config public naming, config revision, secrets provider) |
| Starter default / all-feature all-target tests | PASS, 28 / 33 tests |
| Shop default / all-feature all-target tests | PASS, 13 / 25 tests |
| Strict Clippy | PASS, SDK audit-only library/test and both applications all-feature all-target |
| Locked native compile | PASS, Core, Audit only, Audit + Config + SecretProvider + Logging, minimum Browser |
| Locked Wasm compile | PASS, Core, explicit Audit selection, minimum Browser, default Browser |
| Dependency isolation | PASS, 14 pre/post locked normal/feature graphs byte-identical; native and Wasm explicit Audit normal graphs equal the corresponding baseline Core graphs; both app inverse feature graphs select Audit only with their configuration case |
| Scoped Cargo formatting, Git whitespace, docs and samples | PASS; 29 required documents, 319 backlog items and 17 sample entries |

The native app test suites ran serially with the existing HTTP and CLI
integration tests. No external sink, alternate transaction ownership,
publication, Windows runtime, actual browser/CSP enforcement, production
load qualification or restored-copy/distributed operation is established by
this checkpoint. Native and Wasm compilation verifies the selected targets.
The controlled reuse evidence admits the bounded structured value and both
adoptions at source scope, with replaceable sink delivery still deferred.
Independent implementation review passed with zero issues and zero required
followups. The reviewer verified the entire 16-file change set against the
reviewed source manifest SHA-256
`c92252f497ea867b9bad1260361d29742dce47397ec4b42f855a5118a913f945`,
confirmed AE01–AE04 and accepted implementation/adoption at the reviewed
source scope. Only this review status and receipt follow the verified
manifest. Guarded local commit and integration handoff follow separately.

## Target scope continuation (native and Wasm)

**Source baseline:** `678e46964c45ed1d97dcd7d04a93234aa1bce058`.
The owner selects the same structured event value API on native and Wasm
targets. Both original persistence-owning consumers are native, but the
shared value implementation uses only portable standard-library operations:
bounded strings, integer time supplied by the caller, exact comparison,
typed payload ownership and fixed formatting. The initial target gate
excluded Wasm despite those properties. The new module gate checks only
the existing explicit `audit` feature; the dependency list remains empty.

A Wasm application can construct and compare its own event values.
A client-declared actor, timestamp, correlation or outcome has only the
authority established by the receiving application. Metadata validity
does not prove identity, provenance or committed server effects. The owner
of the actual business transaction determines authoritative history and
persistence. The same explicit projection and privacy obligations apply
on both targets. Browser adapters and default Core still select their
existing independent feature sets. The two native adopter paths, public
types, field limits, error semantics, SQL and delivery policy are retained.

Acceptance requires compiling the public SDK audit tests for
`wasm32-unknown-unknown` so the target must resolve and use the actual
module, native public tests and rustdoc, focused Wasm execution of the
portable event contract, matching locked dependency graphs and explicit
Wasm Browser composition. Review, strict/builtin Commit Guard and local
commit follow verification. This source-only continuation does not change
SDK package versions or the published reader edition.

### Target scope verification

Linux x86_64 with Cargo 1.99.0 and Node 24.22.1. Removing the native-only
gate from the existing public test target first reproduced the missing
`yetlet::audit` import on `wasm32-unknown-unknown`. Changing the library
gate resolved that failure.

| Verification | Result |
| --- | --- |
| Locked native audit-only test target / rustdoc | PASS, 6 tests / 1 doctest |
| Locked Wasm public test build | PASS, all six existing tests compiled and linked as a Wasm test executable |
| Wasm API execution | PASS, an independent Rust consumer linked the actual SDK rlib and ran in Node's WebAssembly runtime with zero host imports; tested metadata and payload, comparison, correlation, exact outcome parsing and redacted Debug |
| Native adopter integration tests | PASS, 3 Starter intake and 3 Shop checkout configuration tests |
| Native and Wasm audit-only strict Clippy | PASS, library and public test target |
| Locked compile checks | PASS, native Core, Wasm Core and minimum/default Browser; default Browser with explicit `yetlet/audit` also passed |
| Dependency isolation | PASS, 12 locked pre/post normal/feature graph pairs identical; Audit normal graphs equal native/Wasm Core; explicit Browser Audit normal graph equals default Browser; inverse feature graphs confirm minimum/default Browser omit Audit and explicit selection includes it |
| Scoped Rust formatting, Git whitespace, docs and samples | PASS, 29 required documents, 319 backlog items and 17 samples |

The original native-only compile failure and accepted results are retained
in the ignored verification record. The entire six-test Wasm executable
was built; the separate import-free runtime consumer executed focused
assertions. Actual browser execution and CSP, Windows runtime and SDK
publication are outside this target-only verification. The two adopter
persistence implementations and manifests, SDK manifests, and both lockfiles
remain unchanged. Independent implementation review passed with zero issues
and zero required followups. The reviewer verified all nine changed files
against manifest SHA-256
`c24d2966f2b81bc3ef6be0873cf42c69a08fdd4bbc0a19eb7ed8183c6d2b7681`
and independently re-executed the linked Wasm consumer successfully. This
review receipt follows the reviewed source. The guarded local commit and
integration handoff follow.
