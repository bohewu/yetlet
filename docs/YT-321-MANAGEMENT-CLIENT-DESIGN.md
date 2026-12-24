# YT-321 — Management v1 consumer design

**Checkout implementation.** Independent review approved this API and the
Console reuse evidence before implementation under the owner's conditional
authorization. The five checked reads and sample age calculation are available
in this checkout only. Publication and application adoption remain separate.

## Evidence and boundary

The [provider](../crates/yetlet/src/management/v1/mod.rs) and
[management guide](../crates/yetlet/guides/management.md) at Yetlet
`e81f79c51c3c238bcf1a4ddcd6b30b0b951f3f49` define the rc.9 wire contract.
[YT-312 and YT-321](BACKLOG.md) and the [roadmap](ROADMAP.md) distinguish the
two synthetic provider trials from subsequent adoption by two independent
registry providers. The trials exercised both candidates together, both
mixed pairs and rollback with the same consumer. The registry providers also
passed mixed-version and rollback checks. These are historical interoperability
results. They do not qualify a new decoder.

Read-only inspection of `yetlet-console` 0.1.0 at
`badae820cdf4d89e6da581954f143d6342f32ef7` identifies one actual independent
consumer with the following reusable behavior.

| Console source | SDK responsibility |
|---|---|
| `src/protocol.rs` — `Json`, `body`, `integer`, `choice` | Bound the entire body, reject repeated decoded keys and validate exact JSON types. |
| `Versions::decode`, `Identity::check_versioned`, `Discovery::decode` | Negotiate v1, distinguish a changed run from a wrong enrollment and check per-capability versions and grants. |
| `Scope::read`, `Collection<T>::decode`, three `Record` implementations | Validate scope membership, coverage, typed rows, unique keys and complete metric sets. |
| `Observation::effective_age_ms`, `fresh`, `ErrorEnvelope::decode` | Apply conservative age and TTL boundaries and correlate error code, HTTP status and retry flag. |

Console's `src/protocol/tests.rs` exercises these distinctions, including
escaped duplicate keys, TTL equality and superseding runs. In `src/read.rs`,
`Endpoint::fetch` and `collection` use the same checks for every enrolled
provider. Sharing the provider's ID, date, version, scope and error rules
would remove an independent reimplementation at this boundary. Console
currently accepts bare extension IDs, a concrete divergence addressed below.
There is no demonstrated second client or shared HTTPS implementation demand.
Defer the adapter. No Console migration or measured savings are assumed.

## Public contract in this checkout

Following [ADR 0014](adr/0014-layered-host-resource-lifecycle.md),
`yetlet::management::v1::client` is behind the default-off `management-client`
feature on native and Wasm. The feature selects `management` and optional
`serde_json = "=1.0.157"`. The provider keeps `management = ["dep:serde"]`
and unchanged constructors and serialization. Wasm support covers decoding
supplied bytes only.

The reviewed design preferred a separate Wasm alias of the native JSON pin.
Cargo 1.99 accepted both dependency trees but rejected compilation on both
targets because the package appeared under two names. The checkout uses one
target-neutral optional dependency instead. Explicitly selecting native-only
`logging`, `acme` or `session-redis` on Wasm now also selects JSON, including
through features that enable them. Those native modules remain unavailable on
Wasm. The eight supported baseline selections below retain their exact trees.

The signatures use the existing v1 `Invalid`, `Identity`, `Scope`,
`Coverage`, `Health`, `Metric`, reason enums and `ErrorCode`. Client responses
are owned data for inspection. Only the decoder results carry the checks
described here. Add no unchecked deserializer to provider types.

