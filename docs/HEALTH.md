# Experimental native application health (checkout)

YT-315 adds the optional native `yetlet::health` evaluator in the checkout.
The published SDK `1.0.0-rc.9` does not include this feature. Select `health`
explicitly with a local checkout path dependency on a native target. Core
keeps empty default features, and the native health module has no external
normal dependencies. Existing Browser and Wasm selections do not expose it.

```toml
[dependencies]
yetlet = { path = "../yetlet/crates/yetlet", default-features = false, features = ["health"] }
```

The application owns the checks, their deadlines and resource lifetime, and
supplies admission, completed observations and evaluation time. The evaluator
is passive. It starts no runtime, checks, retries, workers, scheduler or HTTP
listener. An ordinary application or HostGroup can retain the health run as
application-owned state.

## Declare and evaluate health

`HealthRun::new` checks a bounded, immutable roster and starts a private local
run. A required dependency accepts a fresh `Healthy` by default. Use
`.allow_degraded()` on a required declaration only if degraded operation can
still serve correctly. Optional dependencies report their outcomes without
blocking readiness. An empty roster supports admission-only evaluation.

```rust
use std::time::Instant;
use yetlet::health::{Admission, DependencySpec, HealthError, HealthRun, Readiness, Verdict};

fn example() -> Result<(), HealthError> {
    let run = HealthRun::new(&[
        DependencySpec::required("store", 1_000),
        DependencySpec::optional("index", 5_000),
    ])?;
    // In an application, execute the actual storage check within its own budget.
    let now = Instant::now();
    let samples = [run.observed("store", Verdict::Healthy, now)?];
    let report = run.evaluate(Admission::Open, &samples, now)?;
    assert_eq!(report.readiness, Readiness::Ready);
    Ok(())
}
```

The literals above illustrate the data path with a synthetic observation and
open admission. Real callers use the actual verdict, monotonic completion time
and current gate state. Construct the run before starting checks and capture
its clone with each attempt. Recreate the owner for a new application run.
A previous-run sample cannot become evidence for a new run.

Declare no more than 128 dependencies. IDs are unique, case-sensitive ASCII,
1–64 bytes, with an alphanumeric initial character and alphanumerics, `.`, `_`
or `-` thereafter. Reserve `self` for an explicit instance aggregate. Set a
TTL of 1–86,400,000 ms per source. Use only application-approved IDs. Evaluation
accepts at most one sample for each declared dependency and rejects duplicate,
undeclared or foreign-run inputs. Treat an evaluation error as not ready.

Readiness is ready only with `Admission::Open` and every required dependency
fresh and accepted by its declared policy. `Report` includes `admission`,
`readiness` and `dependencies` in declaration order, each with its ID, TTL and
outcome.

| Outcome | Meaning and effect for a required dependency |
| --- | --- |
| Observed `Healthy`, fresh | Ready if the other conditions pass. |
| Observed `Degraded`, fresh | Pass only with explicit degraded acceptance. |
| Observed `Unhealthy` or `Unknown` | Not ready. `Unknown` is a completed inconclusive observation. |
| Observed verdict with stale or unknown freshness | Not ready. Preserve the verdict separately from the freshness. |
| Missing | No current sample for the declared ID. Not ready. |
| Unavailable | Acquisition failed (`Timeout`, `Capacity`, `SourceUnavailable`, `ClockUnknown`). Not ready. |
| Unsupported | `NotApplicable` or `NotInstrumented`. Not ready. |

Samples supplied by `run.observed`, `run.unavailable` and `run.unsupported`
retain their run identity and declared ID. A check that establishes dependency
failure can return `Unhealthy`. A check that fails to obtain a verdict returns
unavailable. If an app retains samples, it owns attempt ordering, replaces
older evidence on a newer applicable failed attempt and ignores superseded
completions. The evaluator keeps no cache. A started blocking call must retain
its permit and resource ownership through actual completion even after the
caller deadline. Set deadlines and bounded acquisition policy in the app;
represent refusals, timeouts and missing observations without a queued retry.

## Freshness, admission and liveness

An observed sample's monotonic age is rounded up to milliseconds, with checked
arithmetic. An age equal to or greater than the source TTL is stale. A sample
before run start, in the future relative to evaluation, or with unrepresentable
age has unknown freshness. The application invalidates or refreshes samples
when source timing, suspension or clock continuity cannot establish a safe
bound. UTC timestamps for external observation remain application-owned.

