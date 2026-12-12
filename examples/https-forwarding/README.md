# HTTPS forwarding on loopback

This checkout sample routes a request to one of two HTTPS services by its
`Host` header. All three listeners bind to `127.0.0.1` on OS-selected ports.
The local client connects over plain HTTP. Only the outbound hop uses TLS.

## Run

From the repository root, start the example.

```sh
cargo run -p yetlet-https-forwarding --locked
```

Copy the printed URL into `url` in another terminal, replacing `PORT` with
the printed port. Both commands request `/`.

```sh
url=http://127.0.0.1:PORT/
curl --noproxy '*' -fsS -H 'Host: a.test' "$url"
curl --noproxy '*' -fsS -H 'Host: b.test' "$url"
```

| Exact Host | HTTPS origin name | Response line |
|---|---|---|
| `a.test` | `one.origin.test` | `from A` |
| `b.test` | `two.origin.test` | `from B` |

Press Ctrl-C in the first terminal to shut down the Yetlet `HostGroup`.

## Forwarding policy

The [handler](src/main.rs) maps each exact header value to a fixed name and
the bound port from its corresponding `WebHandle`. Unknown Hosts receive 421.
The handler always sends a fresh GET for `/` and ignores incoming query strings,
request bodies and other headers. It passes back only the status and streamed
body. This deliberately narrow example omits authentication and general proxy
behavior.

At startup, rcgen creates one CA and two leaf certificates in memory.
Each upstream uses `WebTls::fixed`. The application's
[reqwest client](https://docs.rs/reqwest/0.12.28/reqwest/struct.ClientBuilder.html)
resolves both names to loopback, verifies the certificate chain against only
that CA and checks the DNS name in the HTTPS URL. It disables proxies and
redirects. No system trust or hosts file changes are needed.

A ten-second total deadline covers the upstream request through body delivery.
Before headers arrive, a timeout produces 504 and other transport failures
produce 502. After headers, a body error ends the stream because the status
has already been sent. The handler connects `bytes_stream()` directly to
`Body::from_stream` so a slow reader can limit upstream progress as network
buffers fill.

## Verify

```sh
cargo test --locked -p yetlet-https-forwarding -- --test-threads=1 --nocapture
```

The [loopback tests](src/tests.rs) check both response bodies, routing
boundaries and two independent TLS failures. One origin has the right name
under an untrusted CA. The other uses the trusted CA with the wrong name.
A paused reader must stop a 64 MiB producer short of completion and receive
every byte after resuming. A four-second header stall exercises a shorter
300 ms deadline. The exact number of buffered chunks varies by system.
