# Experimental application management v1

The Experimental `management` feature selects only `dep:serde` and
exposes checked, transport-independent provider output in
`yetlet::management::v1`. The read protocol supplies a foundation for an
independent management Console consuming authorized application observations.
A consumer can implement the same wire contract in any language.

```toml
[dependencies]
yetlet = { version = "=1.0.0-rc.13", default-features = false, features = ["management"] }
serde_json = "1"
```

Applications own their listener, authorization, sampling, clocks, deadlines,
serialization budgets and lifecycle. Importing these types starts no services.
The feature supplies provider output only, without a client, authentication
adapter, action interface or deployment integration.

## Checked consumer

The separate, default-off `management-client` feature selects
`management` and `serde_json` and exposes
`yetlet::management::v1::client` on native and Wasm. It starts no transport
and handles no credentials.

1. Construct `client::StableTuple::new(application, group, instance)` from the
   approved enrollment. Pass the HTTP status, decoded body bytes and a reference
   to this tuple to `client::versions`. The result selects major 1 when available
   and identifies the current run. Compare it with the last run and invalidate
   prior-run samples on change.
2. Pass the status, bytes and a reference to that result's `identity` to
   `client::discovery`, then use `capability(id)` to find advertised grants.
   Check local authority separately. Extension metadata carries independent
   version lists. The application interprets extension payloads.
3. For the requested route use `client::inventory`, `client::health` or
   `client::resources` with the same identity. Each typed collection supplies
   its current scope, which supersedes discovery for that read. Recheck local
   permissions, including aggregate access. Discard mixed-run polls on
   `DecodeError::RunChanged`. A valid remote 406 yields `DecodeError::Remote`,
   distinct from `Incompatible` when negotiation finds no supported major.
4. Call `observation.freshness(elapsed, client_ttl_ms)` separately on membership
   and each row. Supply `Some(duration)` since request start through cache
   residence, or `None` when continuity is unknown. The latter yields
   `Freshness::Unavailable` and no `effective_age_ms`. Apply the retention and
   invalidation rules below, including on 401 or 403 even for a malformed body.

Bound decompression and reads before buffering. The decoders enforce
`client::BODY_LIMIT`, nesting, duplicate decoded keys and the limits below.
They accept unknown additive success fields and reject conflicting known
fields, explicit nulls for omitted protocol fields and excess rows. Only
decoder outputs have undergone these checks. Treat the public fields as
snapshots and keep endpoint selection, headers, TLS, credentials, scheduling,
backoff, storage and display policy in the application.

## Private HTTPS read profile

The caller explicitly enables a private HTTPS listener, enrolls one stable
tuple per approved origin and provisions trusted TLS identities, allowed
network peers and read credentials. The independent consumer verifies TLS
1.2 or newer, certificate trust and expected name or IP SAN, and restricts
requests to the approved origin without redirects or unapproved proxies.
Each request uses an opaque Bearer credential scoped to one principal and
enrolled tuple. Credentials must contain at least 256 random bits. Authenticate
and authorize every request, including discovery, against current local policy
before enumerating or aggregating any resources. The consumer separately checks
its own user's grants for every read or view of cached material.

The literal prefix `P` below is
`/management/apps/{application_id}/groups/{group_id}/instances/{instance_id}`.
All requests use GET, no query or body, and accept JSON. All successes (200)
and protocol errors are UTF-8 JSON with `Content-Type: application/json` and
`Cache-Control: no-store`. Mount the corresponding routes in the application's
chosen HTTP stack.

| Path | Provider output |
|---|---|
| `P/versions` | `Versions` |
| `P/v1/identity` | `Discovery` |
| `P/v1/inventory` | `Collection` of `Item::inventory` |
| `P/v1/health` | `Collection` of `Item::health` |
| `P/v1/resources` | `Collection` of `Item::resource` |

The provider implements both discovery routes and all three baseline read
routes. A consumer selects the highest mutually supported major from
`Versions` and verifies the approved tuple in every success. Extension read
versions may be advertised through `Capability` when locally implemented and
authorized, but extension-specific payloads are application-owned. Reads use
already recorded samples and do not initiate active probes, sampling, workload
changes or other actions. Normal application work continues independently of
management enrollment or consumer availability.

### Optional native transport

