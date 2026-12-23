# Integrated native observability

This YT-322 checkout sample composes the experimental native `logging`,
`metrics`, `health` and `web` features of Yetlet with default features
disabled. The published SDK `1.0.0-rc.9` does not include the three
observability features.

## Run locally

From the repository root in the first terminal, run:

```sh
cargo run --locked -p yetlet-observability-sample
```

JSON log records go to stdout. Startup instructions and the OS-selected
application and private probe URLs appear on stderr. In a second terminal,
replace the following ports with the printed values and run the checks:

```sh
app=http://127.0.0.1:APP_PORT/work
probe=http://127.0.0.1:PROBE_PORT
curl --noproxy '*' -i "$probe/health/live"
curl --noproxy '*' -i "$probe/health/ready"
curl --noproxy '*' -i "$app"
curl --noproxy '*' -i "$probe/metrics"
```

On healthy startup, both health endpoints return 200. A work request returns
200 after five seconds. While that request occupies the single work slot, a
second request returns 429 and readiness stays at 200. The scrape returns
Prometheus text (`text/plain; version=0.0.4; charset=utf-8`) with
`Cache-Control: no-store` and these families:

- `sample_work_total` counts requests by the fixed `outcome` values `ok`,
  `busy` and `unavailable`. Labelled series appear when first recorded.
- `sample_work_active` records admitted work in progress.
- `sample_work_duration_seconds` records completed healthy work duration as a
  histogram (finite buckets at 0.1, 1, 5 and 10 seconds).

On stdout, look for the `started` and `work` events with envelope fields
including `application`, `instance`, `run`, `severity` and `component` and
the work event's approved `outcome` attribute.

## Dependency failure and recovery

Stop the first run with Ctrl+C, then start the sample with the synthetic
dependency unavailable:

```sh
cargo run --locked -p yetlet-observability-sample -- --dependency-down
```

Update the two URL variables using the new printed ports. Repeat the health,
work and scrape commands. Liveness returns 200, readiness returns 503 and the
work request returns 503. The `unavailable` outcome appears in both the
counter and the structured work log.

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
event and closes both listeners and its logging owner. The probe closes once
drain finishes. The HTTP tests exercise this timing deterministically.

## How it works

The [entry point](src/main.rs) owns the scoped tracing subscriber, event
allowlist and stdout sink. The sink retains up to 64 records and 64 KiB of
encoded payload, with a one-second operation budget. Capture is restricted to
target `sample`, events `started`, `work`, `draining` and
`metrics_update_failed`, and the `outcome` field. The
[metrics owner](src/metrics.rs) defines the finite schema, pairs active gauge
updates even on cancellation, and caps output at 4 KiB per scrape. Collection
failure returns HTTP 500 with `metrics unavailable`.

The dependency is synthetic. Each readiness request reads its state with a
single atomic operation, captures the observation with a 1,000 ms TTL, and
evaluates it with current Web Host admission. Liveness remains independent of
the dependency. `HostGroup` owns Web Host startup and drain. The application
keeps the probe available through drain, awaits both listeners, then shuts
down the separately managed logging owner. It reports log loss or incomplete
shutdown through fixed diagnostics.

Both listeners bind to `127.0.0.1` and use plain HTTP. Other local processes
can reach them. Keep the probe listener off public routes and reverse proxies.
The sample has no caller authentication. Use only approved, non-sensitive
fields and fixed metric labels. A bounded stdout sink delivers best-effort
records, and its I/O can still block during shutdown.

See the checkout guides for [logging](../../docs/LOGGING.md),
[metrics](../../docs/METRICS.md) and [health](../../docs/HEALTH.md). Applications
that independently select `management` may project existing observations
through their own [management v1 provider](../../crates/yetlet/guides/management.md).
The sample remains local and synthetic. Distributed tracing requires separate
YT-316 qualification.

## Verify

```sh
cargo build --locked -p yetlet-observability-sample
cargo test --locked -p yetlet-observability-sample
```

Local checkout qualification (2026-12-23, Ubuntu 26.04.1 x86_64,
Rust 1.99.0, checkout version `1.0.0-rc.9`): locked native build, strict
package Clippy, formatting and both [loopback tests](src/tests.rs) passed.
The tests cover same-run dependency failure and recovery, overload, drain,
route isolation, bounded scrape output and listener closure after a signal
error. The CLI smoke exercised healthy and dependency-down runs, including
HTTP 503 readiness and HTTP 200 liveness during drain, seven approved JSON log
records without the synthetic private-input value, successful SIGINT exit and
reuse of both ports in each run. The scope is native local process and HTTP
behavior with a synthetic dependency and a stdout sink.
