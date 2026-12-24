# YT-316 — Optional native distributed tracing and correlation

**Date** 2026-12-23. **Status** Independent design and implementation reviews
passed. The locally qualified native first slice is complete in the checkout.
**Scope** Experimental checkout-only first slice. The published SDK
`1.0.0-rc.9` has no such capability. YT-315 and YT-322 completed their local
qualification gates. The original reviewed design is retained with its
qualification contract and source identity.

## Demand and decision

The [YT-123 study](https://github.com/bohewu/yetlet/blob/4ad0978f8a70b36c307f5e538aa1a3aa496a7403/docs/YT-123-TRACING-CORRELATION-STUDY.md)
retained application tracing and RequestIds because repeated propagation glue
had yet to emerge. The subsequent YT-182 [request and worker reference](PROVIDER-OPERATIONS.md#request-tracing-and-owned-worker-spans)
and current Starter source establish a narrower shared need.

| Current consumer | Observed use and limitation |
| --- | --- |
| Production Starter [HTTP observer](../examples/production-starter/src/web.rs) and [SQL store](../examples/production-starter/src/store.rs) | `observe` reads the generated local RequestId, selects a finite method and instruments the request future. `Store::run` captures a Span and Dispatch before `spawn_blocking`, scopes the actual SQL work and records a finite result. [HTTP tests](../examples/production-starter/tests/http.rs) exercise local correlation and private-input exclusion. No remote parent or trace export is established. |
| Lab Operations Board [request tracing](../examples/lab-operations-board/src/request_tracing.rs) and [Admin output](../examples/admin-dashboard/src/tracing_output.rs) | Default-off reference gives each request a safe explicit root, captures an approved span and Dispatch for the owned worker, and creates a worker child. Admin owns the namespace-filtered JSON subscriber. [Tests](../examples/lab-operations-board/src/tests/request_trace_tests.rs) distinguish concurrent roots, dropped futures, worker completion, privacy and diagnostic failure. Caller trace context is excluded. |
| YT-313 [native logging](LOGGING.md) and [YT-322 integrated sample](../examples/observability-sample/README.md) | Logging already accepts explicitly selected request, trace and span ID fields. The sample owns the subscriber and captures only the selected outcome field. It has local logging, metrics and health observations with a synthetic dependency. Its existing qualification establishes neither cross-service propagation nor exported span identity. |

Both application references repeat request-to-worker context selection and
carry their diagnostics across execution boundaries. Their business outcomes
and worker permits have application-specific lifetimes. Keep those spans,
filters, worker logic and local RequestIds application-owned. A provider-local
`RequestId(pub u64)` can repeat across providers, replicas and restarts. It
remains useful alongside a distributed trace's distinct 128-bit trace ID and
64-bit span IDs. Neither identity carries authorization, tenant identity,
idempotency or durable audit meaning.

| Option | Evaluation |
| --- | --- |
| Application-local `tracing` spans and `Instrument` | Already useful and sufficient for local context. Keep as the dependency-light path. |
| Direct application `tracing` plus OpenTelemetry API, SDK and bridge | Maintained span model, sampling, export and W3C propagation. Suitable for direct composition. Every adopter still needs to choose safe peer boundaries, enforce strict bounded input and handle absent or filtered spans consistently. |
| Small optional Yetlet propagation and correlation helper around those libraries | Proposed for the first slice. Repeated context selection and logging-field needs justify qualifying a small shared boundary with two independent local peers. There is still no qualified real cross-service use or collector evidence, so scope stops at interoperability and local capture. |

If independent review finds the helper's safe boundary responsibilities can be
fulfilled just as simply in ordinary application composition, retain direct
application integration. Avoid a new telemetry framework or middleware engine.
The candidate follows [ADR 0005](adr/0005-opt-in-capability-modules.md) and
[ADR 0014](adr/0014-layered-host-resource-lifecycle.md).

## Feature and API boundary

Propose native `distributed-tracing` and `yetlet::distributed_tracing` inside
`yetlet`, independently of `web`, `request-id`, `logging`, `metrics`, `health`
and `management`. Gate the module and optional dependencies outside `wasm32`.
Use the existing `tracing` 0.1.44 dependency, `opentelemetry = 0.33.1` and
`opentelemetry_sdk = 0.33.1` (both exact, default features disabled, `trace`
only), and `tracing-opentelemetry = 0.34.0` (exact, defaults disabled). Source
metadata confirms compatible requirements: SDK requires API `^0.33.1` and
bridge requires API `^0.33.0`, with Rust 1.75 minimum for these releases.
The bridge uses `tracing-subscriber` registry support. Disabling its defaults
excludes its optional metrics and tracing-log integration. The SDK trace
feature has additional random-ID, encoding and futures dependencies. The
existing workspace lock has no OpenTelemetry packages. Cargo package metadata
and upstream APIs support this proposal; a locked resolved dependency graph,
build and runtime behavior remain implementation gates.

Choose a narrow transport-independent surface with provisional names, using
borrowed raw header values and standard tracing spans. Its responsibilities are:

- Select an inbound policy (`Restart` by default or explicit `ContinueTrusted`)
  and apply the chosen parent to a new `tracing::Span`. Return a bounded typed
  disposition for continued, missing, invalid or intentionally ignored context.
  Separately report instrumentation unavailable or parent assignment failure.
- Read a validated pair of trace and span IDs from a selected local span,
  using `OpenTelemetrySpanExt::context()` after parent selection. The pair
  supports canonical fixed-width lowercase hex display for approved log fields.
- Produce an optional single outgoing `traceparent` from a caller-selected
  local `&tracing::Span` when the caller has explicitly approved the final
  destination. The caller may deliberately select `Span::current()` within
  its client span. Report lack of usable local context separately from policy
  denial. The application's HTTP client decides where to insert the header.

These operations need no injected runtime, provider, storage, HTTP client,
transport-specific middleware, global propagator or automatic subscriber.
Use finite error/disposition variants without raw header values or error chains.
Bridge calls may start a span and must occur in ordinary application code;
keep them out of subscriber layer callbacks to avoid lock re-entry. When a span
is disabled, the bridge layer is absent or filters out that span, or its
context is invalid, return unavailable and omit trace/span fields and outgoing
context. Report a late parent assignment failure and suppress use of that
span as an accepted propagated context. Do not fabricate IDs or fall back to
an unrelated ambient span. A valid unsampled span can still have correlation
IDs, and its use does not establish that a trace was exported.

The [bridge API](https://docs.rs/tracing-opentelemetry/0.34.0/tracing_opentelemetry/trait.OpenTelemetrySpanExt.html)
supports `set_parent` before span activation and `context` for reading span
context. Both the assignment result and presence of valid local context must
be checked (a filtered layer may have no per-span bridge data).

## Trust and wire contract

Use the maintained OpenTelemetry SDK
[`TraceContextPropagator`](https://docs.rs/opentelemetry_sdk/latest/opentelemetry_sdk/propagation/struct.TraceContextPropagator.html)
and the [W3C Trace Context](https://www.w3.org/TR/trace-context/) format. The
first slice deliberately accepts only the version `00` `traceparent` subset.
The helper supplies the strict envelope check because the maintained parser
also accepts forms beyond this policy. It uses the maintained propagator for
ID decoding, flags and encoding.

- A public, unknown or otherwise unapproved inbound peer always starts a clean
  local root, including when a valid header requests sampling. Continuing a
  remote parent requires an explicit application decision based on a trusted
  peer relationship and ingress policy. A header, local address or trace ID
  alone cannot establish trust.
- Accept at most one case-insensitively located header value on continued-peer
  ingress. The caller must expose the individual values rather than supplying
  a map that hides duplicates. Inspect at most two values to detect duplicates.
  Check the exact 55-byte ASCII length before allocation or parsing. Require
  `00-` followed by exactly 32 lowercase hexadecimal trace digits, a hyphen,
  16 lowercase hexadecimal parent digits, a hyphen, and two lowercase
  hexadecimal flag digits. Reject zero trace or parent IDs, non-ASCII/UTF-8
  values, uppercase, whitespace, combined comma values, unknown versions and
  suffixes. Reserved flag bits are ignored and cleared in the maintained
  propagator. Missing, duplicate, oversized and malformed input all select an
  empty parent context without changing the HTTP/business result. Keep finite
  disposition distinctions available for application diagnostics.
- Extract with `extract_with_context` from `Context::new()` using only the
  approved traceparent value. Never consult the ambient OpenTelemetry context.
  Supply no `tracestate` or `baggage` to extraction. Ignore both inbound
  regardless of size, presence or peer policy. The boundary selection creates
  a new span with `parent: None` and calls `set_parent` with the selected
  remote context or clean empty context before entering, accessing context,
  creating children or recording correlation fields. Immediately check the
  assignment result and read the span's context to confirm valid local IDs
  (`is_valid()` and a non-remote span context).
  If the span lacks per-layer bridge data or usable local context, return the
  unavailable disposition even when `set_parent` returned success. This prevents
  unrelated local parent selection and ambient trace leakage on invalid input.
- Outbound injection is explicit and per destination, including redirect or
  retry targets. Read the caller's selected span's valid local OpenTelemetry
  context without an ambient lookup. Rebuild the serialization context from
  its IDs and sampled flag with empty trace state. Use the propagator with an
  injector that retains only
  the resulting `traceparent` value. The result is one canonical 55-byte
  version `00` header. The application builds or clears its outgoing carrier
  every time, removing stale `traceparent`, `tracestate` and `baggage` values
  before applying the authorized result. Denied destinations and missing or
  invalid context produce no propagation. Never replay an inbound header,
  blindly forward raw header maps, or automatically echo context on responses,
  SSR HTML, hydration, browser state or action payloads.

The selected policy is a diagnostic control at an application boundary. The
application still owns peer authentication, authorization, destination approval,
network policy and transport header limits, including any redirects. The
helper bounds its own traceparent inspection and retention; the HTTP parser's
capacity and request size remain host responsibilities.

## Sampling, privacy and lifecycle

Use an application-owned `SdkTracerProvider`, `tracing-opentelemetry` layer and
subscriber. Construct and retain the provider at startup and install the layer
only in explicitly enabled native application configuration. Select finite
service/resource identity and an explicit sampler. The remote sampled bit is
advisory. Public ingress restarts and local sampling can decline work even on
a continued remote trace. A parent-based sampler respecting a trusted remote
bit is an application choice, subject to local admission limits. A ratio
sampler does not give a hard rate bound. The application must limit admitted
work/concurrent operations and newly recorded traces per scope if required by
its budget, and configure finite span attributes, events and links via SDK
`SpanLimits`. Limit sizes of approved values separately. Neither the ratio nor
SDK count limits alone bound process memory or arbitrary string values.

Select fixed names, span kinds and finite method/operation/outcome fields in an
approved instrumentation namespace. Set bridge filters coherently for parent
and child spans and configure its optional automatic location, thread and
error-to-exception metadata to avoid unnecessary or unsafe collection. Values
are chosen before emission, including for the bridge. The logging allowlist
is separate from the bridge's span attribute/event collection. Exclude raw
URI/query, request/response payloads and headers, SQL parameters, actor/session
identifiers, credentials, arbitrary errors, file contents and private business
values. Do not attach trace/span IDs as metric labels. These IDs can be
linkable even when valid. Applications own telemetry access, retention and
approved destinations.

Preserve [logging's](LOGGING.md) explicit `FieldPolicy` and `RecordLimits`.
Applications may declare `trace_id` and `span_id` as empty span fields, select
a parent, call the context helper, and then record both canonical values
before emitting the selected events. Include `request_id` only from the existing
trusted local provider, plus both trace fields explicitly in the allowlist.
Record the child span's own pair before child events so the nearest approved
context wins. Missing/filtered instrumentation must not present an inherited
parent's pair as the child's. Emit selected events without trace correlation
in a scope or policy where unavailable IDs cannot be inherited misleadingly.
No SDK logging layer change or automatic span lookup during capture is needed.
Unsampled IDs can correlate events locally without promising export.

Use the already established `Instrument` and explicit `Dispatch` patterns for
workers. Capture the selected span and its Dispatch while in scope; attach both
when polling a spawned future, and scope blocking work synchronously under the
captured Dispatch and an explicitly parented worker span. Keep entry guards
out of `.await`. Scope the instrumentation to the actual task lifetime so
concurrent, dropped and subsequent work cannot inherit another request's span
or subscriber. Propagate bounded, approved values only. Caller drop does not
cancel started blocking work. Report response construction, future drop and
worker completion separately; none establishes response-body delivery or a
durable business commit.

The SDK helper starts no background work and registers no global provider or
runtime. An application choosing an OpenTelemetry processor/exporter owns the
provider lifetime, delivery capacity and failure handling. For qualification
use a controlled, finite local `SpanExporter` with the maintained processor,
no network exporter. Select bounded span count and bounded test data size;
report saturation and keep the fixture free of independent buffering and I/O.
Where an application independently chooses a batch processor or network
exporter, it owns its one bounded queue, deadline, callbacks and cleanup. Stop
admission, await owned work, close spans and flush/shut down the provider on a
suitable caller thread with an explicit time budget and observed result. The
[HostGroup and resource lifecycle](adr/0014-layered-host-resource-lifecycle.md)
can sequence application-owned lifetimes. Provider shutdown timeouts cannot
interrupt arbitrary exporter callbacks. A stuck callback or incomplete release
requires explicit application handling. No new SDK lifecycle wrapper is needed
for this slice. Delivery is best-effort, and audit durability stays separate.

See the [OpenTelemetry trace data model](https://opentelemetry.io/docs/specs/otel/trace/data-model/)
for span/parent/resource semantics. Network export (including OTLP), collectors,
retry/queue infrastructure, automatic HTTP instrumentation, Browser tracing,
trace-state and baggage, distributed job linkage, query UI and production
qualification require separate real demand and decisions.

## Acceptance gates for the first implementation

These are future checks. Use existing SDK tests and local native HTTP fixtures,
with a bounded local exporter and actual independently owned subscribers and
providers. No new validation infrastructure is selected.

| Gate | Required evidence |
| --- | --- |
| T01 — Input and trust | Test absent, duplicate, oversize, short, invalid separators/hex/case/version, zero IDs, trailing bytes, whitespace, comma-combined and non-UTF-8 input. Verify canonical valid sampled and unsampled parents, reserved-bit masking, public restart even with valid sampled context, and clean fallback in a conflicting ambient tracing/OTel context. HTTP result remains unchanged. Inbound state and baggage never appear in selected/exported context. |
| T02 — Identity and outbound | With a configured layer, verify canonical, nonzero local trace/span IDs after parent assignment and distinct child IDs. Missing, disabled, filtered and unconfigured instrumentation produces no synthetic IDs or outgoing header. Reject unsafe late parent assignment. Prove valid unsampled context can propagate without a captured span. Exercise approved and denied destination handling, repeated writes with stale headers cleared, canonical single-header output, no raw state/baggage/echo and explicit selected-span output under unrelated ambient context. |
| T03 — Actual two-peer exchange | Run two independent native service contexts over real loopback HTTP with independent application-owned subscribers, local providers and bounded span capture. A's root and selected outgoing client span, B's trusted incoming server span and B's child share one trace ID with distinct span IDs and the correct exported parent chain. Check sender header equals its current client span, verify B's separate public-restart path has a new trace, and inspect captured span kind, identities, safe resource/attributes and successful shutdown. A synthetic local exchange proves wire behavior, not production interoperability or availability. |
| T04 — Execution and logging | Exercise selected worker spans using explicit Dispatch through an async task and blocking work, concurrent request roots, caller drop with started worker completion and subsequent unrelated work. Verify separate lifecycle outcomes and restored context. Compose with YT-313 logging, explicitly select the request/trace/span pair, check each appropriate event against its actual span and ensure exclusion of private markers, raw context and misleading IDs on unavailable paths. Validate ordinary disabled-path business behavior and unchanged local RequestId. |
| T05 — Cost and ownership | Use explicit local sampling (including rejection of a trusted sampled remote parent), bounded span/data limits and finite local export retention. Observe saturation with no unbounded growth or extra queue, normal explicit bounded provider flush/shutdown after work, and reported failure when controlled delivery fails. Show helper use without exporter or provider creation, and no automatic global subscriber/runtime/network setup. No throughput, whole-process-memory or arbitrary blocking-I/O guarantee is implied. |
| T06 — Independence and documentation | Capture locked pre/post native and Wasm normal/feature graphs for Core, Browser defaults/minimum and existing observability features. Check the explicit native feature and native logging combination, existing isolated feature builds and absent Wasm module/dependencies even when the feature is selected. Run applicable focused SDK tests, strict Clippy, format, documentation and release-doc checks. Review checkout-only guide/API entries, limits and sample-independent wiring against actual implementation. Record platform, exact source/version, command outcomes and limitations. |

A separate independent design PASS is required before any implementation. After
local T01–T06 qualification, independent implementation review and the separately
authorized guarded local SDK commit, extend YT-322 in a separate delivery. The
sample extension should demonstrate actual trace correlation alongside its
existing logging, metrics and health behavior. No sample change, network exporter,
publication, push or production claim is part of this design. Historical YT-123,
YT-182, YT-313 and YT-322 qualification scopes remain intact.

## Native implementation checkpoint — 2026-12-23

Independent design review passed with zero issues or required followups. The
retained reviewed candidate SHA-256 is
`2d272e93f670c24761cb75d2f0db87a9d1917e650d1e8e31fe1a9e925f82f4c8`.
The checkout adds the native-only `distributed-tracing` feature and
[`yetlet::distributed_tracing`](../crates/yetlet/src/distributed_tracing/mod.rs).
The [tracing guide](TRACING.md) shows the actual `apply_inbound`, `span_ids`
and `outgoing_traceparent` surface and application-owned setup. Resolution adds
OpenTelemetry API and SDK `0.33.1` (trace-only) and bridge `0.34.0` (defaults
disabled) to the lockfile, preserving existing package versions. The helper
owns no provider, exporter, subscriber, runtime or transport.

Local qualification used Ubuntu 26.04.1 LTS x86_64 GNU, Linux
7.0.0-48-generic, Rust/Cargo 1.99.0, checkout SDK `1.0.0-rc.9`, and base commit
`f5fcf3afb72e9ee094844d387712b8d5fd65e13c`. The post-change `Cargo.lock`
SHA-256 is `3ff6cf816ffa86d35c1da0c700c2622c6f48d333d0404bc8a5a71d66d47c2179`.
The retained local task receipts `f1`–`f4` bind the commands, exact source and
lock hashes, targets, outcomes and logs. Independent implementation review
passed with zero issues or required followups.

| Gate | Local qualification result |
| --- | --- |
| T01 | Seven focused [SDK unit tests](../crates/yetlet/src/distributed_tracing/tests.rs) passed in total. They cover strict version-00 grammar, malformed/oversized/duplicate input, bounded iterator inspection, sampled/unsampled and reserved-bit behavior, restart without inspecting values, and clean roots with conflicting ambient tracing and OpenTelemetry context. The [HTTP fixtures](../crates/yetlet/tests/distributed_tracing_http.rs) confirm absent, duplicate, malformed and public-restart dispositions still return HTTP 200 and the same body. Inbound state/baggage are absent from selected and captured context. |
| T02 | The same unit tests cover canonical nonzero local IDs, distinct child IDs, late assignment failure, disabled/absent/no-op/filtered bridge cases, selected-span identity under unrelated ambient context, and denial without activation. The HTTP fixture removes stale state, baggage and repeated traceparent values, then inserts one canonical approved header or clears the carrier on denial/unavailability. No context header is echoed. The local sampling test shows valid unsampled correlation and propagation without a captured span. |
| T03 | The actual loopback exchange with independent subscriber Dispatches and providers retained 2 spans at peer A and 6 at peer B without loss. Four spans establish the exported server/client/server/internal parent chain, one trace ID and four distinct span IDs. B observes A's exact selected client header. Public restart and the missing, duplicate and malformed routes produce distinct roots. Service resource names and fixed `method=GET` attributes are checked. Both listeners stop, join and rebind, then both providers flush and shut down successfully under the fixture's five-second budget. The peers are synthetic local services. |
| T04 | The [worker integration fixture](../crates/yetlet/tests/distributed_tracing_workers.rs) passed under `distributed-tracing,logging,request-id`. A real RequestIds boundary in the in-process HTTP router supports concurrent distinct roots, captured Dispatch through async and blocking work, caller drop after the worker starts, actual worker completion and restored unrelated context. Seven bounded JSON log records are delivered, including the async task/root, second response and blocking child with their true pairs. Filtered, unbridged and disabled spans supply no fabricated or inherited pair to the three separate unavailable diagnostics. Private sentinels and raw context are excluded. RequestIds 2 and 3 and the successful response status survive the enabled and disabled paths. The existing 7 RequestId and 17 logging tests also passed on their unchanged sources. |
| T05 | The four HTTP/capture tests passed. The fixture's explicit `AlwaysOff` sampler declines a trusted sampled parent while preserving valid local IDs and emitting an unsampled traceparent with no captured span. The independent finite exporter uses the maintained simple processor, with a one-attribute cap, fixed string lengths and zero event/link capacity. Capacity one retained one of three attempted exports and rejected two. Flush succeeds, and the fixture reports prior loss explicitly at shutdown, which returns an error. Normal provider release and the no-runtime carrier-clear case pass. The fixture has no additional delivery queue. These results do not establish throughput, a process-memory bound or an arbitrary callback cancellation guarantee. |
| T06 | All thirteen retained baseline normal/feature graphs were hash- and source-checked, and their locked post-change graphs matched byte-for-byte. These include native Core and Browser default/minimal, View, isolated logging/metrics/health/management, the combined native Web/observability/management selection, Wasm Browser default/minimal and the nine-package CI Wasm selection. Twelve native and six Wasm locked build checks passed, including native tracing alone and with logging. Explicit Wasm tracing has the same dependency-free graph as minimal Wasm Core and its sole module export is source-gated off Wasm. Final native tracing builds and existing logging/RequestId tests were rerun after the SDK source was finalized. Focused strict Clippy and format checks passed. The guide and checkout capability entry cover the actual opt-in API and ownership boundaries; documentation and release-doc command outcomes are retained in f4. |

The focused native test commands use `cargo test --locked --offline -p yetlet
--no-default-features --features distributed-tracing` with `--lib
distributed_tracing` (7 tests) and `--test distributed_tracing_http` (4 tests).
The combined `distributed-tracing,logging,request-id` selection passed
`--test distributed_tracing_workers` (1 test), `--test request_id_opt_in`
(7 tests) and `--lib logging::` (17 tests). Scoped Clippy with `-D warnings`
and package formatting passed. Exact graph comparisons, complete build
selections, feature-tree outputs and exit statuses are in the local f3
receipt.

This checkpoint qualifies the selected native local source and Wasm compile
isolation. Browser runtime, CSP, Windows runtime, network exporters, collector
interoperability, production capacity and availability, and SDK publication
remain separate gates. YT-322 and the application references retain their
existing qualification. YT-323 queues the separate sample extension after the
authorized guarded local SDK commit. It requires front-to-worker loopback
propagation, correlated structured logs, preserved metrics and health behavior,
local tests, CLI smoke and independent review. Sampling, limits and lifecycle
remain application-owned. External export is outside that sample scope.
