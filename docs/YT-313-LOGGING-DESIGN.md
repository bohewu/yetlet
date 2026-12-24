# YT-313 — Optional application logging and delivery

**Decision scope (2026-12-23):** independent review passed for the first
Experimental logging design and acceptance contract, including the correction
for cross-sink diagnostic recursion. SDK rc.9 and the management provider
adoption gates passed before separate owner authorization of the native first
slice. The design and native first slice are Done after local qualification and
independent implementation review passed with zero issues or required followups.
The published SDK and CLI have no new logging API.

## Evidence and choice

The [settings and logging guide](SETTINGS-OPTIONS-LOGGING.md) already describes
application-owned `tracing`: Starter installs a JSON subscriber and emits
lifecycle, request and worker events; the native Admin example selects a
restricted target and propagates span context. Their implementations repeat
subscriber formatting and context selection, but deliberately choose different
filters and destinations. An independent application also demonstrates bounded
structured forwarding with approved destinations, failure counters and local
operational health. This supports evaluating shared event normalization and
bounded delivery. It does not establish a shared deployment configuration or
a second consumer for every external exporter.

| Approach | Evaluation |
| --- | --- |
| App-owned tracing subscriber and stdout | Existing minimal path; retain it. It provides useful diagnostics without an SDK feature. |
| Ecosystem nonblocking appender | Suitable for app-owned output buffering. Its line-count queue and worker guard require additional evidence for byte budgets, destination-specific outcomes and cooperative shutdown. |
| A small SDK tracing layer and bounded sink owner | Selected first candidate. Reuse tracing instrumentation, validate selected fields once and provide consistent sink admission and lifecycle evidence. |
| Established OpenTelemetry integration or Collector | Prefer for actual OTLP export demand. Evaluate the mature pipeline as its own delivery owner or a one-shot exporter; do not place two independently buffered retry pipelines in series. |
| Direct Loki adapter | Evaluate only on demonstrated direct-export demand. The common local record remains useful without Loki. |