Enable `https-read` to use `yetlet::https_read::Client`
on a native Tokio runtime with I/O and timers enabled. This default-off
feature is independent of `management` and `management-client`. It has no
Wasm implementation.

1. Call `Client::new(address, roots)` with an approved private or loopback
   `SocketAddr` and a nonempty Rustls 0.23 `RootCertStore`. The client checks
   the certificate against these roots and the literal IP. The port must be
   nonzero. Choose the endpoint and load and rotate credentials locally.
2. Start the elapsed clock, then call
   `client.get(path, &authorization, timeout, limit).await` with a route
   above and a complete, sensitive `http` 1.x Bearer `HeaderValue`. For
   example, use five seconds and 262,144 bytes. This sends one HTTP/1.1 GET
   without a proxy, redirects or automatic retries.
3. Inspect `response.status()` first. On 401 or 403 immediately invalidate
   cached authority, even if the body never arrives. Check
   `response.headers().get_all(...)` for exactly one of each required header
   with the expected value. Drop unwanted responses or call
   `response.body().await` once. The original timeout covers these checks
   and the entire body. The transport counts all body bytes after framing
   and performs no decompression. Pass the status and validated bytes to
   the matching decoder. Retain application control of cache, backoff,
   scheduling and authorization decisions.

## Construct provider output

All checked constructors return `Result<_, Invalid>`. The returned values
implement `serde::Serialize`. The following example constructs replies using
one synthetic authorized inventory sample. In an application, select the
current identity, grants, recorded sample, honest age bound and serialization
time independently for each request. The example uses fixed values solely to
demonstrate the wire shapes.

```rust
use yetlet::management::v1::{
    Capability, Collection, Coverage, Discovery, ErrorCode, Identity, Item,
    Observation, ReadError, Scope, Versions,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let identity = Identity::new("example.service", "east", "primary", "run-3")?;
    let scope = Scope::assigned(["worker-1"])?;
    let served_at = "2030-01-01T12:00:00.100Z";
    let sampled_at = "2030-01-01T12:00:00.000Z";
    let sample = Observation::observed("registry", sampled_at, 150, 5_000)?;

    let versions = Versions::new(identity.clone(), vec![1])?;
    let discovery = Discovery::new(
        identity.clone(), served_at,
        vec![Capability::new("inventory", vec![1], scope.clone())?],
    )?;
    let inventory = Collection::new(
        identity, served_at, scope, Coverage::Complete, sample.clone(),
        vec![Item::inventory("worker-1", sample, Some("worker"), Some("Worker 1"))?],
    )?;
    println!("{}", serde_json::to_string(&versions)?);
    println!("{}", serde_json::to_string(&discovery)?);
    println!("{}", serde_json::to_string(&inventory)?);

    let code = ErrorCode::Unavailable;
    let error = ReadError::new(code, "request-17")?;
    assert_eq!(code.status(), 503);
    println!("{}", serde_json::to_string(&error)?);
    Ok(())
}
```

The application must enforce the wire byte limit and deadline before sending a
serialized reply. The example prints synthetic values locally; it installs no
HTTP route.

### Identity and grants

- `Identity::new` accepts stable application, group and instance IDs and a new
  run ID for every execution. Preserve the stable tuple across restarts and
  never reuse a run ID. The four fields have corresponding getters.
- `Versions::new` includes major 1. Version lists contain one to eight strictly
  increasing majors in 1–65,535. `Capability::new` requires exactly `[1]` for
  `inventory`, `health` and `resources`. Each extension has its own version list
  and a namespaced ID containing a dot, such as `example.extra`.
  `Discovery::new` accepts at most 16 distinct currently authorized capabilities.
- IDs have 1–64 ASCII bytes, start with an alphanumeric and continue with
  alphanumerics, `.`, `_` or `-`. They are case-sensitive. All timestamps use
  valid UTC date/time strings in `YYYY-MM-DDTHH:MM:SS.sssZ` format.
- `Scope::all()` represents authority over all resources, including aggregates.
  `Scope::assigned` accepts at most 128 distinct IDs, including authorized
  expected resources temporarily absent; an empty scope assigns no resources.
  `resource_ids()` returns `None` for all and a slice for assigned scope.
  `allows(id)` checks membership in that supplied scope. These helpers do not
  consult policy. Reserve `self` for instance-wide observations and explicitly
  authorize aggregate views. Every collection carries the grant for its read.
  Apply policy before enumeration, counting, aggregation and truncation.

