# YT-317 — Audit event and replaceable sink evaluation

**Date:** 2026-12-23. **Source evaluated:** `e81f79c51c3c238bcf1a4ddcd6b30b0b951f3f49` (SDK development manifests `1.0.0-rc.9`).
**Decision scope:** Design evaluation. Reusable demand is insufficient in the
inspected consumers. Independent design review passed. Implementation
admission remains blocked by insufficient reusable demand.

[YT-317 in the backlog](BACKLOG.md#queued-optional-application-capabilities)
revisits the independently reviewed, research-only
[YT-118 study](https://github.com/bohewu/yetlet/blob/4ad0978f8a70b36c307f5e538aa1a3aa496a7403/docs/YT-118-AUDIT-STUDY.md)
after YT-315. YT-118 (study source `8c4ca0618b7c4f86a8400a32c0163bc45333d121`)
retained application-owned business history and security-event policy because
the inspected applications lacked common event projection and replaceable
sink demand. The following source comparison evaluates whether newer
application and observability capabilities have changed that conclusion.

## Current consumer evidence

| Consumer and source | Observed behavior and significance |
| --- | --- |
| [Lab Operations Board](../examples/lab-operations-board/src/database.rs), `Database::save`, `save_checked`, `apply_save`, and [history schema](../examples/lab-operations-board/migrations/0001.sql) | An Immediate SQLite transaction applies the create/update and appends item ID, project, version, server-local actor, fixed action, title/status snapshot and database insertion time. Successful commit persists both. History capacity (100,000 rows) and insert failure prevent commit. The latest-100 query is a display bound. The row's presence identifies a committed effect; an explicit outcome, request correlation and sink selection are absent. |
| [Board native handlers](../examples/lab-operations-board/src/lib.rs), `save` and `user`, [triage handler](../examples/lab-operations-board/src/triage.rs) and [Admin dashboard](../examples/admin-dashboard/src/main.rs), `application` | Native and triage paths enforce session, CSRF, project and write checks and share the same database save. Admin composition serves Board through its existing router. These paths represent one audit-history implementation lineage. [OIDC callback](../examples/lab-operations-board/src/oidc.rs) verifies and maps identity before rotating the session. Login, logout, rejected policy/CSRF and failed write paths have no corresponding business-history append. |
| [SQLite CRUD](../examples/sqlite-crud/src/lib.rs), `Database::{create,update,delete}`, `insert_audit` and [note audit schema](../examples/sqlite-crud/migrations/0001_init.sql) | Independent Immediate SQLite transactions append note ID, action, note version, title and Unix-seconds insertion time. Delete records the pre-deletion version. History persists atomically with the mutation. There is no verified actor field, explicit outcome, correlation or destination choice. |
| [Auth Notes](../examples/auth-notes/src/lib.rs), `NotesStore`, `login`, `logout`, note handlers | Application-owned identity verification, session rotation, owner checks and CSRF protect bounded process-local state. This consumer could motivate an explicit security-event producer in future. The current paths update state and return responses without appending audit events. |
| [Production Starter HTTP observer](../examples/production-starter/src/web.rs), `observe`, `admit`, [store](../examples/production-starter/src/store.rs) and [metrics](../examples/production-starter/src/observability.rs) | A generated RequestId, bounded method, HTTP status, elapsed time and finite worker results are diagnostics. The timeout response explicitly acknowledges that submitted writes may still complete. The SQL completion metric documents its limit as an operation result. These paths supply no authoritative domain-event acknowledgment or protected audit retention. |
| [Board request tracing](../examples/lab-operations-board/src/request_tracing.rs), `observe`, `WorkerTrace` | The optional diagnostic path captures request IDs, bounded method/status and worker start/completion. The observer distinguishes a constructed response from a dropped HTTP future. Worker results are classified `ok` or `error`; correlation is carried through a selected span, while the transactional history schema remains domain-specific. |
| [YT-283 revision audit consumer](../examples/external-consumers/yt283-revision-audit/src/lib.rs), `AuditRecord`, `RevisionAuditHost`, `prepare_tick`, `commit_published` | An independent domain-specific Host proves generation/revision, action, exact state transition and readback. RA1 preflights a 16-entry caller-local ledger. Tick mode prepares storage before publication and retains the latest 16 proofs. The ledger has local ordering and lifecycle obligations, with no persistent delivery sink, request correlation or verified human actor. Mapping it to a generic audit delivery interface would lose its exact transition proof. |
| [YT-284 public compatibility consumer](../examples/external-consumers/yt284-public-compat/src/lib.rs), `local_rc_custom_host` | A borrowed vector records three local values and survives the ordered close of a composition. This is caller-owned lifetime evidence. |
| [Management v1 provider](../crates/yetlet/src/management/v1/mod.rs) | Checked, authorized read-profile replies describe current observations, health, metrics, availability and freshness under provider-owned grants and clocks. A snapshot or aggregate observes current or sampled state. It establishes no event append or durability contract. |
| [Integrated observability sample](../examples/observability-sample/README.md), [Logging design](YT-313-LOGGING-DESIGN.md) and [Distributed Tracing design](YT-316-DISTRIBUTED-TRACING-DESIGN.md) | The checkout demonstrates diagnostic logging, metrics, health and scoped trace propagation. Logging can fan out to one-shot sinks under bounded, best-effort delivery. Tracing uses application-selected peers, spans and sampling. These capabilities address diagnostic delivery and correlation. No inspected audit producer requires these sinks to acknowledge transactional business history. |

Board and SQLite CRUD therefore share the useful requirement to record a
successful mutation atomically with its history. Their repeated implementation
is small, specific SQL and version handling. The rows have different target
scopes, action sets, actor availability, snapshot data and version semantics.
The Board's newer optional [commit-write authorization](../examples/lab-operations-board/src/database/write_authorization.rs)
checks a SQL-owned grant generation in the same Immediate transaction before
`apply_save`. Its authority update is a separate application operation. This
strengthens a particular write boundary while retaining the same business-history
projection. The optional diagnostics add request correlation outside history.
Neither supplies shared audit projection, redaction or durable sink replacement.

The overlap remains materially the same as YT-118. The added revision consumer
has a genuine audit requirement with different correctness semantics. The
additional compatibility, management and observability examples add evidence
of local lifetime ownership and diagnostic needs. Across these inspected
consumers there is still no demonstrated repeated event construction,
validation/redaction, correlation projection or sink-dispatch implementation
that a common audit service would remove. There is also no pair of independent
real applications that need to exchange one audit sink for another under a
common delivery contract. Existing source tests for rollback, history capacity,
conflict and revision evidence were inspected as source; their runtime results
were not obtained in this design evaluation.

## Candidate event semantics for comparison

The following semantic checklist carries forward the YT-118 evaluation and the
[Threat Model](THREAT-MODEL.md#13-logging-audit-metrics-and-privacy). It is a
candidate projection for future evidence, with exact types, field names, limits,
serialization and public API unselected.

| Fact | Candidate interpretation and application differences |
| --- | --- |
| Actor | Use a stable verified local reference plus a namespace, or explicitly classify anonymous, system or unknown identity. Board uses a server-local principal after the current session and project checks. Its OIDC subject mapping provides the local reference after verification. SQLite CRUD has no actor evidence. A submitted username is attempted identity only. A client-provided actor or trace ID supplies no authentication or authorization evidence. |
| Action | Select a finite application operation code and the event phase. Board uses create/update, SQLite CRUD also uses delete, and Auth Notes could distinguish sign-in, sign-out and denial. The revision ledger owns a distinct command vocabulary. Map the action at the authorized domain boundary. |
| Target | Select a minimal typed reference scoped to the application and, when relevant, tenant/project. Use authorized item/note identifiers and version only when their meaning and disclosure are appropriate. A creation attempt or rejected locator may lack a resolved target. Keep missing, unresolved and verified targets distinguishable and omit unauthorized target details. |
| Phase and outcome | An attempt, authorization decision and committed effect are distinct observations. Use bounded outcome/reason categories such as rejected, failed, committed and unknown, with only valid phase/outcome combinations. Persisted transaction history describes committed effects. A rejection record describes the decision; response status alone cannot determine either commit or audit acceptance. |
| Time and identity | Distinguish event occurrence time and recording time when applicable. Choose clock, precision and scope explicitly. A namespaced event identifier is necessary if delivery retries require deduplication. Business version, database row ID and timestamp each have local meaning. Distributed total order and exactly-once processing require their own proof. |
| Correlation | Select an optional, bounded, provenance-checked request or trace reference. The [RequestId provider](../crates/yetlet/src/request_id/mod.rs) supplies per-instance, process-local IDs; cross-restart or replica correlation requires an application namespace or a separately selected trusted scheme. A validated trace context from an approved boundary can link activity; sampling may omit its diagnostic span. Emit required audit with a missing correlation classification when no trusted value exists. |
| Optional policy and reason | Include policy version, decision provenance or a bounded operator reason only when actually supplied by the authoritative application and necessary for the audit purpose. The Board's grant generation has local write-authority meaning. Missing policy provenance must remain explicit. |

The application selects which attempts, rejections, committed changes or other
facts require audit evidence and where they are authoritative. A denial trail
may be necessary even when the rejected mutation has no business transaction.
A durable event may be required while diagnostic tracing is disabled or sampled.
Use one bounded safe projection per event purpose and validate it before
emission. Allowlist names, types, values and lengths, cap total event size, and
encode for the selected destination to prevent control-character and record
injection. Classify or omit invalid optional data without silently losing a
required denial. Unprojectable required facts must reach the application's
explicit failure policy with sanitized diagnostics.

Exclude credentials, passwords, secret-provider values, cookies, session IDs,
CSRF, authorization headers, OIDC codes/state/nonce/verifiers, access/refresh/ID
tokens, arbitrary request headers, URLs/query strings, raw bodies, raw error
chains, principal/Session debug output and entire settings/State/Extensions.
Treat actor/target identifiers as potentially sensitive and minimize access and
retention. IP addresses, user agents, policy detail and free-form business text
require explicit purpose and privacy review. Board and SQLite already retain
titles for domain history under their own storage policy. Copying those titles
into an external envelope would require a separate projection decision.
Redaction applies to event construction, error paths, sink diagnostics, buffer
content and destination serialization. Protected audit storage also requires
application/operator-controlled access, retention/deletion, backup and tamper
protection appropriate to risk. Field allowlists alone cannot establish those
operational properties.

## Sink and delivery evaluation

| Composition option | Consequence for the observed consumers |
| --- | --- |
| Application-owned append inside the domain transaction | Retains Board/SQLite atomicity and their schema, constraints, versions and query behavior. Ordinary application functions suffice at the current reuse level. |
| Explicit application event projection and injected callback/typed State | A useful seam if an application gains multiple destinations. The caller selects the operation purpose, authority and delivery contract. No current repeated dispatch code warrants SDK extraction. |
| Opt-in diagnostic Logging and Tracing | Suitable for bounded, potentially lost diagnostic observations. YT-313 stdout acknowledgment concerns writing a complete diagnostic record to the selected writer. It provides no durable transaction evidence. Existing trace sampling, fan-out and worker outcomes remain diagnostic. |
| Common SDK audit envelope and replaceable sink | Deferred. A common adapter could remove repeated validation or delivery glue only after independent real producers demonstrate the same contract and a practical replacement need. Replacing same-transaction SQL with a separate IO call would weaken the current atomicity. |

The authoritative domain transaction determines a committed effect. Board and
CRUD preserve history insertion and the business mutation in one transaction.
The insertion error, capacity rejection, version conflict or rollback prevents
both from becoming visible. A future external sink for required audit needs an
explicit equivalent durability contract. A possible application-owned outbox
could commit intent with the mutation and separately deliver it, so local
commit and external receipt remain distinct states. That option requires
application-specific schema, recovery and retention choices and a demonstrated
use case. A failed external delivery after commit cannot reverse that commit.

The normal Board path rechecks identity/authorization before queued SQL, so
the [YT-126 cross-store consistency limit](https://github.com/bohewu/yetlet/blob/4ad0978f8a70b36c307f5e538aa1a3aa496a7403/docs/YT-126-ADMIN-VALKEY-AUTH-ADOPTION.md#existing-write-consistency-limit)
continues to apply. The optional commit-write authorization path supplies the
additional local SQL-owned deny check described above. Audit evidence by itself
cannot fence revocation across Session, policy files, Valkey and the domain
database. Session rotation/finalization, a deadline, cancellation or a lost
response can leave the business effect and the eventual HTTP response with
different outcomes. Do not undo logout/revocation to satisfy audit delivery.

Any genuinely replaceable sink would need consumers to agree on the meaning
of acknowledgment and which failure behavior fits their transaction policy.
In evaluating a candidate contract, distinguish at least these states.

| Delivery observation | Required interpretation |
| --- | --- |
| Rejected before acceptance | No admitted record, including invalid projection, closed admission or capacity exhaustion. |
| Accepted into process memory | An owned record admitted within bounds, still vulnerable to process loss. |
| Recorded with a committed application transaction | Local durable intent/history within that store's stated commit and recovery guarantees. |
| Destination acknowledged | The destination's defined acknowledgment boundary was satisfied. Durable external recording requires an explicit verified destination guarantee. |
| Failed or unknown | A confirmed rejection/failure and an uncertain result after timeout, cancellation or lost acknowledgment require distinct recovery decisions. |

The application must decide bounded admission and the required durable boundary
before a protected mutation. If that boundary is part of the same transaction,
its failure rolls back both. For other required audit purposes, agree whether
the operation must reject before acting or use a durable local admission/recovery
mechanism. Rejection of telemetry must never permit a forbidden operation.
Best-effort diagnostics can select bounded loss with observable drop/failure
counts. A retry needs stable event identity and an explicit destination
deduplication/unknown-result policy. Retrying event delivery must be independent
of replaying a potentially committed mutation. Event and queue sizes, capacity
(including admitted/in-flight work), deadlines, retry/backoff, drain and failure
reporting must be bounded if a selected delivery design owns asynchronous work.
Shutdown must report incomplete delivery and preserve the owner/completion state
required by the selected [ADR 0014](adr/0014-layered-host-resource-lifecycle.md)
lifecycle; cancellation alone establishes no acknowledgment. Exact limits,
ordering, atomicity across systems and synchronous/asynchronous signatures
remain open until a real shared destination and consumer require them.

## Ownership, compatibility and feature isolation

Under [ADR 0005](adr/0005-opt-in-capability-modules.md),
[ADR 0006](adr/0006-handler-first-mvc-optional.md) and the feature-first
[ADR 0014](adr/0014-layered-host-resource-lifecycle.md), retain ordinary handler
and domain functions. Applications own identity mapping, authorization and
policy freshness, resource naming, event selection/projection, transaction and
persistence policy, schema and migration, idempotency, and any chosen delivery
adapter. Operators and applications own collection, access, retention, recovery
and tamper-resistance policies. Existing native Axum/Tower scopes, typed State
and explicit function injection provide the composition seams. Automatic
middleware capture, global sink registry, generic database schema, audit
query/presentation and deployment orchestration remain outside this evaluation.

[Configuration](CONFIGURATION.md) remains an opt-in native typed startup loader.
Applications can validate finite sink options and construct a selected adapter
before startup if required. Existing source precedence, ordinary `load` and
`load_with_env`, typed validation and `deny_unknown_fields` behavior govern any
application-owned settings. If credentials are required, compose the existing
[secrets](SECRET-PROVIDERS.md) and
[explicit secret binding](SETTINGS-SECRET-PROVIDER.md) contracts, with provider
resolution only for selected protected fields. Preserve provider precedence,
closed failures and redacted errors. Pass only narrow validated options or
credentials to the adapter and keep them out of event fields and serialization.
Live revision/apply, settings persistence and secret rotation are separate
application decisions. Audit selection must introduce no mandatory config or
secret-provider dependency and no circular bootstrap.

If a later evaluation admits extraction, the preferred packaging direction is
an independent native, default-off optional `yetlet` module within the existing
SDK cohort. Core remains the empty-default std-only lifecycle foundation.
The current [feature manifest](../crates/yetlet/Cargo.toml) and
[native module gates](../crates/yetlet/src/lib.rs) govern dependency isolation.
The candidate must keep native capabilities, event buffers, identity and
credentials outside Browser/Wasm and hydration, with no automatic dependencies
on Web, View, Session, Auth, Logging, Metrics, Health or Tracing. Existing
composition can own an explicitly selected resource if a future sink needs
one. Feature name, adapter API and any lifecycle integration remain unselected.

## Implementation admission decision

| Gate | Current disposition |
| --- | --- |
| Demonstrated reusable demand | **Insufficient.** Two independent SQL history implementations share atomic business-history needs with distinct domain SQL. The inspection found no shared safe projection/redaction/correlation implementation with common replaceable delivery needs. Revision audit and diagnostics retain their separate responsibilities. |
| Independent design review | **Passed.** The independent reviewer accepted the source comparison, proposed semantics, tradeoffs and insufficient reuse conclusion. |
| Implementation admission | **Blocked.** Sufficient demonstrated demand and independent acceptance of a concrete API/delivery design remain required. The owner provided conditional first-stage implementation authorization for this evaluation if both gates pass. |

Retain application-owned history and the existing diagnostic composition. Reopen
this decision only with concrete independent consumers, their duplicated
validation/projection/redaction/correlation and delivery code or equally concrete
shared demand, and a named sink replacement need. Establish compatible phase,
authority, failure and acknowledgment semantics with each consumer while
preserving mandatory history atomicity. Determine the smallest reusable boundary
from that evidence, then propose the first-stage contract and focused acceptance
cases for separate review. No first-stage API, event schema, sink trait, queue,
outbox, migration, new crate or feature is selected at the current demand level.

Open decisions for a future admissible proposal include event identity and
namespace, which phases require recording, privacy and retention obligations,
required durability boundary, how a sink acknowledges it, how uncertain outcomes
recover, and the actual delivery/lifecycle limits. This source evaluation makes
no runtime, SDK publication or production qualification claim. No application
or service execution is required for the present design decision. The next
eligible queued evaluation after this review is YT-318, subject to its own
consumer-demand, review and authorization gates.

## Independent review and verification receipt

The independent reviewer accepted the design at evaluation scope with zero
issues and zero required followups. The reviewed source document had SHA-256
`eba7155f93225871512c251b0d13040dc33760862188774098f03c7745ee27a3`
on the evaluated source revision above. The review confirmed insufficient
reusable demand. The status and conditional authorization clarification in
this receipt follow review; the semantic design is unchanged.

On Linux x86_64 with Cargo 1.99.0, `cargo xtask check docs` passed (29 required
documents and 319 backlog items). `git diff --check` and scoped document checks
for whitespace, EOF, Markdown fences and relative links passed. No runtime
behavior changed or was exercised.

## Subsequent application case evaluation

The owner subsequently selected two independent working application cases.
See [the application case reassessment](YT-317-318-APPLICATION-CASES.md) for
the new committed-event evidence, application-owned delivery boundaries and
current extraction admission assessment. This historical review retains its
original source and design-only scope.

## Subsequent structured event extraction

After the application-case study and scoped revision adoption, the owner
authorized a concrete first-stage structured event API. The
[native structured event design](YT-317-STRUCTURED-AUDIT-EVENT-API-DESIGN.md)
records the new reuse evidence, independent admission and application
adoption. Replaceable delivery remains deferred; the original design-only
receipt above refers to its historical source baseline.
