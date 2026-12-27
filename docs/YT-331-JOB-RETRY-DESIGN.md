# YT-331 — Persistent Job Retry

This [roadmap item](ROADMAP.md#yt-331--persistent-job-retry) defines the v2
contract. See the [jobs guide](../crates/yetlet/guides/jobs.md#optional-persistent-job-retry)
for the checkout API. Publication and migration from v1 are separate from
this implementation slice.

## Application decisions

The application opts in by job kind only when it can safely handle duplicate
delivery, including recovery after an interrupted handler. At submission,
snapshot a positive attempt limit and a fixed positive delay in milliseconds
for that kind. Changing the policy affects new jobs only. Duplicate submission
leaves the original ID, kind, payload, initial due time, policy and state intact.

The handler or application explicitly classifies a failure as retryable.
Success and permanent failure are terminal. An unclassified handler failure
is permanent. A panic, missing handler, decode error or storage error stops
the worker without requesting a retry. An unsettled claim can still expire.
Keep the [runner](../crates/yetlet/src/jobs/runner.rs) application-owned.
Closing admission lets admitted work settle within its lease. Workers never
hold a transaction across handler execution or sleep through a job's delay.

The [resilience helper](../crates/yetlet/guides/resilience.md) bounds calls
within one Tokio future. Its attempts and timers end with that future.
Persistent retry neither invokes `RetryPolicy` nor requires Tokio. Applications
that combine both must account for every possible external call.

## Durable transitions

Count committed claims, including the first delivery and every recovery.
The stored generation doubles as the attempt count. A crash before dispatch
still consumes that attempt. Scheduling a retry does not increment it.
Use trusted, consistent nonnegative Unix UTC milliseconds across workers.
Check the clock at the conditional write after acquiring any required lock.
Validate the policy and existing lease bounds. Use checked signed 64-bit
arithmetic for generation, expiry and eligibility. Reject invalid values,
corrupt state and overflow without mutation.

| Stored state and condition | Atomic transition under the original Job ID |
| --- | --- |
| New submission | Pending at the original due time, generation zero, no lease. |
| Pending or waiting, now at or after eligibility | Claim once, increment generation and set an exclusive lease expiry. Clear any retry time. |
| Live claim, success or permanent failure | Record the terminal outcome and clear the lease. |
| Live claim, retryable failure below the limit | Clear the lease and enter waiting with next eligibility equal to settlement time plus the saved delay. |
| Live claim, retryable failure at the limit | Record terminal failure and clear the lease. |
| Expired claim below the limit | Recovery can claim immediately with a new generation and expiry. |
| Expired claim at the limit | A recovery scan prioritizes final expired claims and marks them failed, clearing their leases without dispatch even when no work is claimable. |

One `claim` call commits at most 16 row transitions and delivers at most
one claim. A recovery-only batch can commit and return `None`. The caller
continues polling to drain further work.

Settlement checks the same store, original ID, claimed state, generation and
exact expiry, with `now < expiry`. At equality only recovery is eligible.
Expiry alone does not write state. Recovery checks the persisted expired
generation and expiry atomically. Among racing finish, retry and recovery
requests for one claim, at most one transition commits. Refuse stale, repeated
or missing claims without mutation. Terminal rows are never eligible.

Report success only after durable commit. After interruption or an unknown
commit result, reopen the same store and read state, attempt count, limit,
eligibility or lease expiry by original ID. A later generation may already
own the job. Never infer a failed write or replay a handler from a lost reply.
The application owns business transactions and must deduplicate effects by
stable identity or reconcile them before repeating work. A lease cannot undo
an external effect or stop a handler that outlives it.

## Storage and compatibility

Both [SQLite](../crates/yetlet/src/jobs/sqlite.rs) and
[PostgreSQL](../crates/yetlet/src/jobs/postgres.rs) v1 require generation zero
for pending rows. Resetting it would reuse a fence. A side table would require
coordinating two records and excluding unaware workers from claim selection.
Use one versioned row with immutable due time and policy. Only waiting rows
have a retry time and require a positive generation below the limit. Only
claimed rows have an expiry. Terminal rows retain their final generation.

Start with a fresh dedicated v2 SQLite file or PostgreSQL schema accepting
only retry-enabled kinds. Check the SQLite version and layout or PostgreSQL
schema and table markers and layout on open. Reject mismatches in both
directions. The v1 dashboard grants reject a v2 store. Explicit retry grants
are tracked separately in [YT-332](ROADMAP.md#yt-332--jobs-dashboard-v2).
Keep each ID routed to its original store. Leave v1 jobs and nonparticipating
kinds on their current path, including expiry recovery without a retry cap.

Use a separate optional store and handler extension. Preserve existing
[`JobStore`](../crates/yetlet/src/jobs/mod.rs) implementations, `Status`,
`Outcome` and runner registration. Manual retry requires separate authorization,
application replay policy and audit decisions.

## Required implementation evidence

Run every row on a dedicated SQLite file and an isolated PostgreSQL schema.

| Case | Required observation |
| --- | --- |
| Delay and restart | Reopen after scheduling. Read the same ID, policy and count. No claim one millisecond early. Two workers at eligibility yield one new claim. |
| Lease race | Race retry against finish. Refuse duplicates and reject both operations at expiry and after takeover. Recovery consumes one attempt. |
| Exhaustion | Test a one-attempt limit and a longer sequence. Final retryable failure and final expired recovery both terminate. Success and permanent failure never retry. |
| Interruption | Stop admission during a handler. Kill a worker before dispatch and after a business effect. Verify bounded recovery and application deduplication. |
| Uncertain commit | Interrupt before commit and lose a reply after commit. Reconcile each by original ID across restart without duplicate submission or blind replay. |
| Validation and compatibility | Reject invalid clocks, delays, overflow and incompatible formats. Reopen unchanged v1 data and exercise ordinary claim, recovery and finish. |

Compile existing custom stores and handlers unchanged. Verify default Core
and Browser feature graphs acquire no retry, runtime or database dependency.

## Checkout qualification

On Ubuntu 26.04.1 LTS x86_64 with Rust and Cargo 1.99.0, `jobs_retry`
passed on SQLite 3.54.1 and on isolated loopback PostgreSQL 17.12, 18.7
and 19.0. The run used the checkout based on `d34197442c2d`, with the
qualified source hashes recorded in a manifest with SHA-256
`a41792b2bf2587eac44cbe6ccbafa9dc1e55c9d9b841ffc387f3191a363f9894`.
The `jobs`, `jobs_retry` and `jobs_runner` targets passed 11 tests in the
combined run, and `postgres_retry` passed in a dedicated run on each
PostgreSQL version. Strict Clippy passed. The default Core and Browser
dependency trees excluded `jobs-retry`, the database adapters and Tokio.

Each store exercised eligibility and exhausted attempts, competing claims,
settlement races, stale and foreign claim rejection, delayed retry and
typed runner shutdown. Seventeen expired final attempts were reconciled
in recovery-only batches of 16 and one. Four separate worker processes
were killed before dispatch, after a durable application effect, during a
recovery transaction before commit and after a retry committed but before
the caller observed the result. Same-ID readback verified the saved state,
rollback of the interrupted recovery batch and deduplication of the example
effect. The lost-reply case covers loss at the application boundary.
Database transport interruption remains unqualified.

The suite reopened v1 stores, exercised ordinary settlement and recovery,
and checked that the formats reject each other. The v1 Dashboard returned
`503` for an existing v2 store through the Axum route on both backends.
This evidence covers the server response. Publication, migration and manual
replay remain separate.