### Observations and collections

| `Observation` constructor | Wire status and fields |
|---|---|
| `observed(source, sampled_at, age_ms, ttl_ms)` | `observed`; source, sampled_at, age_ms, ttl_ms |
| `unavailable(source, reason)` | `unavailable`; source and reason from `UnavailableReason` (`source_unavailable`, `sample_missing`, `clock_unknown`) |
| `unsupported(source, reason)` | `unsupported`; source and reason from `UnsupportedReason` (`not_applicable`, `not_instrumented`) |

`is_observed()` reports the status alone. Membership observations allow
observed or unavailable. Each item has its own observation and resource ID.
Values appear only when observed, according to these constructors.

| Constructor (arguments following resource ID) | Values and unique record key |
|---|---|
| `Item::inventory(observation, kind, label)` | Required kind ID and optional label of at most 128 UTF-8 bytes without control characters. Key is resource ID. |
| `Item::health(observation, health)` | Required `Health` (`Healthy`, `Degraded`, `Unhealthy`, `Unknown`) when observed. `Unknown` is a sampled inconclusive verdict. Key is resource ID. |
| `Item::resource(metric, observation, value, window_ms)` | Required integer value when observed and positive window only for observed CPU usage. Key is resource ID and `Metric`. |

`Metric` defines the four required resource keys through `METRICS`.

| Metric | Unit and meaning |
|---|---|
| `CpuLimitMillicores` | Assigned CPU ceiling in thousandths of a logical core |
| `CpuUsageMillicores` | Mean CPU usage in thousandths of a logical core over `window_ms` ending at `sampled_at` |
| `MemoryLimitBytes` | Assigned memory ceiling in bytes |
| `MemoryUsedBytes` | Current attributed memory in bytes |

Measurements and durations are nonnegative integers up to 9,007,199,254,740,991
(the exact JSON integer limit). A CPU usage window is positive. Define local
memory accounting consistently. Omit all value fields for unavailable or
unsupported observations (pass `None`), including `window_ms`; retain the
metric key. Missing measurements or unsupported ceilings have no fabricated
zero value. Overlapping resource readings require explicit aggregation rules.

`Collection::new` accepts identity, served time, scope, `Coverage`, membership
observation and items. All rows must belong to one baseline route and the given
scope, with distinct record keys. An empty collection is valid when consistent
with its coverage. Complete resource collections require all four metrics for
every enumerated resource. The caller must establish completeness within the
entire authorized membership; constructors check only supplied data.

| `Coverage` | Wire coverage and reason | Requirements |
|---|---|---|
| `Complete` | `complete`, omit reason | Observed membership, all authorized applicable keys represented |
| `SourcePartial` | `partial`, `source_partial` | Membership or keys only partly established; observed or unavailable membership |
| `LimitReached` | `partial`, `limit_reached` | Ordered authorized subset; observed or unavailable membership |
| `Unavailable` | `unavailable`, `source_unavailable` | Unavailable membership and empty items |

The constructor checks all input records before sorting by lexicographic key
and truncating to 256. `with_limit(usize)` can retain a smaller ordered prefix;
actual truncation marks `partial/limit_reached`. Use this to meet stricter
record or byte budgets. Decoded JSON bodies must be at most 256 KiB (262,144
bytes) and at most 16 nested objects/arrays. The provider bounds enumeration
work and serialization, checks the final byte and depth limits, and returns
partial coverage or a service error when within-budget output is impossible.
No pagination, total counts or cursors accompany a truncated collection.
Oversized, malformed, duplicate-key or inconsistent bodies must be rejected
by the consumer before use.

### Sample age and freshness

Preserve each actual `sampled_at`; `served_at` identifies response serialization
time. The provider supplies a conservative `age_ms` from actual sampling through
serialization (round elapsed duration up, including relay, cache and encoding
time), and a source TTL of 1–86,400,000 ms. Use monotonic timing where possible.
If a bound cannot be established, emit `clock_unknown` unavailable; if encoding
exceeds the assumed age budget, do not send an under-aged success. Age may equal
or exceed TTL. Do not reuse samples from an earlier run as current.