```rust
pub const BODY_LIMIT: usize = 262_144;
pub struct StableTuple { /* private */ }
impl StableTuple {
    pub fn new(application: &str, group: &str, instance: &str) -> Result<Self, Invalid>;
}
pub enum DecodeError {
    Invalid, IdentityMismatch, RunChanged, Incompatible, OutOfScope,
    Remote { code: ErrorCode, request_id: String },
}
pub fn versions(status: u16, body: &[u8], expected: &StableTuple) -> Result<Negotiated, DecodeError>;
pub fn discovery(status: u16, body: &[u8], expected: &Identity) -> Result<Discovery, DecodeError>;
pub fn inventory(status: u16, body: &[u8], expected: &Identity) -> Result<Collection<InventoryItem>, DecodeError>;
pub fn health(status: u16, body: &[u8], expected: &Identity) -> Result<Collection<HealthItem>, DecodeError>;
pub fn resources(status: u16, body: &[u8], expected: &Identity) -> Result<Collection<ResourceItem>, DecodeError>;

pub struct Negotiated { pub identity: Identity, pub supported_versions: Vec<u16>, pub major: u16 }
pub struct Discovery { pub identity: Identity, pub served_at: String, pub capabilities: Vec<Capability> }
impl Discovery { pub fn capability(&self, id: &str) -> Option<&Capability>; }
pub struct Capability { pub id: String, pub versions: Vec<u16>, pub scope: Scope }
pub struct Collection<T> {
    pub identity: Identity, pub served_at: String, pub scope: Scope,
    pub coverage: Coverage, pub observation: Observation, pub items: Vec<T>,
}
pub struct InventoryItem {
    pub resource_id: String, pub observation: Observation, pub kind: Option<String>, pub label: Option<String>,
}
pub struct HealthItem { pub resource_id: String, pub observation: Observation, pub health: Option<Health> }
pub struct ResourceItem {
    pub resource_id: String, pub observation: Observation, pub metric: Metric,
    pub value: Option<u64>, pub window_ms: Option<u64>,
}
pub enum Observation {
    Observed { source: String, sampled_at: String, age_ms: u64, ttl_ms: u64 },
    Unavailable { source: String, reason: UnavailableReason },
    Unsupported { source: String, reason: UnsupportedReason },
}
pub enum Freshness { Fresh, Stale, Unavailable }
impl Observation {
    pub fn effective_age_ms(&self, elapsed: Option<std::time::Duration>) -> Option<u64>;
    pub fn freshness(&self, elapsed: Option<std::time::Duration>, client_ttl_ms: u64) -> Freshness;
}
```

## Decode and use one poll

1. Bound the decoded body before parsing, including whitespace. Require one
   UTF-8 JSON object with no trailing data except whitespace. A streaming
   visitor must enforce at most 16 nested containers (root counts as one)
   and reject duplicate decoded keys in every object, even in ignored arrays
   and additions. Never first parse into a map that overwrites duplicates.
   Allow unknown additive success fields within those bounds. Reject known
   fields from conflicting envelopes, routes or variants, including explicit
   null in place of omission. Use exact string enum tags and booleans. Reject
   fractional, exponent, signed or string encodings of unsigned integers.
   Apply the provider's case-sensitive 1–64 byte ID grammar, exact millisecond
   UTC calendar validation and integer ceiling of 9,007,199,254,740,991.
   Malformed inputs yield `Invalid` without echoing data.
2. Only 200 accepts success. Otherwise require exactly the guide's `error`
   envelope and its three fields. Check the opaque request ID, all ten
   `ErrorCode` mappings, `code.status()` and `code.retryable()` before returning
   `Remote`. Reject unknown statuses, mixed envelopes and contradictions.
   A valid remote 406 remains distinct from local negotiation failure.
3. Pass the enrolled tuple to unversioned `versions`. Compare all three IDs
   on every success (`IdentityMismatch`). Require 1–8 strictly increasing
   majors in 1–65,535. Select the highest mutual major, currently 1 even
   for `[1,2]`. A valid list without 1 yields `Incompatible`. Use the returned
   identity for discovery and each read. Require its exact run (`RunChanged` on
   mismatch), a valid `served_at` and integer `version: 1` (`Invalid` otherwise).
   A new versions response can establish a new run. The application compares
   it with the last run, invalidates prior samples and discards mixed polls.
