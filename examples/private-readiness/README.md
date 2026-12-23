# Private readiness during Web Host drain

This checkout sample serves work and readiness on two OS-selected loopback
ports. A supervisor can check whether the managed Web Host admits requests
even when the application listener has started draining.

## Run

Start the sample from the repository root in the first terminal.

```sh
cargo run -p yetlet-private-readiness --locked
```

In a second terminal, replace the two URLs below with the printed application
and probe URLs. Check for HTTP 200, then start a request in the background.

```sh
app=http://127.0.0.1:APP_PORT/work
probe=http://127.0.0.1:PROBE_PORT/ready
curl --noproxy '*' -i "$probe"
curl --noproxy '*' -i "$app" &
work_pid=$!
```

When the first terminal prints `Work admitted for 15 seconds`, run these
commands in the second terminal. The work slot is occupied, so the second
request gets 429 and readiness stays at 200.

```sh
curl --noproxy '*' -i "$app"
curl --noproxy '*' -i "$probe"
```

Press Ctrl+C in the first terminal while the first request is still running.
In the second terminal, check for 503, then wait for the original 200 response.

```sh
curl --noproxy '*' -i "$probe"
wait "$work_pid"
```

The probe closes as soon as drain finishes. If the first request finishes
before you check, restart the example or use the deterministic test below.

## How it works

The [application](src/main.rs) drives a Yetlet `WebHost` with `HostGroup`.
A one-permit semaphore limits `/work`. The separate Axum listener handles
`/ready` with the checkout's opt-in `health` feature. Its `HealthRun` has
an empty dependency list, so readiness follows the application Host's
current `WebHandle::is_admitting()` result.
Temporary slot exhaustion leaves admission open. Ctrl+C requests group
shutdown, closing admission while admitted work finishes. The application
keeps driving both servers until the group completes, then shuts down and
awaits the probe.

Both sockets bind to `127.0.0.1`. Other local processes can reach them.
Keep the probe off public routes and reverse proxies. This example checks
Host admission only. It does not check dependency health or authenticate
callers.

## Verify

```sh
cargo test --locked -p yetlet-private-readiness -- --nocapture --test-threads=1
```

The [HTTP test](src/tests.rs) uses notifications to hold work until it
observes the 503. It also checks normal service, overload, route isolation,
the original response and reuse of both ports after shutdown.