At receipt the consumer adds the full monotonic request duration to provider
age, then adds monotonic elapsed time for cached views. Age arithmetic saturates.
The sample is stale at or above the minimum of provider TTL and any stricter
consumer freshness period, even after a successful HTTP 200. An unknown age is
unavailable. Wall clocks across machines do not establish elapsed age.
Coverage and freshness are independent. Only fresh complete membership supports
an absence determination; missing keys in stale, partial or unavailable
collections have unknown coverage. A changed run invalidates prior-run samples;
discard mixed-run poll results. Reachability and reported workload health remain
independent. Retain authorized last-known data only as labeled cache data with
continuing age and a maximum lifetime of 24 hours after a successful fetch.
Invalidate affected data on changed bindings, credentials, permissions, runs
or authentication, authorization or identity failure, and recheck grants on
cached views. Restarting the consumer requires dropping samples whose age
continuity cannot be established.

## Read errors

`ReadError::new(code, request_id)` serializes only the outer `error` object
with `code`, an opaque provider-generated `request_id` and `retryable`.
`ErrorCode::status()` and `retryable()` supply the fixed mappings below.
The caller sets the HTTP status and required headers. Authenticate and check
applicable local scope before revealing version or capability details. A denied
capability receives 403 even if unimplemented; a granted unsupported major
receives 406, and a granted unimplemented capability at a supported major
receives 404 `unsupported_capability`.

| `ErrorCode` | HTTP | Retryable | Wire code |
|---|---:|---|---|
| `InvalidRequest` | 400 | false | `invalid_request` |
| `Unauthenticated` | 401 | false | `unauthenticated` |
| `Forbidden` | 403 | false | `forbidden` |
| `RouteNotFound` | 404 | false | `route_not_found` |
| `UnsupportedCapability` | 404 | false | `unsupported_capability` |
| `MethodNotAllowed` | 405 | false | `method_not_allowed` |
| `UnsupportedVersion` | 406 | false | `unsupported_version` |
| `RateLimited` | 429 | true | `rate_limited` |
| `InternalError` | 500 | true | `internal_error` |
| `Unavailable` | 503 | true | `unavailable` |

For 401 include `WWW-Authenticate: Bearer`; for 405 include `Allow: GET`.
429 and 503 may include `Retry-After` in whole seconds. Callers bound work,
request concurrency, admission rates and deadlines. Consumers bound polling,
concurrency and retry backoff; a failed trust, identity or authorization check
must halt affected reads until the approved binding or grant is restored.
Protect response and log contents, keep credentials out of URLs and browser
state, and escape displayed labels. Constructors cannot determine whether
caller-supplied data is safe to expose under current policy.

## Optional operation wire

Operations extend Management v1 independently of the baseline read routes.
The provider and consumer can implement this wire in any language. Both
apply their own current authorization. The provider owns payload schemas,
local approvals, operation persistence, idempotency and actual effects.

Enable the optional `management-operations` feature in Yetlet `1.0.0-rc.12`.
It extends `management-client` and exposes
transport-free checks in `yetlet::management::v1::operations`. The feature
adds no HTTP or runtime dependency and remains off by default. The published
read baseline and its existing read-error API are unchanged.

Use `Timing::new` with the caller's current UTC time and maximum sample age.
The freshness check rejects future samples and samples at or beyond that age.
Use `Target::new` for the selected extension, action, major and resource,
and `Request::parse` for the checked review inputs. The `discovery` function
checks the descriptor set. Its result checks `preview`, `submit` and
`status` responses. `Preview::confirm` creates a confirmation bound to the
reviewed operation and same inputs. `Admission::New` and `Admission::Duplicate`
preserve the HTTP admission distinction. After rediscovery, check `status`
against the recorded operation, with the previous receipt when available.
For actions using the managed effect convention, `Receipt::effect()` checks
that optional profile explicitly. The caller sends every request and selects
the appropriate provider, principal and local policy.

Use the [synthetic wire vectors](../tests/management-v1/operations.json) to
compare discovery, preview and submit bodies, normal and recovered receipts,
and action errors in an independent implementation.

### Discovery and route

An authorized `GET P/v1/identity` response may add an `operations` array
alongside `capabilities`. An omitted or empty array advertises no actions.
Each descriptor identifies one exact `extension_id`, `action_id` and
integer `action_version` from 1 through 65,535, with `status_scope` and
optional `submit_scope`. Reject duplicate descriptors for the same action
major. For example:

