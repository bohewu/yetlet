# Experimental native distributed tracing (checkout)

YT-316 adds the optional `yetlet::distributed_tracing` boundary in the
checkout. The published SDK `1.0.0-rc.9` does not include this capability.
Select `distributed-tracing` explicitly from a local path dependency on a
native target. Core has empty defaults, and the module and its dependencies
are native-only. Logging, metrics, health, Web and Browser are independently
selected features.

```toml
[dependencies]
yetlet = { path = "../yetlet/crates/yetlet", default-features = false, features = ["distributed-tracing"] }
tracing = { version = "0.1.44", default-features = false, features = ["std"] }
tracing-subscriber = { version = "0.3.23", default-features = false, features = ["registry"] }
opentelemetry = { version = "=0.33.1", default-features = false, features = ["trace"] }
opentelemetry_sdk = { version = "=0.33.1", default-features = false, features = ["trace"] }
tracing-opentelemetry = { version = "=0.34.0", default-features = false }
```

The helper uses maintained OpenTelemetry trace context and a tracing layer.
Applications construct and retain an `SdkTracerProvider`, its tracer, and a
subscriber with `tracing_opentelemetry::layer().with_tracer(tracer)`. Select an
explicit instrumentation namespace and coherent layer filters for root and
child spans. Construct a `Dispatch` from that subscriber and scope it to the
application's own work. Yetlet registers no global subscriber, propagator or
provider and starts no runtime, network exporter or background worker.

## Choose the inbound parent

Create a new root for each inbound operation under the application's selected
Dispatch. Use `parent: None` and apply the ingress decision once, before
entering the span, creating children, reading its context or recording
correlation IDs. Call the helpers in ordinary application code outside
subscriber callbacks.

```rust
use yetlet::distributed_tracing::{apply_inbound, InboundPolicy};

// Inside the application-selected subscriber scope.
let request = tracing::info_span!(parent: None, "request", otel.kind = "server");
let disposition = apply_inbound(&request, InboundPolicy::Restart, std::iter::empty());
let trace_root = disposition.is_ok().then_some(request);
```

`Restart` is the default for public and unapproved peers. Select
`ContinueTrusted` only after establishing an explicit trusted peer relationship
under the application's ingress policy. Supply an iterator over the original
individual byte values of the case-insensitive `traceparent` HTTP header.
Missing values yield an empty iterator. Preserve duplicate values instead of
combining them or selecting one. A header or trace ID establishes no identity
or access rights.

`apply_inbound` returns one of these finite `InboundDisposition` values when
usable local context was established:

| Result | Selected context |
| --- | --- |
| `Ignored` | Restart policy selects a clean local root. |
| `Missing` | Continued-peer policy received no value and selects a clean local root. |
| `Invalid` | Continued-peer context failed validation and selects a clean local root. |
| `Continued` | Valid trusted-peer parent selected. |

Continued-peer input accepts exactly one 55-byte, lowercase version-`00`
`traceparent` with nonzero trace and parent IDs. The helper looks at at most
two values, rejects malformed, oversized, duplicate and combined input, and
ignores reserved flag bits. Inbound `tracestate` and `baggage` are excluded.
The local context is selected independently of ambient OpenTelemetry or
tracing spans. The host owns request parser and header capacity limits.
Malformed or ignored tracing context remains a diagnostic disposition, with
normal request handling continuing under the application's own policy.

`TraceError::Unavailable` means usable instrumentation is absent, including
disabled spans and absent or filtering bridge layers. `TraceError::AlreadyStarted`
means parent assignment was too late. On either error discard the root for
correlation and propagation, and continue business work without its trace IDs.
The error variants carry no raw header data. The application may independently
record the finite disposition or error.

