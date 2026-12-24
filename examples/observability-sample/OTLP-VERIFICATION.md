# Observability Sample — local OTLP trace verification

On 2026-12-24 the sample delivered one complete three-span trace to a temporary
OpenTelemetry Collector. Work and health remained available when export failed.
This extends the local YT-323 evidence for the checkout only.

## Inputs and reproduction

- Ubuntu 26.04.1 LTS, x86_64, Docker Engine 29.10.2, Rust and Cargo 1.99.0.
  The unpublished sample and checkout SDK retain version `1.0.0-rc.9`.
  The code tested here adds the sample feature to integration commit
  `967240776e9f79d8a97e9cf9f6bde55697f4ed6e`. From the repository root,
  `sha256sum Cargo.lock examples/observability-sample/{Cargo.toml,collector.yaml,src/*.rs} | sha256sum`
  in Bash with C collation gives
  `1f8eeaaf4d142469cf8030dcbaca99301a69347e2eeceb71cfac8969b41e411b`.
- The upstream [OTLP exporter](https://docs.rs/opentelemetry-otlp/0.33.1/opentelemetry_otlp/#stability),
  OpenTelemetry API and SDK are 0.33.1. The trace exporter is beta.
  The bridge is `tracing-opentelemetry` 0.34.0. Only traces use OTLP.
  The exporter uses blocking Reqwest 0.13.5, separate from the existing async
  0.12.28 worker client. The endpoint is fixed to
  `http://127.0.0.1:14318/v1/traces` with OTLP/HTTP binary protobuf.
  Proxies, redirects and retries are disabled.
- The [run instructions](README.md#export-traces-to-a-local-collector) pin
  `otel/opentelemetry-collector:0.167.0` by digest. Docker reported
  `sha256:5aa3a4501ec3748a48ec7bc1558ce8803d8250f3f859cd8fbc789f3f771dac83`
  on linux/amd64. The image reported `otelcol version 0.167.0` and validated
  [collector.yaml](collector.yaml). Its sole pipeline connects the loopback
  HTTP receiver directly to the detailed debug exporter. No remote backend
  or persistent store was involved.

Build once with `cargo build --locked -p yetlet-observability-sample --features otlp`.
Run `"${CARGO_TARGET_DIR:-target}/debug/yetlet-observability-sample" > sample.jsonl`
in a fresh process for each case, retaining separate logs. Start with a ready
Collector, repeat with it stopped, then start it again and run
`docker pause yetlet-otel` before starting the third process. In each run use
the printed URLs, check health, perform one request and check metrics and
readiness again.

```sh
curl --noproxy '*' -i "$probe/health/live"
curl --noproxy '*' -i "$probe/health/ready"
curl --noproxy '*' -i "$app" \
  -H 'traceparent: 00-0123456789abcdef0123456789abcdef-1234567890abcdef-01' \
  -H 'baggage: secret=private_input'
curl --noproxy '*' -i "$probe/metrics"
curl --noproxy '*' -i "$probe/health/ready"
```

Send SIGINT immediately after the checks, before the 30-second timer. Inspect
stdout and stderr. Read `docker logs yetlet-otel` before stopping the healthy
Collector. For the paused case, wait for the sample to exit, read the logs,
run `docker unpause yetlet-otel`, inspect the logs again and finish with
`docker stop yetlet-otel`. Use only synthetic data on a trusted local machine.

## Receiver and log evidence

The healthy Collector reported one resource with
`service.name=yetlet-observability-sample`, instrumentation scope `sample`
and three spans. The receiver and all three JSON events shared trace
`e2567046cf7fa37a200456bdf21f8065`. The supplied parent trace ID and synthetic
baggage marker were absent from the received data and stdout.

| Received span | Kind | Span ID in Collector and stdout | Collector parent ID | JSON event |
|---|---|---|---|---|
| front | Server | `d94f6f7eb29cf80c` | empty | work |
| send | Client | `470b588ed461dbd7` | `d94f6f7eb29cf80c` | send |
| worker | Server | `81cbb403536f2cb3` | `470b588ed461dbd7` | worker |

Every run returned HTTP 200 for both probes, work and the scrape. The work
counter recorded one `ok` and the active gauge returned to zero. Each OTLP run
wrote five JSON records, including uncorrelated startup and drain events.
The default build wrote four records and made no connection to port 14318.

## Failure and lifecycle results

The sample measured synchronous calls with Rust `Instant`. A parent process
timed SIGINT to observed exit with a monotonic clock and an eight-second wait
limit after the completed request. Local `strace` observed `connect` and
`getsockopt` for the failure and default runs. These are single observations
including scheduling and tracing overhead.

| Collector state | Final flush | Provider shutdown | SIGINT to exit | Exit code |
|---|---:|---:|---:|---:|
| Ready | OK, 5.001 ms | OK, 1.009 ms | 15.473 ms | 0 |
| Stopped | Failed, 4.676 ms | OK, 1.994 ms | 15.794 ms | 1 |
| Paused | Failed, 403.431 ms | OK, 3.077 ms | 419.229 ms | 1 |
| Export disabled | Uninstrumented | Uninstrumented | 7.708 ms | 0 |

Both failures produced `flush_ok=false`, `shutdown_ok=true` and
`trace flush failed`. The stopped endpoint refused the only connection
(`ECONNREFUSED`). The paused endpoint completed one TCP connection and sent
no timely response. Its logs showed no trace before resume. After resume the
Collector decoded all three spans of `eed8c4871e4d76020557cd3b2621d7b5`,
matching stdout. A timeout leaves delivery uncertain even after the client
has exited. A separate startup with a synthetic OTLP trace header setting
exited 1 before serving, without printing its value.

The [sample](src/traces.rs) sets a 400 ms HTTP timeout and a 64-span queue
and batch limit. Its [batch processor](https://docs.rs/opentelemetry_sdk/0.33.1/opentelemetry_sdk/trace/struct.BatchSpanProcessor.html)
exports on a dedicated thread. The application awaits blocking setup and
finalization off the current-thread Tokio executor. After listener drain and
subscriber removal it calls `force_flush` and then `shutdown_with_timeout`
even on flush failure, followed by logging shutdown. The SDK's flush wait
limit is five seconds. Shutdown gets the remainder of one second after flush,
floored at zero. The one-second budget cannot interrupt flush. Scheduling,
thread joins, drain and stdout I/O preclude a hard process deadline.

These runs exercised a single pending batch per process. Shutdown success
alone gives no receipt of delivery. Earlier timer or size-triggered failures,
queue loss and partial rejection cannot be inferred from a successful final
flush. There is no durable retry or exactly-once guarantee. All four processes
exited, their twelve listener ports rebound, and both temporary containers,
Collector processes and the listener on 14318 were absent after cleanup.

## Isolation and adapter decision

Locked native builds and all three loopback tests passed with and without
`--features otlp`. Strict all-target package Clippy passed in both modes.
Package formatting passed. Locked metadata resolved the OTLP selection.
The default sample's normal dependency tree excluded the exporter, protobuf
and the second HTTP client version.

For both `yetlet` and `yetlet-browser`, `cargo check --locked --lib` and
`cargo tree --locked -e normal` used each of `--target x86_64-unknown-linux-gnu`
and `--target wasm32-unknown-unknown`, with defaults and with
`--no-default-features`. All eight checks passed. The eight trees matched
both the integration commit and the pre-integration baseline
`e81f79c51c3c238bcf1a4ddcd6b30b0b951f3f49` byte for byte. This covers compile
and dependency isolation only. Browser execution, CSP, Windows, production
capacity and publication remain unverified here.

**No Yetlet SDK adapter is needed for this sample.** Existing propagation
and ID helpers work with the upstream exporter. The application selects the
destination, transport, limits and failure policy and owns the provider and
shutdown. A shared adapter would need a separate demonstrated reuse case.