4. Discover up to 16 distinct grants. Require exactly `[1]` for inventory,
   health and resources. Follow provider `Capability::new` for extensions,
   requiring a dot and an independently valid major list, even `[2]`. Preserve
   extension metadata without interpreting payloads. Read only advertised,
   locally authorized capabilities. Each collection's own scope supersedes
   discovery. `all` omits IDs and `assigned` requires 0–128 distinct IDs.
   Reject every row outside that scope with `OutOfScope`. Assigned IDs may be
   absent. The caller must recheck local grants, including `self` and aggregates,
   and invalidate data affected by revoked or changed scopes.
5. Reject more than 256 rows or duplicate keys before use. Never silently
   truncate input. Apply the guide's exact coverage/reason and membership
   combinations. Validate each route's value presence against observed status,
   inventory kind and label (at most 128 UTF-8 bytes, no controls), health
   verdict and resource metric. Only observed CPU usage has a required positive
   window. Resource keys pair ID with metric and complete coverage requires
   all four metrics per represented ID. Other routes key by ID. Empty or
   valueless rows can be wire-identical across routes. The caller supplies
   the actual request route.
6. Check provider TTL in 1–86,400,000 ms. For each observed sample add the
   caller's full monotonic elapsed interval from request start through any
   cache residence, rounding up to milliseconds and saturating conversion and
   addition at `u64::MAX`. Age at or above the smaller TTL is stale. Missing
   elapsed continuity or non-observed status yields no age and `Unavailable`.
   Never derive elapsed time from UTC strings. Keep membership, each row,
   coverage, reachability and health independent. Only fresh complete
   membership permits an absence inference within current authority.

Applications own origin enrollment, TLS, endpoints, credentials, authorization,
headers, request and decompression limits, clocks, scheduling, backoff, cache,
storage and UI. Preserve the guide's invalidation and retention rules. For
example, Console's `Endpoint::get` invalidates on 401/403 before reading the
body, even if malformed. Decoding alone cannot enforce that policy.

## Focused acceptance contract

- Check in hand-written, language-neutral JSON fixtures for all five successes
  and a remote error with explicit expected fields. Include independent invalid
  wire examples. Separately serialize checked provider values for all routes
  and error mappings, decode them and assert typed values. Retain the existing
  provider tests under both `management` and `management-client`.
- Test exact and over-limit bytes, nesting and counts, escaped duplicate keys
  in additions, invalid UTF-8, trailing input, conflicting or noncanonical
  fields, dates and numeric bounds. Exercise tuple and run mismatches, newer
  majors, missing v1, namespaced and bare extensions, changed grants, scope
  violations, wrong-route values, incomplete metrics, status and retry mismatch.
  Cross coverage with fresh, stale and unavailable membership and row samples,
  including equality, stricter TTL, sub-millisecond rounding and saturation.
- Compare locked normal/build feature trees byte-for-byte against the eight
  captured baseline selections. Check `yetlet` without defaults on native and
  `wasm32-unknown-unknown` for Core and `management`, plus native `web`.
  Check Wasm `yetlet-browser` with defaults, without defaults and with only
  `actions`. Compile each selection independently and inspect both explicit
  client-only trees and builds for transport isolation. Wasm compile evidence
  does not establish browser execution, CSP or HTTPS interoperability.
- Run locked focused tests and strict scoped Clippy, format checking and
  `cargo xtask check docs`. Record actual results and limits before independent
  implementation review. Release qualification remains separate.


## Checkout verification

On Ubuntu 26.04.1 LTS x86_64 with Rust and Cargo 1.99.0, the implementation
based on `e81f79c51c3c238bcf1a4ddcd6b30b0b951f3f49` passed all nine provider
tests under each selection and twelve native client tests. The
[client tests](../crates/yetlet/tests/management_client.rs) exercise independent
JSON fixtures, checked provider round trips and malformed responses.
All eight baseline builds passed with byte-identical locked
`cargo tree -e normal,features` output. Both client builds passed and selected
only Serde, serde_json and their dependencies. Strict Clippy passed for both
features on native (library and tests) and Wasm (library), as did workspace
format checking. The local evidence directory is
`artifacts/verification/yt321-management-client-20261223`, including the
original alias compilation failures. This checks the source implementation
only. Browser execution, CSP, HTTPS integration and production readiness were
outside these checks.
