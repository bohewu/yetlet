# HostGroup Starter

Run a custom Host by itself, then add an HTTP service to the same
`HostGroup`. This standalone Cargo project requires Rust 1.99 or later and
uses Yetlet SDK `1.0.0-rc.3` from crates.io. Its lockfile goes with the sample
if you copy this directory out of the repository.

## Run the local Host

From the repository root, run the default configuration. It uses the Rust
standard library and Yetlet Core.

```sh
cargo run --locked --manifest-path examples/hostgroup/Cargo.toml
```

The group starts the Host, admits one local job, then shuts down and joins.

```text
local: started
local: sum = 10
local: stopping
host group: stopped
```

## Add an HTTP service

Enable `web` to add an API-only `WebHost` to the group and drive both
Hosts on the application's Tokio runtime.

```sh
cargo run --locked --manifest-path examples/hostgroup/Cargo.toml --features web
```

The server binds to an available loopback port. Copy the URL printed after
`GET` and request it from another terminal. Replace `PORT` below with the
printed port.

```sh
curl -i http://127.0.0.1:PORT/health
```

The endpoint returns HTTP 200 with the body `ok`. Press Ctrl+C in the
server terminal. The application requests group shutdown and keeps driving it
until both Hosts have joined. The last line is `host group: stopped`.

## Run a background worker

Run the [background worker example](examples/background-worker.rs) from the
repository root. The Web Host and a custom worker Host share one `HostGroup`
on the application's Tokio runtime. Each timed work unit increments a count
in memory.

```sh
cargo run --locked --manifest-path examples/hostgroup/Cargo.toml --features web --example background-worker
```

Set `url` to the printed loopback address, omitting `/status`. In a second
terminal, read the status and pause the worker.

```sh
url=http://127.0.0.1:PORT
curl "$url/status"
curl -fsS -H 'Content-Type: application/json' --data false "$url/worker"
curl "$url/status"
sleep 1
curl "$url/status"
```

Both requests after pausing return HTTP 200 with `Paused` and the same count.
Send `true` to resume. The status returns to `Running` and the count increases
from where it stopped.

```sh
curl -fsS -H 'Content-Type: application/json' --data true "$url/worker"
sleep 1
curl "$url/status"
```

The worker reports readiness when its task reaches the admission gate. It
starts counting only after the group admits work. Press Ctrl+C while running
or paused. Shutdown closes admission, wakes the worker and observes its
original Tokio task completion. The terminal prints `worker: joined` before
`host group: stopped`.

See the [sample source](src/main.rs), the [composition API guide](../../docs/API-REFERENCE.md#published-application-composition),
or the [source-checkout example with two managed Web services](../external-consumers/web-hosts/README.md).
