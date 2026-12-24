# Experimental native application metrics (checkout)

YT-314 adds an optional native `yetlet::metrics` module in the checkout.
The published SDK `1.0.0-rc.9` does not include this feature. Select
`metrics` explicitly with a local checkout path dependency on a native target.
Core has empty default features and existing Browser selections do not acquire
metrics dependencies.

For example, if your application is adjacent to the Yetlet checkout:

```toml
[dependencies]
yetlet = { path = "../yetlet/crates/yetlet", default-features = false, features = ["metrics"] }
```

The registry uses the maintained Prometheus 0.14 scalar collectors and text
encoder with default backend features disabled. The application owns the
registry and all recording sites. It can
keep the registry as ordinary shared state for the lifetime of its application
or HostGroup. No global registry, worker, HTTP server or async runtime is
required. Build-time feature selection and runtime construction are separate
choices.

## Declare a bounded registry

Declare the schema before recording. Each family has a name, help text, base
unit, kind and finite, ordered label domains. Histograms also declare a
strictly increasing, nonempty list of finite nonnegative bucket boundaries.
Use conventional metric namespaces and count/unit suffixes for new families.
Preserve established metric names when migrating an existing consumer.

For example, the application can initialize a registry with a two-value
outcome domain, record a successful response and collect its local text
response with the following function:

```rust
use yetlet::metrics::{
    LabelDomain, MetricFamily, MetricKind, MetricsError, MetricsLimits,
    MetricsRegistry,
};

fn example() -> Result<Vec<u8>, MetricsError> {
    let registry = MetricsRegistry::new(MetricsLimits::default(), vec![
        MetricFamily {
            name: "demo_responses_total".into(),
            help: "Responses created".into(),
            unit: "count".into(),
            kind: MetricKind::Counter,
            labels: vec![LabelDomain {
                name: "outcome".into(),
                values: vec!["ok".into(), "error".into()],
            }],
        },
    ])?;

    let responses = registry.counter("demo_responses_total")?;
    responses.inc(&["ok"])?;
    assert_eq!(responses.get(&["ok"])?, Some(1));
    assert_eq!(responses.get(&["error"])?, None);
    registry.scrape()
}
```

Clone the registry or a typed handle to share that owner's state. Every
recording uses the label key order declared in its family; unlabelled
families take `&[]`. Family and unit identifiers use ASCII letters, digits
and underscores and cannot start with a digit. The unit records the
declared meaning; the application chooses the actual metric name.

The owner limits bound the complete declared space, including combinations
that have never received a recording. The hard ceilings are 64 families,
8,192 logical series, 16,384 exposed samples, 32 finite histogram buckets,
four labels per family, 128 bytes per name or label value, 256 bytes per help,
64 KiB of schema strings and 2 MiB of encoded output. Applications can choose
smaller limits. The logical series budget charges the full product of the
label domain sizes for each family; each histogram series charges its finite
buckets plus three samples (the `+Inf` bucket, sum and count). The encoding
budget covers a single response. These budgets do not estimate process
memory or constrain application-owned HTTP response concurrency.

Choose fixed, safe classifications such as method, status or outcome. Do not
use actual URLs, user/session/request/trace/run IDs, credentials, payloads or
raw errors as label or metadata values. Reserved labels and conflicting
family names are rejected, including the generated histogram names. Unknown
tuples, including an undeclared fallback, are rejected without rendering
their contents. The application's declared constants must themselves be safe.

## Record and scrape

Use `registry.counter(name)`, `gauge(name)` or `histogram(name)` to obtain
a typed recording handle. The owner creates labelled series on their first
accepted recording; unused tuples remain absent. Unlabelled counters and
histograms start empty, representing known zero activity since owner start.
`Counter::inc(labels)` and `add(labels, delta)` use nonnegative integer
increments. `Gauge::set(labels, value)` supplies or replaces a known initial
value; `add(labels, delta)` uses a signed integer. Initialize an active-work
gauge to zero and decrement it on cancellation or
completion only after a successful increment. The application owns this RAII
pairing. Counters, gauge magnitudes and histogram counts are bounded by
`9_007_199_254_740_991` (2^53 - 1). `Histogram::observe(labels, value)`
accepts finite nonnegative samples and keeps count, cumulative buckets and
finite sum coherent. The sum follows floating-point arithmetic. Counter and
gauge `get(labels)` return `Ok(None)` for an absent series without creating
one. Histogram results are available through collection.

