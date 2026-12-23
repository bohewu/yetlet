# Experimental native application logging (checkout)

YT-313 introduces an opt-in `yetlet::logging` module in the checkout. The
published SDK `1.0.0-rc.9` does not include this feature. Use a local checkout
path dependency and select `logging` explicitly on a native target. Core
continues to have empty default features, and existing Browser selections do
not acquire logging dependencies.

For example, if your application is adjacent to the Yetlet checkout:

```toml
[dependencies]
yetlet = { path = "../yetlet/crates/yetlet", default-features = false, features = ["logging"] }
tracing = "0.1.44"
tracing-subscriber = { version = "0.3.23", default-features = false, features = ["registry"] }
```

Check the SDK's native feature from the repository root with
`cargo check --locked -p yetlet --no-default-features --features logging`.

## Prepare and start

The application owns instrumentation, subscriber construction, filtering and
sink selection. `Logging::prepare` validates the configuration and returns an
inert owner, a tracing layer and a read-only status handle. It starts no worker
or destination I/O. The following fragment prepares one explicit stdout sink
and installs the layer in the application's native startup function:

```rust
use std::{task::Poll, time::Duration};
use tracing_subscriber::{filter::LevelFilter, prelude::*};
use yetlet::logging::{FieldPolicy, LogIdentity, Logging, RecordLimits, SinkLimits, SinkSpec};

let identity = LogIdentity::new("demo-service", "local", "run-123")?;
let policy = FieldPolicy {
    targets: &["demo"],
    events: &["started"],
    fields: &["request_id", "ready"],
};
let budget = Duration::from_secs(1);
let sink = SinkSpec::stdout("stdout", SinkLimits {
    records: 1024,
    bytes: 1024 * 1024,
    operation_budget: budget,
});
let (mut owner, layer, status) =
    Logging::prepare(identity, RecordLimits::default(), policy, vec![sink])?;
tracing_subscriber::registry()
    .with(layer.with_filter(LevelFilter::INFO))
    .try_init()?;

if let Poll::Ready(Ok(())) = owner.start_within(budget) {
    tracing::info!(target: "demo", event = "started", ready = true);
}
```

Use real application, instance and run identifiers selected at startup. Give
all three non-sensitive values and validate their lengths. Their presence gives
no authorization or trust. Keep the same owner after pending or failed startup
and drive cleanup even if service startup fails. Install the subscriber only
once, and retain other application tracing layers and their own filters as
needed.

Every captured record has `version = 1`, `application`, `instance`, `run`,
`timestamp_unix_ms` (UTC), `severity`, `component` (the target), `event` and
`attributes`. The event must have an allowed string name or an allowed static
callsite name. Capture uses exactly the approved targets and selected scalar
fields. Fields include strings, booleans and representable finite numbers.
`RecordLimits` limits selected field count, UTF-8 field and metadata sizes,
encoded bytes including the newline, retained span contexts and ancestor depth.
Event fields override inherited fields, with the nearest approved contiguous
ancestor first. An untracked ancestor ends the context walk. Optional
`request_id` must be an identifier or `u64`, and optional `trace_id` and
`span_id` must be explicit nonzero lowercase hex strings of 32 and 16 digits
respectively. Include these fields in `FieldPolicy` to capture them. Correlation
IDs appear at the record top level when present.

Choose approved fields that never carry secrets or private payloads. Raw
messages and unapproved fields are ignored, reserved envelope fields and invalid
selected values reject the event, and oversized events are dropped before
fan-out. The layer does not format arbitrary `Debug` or `Display` values.
A policy allowlist does not perform content-level redaction of approved strings.

## Destinations and observations

Each of 1–16 explicitly named sinks has a native worker and independent
`SinkLimits`. Records and bytes cover queued and in-flight work. Admission can
reject immediately due to capacity, closed state or contention. The aggregate
configuration ceilings are 1,048,576 records and 256 MiB of retained encoded
payload, with separate metadata overhead. The payload budget does not measure
process memory. An idle or blocked destination does not own another sink's queue.

`SinkSpec::custom(name, limits, sink)` accepts an application implementation
of `LogSink`. Its synchronous `write(&mut self, line: &[u8], budget: Duration)`
returns `WriteOutcome::Delivered`, `Failed` or `Uncertain`. The record is one
UTF-8 JSON line including its newline. Use `SinkError` for failures of
`acquire`, `flush` or `release`. Respect cooperative budgets and avoid a second
queue or detached work. One-shot writes are best-effort, without automatic
retry or delivery durability. `Delivered` reports full write acceptance;
flush and release have separate outcomes. An uncertain or partial write is
accounted as a failed record.

`status.capture()` reports invalid, oversized and omitted-context counts.
`status.sinks()` samples each destination's counters and observations in
configuration order. Accepted records equal delivered + failed + discarded +
pending; uncertain is a subset of failed, and contention a subset of rejected.
Pending includes the active write and its bytes. Attempts, retries (zero for
this slice), last delivery time, closed/saturated/failing state and separately
observed acquisition, flush and release outcomes are available. Samples are
bounded and per-sink, with sanitized reasons instead of raw callback errors.

SDK capture is suppressed across SDK layers on the owned worker thread during
sink callbacks and destruction, including unwinding. Other subscriber layers
remain active. The application owns its panic hook, other layers and downstream
sink diagnostics, including excluding any diagnostics from other threads from
all SDK capture policies. SDK field validation does not protect those outputs.

## Shut down the owner

On a blocking caller thread, `owner.start_within(budget)` can return
`Poll::Pending`; call it again on the same owner to resume acquisition, or begin
shutdown. `owner.shutdown_within(budget)` closes admission and returns
`yetlet::composition::ReleaseCompletion::Pending` or `Released(Result<_, _>)`.
The first direct shutdown budget sets the drain deadline. Later calls observe
the same cleanup, without resetting the deadline. Zero skips queued writes.
Retain the owner on `Pending`. Interpret a release error and the status outcomes
before claiming a successful shutdown.

For managed lifetime, place the inert owner in an existing `ResourceGroup`
using `with_managed_resource("logging", owner)` and let the `HostGroup` drive
its `ManagedResource` contract. The first managed release closes admission and
uses each sink's `operation_budget` as its total drain ceiling. The HostGroup's
per-poll observation budget is a nonblocking quantum and a zero quantum still
allows worker draining. Both paths preserve pending ownership until workers
have finished and been joined. Native stdout or custom I/O can remain blocked
past the budget; the SDK cannot interrupt it. Dropping a live owner closes
admission and joins synchronously, which can block indefinitely on stuck I/O.
The SDK does not detach workers.

## Existing native consumer

The [Production Starter](../examples/production-starter/README.md#run-with-existing-tools)
retains its application-owned JSON `fmt` subscriber by default. Follow its
settings and local startup preparation. To build and exercise its optional
SDK logging path from the repository root:

```bash
cargo build --locked --manifest-path examples/production-starter/Cargo.toml --features sdk-logging
cargo test --locked --manifest-path examples/production-starter/Cargo.toml --features sdk-logging
```

The [entry point](../examples/production-starter/src/main.rs) chooses
one output format, uses its existing logging-level setting, and retains the
owner through service and startup errors. An unresolved shutdown after the
one-second direct budget deliberately exits nonzero with a fixed diagnostic.
This is an application process policy for incomplete delivery. The default
subscriber remains the simpler path when bounded asynchronous delivery is not
needed.

See the [YT-313 design and local qualification](YT-313-LOGGING-DESIGN.md)
for test evidence and review status. OTLP, Loki, remote transport, retry
scheduling, durable audit and query/presentation need separate evaluation.
