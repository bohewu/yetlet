# YT-315 — Application and dependency health

**Decision scope (2026-12-23).** Native first slice, independently reviewed
with PASS, zero issues and no required followups.
[YT-315](BACKLOG.md#queued-optional-application-capabilities)
follows the locally qualified YT-313 and YT-314 slices and the accepted YT-309
and YT-312 contracts. The owner conditionally authorized implementation after a
successful design review. The frozen reviewed proposal has SHA-256
`05db032f96c6957de93d42fb797bc62157f94adfeaa548405539ade187253eb1`.
Implementation qualification and independent implementation review are
separate gates before the authorized commit. The design cannot establish
publication; see the implementation checkpoint below for actual checkout
scope and evidence.

## Evidence and decision

| Existing consumer | Shared behavior and application responsibility |
| --- | --- |
| [Private Readiness](../examples/private-readiness/src/main.rs) | Reads `WebHandle::is_admitting()` from an independent loopback listener. The [HTTP case](../examples/private-readiness/src/tests.rs) holds an admitted request, observes readiness 200 during a competing 429, then readiness 503 during drain, completion 200 and listener release. This is admission evidence only. |
| [Production Starter](../examples/production-starter/src/web.rs) | `/health/live` executes no SQL. `/health/ready` checks app admission, attempts storage readiness within one second and rechecks storage and app closure. Its [Store](../examples/production-starter/src/store.rs) owns four immediate SQL permits and requires schema and read success. [HTTP cases](../examples/production-starter/tests/http.rs) cover an actual database fault, HTTP saturation and drain. [Startup and shutdown](../examples/production-starter/src/main.rs) own listener, resource and grace-period policy. |
| [Lab Operations Board](../examples/lab-operations-board/src/lib.rs) | `/healthz` reports local responsiveness, while `/readyz` requires a non-stopping app and a successful database check. Its [independent database fault case](../examples/lab-operations-board/src/tests.rs) renames a table, observes readiness 503 and liveness 200, restores the table and verifies readiness and business recovery. The application owns its worker and check semantics. |

These sources demonstrate shared observation, admission and readiness semantics.
[YT-128](PRODUCTION-READINESS-PHASE2.md#yt-128--a2-opt-in-application-observability)
and the [metrics design](YT-314-METRICS-DESIGN.md) distinguish a completed
readiness metric from continuing health. A probe log or gauge cannot establish
current readiness. Select a passive, checked observation and readiness evaluator
using standard-library values. Sharing it avoids repeated required-dependency
and freshness rules. Application-local execution already owns resources and
admission. [Kubernetes probe semantics](https://kubernetes.io/docs/concepts/workloads/pods/probes/)
provide an external example of separately consumed startup, readiness and
liveness signals. No common check scheduler or restart policy is justified.

## Proposed native first slice

Add a default-off native `health` feature and `yetlet::health` module in the
existing SDK, with no dependency additions. Follow
[ADR 0005](adr/0005-opt-in-capability-modules.md),
[ADR 0013](adr/0013-composable-application-and-hosts.md) and
[ADR 0014](adr/0014-layered-host-resource-lifecycle.md). Core composition stays
available with its empty default feature set. Browser/Wasm exposes no native
health API. Health selects no Web, Tokio, serde, management, logging, metrics,
transport, database or new package. The app may use it directly or retain its
passive values as ordinary state in a HostGroup. Feature-disabled applications
need no health owner or evaluation.

Candidate types describe the contract. Names and Rust signatures remain subject
to implementation review.

| Component | Responsibility |
| --- | --- |
| `Liveness` | `Live`, `NotLive` or `Unknown`, supplied by the app from a current local observation. Independent of admission and dependency readiness. |
| `Admission` | `Open`, `Closed` or `Unknown`, supplied from application and, where managed, current host/group admission. |
| `Verdict` | `Healthy`, `Degraded`, `Unhealthy`, `Unknown`. The last variant is a completed inconclusive observation. |
| `DependencySpec` | Stable declared identifier, required/optional policy and source freshness TTL. A required dependency accepts fresh `Healthy` by default. Explicit policy may accept fresh `Degraded` when the app can serve correctly. |
| `Sample` | Run-bound dependency outcome, either observed verdict with actual monotonic sample instant, unavailable with a finite reason, or unsupported with a finite reason. Missing is absence of a current sample. |
| `HealthRun` | Immutable bounded declaration, private run identity and start instant. An evaluator takes current app-owned keyed samples, `Admission` and a common evaluation instant, and returns typed `Readiness` (`Ready` or `NotReady`) and bounded dependency/freshness results. Liveness is reported independently. |

Keep declaration and evaluation separate so a failed or omitted check cannot
disappear from required membership. Define at most 128 declarations with unique,
case-sensitive 1–64 byte ASCII identifiers (alphanumeric initial, then
alphanumeric, `.`, `_`, `-`), reserving `self` for an explicit instance aggregate.
TTL is an integer 1–86,400,000 ms. Validate the complete list before exposing an
owner. An empty roster is valid for admission-only health. Accept at most one
outcome per declared dependency and at most 128 inputs. Reject duplicate or
undeclared identifiers with a typed error; invalid evaluation fails readiness.
An omitted declared ID yields `Missing`, even when optional. Fixed bounds allow
simple bounded slice matching, with no dynamic registration, free-form detail,
history or sample queue.

Create a new owner for each run with unique private local identity (for example
shared `Arc` identity). Capture the owner before dispatching a check; each sample
retains its identity and declared dependency. Only matching current-run,
matching-dependency samples may contribute. Foreign evidence is invalid for the
current run. The evaluator cannot re-tag a previous-run completion. The app
assembles current outcomes, including failures, for each evaluation. The first
consumer uses on-demand checks without a last-good cache. If an app chooses to
retain samples, it owns attempt ordering, replaces old evidence on newer failed
attempts and rejects superseded completions. The immutable owner keeps no cache,
worker, check handle or resource.

### Readiness and freshness

At an explicit decision instant, readiness is `Ready` only if admission is
`Open` and every required dependency has a fresh, accepted current-run verdict.
Other observations remain individually visible. No health result opens a gate.

| Dependency result | Required | Optional |
| --- | --- | --- |
| Fresh `Healthy` | Pass | Report |
| Fresh `Degraded` | Fail unless explicitly accepted | Report |
| Fresh `Unhealthy` or observed `Unknown` | Fail | Report |
| Stale observed verdict, including `Healthy` | Fail | Report as stale |
| Missing, unavailable, unsupported or unknown age | Fail | Report distinct status |

Unavailable reasons include source unavailable, timeout, capacity and unknown
clock. Unsupported means not applicable or not instrumented. A completed check
that verifies failure may report `Unhealthy`; inability to obtain a verdict is
unavailable. Do not continue to evaluate an older healthy reading when a newer
applicable attempt fails, times out or is refused.

Derive age using `Instant::checked_duration_since` from actual sample to current
evaluation, rejecting future or before-run instants as unknown-age evidence.
Round age up to milliseconds with checked conversion; unrepresentable age fails
closed. Stale means age at or above TTL, including equality. Keep verdict and
freshness separate. Re-evaluate time and current admission at use; a prior
`Ready` is point-in-time evidence. Rust
[`Instant`](https://doc.rust-lang.org/stable/std/time/struct.Instant.html)
provides monotonic elapsed-time arithmetic and checked ordering, with platform-
dependent suspend behavior. The app invalidates or refreshes evidence when a
clock discontinuity, suspension or source timing makes the age bound unsafe.
Wall-clock adjustment cannot make stale evidence current. Actual UTC timestamps
remain application-owned.

### Lifecycle and bounded checks

The [WebHandle](../crates/yetlet/src/web/host.rs) distinguishes `is_ready()`
(initialized host with optional startup probe passed, while not closed) from
`is_admitting()` (ordinary admission open after the whole group is ready).
Managed readiness uses the latter, combining any additional application gate.
Direct serving uses its existing app flag and resource closure state. During
startup, failed start/rollback and shutdown admission closure, readiness fails.
Capacity-only rejection such as the Private Readiness 429 does not close the
admission gate. Already admitted work may finish while readiness is not ready.
Keep the private probe reachable during drain when needed, as in YT-309.

Skip costly checks while closed where appropriate. Read admission before checks
and re-read all governing gates after awaits, immediately before evaluating and
responding. Closure or unknown admission makes readiness fail. A later
transition can follow a returned verdict; the actual admission guard governs
the next request. A dependency fault or drain alone does not establish failed
liveness. The application chooses the local signal and exposure during startup
and shutdown. Liveness avoids dependency waits and business permit consumption.

Preserve Starter's immediate bounded SQL admission, one-second readiness caller
budget, actual schema/read check and shutdown policy. A caller timeout ends
its result as unavailable. Started `spawn_blocking` SQL owns its permit and
completion through actual closure completion and connection release, even if
the caller is dropped. A late success cannot replace a superseded result.
Saturation starts no queued retry and cannot bypass configured capacity. A new
fresh success can recover readiness after capacity or dependency recovery if
admission is open. Preserve ADR 0014's original-owner drain contract, including
truthful Pending for unfinished cleanup. The app owns check deadlines, work
limits and refusal behavior. Health takes no executor, check callback, timeout,
semaphore, automatic scheduler/retry, transport or global state.

Applications own route names, HTTP status/body policy, authentication, listener
exposure and probe rate controls. In opt-in mode the consumer preserves existing
safe readiness 200/503 and liveness behavior; direct mode stays available. Return
bounded classifications, excluding credentials, raw errors, SQL, paths, URLs,
request and dependency payloads. Use application-approved identifiers. Logging
and metrics can independently record approved observations at existing sites.

## Management v1 provider projection

Use the [management v1 guide](../crates/yetlet/guides/management.md#observations-and-collections)
and [checked builders](../crates/yetlet/src/management/v1/mod.rs). The application
explicitly selects both features and owns projection and policy. No automatic
conversion or wire revision is needed.

| Local evidence | Existing v1 `Observation` and `Item::health` |
| --- | --- |
| Observed verdict with established timing, fresh or stale | `observed(source, sampled_at, age_ms, ttl_ms)` and `Some(Health::{Healthy,Degraded,Unhealthy,Unknown})` matching the verdict. Preserve stale age and TTL. `Unknown` is an actual inconclusive verdict. |
| Missing or discarded prior-run evidence | `unavailable` with `SampleMissing`, `None`. |
| Failed acquisition, timeout, saturation or unavailable source | `unavailable` with `SourceUnavailable`, `None`. |
| Invalid or unestablished timing | `unavailable` with `ClockUnknown`, `None`. |
| Unsupported | `unsupported` with `NotApplicable` or `NotInstrumented`, `None`. |

Supply approved source/resource IDs and the current v1 run identity. Preserve
actual UTC `sampled_at`, monotonic age rounded up conservatively through
serialization, and source TTL. Never substitute projection or response time for
a delayed sample. If UTC or a conservative age bound cannot be established,
use `clock_unknown` unavailable. Meet v1 age, TTL and response bounds including
encoding time; exceeding the assumed age budget cannot yield an under-aged
success. Stale healthy evidence cannot support current readiness. Discard
mixed-run results.

Apply scope before enumeration, counting or aggregation. Map authorized
resource membership with its own actual timing, TTL and coverage. Complete
coverage requires established complete authorized membership and applicable
keys. A missing dependency sample can have an unavailable row within complete
membership. Incomplete enumeration or unavailable membership requires matching
partial/unavailable coverage. The local roster alone does not establish that
scope or completeness. Use existing limit/byte handling. Explicitly authorize
`self` and any aggregate and establish meaningful evidence for their own timing
and scope. Management `Health` cannot infer readiness, liveness, admission,
restart policy, operational authority or continuous availability. A management
HTTP 200 is independent of probe success. Do not fabricate workload verdicts
from boolean readiness or use any observation to authorize actions.

## Reviewed qualification gates

The independent design review accepted the following qualification gates.
The implementation checkpoint records their actual results.

| Gate | Required evidence |
| --- | --- |
| H01 — Reuse and opt-in | Adopt the evaluator in Starter and/or Private Readiness with direct behavior preserved; exercise admission-only and dependency-aware cases, including one actual dependency fault/recovery consumer. Establish shared evaluation rules against the three source patterns above. |
| H02 — Bounded policy | Enforce roster, duplicate/unknown keys, limits, empty set and declared required membership. Cover each verdict, missing/unavailable/unsupported, strict and explicitly degraded-accepting required policy and optional independence. Invalid input cannot yield ready. |
| H03 — Freshness and run | Controlled instants cover fresh, TTL equality, expired, rounding, future/before-run, invalid age and TTL, stale healthy, observed unknown, new-run reset and foreign samples. New timeout/failure replaces prior good evidence and superseded completion cannot restore readiness. |
| H04 — Probe ownership | Exercise actual missing/schema-damaged storage and recovery, saturated SQL permits and caller timeout with started blocking work. Observe permits and late completion, bounded refusal without queue or premature release, real drain and independent liveness. |
| H05 — Admission and drain | Exercise actual loopback managed HostGroup and direct Starter admission; closed startup (including host-ready before group admission), open readiness, overload while admitting, closure while checks are pending, readiness 503 before admitted work completes, release/rebind and failed-start rollback. Verify the original owners govern admission and completion. |
| H06 — Projector | Serialize actual application-origin dependency and admission observations through management v1, with controlled freshness cases and approved scope. Check observed unknown, missing/unavailable/unsupported, stale healthy, UTC sample time, independent membership timing/coverage, limits, changed run and data exclusion. Existing v1 tests and wire shape remain compatible. |
| H07 — Isolation | Locked native feature checks for health alone, disabled Core, Web, management, logging, metrics and combined selections; compare normal dependency graphs with baseline, including View and Browser. Health adds no normal external dependencies. Native/Wasm Core and Browser checks verify no native health exports on Wasm. Use focused tests, formatting, strict lint and docs verification. |

Controlled time, fault and local loopback results qualify only the tested
source and platform. Production availability, deployment probe policy and
publication remain separate gates. Broader scheduling, check graphs, automatic
resource discovery and external integrations require observed shared demand and
a separate decision. The integrated Logging/Metrics/Health sample is a separate
delivery after the Health commit.

## Native implementation checkpoint — 2026-12-23

The checkout adds `health` with no dependency or lockfile changes. The actual
[Health guide](HEALTH.md) describes the native API. A cloned `HealthRun`
shares the immutable declaration and private run identity; `evaluate` returns
bounded results in declaration order. Starter selects the application-local
path by default or the SDK path with `sdk-health`, using the same SQL owner,
HTTP probe, metrics and logging. Private Readiness selects `health` and uses
an empty roster with current WebHandle admission. The Lab Operations Board
remains an independent application-local reference. Neither consumer introduces
a scheduled check or sample cache.

The independent design review passed with zero issues or required followups.
Local implementation qualification uses Ubuntu 26.04.1 LTS x86_64,
Rust/Cargo 1.99.0, SDK and Private Readiness checkout manifests at
`1.0.0-rc.9`, and Starter `0.1.0`, over base commit
`89b26aaff3344d2d75cad6902f940b413bee7477`. Local task receipts `f1`–`f4`
retain exact commands, source and lock hashes, ordinary exit statuses and logs.
Independent implementation review passed with zero issues or required followups.

| Gate | Local qualification result |
| --- | --- |
| H01 | Starter default and SDK selections each passed 13 unit and 15 HTTP tests. The shared evaluator covers a required storage check in Starter and admission-only Private Readiness. The latter passed its actual loopback test. The existing Lab Operations Board source pattern informed the design; it was not migrated or rerun here. |
| H02 | Seven native SDK health-only unit tests passed in total. They exercise bounded declarations and evaluation inputs, identifier/TTL validation, duplicate and foreign evidence, declaration order, empty roster, required/optional policy and failure variants in [the SDK tests](../crates/yetlet/src/health/tests.rs). |
| H03 | The SDK tests cover controlled monotonic time, conservative rounding, TTL equality, stale and unrepresentable age, future/before-run timing, observed unknown, failure replacement, missing and new-run invalidation. Starter tests cover new attempts, deadline/refusal and late completion while retaining no cache. |
| H04 | Starter's [HTTP cases](../examples/production-starter/tests/http.rs) use actual SQLite files for missing-storage/restoration and damaged-schema/recovery. Four concurrent probes time out while the started blocking operations still own all four permits; subsequent work is refused without queueing. Late successful SQL completion leaves the completed-probe readiness gauge at zero, and a new timely check recovers readiness. Independent liveness and existing cancellation/drain ownership tests pass in both selections. |
| H05 | Starter exercises closed and open admission, HTTP overload, app and store closure while checks are pending, 503 during closure before pending SQL finishes, and independent liveness through the actual in-process Axum router. Separate loopback startup and TERM child cases pass. The [Private Readiness test](../examples/private-readiness/src/tests.rs) verifies 503 before startup, normal 200, competing 429 with readiness 200, then readiness 503 before admitted work completes with 200, route isolation and both listener rebinds. Fresh tests on the unchanged WebHost lifecycle cover an initialized first host before group admission (controlled unit case) and failed startup probe rollback with listener release (loopback integration case), one passing test each. |
| H06 | Three new [provider fixture tests](../crates/yetlet/tests/health_projection.rs) project app-defined queue and admission observations through the existing v1 builders. They cover actual serialized fields, sampled inconclusive verdict, stale healthy, unavailable/unsupported and discarded-run samples, conservative age with controlled UTC and monotonic time and modeled encoding cost, timing unknown/overflow, independent membership and grant scope, missing rows, partial/unavailable coverage, truncation and explicit `self`. The existing nine v1 tests passed. The first fixture run passed two of three tests; the missing fixture gate observation was corrected and all three passed, with the initial failure retained. No live management endpoint was tested. |
| H07 | All 15 saved baseline dependency graphs had verified source/hash inputs. The corresponding 15 locked normal/feature graphs without health and 15 explicitly selecting health matched byte-for-byte, covering Core, View, Web, management, logging, metrics, combinations and native/Wasm Browser selections. Core-minimal plus health has zero external normal dependencies. Ten locked native and six Wasm build checks passed, including combined native features, minimal and explicit-health Wasm Core, Browser selections and Wasm CI with and without health. The sole health module export is source-gated off Wasm. Scoped strict Clippy and formatting passed. |

The native SDK selection passed
`cargo test --locked -p yetlet --no-default-features --features health --lib`
(7 tests) and strict Clippy for the same feature selection (`--lib --tests --
-D warnings`). Starter passed `cargo test --locked` and
`cargo test --locked --features sdk-health` (28 tests each) in its standalone
workspace. The combined `sdk-logging,sdk-metrics,sdk-health` selection passed
all 15 HTTP tests. Strict `--all-targets` Clippy passed in all three Starter
selections and the scoped formatting check passed. Private Readiness passed
`cargo test --locked -p yetlet-private-readiness -- --nocapture --test-threads=1`.
The health/management integration projection, existing v1 and host lifecycle
checks, strict lint, formatting and feature-graph commands are preserved with
the local f3 evidence. Existing lifecycle and v1 tests were freshly run on
their unchanged sources; no prior runtime test result was substituted for
the changed consumer behavior.

These checks qualify bounded native source behavior and Wasm compile isolation.
Browser runtime, CSP, Windows runtime, production capacity and availability,
live management transport and SDK publication require separate evidence.