References for the design choices are the [tracing Layer contract](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/layer/index.html),
[nonblocking appender contract](https://docs.rs/tracing-appender/latest/tracing_appender/non_blocking/index.html),
and [OpenTelemetry Logs SDK](https://opentelemetry.io/docs/specs/otel/logs/sdk/).
No new dependency was installed or selected at a release version during the
design review.

## Proposed first slice

Add a native-only opt-in `logging` feature and `yetlet::logging` module to the
existing `yetlet` package. Depend on compatible maintained `tracing`, a
minimal `tracing-subscriber` Layer/registry selection, and serialization only
as needed. Use an owned native worker for each configured sink. Keep Core
empty-default and Browser, View, Web, management and runtime feature selections
independent. No implicit network, runtime, global subscriber, logger or
configuration source is installed. The application's existing `tracing` calls
remain the instrumentation interface.

The following names describe the proposed interface rather than a frozen Rust
signature. Final signatures and dependency versions belong to implementation
review.

| Proposed component | Contract |
| --- | --- |
| `LogIdentity` | Validated application, instance and run identifiers configured once per owner. They identify observations and grant no authority. |
| `RecordLimits` and `FieldPolicy` | Explicit limits and an application-approved set of event/span targets and scalar field names. Validation rejects impossible or overflowing limits at configuration time. |
| `Logging::prepare(...)` | Creates an inert owner descriptor, attachable `LoggingLayer` and read-only status handle. No worker or I/O starts during construction. The app attaches the layer to an application-owned subscriber with its own per-layer filter. |
| `SinkSpec` / `LogSink` | A named destination, explicit limits and a worker-owned one-shot JSON record output seam. The SDK supplies a stdout sink. An app may supply an independently testable compatible sink. No ambient destination discovery. |
| `LoggingOwner` | Owns admission, all sink workers and their lifetime. Uses explicit acquisition and bounded shutdown, with an adapter to the existing managed resource contract if a HostGroup owns the resource. Direct native applications use the same owner operations without a mandatory HostGroup. |
| `LoggingStatus` | Read-only bounded per-destination counters and current delivery/lifecycle observations. It is not a metrics exporter or an advertised management capability. |

Applications choose the declared destinations and own subscriber setup,
filtering, credentials and deployment policy. No implicit default destination
is installed. A selected stdout sink produces one UTF-8 JSON record and newline
per event. Existing app-owned synchronous or ecosystem appenders remain valid.

## Record and capture contract

Use one versioned local JSON record shape. Every accepted record carries
application/instance/run identity, UTC event timestamp, severity, a bounded
component (instrumentation target), event name and selected scalar attributes. The component is an approved
static instrumentation target. The event name is an explicit approved string
field or an application-selected static callsite name; missing names reject
the event. Request correlation is optional. Trace and span IDs are optional
explicit context validated against the selected trace format; local tracing
span identifiers never become distributed trace IDs. Omit
unknown optional values. Reserve the envelope names and prevent attributes from
replacing them.

Only approved targets and fields may contribute data. Restrict approved field
values to strings, booleans and representable finite numeric scalars. Do not
format arbitrary `Debug`/`Display` values or errors, capture raw messages by
default, or collect headers, cookies, bodies, queries, settings, credentials or
ambient payloads. The application selects safe fields; SDK policy bounds and
rejects invalid approved values before fan-out. Ignore unapproved fields.
Reject an event with invalid required metadata, conflicting reserved fields or
an exceeded record bound; count the rejection without echoing its content.

Bound field count, field and metadata byte lengths, encoded record bytes,
tracked span contexts and captured ancestor depth. Capture only approved span
fields; cap retained span contexts and release them when spans close. If the
context limit is reached, new events can omit that context and record a bounded
diagnostic count. Event fields take precedence over same-name approved ancestor
attributes; nearest ancestor takes precedence over more distant context.
Identity and reserved metadata always originate from their explicit owner.
No unbounded formatting, event/span maps or unbounded recursive context walks.

## Admission, ownership and delivery

Each sink has an independent record and byte budget covering queued **and
in-flight** records. Validate finite, nonzero record/byte ceilings, the maximum number of sinks
and checked aggregate budgets before acquisition. Capture and sanitize once, encode through a bounded writer,
then admit immutable JSON bytes and fixed-size queue metadata to each selected
sink. A sink charges the full retained payload bytes even when the immutable
buffer is shared. The budget bounds retained payload and record counts, with
separately bounded metadata/worker overhead; it is not a process RSS estimate.
Temporary event capture is bounded per call.

Admission must never wait for a worker, blocked stdout, network, retry, I/O or
another sink. Reserve both count and bytes atomically or reject immediately;
release reservations on failed enqueue and every terminal outcome. Bound any
synchronization and report contention as an admission drop. Independent sinks
continue delivery when a different sink is full, slow or failed. Every sink
has one owner of its queue, active write and any future retry state.

Initial stdout and custom one-shot sink calls get a record and a caller-selected
operation budget. The worker calls the sink outside locks used for admission.
The sink reports complete acceptance, permanent failure or uncertain outcome;
the first slice does not retry ambiguous/partial writes or implement a retry
scheduler. The stdout acknowledgement means a complete record was written to
the configured local stream; flush outcomes are recorded separately. It is
best-effort delivery and does not establish durable storage. Accepted remote
records in a later adapter may be duplicated if an ambiguous transport failure
is retried under a separately bounded policy.

Capture-level counters distinguish invalid or oversized events and omitted
context before fan-out. Per-sink counters distinguish accepted and delivered
records, rejection before acceptance, discard after acceptance, terminal
failure, attempts and retries. Uncertain outcomes are terminal failures with a distinct bounded
reason; delivery counts are never inferred from queue admission. After
quiescence, accepted records equal delivered plus terminal failure plus
post-acceptance discards. While active, the remainder is pending, including
in-flight work. Count separately per sink; record retries and attempts as
attempt counts rather than additional records. Counters use nonwrapping
semantics; snapshots report current pending state, last successful delivery
and closed/saturated/failing state using sanitized reason codes. Suppress SDK
logging capture across all destinations during sink acquisition, write, flush
and release callbacks on owned workers, regardless of outcome. This scoped
suppression applies only to SDK logging layers; unrelated application layers
remain usable. First-slice custom sink calls are synchronous and must not
start detached emitters. A sink using other threads must reserve a diagnostic
target excluded from SDK capture. Do not publish sink failures as records
through the delivery owner.

Preparation validates only. Acquisition starts the selected workers once;
partial startup failure retains ownership until already acquired workers
are released. Before acquisition and after admission closes, capture cannot
queue work. Shutdown closes admission, requests bounded draining and flushing,
and returns completion only after owned workers finish. A blocked native
writer cannot be forcibly interrupted by this interface. On budget expiry,
return pending and retain the owner and charged in-flight work; on resumption,
finish cleanup or account for queued records discarded by the expired budget.
A caller may decide how to handle process termination. Never detach a worker
or claim successful flush on an unresolved write. The
[managed resource lifecycle](../crates/yetlet/src/composition/hosts/resources.rs)
provides the existing cooperative acquisition/release contract; both direct and
HostGroup integration must use the same owner state and completion semantics.

## External export gate

The first slice has no OTLP, Loki, Syslog, HTTP transport, network dependency,
disk spool, log rotation, retention, audit durability or log query surface.
Evaluate optional `logging-otlp` and `logging-loki` only against actual
consumer demand and independently reviewed dependency and delivery contracts.
A mature adapter that already owns queues and retries must satisfy equivalent
bounds, outcomes and shutdown; a one-shot adapter can use the common owner.
Do not duplicate buffers and retry policies or invent a protocol client when a
maintained integration satisfies the requirements.

Map approved application resource identity, severity, timestamp and valid
trace/span context to the [OpenTelemetry log data model](https://opentelemetry.io/docs/specs/otel/logs/data-model/).
A later OTLP adapter must account for rejected records and avoid retrying a
partial-success batch as specified by [OTLP](https://opentelemetry.io/docs/specs/otlp/).
For a later Loki sink choose only deliberately bounded source dimensions as
labels; instance, run, request and trace identifiers belong in structured
metadata or record fields according to [Loki label guidance](https://grafana.com/docs/loki/latest/get-started/labels/).
Destination profiles, secret references, verified TLS and credential handling
remain application-owned; no external adapter may expose private payloads or
credentials in event or sink diagnostics. Log storage/query and application
operator authorization remain separate responsibilities.

## Acceptance gates

Independent review accepted the design-evaluation scope and the owner later
authorized the first implementation slice. The following table preserves the
original acceptance contract. Actual local results follow it. Release requires
separate authorization.

| Case | Required evidence on the first candidate |
| --- | --- |
| L01: feature isolation | Default Core and existing Browser feature graphs and compilation remain unchanged. Native logging compiles explicitly with no Web, management, native TLS or async runtime dependency. |
| L02: application integration | At least one existing native example uses the layer with explicit subscriber/filter and owner. Disabled mode creates no worker and emits no SDK output. Existing tracing code and unrelated subscriber layers retain their behavior. |
| L03: validated record | Fixture verifies JSON newline shape, configured identity, UTC time, severity, selected context precedence, absent optional IDs, finite scalars, rejected reserved fields and exact encoded-size/field/span limits. |
| L04: safe data | Synthetic markers in unapproved fields, request data and credentials do not appear in sink output or status. Oversized/invalid selected values are rejected before delivery. Two sinks emit otherwise approved diagnostics during successful and failed writes and flush; one source event admits at most one record to each sink, while an unrelated application layer keeps receiving diagnostics. |
| L05: two independent sinks | Controlled local sink fixtures include one successful and one held or failing destination. The healthy sink continues; both record and byte saturation and in-flight reservations stay within each configured limit. No blocking in event admission. |
| L06: delivery accounting | Successful, rejected, failed, uncertain and shutdown-discard paths reconcile per-sink counts and byte reservations. No false delivered result or implicit retry for the first slice. A separate later adapter tests its actual retry and partial-success semantics. |
| L07: lifecycle | Explicit start, partial acquisition failure, admission closure, orderly drain, flush failure and blocked writer demonstrate bounded caller progress, pending ownership, recovery to released and no abandoned workers. Exercise the existing managed resource lifecycle using the same owner. |
| L08: reuse and performance | Compare the same consumer's prior and candidate wiring, dependency graph and bounded behavior. Record observed tradeoffs; do not replace plain application tracing without measurable shared value. |

Network adapter delivery later requires two local synthetic destinations with
verified TLS, destination approval, bounded attempts/backoff/deadlines, slow
and failed delivery, partial acknowledgements when applicable, bounded shutdown,
no credential leakage and feature isolation. These cases do not authorize
network adapters in the first slice.


## Native implementation checkpoint (2026-12-23)

The authorized first slice is implemented in `yetlet::logging` behind the
native-only `logging` feature. See the [checkout usage guide](LOGGING.md)
for actual signatures, record limits, explicit sink configuration and startup.
The [Production Starter entry point](../examples/production-starter/src/main.rs)
uses the same tracing instrumentation with explicit opt-in `sdk-logging` and
retains its ordinary JSON subscriber by default. No new feature is available
in the published rc.9 packages.

Two lifecycle details are important. Direct `shutdown_within` takes the drain
ceiling from its first caller's budget. Managed release takes the per-sink
`SinkLimits.operation_budget` as the drain ceiling and uses the HostGroup
poll's observation budget for cooperative observation, including zero. Neither
resets an established deadline. Both retain pending ownership and wait for the
worker to finish and join before reporting release. Native I/O can remain
blocked. `Drop` closes admission and joins synchronously, so it can block
indefinitely if a callback never returns. The SDK cannot detach the worker.
Capture suppression is scoped to SDK layers on the worker thread during
callbacks and sink destruction; unrelated subscriber layers, the application
panic hook and downstream sink output remain application responsibilities.

Local qualification uses Ubuntu 26.04.1 LTS x86_64, Rust/Cargo 1.99.0, the
`wasm32-unknown-unknown` compilation target and SDK checkout manifests still at
`1.0.0-rc.9`, over base commit `086dfadf49e2b248b3fe6683aa9d1140d886986e`.
The integrated source input manifest covered 22 matched files and has SHA-256
`1d5e5df16811ddd23ec57f664ecf38db9cce7561cf5f1b65c183f0b1e4331a1e`.
Starter version is `0.1.0`. The local qualification receipt identifies the
commands, original failures and corrections, exact source inputs and test
logs. Independent implementation review passed with zero issues or required
followups.

| Gate | Local qualification result |
| --- | --- |
| L01 | Seven locked SDK and Browser normal/feature dependency graphs matched the baseline byte-for-byte. Native Core and Browser default/minimum builds and the explicitly selected native logging-only build passed locked checks. Locked Wasm Browser minimum, SDK pair and existing CI consumer checks passed. Logging selects `tracing` 0.1.44, `tracing-subscriber` 0.3.23 and the existing optional `serde_json` 1.0.157, independent of Web, management, TLS and async runtime. Explicit Wasm logging graph contained only `yetlet`. |
| L02 | Starter passed 26 tests in each mode (13 unit and 13 HTTP/process). Local live, ready, unmatched and authenticated requests returned the expected 200, 200, 404 and 200. Generated request correlation was retained, the level filter worked, no synthetic private markers appeared, and normal SIGTERM returned exit 0. The default mode created no SDK logging worker or output. |
| L03–L04 | Eight focused capture tests verified versioned JSON lines, identity, UTC Unix milliseconds, field/context precedence and limits, reserved-field rejection, valid explicit IDs, omitted context and excluded private values. The two-sink callback test verified bounded cross-sink diagnostic suppression and continued delivery to an unrelated application layer. |
| L05–L06 | Controlled sinks demonstrated independent delivery under a held peer, count/byte bounds including in-flight work, contention and closed-admission rejection, nonwrapping counter reconciliation, uncertain writes, discards, separate flush result and zero retries. |
| L07 | Partial startup, orderly drain, held writer with pending shutdown, resumed release, direct zero-budget discard, managed zero-observation-budget draining and the existing HostGroup integration passed. All 17 SDK logging tests, 21 composition tests and 27 HostGroup tests passed. |
| L08 | Same-consumer wiring and local pressure comparison passed as described below. |

Workspace and explicit logging feature Clippy with `-D warnings`, both Starter
mode Clippy runs, SDK/workspace and Starter formatting checks passed. The
native logging, composition and HostGroup test selections used locked builds.
Earlier capture-compile, unwired lint and consumer dependency-resolution
failures were corrected before these integrated passes. The existing optional
SDK `serde_json` exact requirement required aligning Starter's lock patch from
1.0.154 to 1.0.157. Enabled mode adds SDK feature edges to packages already
selected by Starter and no additional package.

The same-consumer runtime comparison used debug builds and the aligned lock.
Before the first request, the ordinary subscriber used three process threads
and the enabled path four (two Tokio runtime workers in each). One smoke
snapshot contained ten INFO records per mode, with 2,113 bytes in the ordinary
format versus 2,822 bytes enabled. In one local loopback pressure run, the
stdout reader paused on a 4,096-byte pipe. With sequential requests and a
500 ms timeout, the ordinary path stalled after 14 completed requests and
exited 0 once the reader resumed. The enabled path completed 1,200 requests
without draining stdout. With the pipe still blocked during SIGTERM, Starter
reported `logging_shutdown_incomplete` and deliberately exited 1 after
1.016 seconds, with 13 records observed in the pipe. These were HTTP response
counts and observed output, not precise logger delivery/drop counts. Starter
used a 1,024-record, 1 MiB sink ceiling covering in-flight work and a one-second
operation and direct shutdown budget. This comparison demonstrates decoupled
request progress in that scenario at the cost of one worker, added wiring,
more JSON bytes and possible loss. Plain application tracing remains available.

The local checks establish the L01–L08 first-slice evidence only. They do not
qualify throughput, process memory, durability, Windows, Browser runtime, CSP,
hosted CI or publication. External export requires the separate reviewed gate
above. Metrics, Health and Management Client remain gated by the existing
priority and approval decisions.