A failed recording leaves the prior sample intact. Handle typed recording
errors at the application boundary and account for any gap without changing
the business outcome. Do not include raw sample values in failure diagnostics.

`MetricsRegistry::scrape()` admits one scrape at a time. Collection captures a coherent
owner snapshot; bounded text encoding then proceeds outside the owner lock.
Recording can continue during encoding. The result is complete Prometheus text
or a typed failure (including `MetricsError::Busy` or `ResponseTooLarge`).
Separate recording calls do not form a joint transaction.
The application owns the private endpoint, access policy, content type,
request timeouts and any returned response buffers. Restarting the application
with a new registry starts a new cumulative run.

## Sampling and management

Instrumented activity and independently sampled resource measurements have
different observation times. A successful scrape gathers a current owner
snapshot; it does not renew the source time of an earlier resource sample.
The application owns a stable source identity, current application/instance/run
identity, actual UTC sample time, monotonic elapsed timing, bounded cadence and
TTL. On a sampling failure preserve the prior valid measurement and its
original time. Represent missing and unsupported observations without a
fabricated zero. A sample whose age reaches its TTL is stale. A previous-run
sample is unavailable as current data. Keep resource freshness separate from
instrumented activity and health.

An application that independently selects `management` can project already
recorded values through the existing
[management v1 provider API](../crates/yetlet/guides/management.md). The four
resource keys are `CpuLimitMillicores`, `CpuUsageMillicores`,
`MemoryLimitBytes` and `MemoryUsedBytes`. CPU usage needs an actual mean
over a measured positive window; memory needs a declared accounting source.
Use checked nonnegative exact integers and the actual measurements, or the
existing unavailable/unsupported reasons. Preserve `sampled_at`, conservatively
rounded age (including serialization delay), TTL and current run identity.
Use `clock_unknown` when elapsed age is unknown.

Apply grant-scoped membership before enumeration or aggregation. Distinguish
complete, partial and unavailable coverage from sample freshness; authorized
resources with complete coverage expose all four keys even if individual
values are unavailable. Reads project existing observations and never need to
start sampling or probes. The registry does not select the management feature
or add a sampler.

## Existing native consumer

The [Production Starter](../examples/production-starter/README.md) retains
its application-local Prometheus recorder by default. Both configurations use
the application's existing instrumentation sites and one selected recorder.
Build and test the SDK metrics selection from the repository root with

```bash
cargo build --locked --manifest-path examples/production-starter/Cargo.toml --features sdk-metrics
cargo test --locked --manifest-path examples/production-starter/Cargo.toml --features sdk-metrics
```

Follow Starter's existing startup settings and set `APP_METRICS__ENABLED=true`
to enable local collection. A disabled endpoint
returns 404, including when the feature is selected at build time. Enabled
collection returns `text/plain; version=0.0.4; charset=utf-8` on success
or HTTP 500 with a fixed message on failure. The SDK adapter initializes the
active HTTP and SQL gauges to zero and readiness to -1 (unknown), and logs a
fixed diagnostic at most once per registry if a recording fails. The
[local collection reference](../examples/production-starter/deployment/telemetry/README.md)
has its own tighter response cap of 64 KiB. Preserve failed collection results
and the last valid sample when a response is over that limit or unavailable.

See the [YT-314 design and local qualification](YT-314-METRICS-DESIGN.md)
for the acceptance gates and review status. External export, remote ingestion,
storage, automatic resource sampling, health and query/presentation require
separate evaluation.
