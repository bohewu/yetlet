# Integrated native observability

This YT-322 sample with the YT-323 extension composes the experimental native
`logging`, `metrics`, `health`, `distributed-tracing` and `web` features of
Yetlet with default features disabled. All four observability features are
available in SDK `1.0.0-rc.10`. The sample runs from the source checkout and
owns its OTLP exporter and lifecycle.

## Run locally

From the repository root in the first terminal, run:

```sh
cargo run --locked -p yetlet-observability-sample > sample.jsonl
```

JSON log records go to stdout (redirected above to `sample.jsonl`). Startup
instructions, diagnostics and three OS-selected listener URLs appear on stderr.
The application serves `/work`, the private probe serves health and metrics,
and the private worker serves `/execute` for the application's outbound HTTP
call. In a second terminal, replace the following ports with the printed values
and run the checks:

```sh
app=http://127.0.0.1:APP_PORT/work
probe=http://127.0.0.1:PROBE_PORT
curl --noproxy '*' -i "$probe/health/live"
curl --noproxy '*' -i "$probe/health/ready"
curl --noproxy '*' -i "$app"
curl --noproxy '*' -i "$probe/metrics"
```

On healthy startup, both health endpoints return 200. A work request makes a
real HTTP call to the worker and returns 200 after about five seconds. While
that request occupies the single work slot, a second request returns 429 and
readiness stays at 200. The scrape returns Prometheus text (`text/plain; version=0.0.4; charset=utf-8`) with
`Cache-Control: no-store` and these families:

- `sample_work_total` counts requests by the fixed `outcome` values `ok`,
  `busy` and `unavailable`. Labelled series appear when first recorded.
- `sample_work_active` records admitted work in progress.
- `sample_work_duration_seconds` records completed healthy work duration as a
  histogram (finite buckets at 0.1, 1, 5 and 10 seconds).

## Inspect correlated logs

After a healthy work request, inspect its JSON log records (requires `jq`):

```sh
jq -c 'select(.event == "work" or .event == "worker") | {event, trace_id, span_id, attributes}' sample.jsonl
```

The `worker` completion and successful `work` event have the same 32-digit
lowercase hexadecimal `trace_id` and distinct 16-digit lowercase hexadecimal
`span_id` values. The `work` event retains its approved `outcome` attribute.
The full records also carry the `application`, `instance`, `run`, `severity`
and `component` envelope fields. Startup and drain events are process lifecycle
events outside the request trace.

Each public work request starts a new local root (`Restart`), even when its
caller supplies a `traceparent`. The healthy request creates a client child
span (`send`, parented to `front`) and a fresh outbound request to the fixed,
approved loopback worker. It sends the canonical `traceparent` generated for
that client span. The worker
applies `ContinueTrusted` under this sample's explicit local peer policy and
records its own server span. If context is unavailable, business work continues
without propagating or inventing correlation IDs. The request does not forward
arbitrary incoming headers, `tracestate`, `baggage` or payloads. Trace IDs stay
out of responses and metric labels.

## Export traces to a local Collector

The optional `otlp` feature sends traces to `http://127.0.0.1:14318/v1/traces`
using OTLP/HTTP with binary protobuf. The sample still writes logs to stdout
and serves metrics locally. Only this mode adds a `send` JSON event with the
client span's IDs. The default build has no OTLP exporter.

On a trusted Linux host with Docker and port 14318 free, start the pinned
Collector 0.167.0 from the repository root. The [configuration](collector.yaml)
binds only to loopback, disables internal metrics and prints detailed traces.

```sh
image=otel/opentelemetry-collector@sha256:5aa3a4501ec3748a48ec7bc1558ce8803d8250f3f859cd8fbc789f3f771dac83
docker run -d --rm --name yetlet-otel --network host \
  -v "$PWD/examples/observability-sample/collector.yaml:/etc/otelcol/config.yaml:ro" "$image"
docker logs yetlet-otel
```

