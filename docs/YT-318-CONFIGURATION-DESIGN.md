# YT-318 — Revision-aware typed configuration evaluation

**Status:** Design evaluation, independent review passed. Implementation
admission remains blocked by insufficient reusable demand for both sub-slices.

**Evaluated source:** `ee70a92560e338e7380b5b8915d19ed9f4ec9c8d` on
`parallel/application-services`.

**Scope:** [YT-318 backlog item](BACKLOG.md#queued-optional-application-capabilities),
following the YT-315 Health gate.

## Summary

The existing native configuration loader already performs bounded source
selection, precedence, key/type checks and typed deserialization. Applications
perform business validation and construct consumers explicitly. Several
consumers need that same ordering at startup. Their implementations differ in
required context, output type and error policy, and their remaining common
sequencing is expressible with ordinary Rust functions and `Result`.

The CLI signing rotation command is a concrete revision-sensitive configuration
edit with preview, confirmation, protected snapshot checks and replacement.
The local secret snapshot reload example demonstrates ordered adoption without
source revision checks. Versioned domain editing demonstrates comparable
conflict handling under an application-owned store. These support evaluating
the semantics of a future revision-aware editing contract, but only one
inspected workflow currently edits configuration through a confirmed plan.

Evaluate the two sub-slices independently. At this source identity, retain
explicit typed validation and application-owned edits. Repeated startup
sequencing alone is insufficient evidence of a useful shared validation hook.
Revision-aware mutation has a concrete consumer but insufficient independent
reuse evidence. Both require demonstrated reusable demand and independent
review before first-stage implementation. Candidate semantics below are
design options, with public API and implementation admission still open.

## Existing contract and consumer evidence

The [configuration guide](CONFIGURATION.md) documents the distributed
Experimental SDK rc.9 startup contract. In the evaluated checkout,
`yetlet::config::Loader` uses `DeserializeOwned` and returns
`Result<T, config::Error>`. `load` snapshots OS variables and
`load_with_env` accepts an explicit environment snapshot while reading selected
files. Base TOML or app defaults declare keys/kinds, the selected finite
profile overlays them, the explicitly enabled Development-only secret file
applies next, and prefixed OS overrides apply last. Production is the default
profile. Missing selected files and malformed, unknown or incompatible inputs
fail closed. `Error::Settings` means typed deserialization failed. Loader
errors omit names, values, paths and upstream error chains. No mutation API or
automatic business-validation hook is present.
[Loader implementation](../crates/yetlet/src/config/mod.rs).

The separate optional `secret-provider` feature resolves explicit
`SecretBinding` selectors into protected fields after ordinary loading.
The injected provider is the sole final source for bound fields. Absent,
unavailable or denied secrets have distinct loader errors and no fallback.
An empty secret remains a valid loaded value subject to application
validation. A failed resolution returns no partially bound settings, and
separate lookups can observe different external versions.
[Binding implementation](../crates/yetlet/src/config/secrets.rs),
[secret binding guide](SETTINGS-SECRET-PROVIDER.md).

### Typed validation at existing call sites

| Consumer | Current operation, error and output | Source |
| --- | --- | --- |
| Production Starter | Selects an absolute configuration root and explicit Development dotenv input, maps Loader errors to its fixed `ConfigError`, initializes a skipped application-owned root and calls `validate(&self) -> Result<(), ConfigError>`. Validation checks loopback/nonzero address, token format, service name and database path. Returns initialized `Settings` before logging or serving. | [config](../examples/production-starter/src/config.rs), [startup](../examples/production-starter/src/main.rs) |
| Admin Dashboard | Selects a root and optional explicit TOML Development-secret path, maps Loader errors to a fixed `io::Error`, initializes its root and validates before returning `Settings`. Checks compiled-feature availability, address, OIDC origin, selected session backend, database and frontend/deployment rules. Later startup may construct a provider, assets and other resources with their own failures. | [config](../examples/admin-dashboard/src/config.rs), [startup](../examples/admin-dashboard/src/main.rs) |
| Typed configuration example | Loads `Settings` and calls `validate(&self) -> Result<(), &'static str>`. Checks required nonempty protected token, public message, attempts, enabled flag and loopback address. The listener-free check path exits with a fixed success message. Actual listener/router construction follows validation. | [typed example](../crates/yetlet/examples/config/typed.rs) |
| CLI settings-enabled templates | `load() -> io::Result<Settings>` selects explicit roots and reads settings. Native and cloud entry points call `validate(false/true) -> io::Result<SocketAddr>`, deriving a nonzero validated address with different host allowance for service mode. They preserve the settings for application state. | [config template](../tools/yetlet-cli/templates/config/config.rs), [native](../tools/yetlet-cli/templates/config/main.rs), [cloud](../tools/yetlet-cli/templates/config/cloud.rs) |
| CLI project settings | Filters public CLI/TLS overrides, selects and checks sources, uses Loader to obtain a merged JSON value, projects CLI and TLS sections and applies cross-field constraints. Handles missing project settings with application defaults only under its specific rules. Maps Loader categories to fixed CLI hints and returns `(Settings, &'static str)` or `String` diagnostics. Validation needs the selected profile and CLI target. | [settings](../tools/yetlet-cli/src/settings.rs), `load_selected` and `loader_hint` |
| Rate limiting example | Loads typed settings and calls `build_rate_limit_policy(&self) -> Result<Option<RateLimitPolicy>, &'static str>`. Disabled settings skip domain-policy construction, while enabled settings pass limits to the existing policy constructor. The startup result is a narrow optional policy used to decide whether to install the limiter. | [native rate limit example](../crates/yetlet/examples/rate_limit/native.rs) |
| Explicit asynchronous secret binding example | Awaits `load_with_env_and_secrets` with a typed binding, then validates application address/enabled before constructing a delivery client with protected token and attempts. The loader returns `config::Error`, the application/client returns a fixed `&'static str` for domain failures, and the application step produces a Router. Client construction receives only selected narrow values and remains fallible. | [binding example](../crates/yetlet/examples/config/secret_provider.rs) |

The first two wrappers repeat load, root initialization, validate and return.
The root-selection and Development-secret selection policies differ. The
template validates with a service-mode argument, the CLI projects settings and
needs the selected profile, and rate limiting conditionally derives a policy.
The typed example has a two-line load/validate sequence. The asynchronous
example must complete secret binding before domain validation and keep client
construction separate from the validity of the configuration. These are actual
uses of typed validation and demonstrate the need to reject bad settings before
resources start. They do not establish a shared validator, common diagnostic
representation or validated-settings type that these callers need to exchange.
The [settings/options guide](SETTINGS-OPTIONS-LOGGING.md) already documents the
explicit sequencing, narrow options and validation in direct constructors.

### Candidate typed validation boundary

| Option | Evaluation against the current consumers |
| --- | --- |
| Explicit `load`, application function, and `?` | Preferred currently. A function can accept context, initialize or consume settings, borrow settings for validation, return derived options, and map safe errors at its own boundary. `Result::and_then` is available when a common error type suffices. |
| Additive, explicitly supplied typed callback | Smallest extraction to consider if concrete consumers need the same enforced load/validate boundary or meaningful shared failure handling. A one-shot callback accepting fresh owned settings and returning an application-selected output/error could accommodate initialized settings, addresses or narrow options and capture context. A borrowing validator with only unit output would leave several documented projections outside the helper. |
| Mandatory settings trait, derive, field-rule language or validated wrapper | No demand identified for such a common schema, validation marker or multi-error protocol. A shared wrapper would still need explicit application-specific constructors and could create an unwarranted impression that direct callers or future mutations were validated. |

Any future optional validation callback should run once after the complete
selected load succeeds and make its output available only on callback success.
Keep application policy, initialization of skipped fields and validation of
derived options with the application. The callback is explicit and can be used
on already loaded values after asynchronous secret binding. Consider a
synchronous first-stage signature only, with no added async runtime or special
secret-provider dependency. Existing direct constructors continue to validate
their own invariants, and validation alone implies neither IO availability nor
successful resource acquisition.

Preserve loader failure categories separately from domain validation errors.
Consumers may continue to map both phases to a single fixed public error by
explicit choice, or keep the distinction. If a common helper needs an error
type, preserve the caller's typed validation error for the trusted caller while
using safe redacted framework formatting/projection. Do not automatically
derive diagnostic Debug, Display or source-chain forwarding over arbitrary
application errors or settings. Exact type, ownership shape and diagnostic
projection require concrete callers. Avoid extending the existing fixed
`config::Error` with generic application payloads or changing its exhaustive
matches.

**Recommendation:** defer this sub-slice. Reopen when at least two independent
concrete consumers identify repeated behavior beyond the existing short
sequencing, such as a shared checked-construction boundary or typed error
adaptation they need to reuse. Show before/after call sites preserving their
outputs and errors, including context initialization. Template repetition from
the same generator is useful coverage of compatibility, with limited evidence
of independent demand. A new method that merely replaces two readable lines
with another spelling has limited benefit.

If demonstrated demand and independent review admit an additive first stage,
limit it to the smallest explicit native typed callback/composition seam
within `config`, with focused consumer adoption. Candidate acceptance:

- V01 — Ordinary load and explicit environment load retain existing precedence,
  defaults, validation of source inputs, types, errors and direct usage. A load
  failure returns the same typed category and never invokes the callback.
- V02 — At least two concrete consumers keep application-specific context,
  validation rules and output/error types, including a non-unit derived
  result where needed. A validation failure produces no successful output or
  listener/client construction through that flow.
- V03 — Ordinary loading and empty bindings perform zero provider requests.
  Existing async resolution keeps its precedence, closed failure, empty-value
  and no-partial-result behavior. Validation of protected fields runs after
  all bindings succeed, and retains domain/lookup error distinctions.
- V04 — Synthetic protected inputs and application errors stay out of
  framework Debug, Display and external diagnostics. Existing callers compile,
  and native `config` remains optional with unchanged Core and Browser graphs.

## Revision-aware editing evidence

| Consumer | Actual consistency and edit behavior | Source |
| --- | --- | --- |
| CLI local signing key rotation | Opens base and selected-profile snapshots, loads/validates the signing projection and checks both snapshots. Rotation rejects masking signing overrides, checks destination, validates key/material selection and shows the provider, key, old/new version, profile and material plan. Approval is interactive or explicit `--yes`. Rechecks snapshots, acquires exclusive directory rotation lock, rechecks snapshot/destination, prepares material and a narrow annotated TOML edit, then publishes the immutable private version and activates via selected-profile replacement. Snapshot checks use file identity and bytes on Linux/Windows. The command reports uncertain activation/durability and retains the new version on activation failure. Source tests cover stale replacement, lock exclusion and failed staging. | [command](../tools/yetlet-cli/src/key.rs), [Linux snapshot](../tools/yetlet-cli/src/platform/fs/key_linux.rs), [Windows snapshot](../tools/yetlet-cli/src/platform/fs/key_windows.rs), [signing operator contract](SECRET-PROVIDERS.md#local-policy-lifecycle-and-operator-cli) |
| Local secret reload | Application example takes a single reload mutex before load, checks a required token, selects the complete protected map and calls `SettingsSecrets::replace`. Tests exercise failed validation and competing reloads. Replacement swaps the entire in-process map under its write lock, including removing omitted names. Lookup sees a complete old or new map, and copied credentials survive adoption. The executable loads once at startup. The serialized read-and-publish entry orders local reloads, while source freshness, rollback detection and distributed adoption require separate contracts. | [example](../crates/yetlet/examples/config/secrets_state.rs), [provider](../crates/yetlet/src/secrets/mod.rs), [reload contract](SECRET-PROVIDERS.md#minimal-local-reload-contract) |
| REST book edit | Validates domain fields, locates the book under the store mutex, rejects mismatched expected version, checks version increment for overflow and updates fields and version in the same critical section. Tests exercise stale preservation followed by a successful update. The version is a book-scoped optimistic concurrency token. | [REST example](../examples/rest-api/src/lib.rs), `update_book` |
| Board triage draft | A domain UI maintains saved and edited item values, local errors and distinct saved, rejected, access, conflict and unconfirmed feedback. It prevents blind retry when the result needs readback and a fresh workspace. This provides an example of draft ownership and ambiguous outcomes for a domain editor. | [board triage](../examples/board-triage/src/lib.rs), `Draft` and `SaveFeedback` |

Signing demonstrates a viable operator preview bound to specific intent.
For generated test material the preview describes the intended operation,
with generation after confirmation. An imported replacement is inspected
before the plan. Material and activation have separate effect boundaries.
Safe filesystem checks, exact snapshot bytes and cooperatively held locks are
part of the CLI's protected-directory contract. They do not provide a general
transaction across independently modified files or outside writers. The
profile replacement may fail after material publication, and a post-replacement
durability or anchor check may fail after the rename. Preserve that uncertain
outcome and the CLI's existing version and ownership policy.

The local reload example needs ordered replacement of selected secrets, with
no user draft/preview or stale plan. An in-process counter on `replace` would
describe adoption order and could not establish the freshness of source input.
The book and board examples handle domain revisions and editable fields under
their own stores and authority. They demonstrate useful semantic analogies
without supplying a second configuration editor. The search of Rust Loader
call sites and these representative versioned workflows identified one concrete
configuration edit-and-confirm implementation. This is bounded source
inspection rather than proof that every possible application lacks such a need.

### Candidate revision and snapshot semantics

Decide the target scope before defining a token. A revision must identify the
application-owned configuration object, its environment/profile, owning store
or instance and generation namespace. Include tenant/resource scope when
applicable. A revision belongs to one consistent snapshot of the relevant
state. It must be scoped to the authority that supplies and compares it.
A token can be opaque, with equality sufficient for conditional apply.
The app must select the required freshness guarantees.

| Candidate identity | Appropriate guarantee and limitation |
| --- | --- |
| Store-issued generation/version | Conditional comparison with a current version under the same authoritative transaction. Include namespace/epoch, prevent wrap/reuse, and advance on every accepted revision when intervening edits must be detected. A recreated store, restart or restored backup needs an explicit identity policy. A local counter only orders its own adoption. |
| Protected source identity plus exact bytes | Can reject changed inspected sources under the CLI's protected cooperative write contract. Include the relevant selected profile, base/defaults and any determinants of the planned effect. Equal bytes/file identity may fail to detect an intervening edit restored to the same bytes. |
| Canonical semantic equality of a selected projection | Useful for human change comparison, including stable ordering and meaningful no-op reporting. It cannot establish unchanged source identity or detect masked edits, ABA (change then revert), other dependencies or concurrent writes. |

A snapshot of effective typed settings, the writable configuration source and
the currently adopted service state can have different revision identities.
For example an environment override can mask a saved profile edit, a secret
provider can rotate after a file parse, and existing clients can retain copied
credentials. Define which authority can supply a coherent revision for the
planned change and reject an apply whose prerequisites cannot be established.
For multiple sources, bind the relevant determinant set to the plan and
require the app to coordinate them or restrict the operation to a scope with
one authoritative compare/write boundary. A snapshot of ambient environment
and files or multiple secret lookups is not inherently transactional. Revision
tokens must not expose raw bytes, protected names or unkeyed digests of
secret-bearing material. Avoid timestamps, public hashes of secrets and
unqualified counters as freshness evidence.

### Candidate Draft / Preview / Apply

These are conceptual operation stages, with exact types and signatures
unselected. Application-owned code defines editable typed intent,
authorization, validation and storage.

1. **Draft.** Open an authorized base snapshot and capture its scoped revision.
   Carry only explicitly editable typed intent (including the meaning of
   removal, defaulting, or unchanged fields). Validate its shape and bounds.
   Keep the base revision immutable through subsequent edits. An edited draft
   invalidates any earlier preview/approval.
2. **Preview.** Derive proposed values against that exact base, run applicable
   application validation and produce a deterministic, bounded, redacted
   change projection. Report intended effects and required prerequisites,
   including restart/adoption if relevant. The preview has no mutating effects:
   no store writes, key generation, credential rotation, client replacement,
   listener or worker start. A preview may use authorized reads and pure
   checks. Label facts that cannot be assessed until apply. Bind approval to
   the target, base revision and exact typed intent/plan, including any
   explicitly described material-generation step. The application owns
   approval lifetime, storage and confirmation.
3. **Apply.** Authenticate and reauthorize the current caller and target
   under current policy. Confirm the approved scope, intent and revision,
   re-read the authoritative state, revalidate the proposal and its relevant
   prerequisites, and perform the conditional compare/write atomically under
   the application's transaction or verified serialization boundary. Any
   authorization or validation whose inputs can change before commit needs
   fencing at the appropriate commit boundary. A preliminary revision check
   is useful for early failure, but a later ordinary write after releasing a
   lock introduces a race. Reject stale plans, even if a field-level diff
   appears non-overlapping. A changed base requires a fresh draft/preview and
   approval under the applicable policy. If the application cannot establish
   the required commit boundary, it must reject that apply. A preview or
   revision is never proof of current authorization.
4. **Result and adoption.** Return a committed revision only on confirmed
   completion under the store's stated guarantees. Distinguish successful
   persistence, subsequent resource adoption and readiness. If an
   acknowledgment is lost or a multi-effect operation completes partially,
   report the actual known effect state and uncertain outcome. Use authorized
   readback and application-owned recovery/idempotency policy before retry.
   Never automatically repeat a possibly committed or material-creating
   operation. Failed adoption may require a separate corrective action with
   its own revision and authority.

A first candidate should protect one application-owned configuration object
and its authoritative version. Distributed multi-source consistency, atomic
resource reconfiguration and general file/database transactions require
independent application guarantees. Keep the CLI's material publication and
settings activation distinct. Its operator confirmation is specific to that
command's selected operation. A generic configuration editor would still
require its own fresh authorization and commit check.

### Comparison and error semantics

The comparison projection should be a small allowlist of stable field
identifiers and typed, authorized public values or safe classifications.
Choose canonical comparison per field (type-aware equality, stable field
order, deliberate list ordering, explicit presence/default/removal behavior).
Show declared source change separately from effective change where the
application can establish both. No-op policy and whether accepted equal edits
advance the revision belong to the store. A semantic no-op must still satisfy
the applicable authorization and revision checks.

Never compare or export the full settings through arbitrary serialization,
Debug, TOML text or reflection. Exclude secret values, protected paths,
provider lookup names, private key material, tokens and unredacted backend
diagnostics. Treat even secret presence/change and field identifiers as
potentially sensitive. Permit a separately approved fixed classification such
as a credential update requested only when the authorized workflow needs it.
Avoid rendering secret lengths, digests or equality oracles. A safe display
projection cannot substitute for an authoritative freshness check. Limit
field counts, sizes and value types, and safely encode authorized public text
for its destination. Keep application-owned private draft material protected
and scoped through failure, cancellation and completion.

Keep bounded, typed failure distinctions in any candidate protocol. Names
below describe semantics and do not select Rust variants or HTTP status codes.

| Outcome | Interpretation |
| --- | --- |
| Load / resolution failure | Preserve existing safe source, deserialization and provider categories for trusted composition. |
| Invalid draft / domain validation | No admitted write. Expose only application-reviewed field codes or fixed messages, without raw input or error chains. |
| Missing / unauthorized target or operation | Current authority denies access or apply. External projection must avoid disclosing target existence, revision or details to callers without access. |
| Revision/scope conflict | No candidate commit under the compare/write contract. Fetch an authorized current snapshot and form a new plan, without advancing the old draft's base silently. |
| Unavailable / definite pre-commit failure | Store or prerequisite failed before commit, with no accepted candidate effect established. A retry requires current validation, authority and revision. |
| Committed | Authoritative write succeeded with its resulting revision. Distinguish unchanged with explicit application no-op policy and distinguish service adoption. |
| Partial / unknown | Some effects may have occurred or confirmation is unavailable. Retain known effect information in an authorized safe projection and reconcile through readback or an application-owned operation identity before further mutation. |

Validation, conflict and failure need distinct recovery paths. An internal
typed error can carry application context within a trusted boundary. Debug,
Display, external projection and telemetry must use finite, sanitized
categories and deliberately selected public facts. The framework cannot infer
the safety of arbitrary caller-supplied errors, identifiers or values.

### Conditional revision first stage

**Recommendation:** defer this sub-slice. Preserve the existing signing
workflow and application reload gate. Reopen with another independent real
configuration edit consumer or equivalent demonstrated shared need that
identifies duplicated, reusable revision/intent/change-projection behavior.
Confirm that both consumers need compatible scope, freshness, approval,
conflict and uncertainty semantics and can provide an authoritative
conditional write. Extracting CLI-specific path checks, signing material
publication or a domain's SQL/version policy as general configuration behavior
would expand the module without demonstrated benefit.

If admitted after demand and independent review, begin with a minimal
transport-independent native typed helper for scoped revision, immutable
approved intent and safe change comparison. Preserve application-owned
conditional compare/write and authorization. Use explicit calls and existing
Loader input contracts, with concrete API and exact projection rules derived
from the identified consumers. Candidate acceptance:

- R01 — Two concrete reuse cases supply an application-owned authoritative
  snapshot/revision and typed intent. A scoped revision from another target,
  profile, store or generation namespace cannot apply. The selected revision
  scheme explicitly handles restart, recreation, rollback, ABA and exhaustion
  within its claimed guarantees.
- R02 — Preview is deterministic for the same authorized base and intent and
  has no writes or resource effects. Approval is bound to the exact intent
  and base revision. Editing intent or prerequisites invalidates approval.
  Canonical allowlisted comparisons cover no-op, ordering, removal and masked
  changes where supported. Synthetic protected values and raw error payloads
  never appear in projected changes, errors, Debug or serialization.
- R03 — Apply revalidates current intent, prerequisites and authorization.
  Stale revisions and revoked authority are rejected before mutation under
  the app's commit policy. Competing writers from the same base cannot both
  commit a revisioned edit. A test forces a change after preliminary checking
  and before commit to prove the atomic comparison boundary.
- R04 — Confirmed commit returns the new authoritative revision. Definite
  rejection, partial effects, lost acknowledgment and failed adoption
  produce distinct results; recovery uses authorized readback and avoids
  blind retry. Signing-specific material retention and local secret replacement
  remain governed by their existing contracts.
- R05 — Existing load, binding and replacement call sites retain their
  behavior and existing errors. The selected native helper adds no mandatory
  store, transport, provider or Browser dependency. Focused consumer tests
  prove the claimed scope, including native platform-specific checks only
  where affected filesystem or OS behavior requires them.

## Ownership, compatibility and feature isolation

Use the existing optional native `yetlet::config` module if evidence admits a
small additive helper. [ADR 0005](adr/0005-opt-in-capability-modules.md) preserves
explicit opt-in and application-owned resource/action policy.
[ADR 0006](adr/0006-handler-first-mvc-optional.md) favors ordinary functions and
native composition. [ADR 0011](adr/0011-application-startup-api.md) retains
explicit startup control. [ADR 0014](adr/0014-layered-host-resource-lifecycle.md)
selects the existing `yetlet` and `yetlet-browser` cohort with std-only built-in
Core and optional capability features. Current `config` and `secrets` are
independently optional and native-gated. `secret-provider` enables both.
[Feature manifest](../crates/yetlet/Cargo.toml),
[module gates](../crates/yetlet/src/lib.rs),
[Browser manifest](../crates/yetlet-browser/Cargo.toml).

Applications own the settings schema, sources, root selection, business
validation, permitted targets/fields, policy and identity, approval, revision
authority, transaction boundaries, persistence, concurrency across writers,
resource adoption and operational recovery. Existing application-selected
Host/ResourceGroup lifecycle owns any explicit resource acquisition, readiness
and completion. No automatic file writing, watcher, hot reload, storage
registry, transactions, config HTTP endpoints or live Host reconfiguration
is selected. Retain direct typed provider and native Axum/Tower composition.
Preserve all existing Loader source/precedence/error rules and
`SecretProvider::get`, `SecretBinding` and `SettingsSecrets::replace` semantics.
The application owns any separate authorized public projection for an admin UI.
No server settings, drafts containing protected inputs, secret handles,
unrestricted configuration access or revision authority become Browser/Wasm,
hydration or default SSR state. Optional validation/mutation must introduce
no mandatory Web, View, Auth, Session, Logging or provider dependency.

## Implementation admission and open decisions

| Gate | Current disposition |
| --- | --- |
| Typed validation reusable demand | Insufficient. Multiple concrete callers establish explicit validation needs. Their remaining common sequencing is small and differing contexts, outputs and error handling need app-specific functions. |
| Revision-aware editing reusable demand | Insufficient. CLI signing is a substantial concrete edit/preview/confirmation/replacement operation. The local secret reload and analogous domain edits have distinct boundaries and no shared configuration editing contract has been identified. |
| Independent design review | Passed for this evaluated source and document. The reviewer independently confirmed both insufficient-demand conclusions. |
| First-stage implementation | Both sub-slices remain blocked by insufficient demonstrated reusable demand. The owner's conditional first-stage authorization already covers the case where both gates pass. |

Open decisions depend on identified consumer requirements. For validation,
establish which repeated behavior is removed, the exact callback ownership,
output/error shape and redacted error projection. For mutation, determine
revision scope, authoritative store and transactional guarantees, approval
binding, comparison field allowlist, no-op policy and uncertainty recovery
with the actual consumers. Reassess each sub-slice independently as evidence
arrives. The next queued capability evaluation is YT-319 (OIDC), subject to
its own gates. YT-318 runtime behavior, cross-platform qualification, SDK
publication and production readiness are outside this source evaluation.

## Independent review and verification receipt

The independent reviewer accepted the design evaluation with zero issues and
zero required followups. The reviewed source document had SHA-256
`05aa3664927ac8ca814b4ac53f9b207bc376992d5f33c69aec602cf07f640a92`
on the evaluated source revision above. The review verified current consumer
source and independently confirmed insufficient reusable demand for the typed
validation convenience and the revision-aware editing contract. The status
and this receipt follow review; the semantic design is unchanged.

On Linux x86_64 with Cargo 1.99.0, `cargo xtask check docs` passed (29 required
documents and 319 backlog items). `git diff --check` and scoped UTF-8,
whitespace, EOF, Markdown fence and relative-link checks passed. No runtime
behavior changed or was exercised.

## Subsequent application case evaluation

The owner subsequently selected two independent working application cases.
See [the application case reassessment](YT-317-318-APPLICATION-CASES.md) for
revisioned issue intake and checkout configuration, typed validation,
preview/apply comparison, conflict and audit evidence, and the resulting
extraction admission assessment. This historical review retains its original
source and design-only scope.

The later [concrete scoped revision and typed intent/preview API design](YT-318-SCOPED-REVISION-API-DESIGN.md)
records the first-stage admission and subsequent checkout implementation.
The original decision on generic startup validation and the prior source-bound
evaluation remain historical evidence.