```json
{
  "extension_id": "example.settings",
  "action_id": "apply",
  "action_version": 1,
  "submit_scope": {"mode": "assigned", "resource_ids": ["node-a"]},
  "status_scope": {"mode": "all"}
}
```

Scopes use `{"mode":"all"}` or `{"mode":"assigned","resource_ids":[...]}`.
An empty assignment authorizes no resources. Status-only discovery omits
`submit_scope`. A submit scope must be contained in the status scope. Read
grants do not authorize either phase. Missing or unsupported action majors
leave that action unavailable without changing core reads. Incompatible
required fields, types or closed values require an action-major change.

Let `O` be `P/v1/operations/{extension_id}/{action_id}/v{action_version}/resources/{resource_id}`.
Use the same approved private HTTPS origin, current Bearer principal, JSON
acceptance and no-store responses as in the [read profile](#private-https-read-profile).
Requests are queryless. POST uses UTF-8 JSON with `Content-Type: application/json`.

| Request | Body | Success |
| --- | --- | --- |
| `POST O/preview` | `parameters` and `preconditions` objects | 200 preview |
| `POST O/{operation_id}/submit` | Same objects and `"confirm":true` | 202 newly admitted receipt or 200 exact admitted duplicate |
| `GET O/{operation_id}` | No body | 200 retained receipt |

The POST bodies contain only the listed top-level fields. Each extension
defines and validates the contents of both input objects.

The operation request checker accepts JSON numbers in `parameters` and
`preconditions`, including nested values, only as integer tokens in the
inclusive range `-9007199254740991` through `9007199254740991`. It rejects
fractions, exponent notation and negative zero before normalization so
decimal rounding cannot collapse distinct reviewed inputs. This limit is
specific to the SDK request helper. Baseline reads and generic operation
replies follow their existing decoding rules. For other numeric domains use
the action's declared string representation or a separately qualified
domain codec.

Each success carries `version: 1`, `identity`, `served_at`, `extension_id`,
`action_id`, `action_version`, `resource_id` and provider-issued
`operation_id`. `identity` contains `application_id`, `group_id`,
`instance_id` and `run_id`. Preview adds `preview` (an action-defined
object) and `expires_at`. The preview is nonmutating and binds the approved
principal, tuple, resource, action major, current run and exact reviewed
inputs. Confirm on the same run and before expiry. The provider rechecks
current grants, binding and preconditions before admitting a request.

### Receipts, errors and recovery

Submit and status responses add `status`, `submitted_at` and `updated_at`.
Require `submitted_at <= updated_at <= served_at`. A terminal receipt's
expiry must be later than `served_at` and the consumer's check time.
States are `accepted`, `running`, `succeeded`, `failed`, `cancelled` and
`indeterminate`. A terminal state (`succeeded`, `failed` or `cancelled`)
includes `receipt_expires_at`. Terminal and indeterminate states include
an action-defined `result` object. Keep the original submission time and
prevent regression from terminal state. The generic result object has no
required `effect` key. An extension can adopt a managed-operation convention
using the closed values `none`, `partial`, `committed` and `unknown`.
Under that convention a succeeded result is committed and an unknown
result is indeterminate.
For a configuration action, a successful commit describes a durable effect.
Check separate application readback and independently probe live behavior.
Keep ownership epoch separate from publication history.

Action errors use `{"error":{"code":"forbidden","request_id":"req-a","retryable":false}}`.
Use 403 `forbidden` for denied authority, 404 `operation_not_found` for a
missing or principal-inaccessible receipt within a granted route, and 409
`operation_conflict`, `preview_expired` or `precondition_failed` for a
changed binding, expired preview or obsolete precondition. Carry the
applicable [baseline error and HTTP header rules](#read-errors); for 405
advertise the method allowed by that route. Check authority before
exposing support or records.

Use the baseline identifier and JSON limits: IDs are 1–64 ASCII bytes,
start with an alphanumeric character, and use only alphanumerics or `._-`.
Allow up to 16 operation descriptors and 128 distinct assigned IDs, with
at most 256 KiB decoded JSON and depth 16. Reject duplicate keys and wrong
types. New additive response fields do not waive phase requirements.
Use valid UTC timestamps in `YYYY-MM-DDTHH:MM:SS.mmmZ` form. A preview
lifetime is positive and at most five minutes from `served_at`.

Retain opaque operation IDs within their original tuple. After a lost
response or restart, rediscover the serving run and look up the original
provider, target, action major and operation ID under a current status grant.
The reply identifies the **current serving run**. Keep the initiating run
for history. A changed run expires an unsubmitted preview while the durable
receipt survives. A retryable error allows bounded status recovery. A
missing, denied, expired or indeterminate receipt never licenses automatic
submit replay. Reconcile with authorized provider evidence before deciding
whether to start a new operation.

## Managed Node v1 readback

Discover `management.managed-node` version 1 in the read `capabilities`
array. An authorized consumer uses `GET P/v1/extensions/management.managed-node/v1`
with the same private HTTPS binding and current serving identity as the
[baseline read profile](#private-https-read-profile). An absent or
incompatible extension leaves the baseline reads available. Its scope grants
readback only. Local policy decides which viewer may see each node and
whether a writer can act.

Use the v1 collection envelope with `version: 1`, `identity`, `served_at`,
`scope`, `coverage`, conditional `reason`, membership `observation` and
`items`. The provider filters by current scope before enumeration. Each item
has a unique `resource_id` and its own `observation`. An observed item adds
the current `mode` (`standalone` or `managed`), `owner_id`, positive
`ownership_epoch` and four separate stage observations. An unsupported or
unavailable item omits those values.

| Stage | What an observed value establishes |
| --- | --- |
| `desired` | The provider's recorded authorized target. |
| `committed` | Durable commitment of that publication. |
| `applied` | Sampled active runtime state. |
| `verified` | A separate runtime effect check against the applied publication. |

A stage has its own `observation`. When observed, it adds `revision`,
`content_identity`, positive `ownership_epoch` and publication `operation_id`.
At initial revision zero, omit `operation_id`. Unavailable or unsupported
stages omit publication fields and provide the corresponding v1 observation
and reason. For example, a node can report complete membership, committed
revision 2, applied revision 1 and unsupported verification. The stages
can advance independently. Revisions and epochs use v1 exact integers.
A stage's publication epoch cannot exceed the item's current epoch.

The item's top-level `ownership_epoch` describes current authority. Inside
each stage, the field of the same name records the epoch at publication.
After handback, the local owner may be at epoch 3 while the active revision
was published at epoch 2. A receipt, revision number or owner epoch alone
cannot establish application. Compare revision, content identity, historical
publication epoch and operation ID when present as one publication key.

### Checked Managed Node readback

Enable the default-off `management-node` feature in Yetlet `1.0.0-rc.12`.
It extends `management-client` and adds no transport or runtime.
Call `yetlet::management::v1::managed_node::decode(status, bytes, &discovery)`
with checked read discovery for the expected serving run. The result is
`client::Collection<Node>` with per-node observations and optional `state`.
Each stage exposes an observation and optional `publication`. A
`Publication` calls its historical epoch `publication_epoch` in Rust.
The response scope governs wire membership. Callers restrict display to
current local approvals and the discovery grant as well. Samples later than
the response's `served_at` are invalid.

Complete, fresh membership is required to conclude group convergence or
use the collection for change admission. Partial coverage can still carry
evidence for an exact authorized node on the current run. Check membership,
node and stage freshness separately using `Observation::freshness` with
elapsed time and the local freshness limit. Treat unsupported, unavailable
and stale stages as distinct outcomes. Only consider verification when
`applied.publication` and `verified.publication` are both present, both
observations are fresh, and revision, content identity, publication epoch
and operation ID (if present) all match. The fresh probe is independent of
submission and readback. Re-sample after restart. The decoder preserves the
stages and coverage for caller evaluation. It supplies no inferred
application or writer authority.
See the [synthetic wire vectors](../tests/management-v1/managed-node.json).

## Verification scope

The checkout candidate has focused serialization, rejection and feature-graph
checks, and local native Web/TLS and no-JS SSR regression tests. Two private
synthetic providers were tested with an unchanged independent consumer, both
candidate providers together, both mixed candidate/original pairs and rollback.
The candidate reduced duplicate provider output implementations. This evidence
is limited to the local tested read profile. Production qualification remains open.