Wait for the ready message. Use a clean OpenTelemetry environment. The sample
rejects `OTEL_EXPORTER_OTLP_HEADERS` and `OTEL_EXPORTER_OTLP_TRACES_HEADERS`
at startup to keep ambient credentials out of this local demo.

```sh
cargo run --locked -p yetlet-observability-sample --features otlp > sample.jsonl
```

Call `/work` once as above, then press Ctrl+C after the response and before
the 30-second batch timer fires. The sample flushes the pending batch and
prints flush and shutdown results and durations in microseconds on stderr.
Compare the Collector's `front`, `send` and `worker` IDs with the corresponding
`work`, `send` and `worker` log records, then stop the Collector.

```sh
docker logs yetlet-otel
jq -c 'select(.trace_id) | {event, trace_id, span_id}' sample.jsonl
docker stop yetlet-otel
```

Repeat with the Collector stopped. Work and health should still return 200.
A failed final flush reports `trace flush failed` and exits nonzero after
cleanup. An empty flush cannot reveal an earlier background delivery failure.
See the [live verification record](OTLP-VERIFICATION.md) for measured limits,
the stalled receiver case and the SDK adapter assessment.

## Dependency failure and recovery

Stop the first run with Ctrl+C, then start the sample with the synthetic
dependency unavailable:

```sh
cargo run --locked -p yetlet-observability-sample -- --dependency-down
```

Update the two URL variables using the new printed ports. Repeat the health,
work and scrape commands. Liveness returns 200, readiness returns 503 and the
work request returns 503. The `unavailable` outcome appears in both the
counter and the structured work log. The flag changes the simulated readiness
state and prevents the application from calling the local worker, which still
has its own bound listener.

Stop and restart without the flag to restore the healthy dependency. Refresh
the URLs and observe both health endpoints and new work returning 200. Each
process starts a new observability run. The HTTP tests cover failure and
recovery within the same run.

## Graceful drain

In a healthy run, start work in the second terminal:

```sh
curl --noproxy '*' -i "$app" &
work_pid=$!
```

Press Ctrl+C in the first terminal while this request is still running. In
the second terminal, immediately query readiness and await the work response:

```sh
curl --noproxy '*' -i "$probe/health/ready"
curl --noproxy '*' -i "$probe/health/live"
wait "$work_pid"
```

Readiness returns 503 and liveness returns 200 while drain is in progress.
The original admitted request completes with 200. The sample emits a `draining`
event. The worker and probe remain available through drain. All three listeners
close, then the tracing provider and logging owner shut down. The HTTP tests
exercise this timing deterministically.

## How it works

The [entry point](src/main.rs) owns the scoped tracing subscriber, event
allowlist and stdout sink. The sink retains up to 64 records and 64 KiB of
encoded payload, with a one-second operation budget. Capture is restricted to
target `sample`, events `started`, `work`, `worker`, `draining`,
`metrics_update_failed` and (with `otlp`) `send`, and the `outcome`, `trace_id`
and `span_id` fields. The
[metrics owner](src/metrics.rs) defines the finite schema, pairs active gauge
updates even on cancellation, and caps output at 4 KiB per scrape. Collection
failure returns HTTP 500 with `metrics unavailable`.

The application scopes the logging and [OpenTelemetry bridge](src/traces.rs)
layers to its own subscriber on the current-thread runtime. Its provider uses
an explicit `AlwaysOn` sampler for this single-slot demo and finite span limits
(two attributes per span, zero events and links).
The bridge captures only `sample` spans with approved fixed-width correlation
fields. The outbound HTTP client uses a fixed loopback URL, disables proxies,
redirects and retries, and applies a seven-second request timeout. The worker
has one work slot and a six-second work timeout. A bounded local span exporter
is used in tests to inspect parentage. The normal run installs no
exporter or global subscriber/provider.

