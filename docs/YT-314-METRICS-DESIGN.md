# YT-314 — Optional application metrics

**Decision scope (2026-12-23).** Independent design review passed for the
first native metrics slice. YT-313, YT-128 and YT-312 provide the prerequisites
for this evaluation. The owner separately authorized the checkout
implementation after design review. Independent implementation review passed
with zero issues or required followups. Done covers design and locally
qualified native first-slice scope. The published SDK and CLI have no new
metrics API.

## Evidence and decision

The [Production Starter registry](../examples/production-starter/src/observability.rs)
uses Prometheus 0.14 with default features disabled. The setting defaults off.
Its ten families cover HTTP response count, duration, active futures and
admission failures, SQL admission, permit wait, active closures and outcomes,
and readiness probes. It uses an isolated registry, finite methods/outcomes,
HTTP status values, explicit buckets and RAII active gauges. Its
[HTTP tests](../examples/production-starter/tests/http.rs) protect registry
isolation, disabled 404, private-field exclusion and an actual storage fault.
The [YT-128 contract](PRODUCTION-READINESS-PHASE2.md#yt-128--a2-opt-in-application-observability)
keeps this instrumentation optional. The accepted
[local collection reference](../examples/production-starter/deployment/telemetry/README.md)
uses a bounded loopback scrape and preserves failed observations and the prior
last-good sample. No remote metrics exporter was qualified there.

The [workload comparison fixture](../examples/axum-workload-comparison/src/bin/auth_postgres/observation.rs)
independently counts SQL/session errors in finite arrays and records durations
in fixed microsecond buckets with count, sum and max. The fixture-only JSON
endpoint and final concurrent test establish a use for bounded aggregates.
Independent atomic reads during ongoing observation do not establish a coherent
snapshot. Its bucket and max semantics are specific to that experiment. It
provides neither a second Prometheus integration nor external export demand.

| Option | Evaluation |
| --- | --- |
| Application-local instrumentation | Valid existing path. Applications keep their own metric definitions and may use the ecosystem directly. Each repeats bounds, registry ownership, numeric checks and encoding policy when needed. |
| Prometheus 0.14 plus a narrow SDK boundary | Selected first candidate. Reuse native integer counters/gauges, classic histograms, isolated registry and text encoder. Add checked finite dimension admission, checked updates and bounded gathering. Qualify against Starter and the fixed-cardinality observation pattern. |
| OpenTelemetry Metrics SDK | Supports views, aggregation, cardinality policies, readers and export temporality. Valuable with demonstrated OTLP or multi-reader need, with corresponding lifecycle, sampling and dependency choices. Preserve application-owned integrations and evaluate shared support separately. |

The maintained interfaces used by the evaluation are the
[Prometheus Registry](https://docs.rs/prometheus/0.14.0/prometheus/struct.Registry.html),
[Histogram](https://docs.rs/prometheus/0.14.0/prometheus/struct.Histogram.html),
[metric types](https://prometheus.io/docs/concepts/metric_types/),
[naming guidance](https://prometheus.io/docs/practices/naming/) and
[OpenTelemetry Metrics SDK](https://opentelemetry.io/docs/specs/otel/metrics/sdk/).
Reuse of a local recorder and bounded pull representation is justified by these
consumers; adding a shared network exporter requires further demand.

## First-slice contract

Propose a native-only opt-in `metrics` feature and `yetlet::metrics` module
within `yetlet`, selecting `prometheus` 0.14 with default features disabled.
Follow [ADR 0005](adr/0005-opt-in-capability-modules.md) and
[ADR 0014](adr/0014-layered-host-resource-lifecycle.md). Use the existing
package and explicit feature selection. The app creates and owns the registry,
configuration and recording sites. No registration in a global registry,
worker, runtime, background sampler, listener or automatic instrumentation is
needed. The application may retain the passive owner as ordinary shared state
in a HostGroup or use it directly. No new lifecycle protocol is needed.

Proposed interfaces describe responsibilities; Rust names/signatures remain
subject to implementation review.

| Component | Responsibility |
| --- | --- |
| `MetricsLimits` and descriptors | Explicit family definitions, names, help, units, kind, finite label domains, histogram buckets and aggregate caps. Validate the complete schema once before exposing recording handles. |
| `MetricsRegistry` | Own one private Prometheus registry and the exact declared schema. Construct independent registries per application/run, create series lazily within declared limits, and provide bounded text collection. |
| `Counter`, `Gauge`, `Histogram` handles | Typed checked updates by exact tuple in the declared order; handles may be shared. The owner retains the sole mutable backend state and owns handle lifetime. Expose typed outcomes, no raw mutable backend or arbitrary collectors. |
| Bounded scrape operation | Synchronously gather and encode one immutable owned Prometheus text response to the configured byte ceiling. Return a complete response or a typed error. Expose no HTTP side effect. |

The compile-time feature is optional; applications that enable it can still
leave the registry unconstructed at runtime. Disabled mode creates no schema,
series, sampler, response or recording work. Core default remains empty;
Browser, View, Web, logging, management, TLS and async runtime selections
remain independent. Native apps may use their existing metrics library
without enabling this feature.

### Bounds and label policy

Declare each family at construction with a finite ordered label domain per
label. A family with no labels has one possible series. Require bounded
ASCII names, nonempty bounded help, one documented base unit (seconds, bytes,
count or another application-declared unit), distinct names and label keys,
and nonempty finite unique domain values. Use a metric namespace and conventional
unit/count suffixes for new names. Preserve established consumer names and
meaning. Reject reserved labels such as `le` and the `__` prefix, and reserve
all synthesized histogram sample names (`_bucket`, `_sum`, `_count`) against
other families. Reject invalid metadata and ambiguous schema before use.

For the first candidate choose explicit owner limits with hard ceilings of 64
families, 8,192 logical series, 16,384 exposed samples, 32 finite buckets per
histogram, four labels per family, 128 bytes per name or label value, 256 bytes
per help, 64 KiB total schema string bytes and 2 MiB per encoded response.
Applications can lower these limits. Validate checked sums and products before
allocation (including all declared domain strings in the schema byte limit).
Charge the full product of domain sizes for each family against logical series,
and charge `series * (finite_buckets + 3)` for each histogram against the
exposed sample budget (`+Inf`, count and sum); counters and gauges have one
sample per series. Bound repeated collector metadata by the per-string,
label-count and aggregate series ceilings, and backend bucket storage by the
aggregate histogram expansion, including the fixed histogram shards. These
limits bound owner structures and per-scrape work, with bounded overhead per
slot; they do not estimate RSS or bound concurrent application-owned HTTP
responses. Check tuple arity and value byte limits before lookup; avoid a
full-domain scan or cartesian-product allocation on each update.

Authorize static classifications such as method, numeric status and fixed
outcome. Never use arbitrary URLs, identity/session/request/trace/run IDs,
credentials, payloads, raw errors or free-form user input as labels, names or
help. Labels grant no authority. The app is responsible for supplying safe
declared constants; the SDK rejects undeclared tuples without storing or
reflecting rejected content. An explicit app-selected `OTHER` classification
is permitted. The SDK does not silently collapse undeclared values.

Keep a tuple-keyed map of admitted series and one maintained scalar collector
per series, using immutable const labels in the private Prometheus registry.
The 0.14 `MetricVec` implementation hashes concatenated label values without
separators: two distinct tuples can alias. The scalar registry descriptor
includes separated label values; registration errors, including collisions,
must fail creation and never merge two tuples. Validate dimensions and the first
update before allocation; publish the new handle/state only after successful
registration. No partial series on rejected input or registration failure.
Lazily create labelled series on their first accepted recording, so unobserved
tuples stay absent. Unlabelled counters/histograms may be initialized empty
when zero activity since owner start is known; gauges need an explicit known
initial value or remain absent until the first successful set. No reset,
eviction, dynamic family addition, arbitrary-label lookup or raw backend handle.

### Recording and consistency

Use the maintained collectors as the sole accumulators. The cached 0.14
source uses unchecked integer atomic arithmetic; its histogram observation
count also reserves a bit for shard selection. Its text encoder converts
integer samples/counts to floating point. Select the exact integer ceiling
`9_007_199_254_740_991` (2^53 - 1) for counters and histogram counts and the
symmetric signed range for integer gauges. Validate every update before calling
the backend, including checked current-value arithmetic:

- Counter adds nonnegative integer deltas and is cumulative for the owner run.
  Reject overflow with the prior value intact. Zero accepted activity is a
  real count; it does not stand for a missing observation.
- Gauge sets a representable signed integer or adds a checked signed delta
  to an initialized value. Reject overflow/underflow and updates requiring an
  absent starting value. Active gauges start at known zero; an application RAII
  guard decrements only after a successful increment, on the same dedicated
  gauge, including cancellation/drop. An application owns pairing and avoids
  competing sets that would invalidate it.
- Histogram records finite nonnegative values (durations in seconds) into
  explicitly configured strictly increasing finite nonnegative bounds, with
  an automatic `+Inf` bucket. Check count headroom and that the new `f64` sum
  remains finite before observing. Keep backend cumulative buckets, count and
  sum together; `+Inf` equals count. Sum follows normal floating-point rounding.
  No negative samples, implicit clipping, nonfinite data, quantile estimator,
  local buffers or duplicate bucket/count/sum storage.

A typed rejection leaves the prior sample intact. Report errors without raw
labels or sample data. The caller accounts for gaps and chooses bounded
operational diagnostics; instrumentation failure must not change a business
outcome or silently claim that a failed observation was recorded.

For this bounded local slice serialize checked updates, lazy registration and
backend gather through one private owner mutex. Read current backend values,
validate and update while holding it; gather the coherent family snapshot under
the same lock. No arbitrary application callbacks, I/O, exporter or text
encoding executes under that lock. Collection sees completed recording calls
as of one registry snapshot, including coherent histogram observations. There
is no transaction across separately issued metric calls (for example, count
and duration of one request), different registries or external source data.
No hard scheduling latency or lock-freedom promise is made. Recoverable failures
are typed; a poisoned/unusable owner reports failure instead of emitting an
assumed-valid snapshot. Qualify contention on a real consumer before adoption.

Use one nonblocking scrape admission per owner through capture and bounded
encoding; concurrent scrapes receive a busy error, and recording continues
while the captured snapshot is encoded. Use the maintained text encoder with a
writer that rejects writes exceeding the configured byte limit; discard any
partial text on failure. The app owns request admission, timeouts, concurrent
HTTP responses, content type and private exposure. The SDK takes no ownership
of returned response buffers. A fresh registry creates a fresh cumulative run;
consumers distinguish resets/restarts through application-provided identity.

### Sampling and management projection

Instrument updates are activity within one registry run. A successful scrape
records an actual collection interval; the app owns its stable source and run
identity, UTC sample time and monotonic timing. A scrape of a cumulative count
can remain unchanged during inactivity. A scrape of a previously sampled
gauge does not refresh the underlying sample time. The application records
source time, provenance, TTL and applicable window at actual measurement,
chooses its bounded sampling cadence, and owns any cache. There is no automatic
CPU, memory, container, process or dependency sampler. Failed samples do not
replace the last valid measurement with zero or current time. Expose a prior
sample with its original time and growing age only when authorized; identify
missing, stale and unsupported values separately.

For an app that independently enables `management`, the provider projects
already recorded resource values through
[management v1](../crates/yetlet/guides/management.md). The four resource keys
are `CpuLimitMillicores`, `CpuUsageMillicores`, `MemoryLimitBytes` and
`MemoryUsedBytes`. CPU usage requires a real mean over a measured positive
window ending at `sampled_at`; memory reflects a declared accounting source.
No reinterpretation of HTTP workload counters as resource usage or fabricated
zeros for missing limits. The provider supplies checked nonnegative exact JSON
integers and the observed CPU window. Invalid or unknown measurements have no
value, using the existing unavailable/unsupported observation reasons. A generic
metric is not automatically a new management resource or capability.

For example, a provider may have a recorded CPU usage of 250 millicores over
1,000 ms and no known CPU ceiling. It emits the actual CPU observation with
its source, original UTC `sampled_at`, positive window, conservative `age_ms`
and provider TTL, and a separate ceiling key with no value and the applicable
unsupported or unavailable reason. Preserve application/group/instance and
current `run_id`. Honor the v1 age and TTL ranges, rounding elapsed time up
through serialization (including cache/relay and encoded response time). Age
at or above TTL is stale even on successful HTTP; unknown elapsed age uses
`clock_unknown`. A previous-run sample is unavailable as current data.

Authorize scope before enumerating, aggregating or projecting. Track membership
observation separately from measurements. Complete resource coverage includes
all four keys for each authorized enumerated resource, even when a measurement
is unavailable or unsupported. Mark partial source/limit coverage or unavailable
membership precisely using `Coverage` and the checked `Collection` and `Item`
constructors. Apply existing authorized membership/record/byte/depth bounds.
Read routes cannot start sampling or active probes; use the existing private
management read contract. Coverage and freshness are independent and neither
establishes health. Keep management projection in application code using its
existing checked types; native `metrics` selects no management dependency.

## Consumer and implementation scope

Use Starter as the first adoption candidate behind explicit SDK selection,
retaining ordinary app-local Prometheus as a supported choice. Build one
backend per selected mode, avoiding duplicate recording. Reuse the application
instrumentation sites, all ten names, exact help/labels, buckets and initialized
readiness sentinel. The method/status domain permits the eight existing method
classes and the library's valid three-digit HTTP status range (100–999), with finite
reason/outcome sets. Keep the private `/metrics` route behavior, content type,
no scrape self-count/admission/SQL, disabled 404, actual request/closure
lifetimes, and zero SQL permit wait for immediate `try_acquire`. Readiness -1
is the explicit existing unknown sentinel, not a health verdict. A normal
bounded local scrape remains usable by the existing collection reference;
if a response exceeds its tighter 64 KiB consumer limit, that is a collection
failure, not a fresh truncated sample. The workload fixture remains an
independent research consumer; use its bounded concurrent pattern as local
qualification without changing its JSON/bucket-max contract.

Defer external OTLP, push/Collector integration, remote-write and storage,
query/alerting UI, automatic resource measurements, distributed metrics,
health standardization and logging metric adaptation until demonstrated reuse
and separate review. Deployment access, scheduling, credentials, transport and
retention remain app-owned. An actual future exporter must use maintained
aggregation/readers or a single collection boundary, with bounded scheduling,
queues and duplicate/reset semantics reviewed against the consumer.

## Acceptance gates

The reviewed gates below define the first-slice evidence and the independent
implementation review criteria.

| Case | Required evidence |
| --- | --- |
| M01: feature isolation | Compare locked Core and Browser default/minimum/native/Wasm feature graphs and builds against baseline; explicit native metrics-only builds without Web, management, logging, TLS or async runtime. Record exact dependency configuration and no Prometheus dependency in unselected/Wasm graphs. |
| M02: real local consumer | Run Starter with the ordinary and SDK-enabled paths. Match existing stable family names, labels, help, type, buckets, initialized/absent series, HTTP content type and lifetime semantics. Verify disabled 404, isolated registries, actual storage/readiness fault and recovery, bounded scrape during workload saturation and no self-scrape count or SQL. Capture a valid local response using the existing offline collection path and failed/disabled responses without replacing last-good data. |
| M03: finite schema and privacy | Test duplicate/invalid names, generated-name collisions, unknown fields/tuples, ambiguous tuple concatenations, registration failure and all count/byte limits (including checked product overflow and aggregate histogram expansion). Distinct admitted tuples export distinct series. Large varied inputs cannot create additional series or expose synthetic private URL, ID, header, body, secret or error markers. Unknown/rejected input is not rendered or retained. |
| M04: numeric behavior | Test initial/absent state, counter monotonicity, exact integer ceilings, positive and negative gauge boundaries, balanced RAII drop, nonfinite/negative histogram samples, finite bucket boundaries and `+Inf` count, histogram sum rejection and count-ceiling check. Exercise boundary checks without impractically large loops. Verify rejected updates leave aggregates intact and text rounding/suffixes match the contract. |
| M05: concurrency and bounds | Concurrent recorders and repeated gathers with known operations verify coherent histogram buckets/count/sum and exact final counts under load, independent registry state and no duplicate series on concurrent first record. Check one admitted scrape, bounded encoded-buffer failure with no partial success, and progress during collection/encoding. Compare ordinary and SDK-enabled native consumer behavior/cost under the same local load. |
| M06: source and freshness | Use actual local controlled samples and clocks to demonstrate source time versus scrape time, cumulative restart with new run, missing/unsupported values, TTL boundary through serialization, sample preservation across error, clock unknown, and distinction between fresh activity and sampled gauge/health. |
| M07: v1 projection | Provider-owned fixture exercises the four existing resource keys, actual CPU window, memory bytes, checked integer bounds, unavailable/unsupported values without zero substitution, current-run identity, age/TTL, complete versus partial/unavailable membership, and grant-bound aggregates with no reads triggering sampling. Use existing management types and wire checks without coupling metrics-only builds. |
| M08: reuse and final review | Compare Starter wiring and dependency/resource cost with direct Prometheus and confirm no shadow accumulator, global registry or mandatory infrastructure. Preserve existing behavior where shared value is unproven. Record source identity, platform, product manifests, exact commands/results and evidence limits; independently review implementation before adoption. |

Local native and Wasm build qualification does not establish remote ingestion,
production capacity, Windows runtime, Browser runtime, CSP, or publication.
Health (YT-315) follows completion of this priority and its own approval gate.

## Native implementation checkpoint — 2026-12-23

The checkout implements the first slice behind `metrics`; see the
[checkout guide](METRICS.md) for actual signatures and error handling. Starter
selects one recorder with `sdk-metrics` while retaining its application-local
Prometheus implementation by default. Both use their existing instrumentation
sites and create an isolated registry only if runtime settings enable metrics.
The SDK adds finite schema validation, checked recording, a single scrape
admission and bounded capture/encoding to the maintained scalar collectors.
It has no shadow accumulator, global registry or required runtime.

Local qualification uses Ubuntu 26.04.1 LTS x86_64, Rust/Cargo 1.99.0,
SDK checkout manifests at `1.0.0-rc.9` and Starter `0.1.0`, over base commit
`ef1f912fac6e1bf02073a9cd38e792da76a1c170`. Independent implementation review
passed with zero issues or required followups after checking all 18 source
hashes and the approved design. The approved design content is retained under SHA-256
`6ab7b07194639de2472e99f119e4643ad8db249485b6e5d7bb2c81f157272689`
in the local qualification evidence, along with the actual command logs and
tested source identities.

| Gate | Local qualification result |
| --- | --- |
| M01 | Eight locked Core, Browser, Wasm CI and logging normal/feature graphs matched the baseline byte-for-byte. Five native SDK selections and five Wasm checks passed, including explicit Wasm metrics selection with the module and Prometheus absent. Native metrics alone selects Prometheus 0.14.0 with defaults off and no Web, management, logging, TLS or async runtime. |
| M02 | Starter passed 26 tests in direct mode (13 unit, 13 HTTP/process) and 27 in SDK mode (14 unit, 13 HTTP/process). The tests cover the ten-family text contract, initial/absent values, privacy, isolated owners, disabled 404, actual storage/readiness failure and recovery, active lifetimes, saturation and self-scrape exclusion. Both modes collected a valid local snapshot and retained their last-good data on collection failures. |
| M03 | The native SDK tests verify complete schema/byte budgets, checked size products and histogram expansion, reserved labels and names, distinct tuples, failed registration without partial state, and rejection of undeclared private inputs without reflecting them. |
| M04 | Tests verify the exact integer boundaries, initial/absent values, checked gauge and counter updates, RAII drop, histogram bounds, finite sum and count ceilings, and preserved values after rejection. |
| M05 | Concurrent recorders and repeated snapshots preserve one coherent histogram and exact final counts. Tests verify one scrape admission, continued recording during encoding, typed poisoned-owner failure and whole-response output bounds. The same-consumer comparison below observes both native recording paths. |
| M06–M07 | Two provider-owned integration tests use an actual recorded workload with a controlled CPU meter delta of 200,000 microseconds over 800 ms and measured local buffers of 1,024 bytes. They verify source time versus scrape time, preserved failed measurements, conservative TTL including modeled serialization delay, new-run identity, unknown clock, four-key v1 resources, exact integer rejection and grant-scoped complete/partial/unavailable coverage. Reads use existing samples. These are controlled resource observations without an operating-system sampler. |
| M08 | The native SDK and both Starter modes reuse one backend and preserve direct application ownership. Their local comparison is recorded below. Independent implementation review passed with zero issues or required followups. |

All 13 native metrics-only unit tests passed with
`cargo test --locked -p yetlet --no-default-features --features metrics --lib`.
The combined SDK metrics and management selection passed 22 unit plus two
provider integration tests. Strict Clippy with `-D warnings` for the native
metrics-only, combined SDK, both Starter selections and the combined Starter
`sdk-metrics,sdk-logging` selection passed, as did the scoped formatting checks.
The combined Starter selection was lint-compiled. The normal Starter code
used for runtime qualification matches the final code; its SDK module source
predates only the final conditional test-module declaration. The combined SDK
run preceded a test-only synchronization improvement to the concurrent
metrics test. The focused metrics tests, strict lint and formatting were
rerun after that improvement. The provider projection fixture required an
explicit integer type annotation before its passing integration run; the
initial compilation failure is retained in the local evidence.

In the same locked native debug-build comparison, both Starter modes
completed 200 loopback readiness requests at up to four concurrent requests
and eight scrapes during that workload. All returned HTTP 200. Initial
metrics text matched exactly. Final collected texts comprised 2,927 bytes
in direct mode and 2,935 bytes in SDK mode. Counts matched and SQL wait
was zero in both; measured duration sums differed. The application-local and
SDK-selected graphs each contained 93 distinct normal package entries, including Starter
and one Prometheus 0.14.0. The SDK selection adds the feature edge and the
schema/checking code; the unstripped debug binary sizes were respectively
69,079,272 and 69,998,352 bytes. The elapsed observations were 48.965 and
51.137 ms, including curl startup. The observed process peak RSS was 13,264
KiB in both cases. These single local measurements characterize that workload
only; production performance and capacity are unqualified.

The existing bounded offline collection reference obtained a fresh response
in each mode with its 65,536-byte limit. Both valid responses fit that limit;
the consumer's oversize rejection was not exercised here. After stopping the process (curl
exit 7), then starting it with metrics disabled (HTTP 404, readiness HTTP
200), collection failed with exit 1 in both cases and preserved the exact
last-good file. Processes were reaped and their loopback ports closed.

The application-local path preserves its simpler recorder when the SDK
boundary is unnecessary. The source sample and management projection fixture
remain application-owned; no new protocol, sampler, listener or remote
export is required. Local native execution and Wasm build checks establish
neither hosted or remote qualification nor Browser runtime, CSP, Windows
runtime or publication.