A ready report describes a decision instant. Re-evaluate at use with current
admission and time. Managed Web uses `WebHandle::is_admitting()` combined with
any application gates. Host initialization (`is_ready()`) can complete before
the whole group admits work. Recheck admission after awaits and immediately
before evaluation and response. Closed or unknown admission prevents readiness;
capacity-only rejection may occur while admission remains open. The original
admission guard still governs the next request. A drain can close admission
while already admitted work finishes.

Supply `Liveness` independently (`Live`, `NotLive`, `Unknown`) from a current
local application signal. Keep that signal responsive without waiting for
dependencies or consuming business permits. Dependency failure, overload and
drain alone do not establish failed liveness. Applications own listener and
route exposure, authorization, probe frequency, HTTP response mapping and
shutdown policy. Expose only approved identifiers and bounded classifications.
Avoid returning credentials, paths, SQL, raw errors or request payloads.

## Management v1 provider output

An app that independently selects `management` can project current-run health
through the existing [management v1 provider API](../crates/yetlet/guides/management.md#observations-and-collections).
The projection is application-owned. Use the following mapping for approved
resource and source IDs:

| Evaluated local evidence | Management `Observation` and `Item::health` |
| --- | --- |
| Observed verdict with known timing, fresh or stale | `observed(source, sampled_at, age_ms, ttl_ms)` with matching `Some(Health)` including `Unknown`. |
| Missing or discarded previous-run sample | `unavailable` with `SampleMissing`, `None`. |
| Timeout, capacity, source unavailable | `unavailable` with `SourceUnavailable`, `None`. |
| Unknown timing | `unavailable` with `ClockUnknown`, `None`. |
| Unsupported | `unsupported` with matching `NotApplicable` or `NotInstrumented`, `None`. |

Use the actual UTC sample timestamp and a conservative monotonic age through
serialization (including encoding delay), keeping the original source TTL.
When elapsed age or UTC time cannot be established, emit `ClockUnknown`.
Keep `served_at` and membership timing independent of dependency sample time.
A management read uses already recorded observations and does not initiate
probes. Stale healthy evidence remains stale, and a management HTTP 200 is
independent of successful readiness.

Apply current grants before enumeration, counting and aggregation. Complete
coverage needs actual complete authorized membership and all applicable
keys; missing samples may appear as unavailable rows. Incomplete or unavailable
membership requires matching partial or unavailable coverage. Follow the v1
record, byte, timing and scope limits. Use `self` or an aggregate only with
explicit authority and its own meaningful observation. Health values do not
convey authority or establish admission, liveness or restart policy.

## Existing native consumers

The [Production Starter](../examples/production-starter/README.md) preserves
its direct application-owned path by default and optionally uses `sdk-health`
for the same dependency-aware readiness. From the repository root:

```bash
cargo test --locked --manifest-path examples/production-starter/Cargo.toml
cargo test --locked --manifest-path examples/production-starter/Cargo.toml --features sdk-health
```

Both paths keep `/health/live` independent of storage and `/health/ready`
using actual admission, schema and read checks. SQL uses immediate bounded
permit acquisition and the app's one-second readiness caller budget. The SDK
path declares required `storage` with a 1,000 ms TTL measured from actual
completion. Ambiguous acquisition failures are `SourceUnavailable` and caller
timeouts are `Timeout`. Storage faults, capacity refusal, timeouts and drain
can fail readiness independently of liveness. A new successful check can
restore readiness while admission is open. Keep Starter's existing private
probe, readiness metrics, logs and lifecycle policy.

The [Private Readiness](../examples/private-readiness/README.md) sample uses
an empty roster for admission-only readiness on a separate loopback listener.
Its `/ready` route can report 200 during a competing workload request's 429,
and 503 during drain while the admitted request completes. It retains the
original WebHost/HostGroup admission and shutdown owners.

```bash
cargo test --locked -p yetlet-private-readiness -- --nocapture --test-threads=1
```

The [Lab Operations Board](../examples/lab-operations-board/src/lib.rs) is
another example of the existing application-owned pattern. Its dependency
failure affects `/readyz` independently of `/healthz`; its implementation
remains application-local.

See the [YT-315 design and qualification](YT-315-HEALTH-DESIGN.md) for the
acceptance gates and independent review status. The native first slice has no
automatic check graphs, remote exporters, deployment probe policy or production
availability claims. Distribution and integrated observability sample delivery
remain separate gates.