The dependency is synthetic. Each readiness request reads its state with a
single atomic operation, captures the observation with a 1,000 ms TTL, and
evaluates it with current Web Host admission. Liveness remains independent of
the dependency. `HostGroup` owns Web Host startup and drain. The application
keeps the probe and worker available through drain, awaits all three listeners
and closes spans, then flushes its provider and gives shutdown any time
remaining in a one-second budget. The OTLP batch processor has a separate
five-second flush wait limit. The logging owner shuts down last.
It reports log loss or incomplete shutdown through fixed diagnostics.

All three listeners bind to `127.0.0.1` and use plain HTTP. Other local processes
can reach them. Keep the probe and worker listeners off public routes and reverse
proxies. The sample explicitly trusts local callers of its worker for trace
continuation and has no caller authentication. Run it only in a trusted local
environment. Use only approved, non-sensitive fields and fixed metric labels.
A bounded stdout sink delivers best-effort records, and its I/O can still block
during shutdown.

See the checkout guides for [logging](../../docs/LOGGING.md),
[metrics](../../docs/METRICS.md), [health](../../docs/HEALTH.md) and
[distributed tracing](../../docs/TRACING.md). Applications
that independently select `management` may project existing observations
through their own [management v1 provider](../../crates/yetlet/guides/management.md).
The sample remains local and synthetic.

## Verify

```sh
cargo build --locked -p yetlet-observability-sample
cargo test --locked -p yetlet-observability-sample
cargo clippy --locked -p yetlet-observability-sample --all-targets -- -D warnings
cargo fmt -p yetlet-observability-sample -- --check
```

YT-323 checkout qualification (2026-12-23, Ubuntu 26.04.1 LTS,
`x86_64-unknown-linux-gnu`, Rust 1.99.0, SDK and sample `1.0.0-rc.9`): locked
native build, strict package Clippy, formatting and all three
[loopback tests](src/tests.rs) passed. The tested source is based on
`b666d4c0b4efbedb6146b3421e95fc8c45e729eb`, with the six changed implementation
inputs identified by source checksum manifest SHA256
`1342d1767edb833aec04370749807d7b5305842cc1ed950c608719de048eedfb`.

- The tracing test verifies a fresh front root despite a supplied parent, the
  exact canonical header from the client child, the remote worker parent and
  a single trace across all three spans with distinct span IDs. It checks the
  correlated logs and excludes synthetic private input and unapproved headers.
- The other tests preserve same-run dependency recovery, overload, bounded
  metrics, route isolation and completion of admitted work through drain. All
  listeners rebind after normal shutdown and a simulated signal error.
- Direct invocations of the built `yetlet-observability-sample` binary with no
  arguments and with `--dependency-down` both passed. Healthy work returned
  200, contention 429 and held work 200 through drain with readiness 503 and
  liveness 200. The healthy run captured seven JSON records, including two
  matching worker/front trace pairs with distinct span IDs. The down run
  returned liveness 200, readiness and work 503, and three JSON records with
  the `unavailable` outcome. Both exited 0 after SIGINT, both processes were
  absent, all six ports rebound and the private-input marker was absent.

The original YT-323 qualification covers local native HTTP, trace correlation and process
lifecycle with synthetic work and a stdout sink. External exporters/collectors,
real dependencies, Windows, Browser/Wasm, CSP, production capacity and SDK
publication were outside that checkpoint.

Previous YT-322 checkpoint at `f5fcf3afb72e9ee094844d387712b8d5fd65e13c`
(2026-12-23, Ubuntu 26.04.1 x86_64,
Rust 1.99.0, checkout version `1.0.0-rc.9`): locked native build, strict
package Clippy, formatting and both then-current loopback tests passed.
The tests covered same-run dependency failure and recovery, overload, drain,
route isolation, bounded scrape output and listener closure after a signal
error. The CLI smoke exercised healthy and dependency-down runs, including
HTTP 503 readiness and HTTP 200 liveness during drain, seven approved JSON log
records without the synthetic private-input value, successful SIGINT exit and
reuse of both ports in each run. The scope is native local process and HTTP
behavior with a synthetic dependency and a stdout sink.
