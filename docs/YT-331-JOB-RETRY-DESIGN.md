# YT-331 — Persistent Job Retry

This [roadmap item](ROADMAP.md#yt-331--persistent-job-retry) defines a
proposed contract. Implementation, public API names, storage migration and
publication remain open. The [jobs guide](../crates/yetlet/guides/jobs.md)
describes the current behavior.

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
| Expired claim at the limit | The next recovery scan must select and mark it failed, clearing the lease without dispatch even when no work is claimable. |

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
Prefer one versioned row with immutable due time and policy. Only waiting rows
have a retry time and require a positive generation below the limit. Only
claimed rows have an expiry. Terminal rows retain their final generation.

Start with a fresh dedicated v2 SQLite file or PostgreSQL schema accepting
only retry-enabled kinds. Check the SQLite version and layout or PostgreSQL
schema and table markers and layout on open. Reject mismatches in both
directions. Existing readers, including the read-only dashboard, must report
v2 as incompatible until separately qualified. Keep each ID routed to its
original store. Leave v1 jobs and nonparticipating kinds on their current
path, including expiry recovery without a retry cap.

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