The wire format is a restricted subset of [W3C Trace Context](https://www.w3.org/TR/trace-context/).
See the [bridge parent and context API](https://docs.rs/tracing-opentelemetry/0.34.0/tracing_opentelemetry/trait.OpenTelemetrySpanExt.html)
for its activation boundary.

## Select an outbound client span

Under a successfully selected local context, create a child for the outbound
operation with an explicit parent and suitable span kind. The application
approves the final destination for context propagation. Destination policy is
evaluated for every request, retry and target change. Disable redirects by
default, or clear and re-evaluate context on each permitted redirect.

```rust
use yetlet::distributed_tracing::{outgoing_traceparent, Destination};

if let Some(request) = trace_root.as_ref() {
    let client = tracing::info_span!(parent: request, "dependency", otel.kind = "client");
    // After the application has approved the destination:
    let header = outgoing_traceparent(&client, Destination::Approved);
    // Use only an Ok(Some(value)) result to populate the clean carrier.
}
```

Construct a fresh outgoing carrier or remove all existing `traceparent`,
`tracestate` and `baggage` values on each send. Insert only the value from
`Ok(Some(value))`. `Destination::Denied` is the default and produces `Ok(None)`.
Any `Err` means propagation is unavailable. Approved propagation emits a single
canonical `traceparent` for the selected span, with only its current sampled
flag. It carries the independent span identity of the selected local client.
The application owns the HTTP request, transport and destination verification.
Avoid copying inbound headers or putting diagnostic IDs in responses, SSR HTML,
hydration, browser state or action payloads.

## Correlate application logs and workers

`span_ids(&span)` reads the selected local pair as `SpanIds` with OpenTelemetry
`trace_id` and `span_id` fields. Both support canonical lowercase hexadecimal
display (32 and 16 digits, respectively). A valid unsampled span still has IDs,
even without an exported record. Disabled, filtered and unavailable spans
cannot supply usable correlation. No synthetic IDs are created by the helper.

Applications that also select `logging` can declare `trace_id` and `span_id`
as empty tracing span fields. After successful parent selection, use
`span_ids`, format both values into strings and record them before selected
events are emitted. Include both fields in logging `FieldPolicy`, alongside
the approved `request_id` if the application also uses the existing
[`request-id` provider](../crates/yetlet/guides/request-id.md).
Local RequestId remains process/provider scoped. A child span must record its
own pair before child events. When a child has unavailable IDs, emit without
trace correlation using a scope or field policy that prevents its parent's
pair from being inherited. The application owns this choice. Use logging
`RecordLimits` and the same allowlist discipline as in the [logging guide](LOGGING.md).

Capture the selected tracing span and Dispatch together within their scope.
Use `future.instrument(span).with_subscriber(dispatch)` with
`tracing::Instrument` and `tracing::instrument::WithSubscriber` so both are
scoped to polling the spawned future. Keep entered span
guards out of `.await`. For synchronous blocking work, use
`tracing::dispatcher::with_default` around an explicitly parented worker span
and its actual work (`Span::in_scope`). The worker retains its instrumentation
through completion, even when the caller drops its future. Response construction,
caller drop and worker completion describe distinct outcomes. None confirms
response-body delivery or a durable business commit.

## Bound sampling, captured data and lifetime

Set bounded resource identity, finite operation names and explicit `Sampler`
and `SpanLimits` on the application-owned provider. Trusted remote sampling
requests are advisory; a local sampler can decline them. Ratio sampling and
count limits need complementary limits on admitted/concurrent work and field
value sizes. Configure bridge filters and automatic location, thread and
error-to-exception collection deliberately. Set only approved bounded values
before emission. The logging field allowlist applies to logs, independently of
the trace layer's span, event and attribute capture. Exclude raw headers,
URIs/queries, payloads, credentials, actor/session identifiers, SQL parameters,
raw errors and private business values. Trace IDs can be linkable and must
stay out of metric labels. Access, retention and destination policy are app
responsibilities.

If the application installs a processor/exporter, it owns the delivery capacity,
queue (if any), failure handling and shutdown. Use the provider's existing
processor without creating a second queue. Stop admission, await owned work,
close spans, then observe `provider.force_flush()` and
`provider.shutdown_with_timeout(remaining_budget)` on a
suitable caller thread within the application's cooperative budget. Retain
unresolved lifetime ownership. Existing [HostGroup and resource lifecycle](adr/0014-layered-host-resource-lifecycle.md)
can sequence these operations. Provider deadlines cannot interrupt arbitrary
exporter callbacks. Trace delivery is best-effort and audit durability is a
separate responsibility.

The [integrated native observability sample](../examples/observability-sample/README.md)
demonstrates local HTTP trace propagation and correlated JSON logs together
with metrics and health. It uses checkout features.

See the [YT-316 design and checkout qualification](YT-316-DISTRIBUTED-TRACING-DESIGN.md)
for the verified scope. Network exporters and collectors, automatic Web
instrumentation, Browser tracing, trace-state/baggage propagation, query UI and
production interoperability remain separate evaluations.
