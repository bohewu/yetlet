# Experimental background jobs

Enable the default-off `jobs` feature in Yetlet `1.0.0-rc.12` for
runtime-independent values and the synchronous `JobStore` contract.
Native applications can select `jobs-sqlite` or `jobs-postgres`. Both enable
`jobs`. The application selects a store and owns worker startup, scheduling
and shutdown.

`yetlet::jobs::sqlite::SqliteStore::open(path)` opens a dedicated new database
or an existing database with a supported store schema. Supply a filesystem
path and keep the same file across worker restarts. Other database schemas,
`:memory:` and `file:` URIs are rejected. The adapter is synchronous. Use a worker
thread or an application-owned blocking context with an async runtime.
SQLite's busy handler waits up to 500 ms on lock contention. Treat a storage
error separately from an empty claim result. Claim transactions end before
a handler runs.

## PostgreSQL storage

Pass the app-configured DSN, a separate jobs schema name and the chosen TLS
connector to `yetlet::jobs::postgres::PostgresStore::open(dsn, schema, tls)`.
Run this synchronous adapter on a worker thread or in a blocking context
outside an async runtime. Application code reads settings and secrets,
chooses TLS trust and credentials, and controls server durability, database
privileges and connection and operation timeouts. Keep credentials out of
source and logs. Use plaintext only for an isolated local test approved by
the application.

Use a dedicated jobs schema, separate from the schema that holds application
data. Names are 1–63 lowercase ASCII letters, digits or underscores and
start with a letter or underscore. The adapter rejects `public`,
`information_schema` and names starting with `pg_`. On first open the role
needs permission to create the configured schema. The adapter reopens its
known versioned schema and refuses existing unmarked schemas, including
empty ones. Tables are explicitly qualified in the chosen schema.

The jobs table uses a `TEXT PRIMARY KEY` for the stable, caller-supplied
`JobId`. That ID supports deduplication and lookup across retries and can
identify scheduled runs. For application tables, see
[production PostgreSQL primary keys](server-axum.md#choose-production-postgresql-primary-keys).

Workers use separate connections to the same jobs schema. PostgreSQL skips
rows locked by competing claims. A `None` claim can mean the eligible rows
are temporarily locked. The same Job ID, eligibility, lease generation and
terminal outcome conventions apply. SQLite remains independently available
for an application-owned dedicated file.

### Compose startup settings and secrets

An application using [Settings](config.md#expected-result-configuration-and-errors)
can opt into `secret-provider` separately from `jobs-postgres`. Define typed
backend and schema fields and a protected `SecretString` DSN field. Use
`Loader::load_with_secrets` (or `load_with_env_and_secrets` for explicitly
supplied environment input) with a `SecretBinding` for the DSN field.
For a deserialized settings type, enable `secrecy`'s `serde` feature in the
application. Ordinary environment overrides take precedence over file
values for backend and schema.
The injected provider is the sole source of the bound DSN after those inputs,
including when an environment literal is present. A provider failure fails
startup without falling back to that literal.

After resolving and validating settings, pass the DSN exposed at the setup
boundary, the separately loaded schema and the application-selected TLS
connector to `PostgresStore::open` in the blocking worker context. For SQLite,
pass the selected database file to `SqliteStore::open`. The job adapters
take explicit arguments and have no Settings or Secrets feature dependency.

### Run the `jobs-settings` sample

The sample uses one `JobStore` workflow for both backends. It ticks a daily
schedule at midnight UTC for the supplied date. The schedule key is
`daily-index`, and the typed `index` job carries `record: 42`. The runner
claims and finishes the selected job, then the sample reads its original
Job ID. Use a disposable database file or schema with no other jobs or
workers. The runner claims the next eligible job in its store.

Create a private settings directory with an empty `development.toml` and
the following `base.toml`. Set `path` to a dedicated SQLite file you can
create. The sample's default configuration leaves the protected DSN empty.

```toml
backend = "sqlite"
path = "/absolute/path/to/jobs-demo.db"
schema = "jobs_sample"
dsn = ""
```

```sh
YTJOB_ENVIRONMENT=Development cargo run --locked -p yetlet --no-default-features \
  --features jobs-sqlite,jobs-postgres,secret-provider,jobs-runner,jobs-schedule \
  --example jobs-settings -- /path/to/settings 2026-01-01
```

The required argument is the UTC date in `YYYY-MM-DD` format. A future
date is rejected before opening the store. On the first run for this date,
expect `sqlite daily-index.1767225600000 submitted handled Succeeded`.
Start a new process with the same settings and date to replay the same
initial progress. Expect `sqlite daily-index.1767225600000 existing replay Succeeded`.
If the existing job is still pending, the sample may instead report
`existing handled` after the runner finishes that same ID. A claimed,
failed or missing job causes the demo to stop with a redacted error.

For the isolated PostgreSQL demo, run the same command with
`YTJOB_BACKEND=postgres`, `YTJOB_SCHEMA=jobs_demo` and
`YETLET_JOBS_DSN_FILE` pointing to a private file containing a DSN for a
single local `127.0.0.1` host, without `hostaddr`. The sample resolves the
protected field through the injected provider. Use its plaintext loopback
connection only with a disposable database. PostgreSQL reports the same
occurrence and outcome fields with a `postgres` prefix.

The demo selects one due slot and starts from the same initial progress on
each invocation. Applications own durable checkpoint persistence and the
cadence of recurring ticks.

#### Recurring sample checkout qualification

Fresh and replay invocations ran as separate processes on an isolated
SQLite file and an isolated PostgreSQL 17.12 database. Both stores returned
the same occurrence ID after replay. Direct readback before and after
replay found one `Succeeded` row at generation 1 with no active lease.
The future-date check exited 1 before creating the SQLite file. This
qualification covers the updated recurring example.

## Submission and status

Assign a stable Job ID and submit a typed application payload. This example
assumes an application-configured store and an ID allocated for the request.

```rust
use yetlet::jobs::{Job, JobStore};

let job = Job::new("index-a", "reindex", 0, &String::from("item-a"))?;
let inserted = store.submit(&job)?;
let status = store.status(job.id())?;
```

`submit` returns `true` for insertion and `false` for a duplicate Job ID.
A duplicate leaves the existing record unchanged. Keep the original Job ID
and use `JobId::new` for later lookup. A worker uses `job.decode::<T>()`
with the application's payload type for the job kind. `Job::from_json`
also accepts bounded JSON bytes. IDs and kinds contain 1–64 ASCII bytes,
start with an alphanumeric character and continue with alphanumerics or
`._-`. Payloads are at most 65,536 bytes.

Set `available_at_ms` to 0 for immediate work or to a future Unix UTC time in
milliseconds for delayed work. Eligibility allows a worker to claim the job.
Polling and available capacity determine when execution starts. Status reports
`Pending` with availability time, `Claimed` with lease generation and expiry,
or terminal `Succeeded` or `Failed`. Read status by the same Job ID while the
worker runs or after it reopens the store. Report any application-specific
progress in application-owned state.

## Claims, recovery and shutdown

`claim(now_ms, lease_ms)` atomically establishes a lease for eligible work.
Supply trusted nonnegative Unix UTC milliseconds and a lease between 1 ms
and 24 hours inclusive. SQLite selects the earliest eligible availability
time, using Job ID to break ties. Each claim advances the generation. A job can
remain `Claimed` after expiry until a worker reclaims it. Compare
`expires_at_ms` with the current time to identify an expired lease.

After the handler finishes, call `finish(&claim, now_ms, outcome)` using
`Outcome::Succeeded` or `Outcome::Failed`. The generation and expiry fence
the write. `true` confirms the terminal transition. `false` means the claim
no longer owns the record, including when the current time reaches expiry.
A claim is a storage token. The application still enforces worker and
handler authorization.

Another worker can recover unfinished work as soon as the lease expires.
This gives at-least-once delivery. A worker can already have performed an
external effect before losing its lease, so fencing alone cannot prevent
duplicate effects. Use an application-owned idempotency strategy for such
operations.

On shutdown, stop claiming jobs and decide how long to drain active work.
A worker can participate in an application-owned `HostGroup` lifecycle.
The application remains responsible for handler deadlines, cooperative
cancellation and any retry policy.

Use [daily recurring schedules](#daily-recurring-schedules) when the
application needs to submit work by local calendar time.
Use the [read-only dashboard](#optional-read-only-jobs-dashboard) to observe
v1 work. Use [persistent retry](#optional-persistent-job-retry) for job kinds
that can safely repeat business effects across worker restarts.

## Optional native runner

Enable `jobs-runner` and separately choose a job-store feature if needed.
The runner uses native threads over
the synchronous `JobStore` contract. The application starts it and supplies a
factory that opens one store per worker. It can run on an application-owned
worker thread supervised through `HostGroup`.

Use `yetlet::jobs::runner::Handlers::new()` and register each job kind with
`register::<T, _>(kind, handler)`. The handler receives the original
`&JobId` and a decoded payload of type `T`, and returns `Outcome::Succeeded`
or `Outcome::Failed`. The returned `JobKind<T>` builds a matching submission
with `key.job(id, available_at_ms, &payload)` when `T` is serializable.
Kinds are case-sensitive and duplicate registration is rejected. Application
code chooses the handlers and supplies its shared state.

Create `Runner::new(workers, lease_ms, poll_ms)` with a positive worker count
and lease and poll intervals from 1 ms through 24 hours. Each worker polls
and claims through its own store. One worker runs at most one handler at a
time, so the count limits each runner. It supplies no aggregate limit across
other runners or processes. `Runner::run(handlers, open_store)` blocks while
it supervises workers.

Obtain a cloneable stop handle with `runner.stop_handle()` before moving the
runner into `run`. Call `stop.stop()` to wake idle workers and close admission.
A worker that already passed its stop check can still claim, dispatch and
settle one job. `run` waits for admitted work to finish. Blocking handlers and
store calls must return before the worker can exit. Handlers own deadlines,
cooperative cancellation, authorization and external effects.

The runner uses the original lease to settle outcomes. An unknown kind,
invalid payload or expiry before handler admission leaves the claim
unfinished. After a handler returns, the runner uses a fresh clock sample
for settlement. A refused or failed settlement surfaces a runner error.
A worker error requests stop for the other workers. The runner performs no
lease renewal, automatic retry or recurring scheduling. Choose the lease
with handler duration in mind and use consistent clocks on workers sharing
a store. Recovery still permits duplicate delivery, so external effects
use application-owned idempotency.

### Runner checkout qualification

With two worker slots on a local SQLite file, two jobs reached live claim
state while a third stayed pending. The stop request let admitted handlers
settle their jobs. Reopening the store found both original IDs in `Succeeded`
state and the third still pending. Focused checks also covered waking an idle
worker, invalid registration, wrong payload, unknown kind, lease expiry and
refused or uncertain settlement. A worker panic requested stop for the other
workers and surfaced `WorkerPanicked`. Five runner tests passed with the
standalone feature and six with SQLite enabled. Formatting and strict Clippy
passed. Native and Wasm feature checks passed with the runner exposed only
on native targets. These results qualify the native runner at local checkout
scope.

## Optional persistent job retry

Enable the optional `jobs-retry` feature and select `jobs-sqlite` or
`jobs-postgres`. Use `yetlet::jobs::retry::SqliteStore::open(path)` with a
fresh dedicated SQLite file or `yetlet::jobs::retry::PostgresStore::open(dsn,
schema, tls)` with a fresh dedicated PostgreSQL schema. Startup settings,
credentials, TLS, blocking execution and worker lifecycle remain
application-owned.

Configure a positive attempt limit and a fixed positive delay in
milliseconds for each participating kind. The store saves the policy at
submission. Subsequent policy changes apply to new jobs. A duplicate
submission leaves the existing job and policy intact.

```rust
use yetlet::jobs::{Job, retry::{Policy, RetryStore}};

let policy = Policy::new("reindex", 3, 1_000)?;
let job = Job::new("index-a", "reindex", 0, &String::from("item-a"))?;
let inserted = store.submit(&job, &policy)?;
let status = store.status(job.id())?;
```

Workers call `claim(clock, lease_ms)` and `settle(&claim, clock, decision)`.
Pass a closure that samples trusted, nonnegative Unix UTC milliseconds
when the store checks the write. Settle with `Decision::Succeeded`,
`Decision::Failed` or `Decision::Retryable`. Success and permanent failure
are terminal. A retryable failure below the limit becomes `Waiting` until
the persisted `retry_at_ms`. At the limit it becomes `Failed`. Settlement
returns `true` after commit and `false` for a foreign, expired, stale or
already settled claim.

Every committed claim, including the first attempt and crash recovery,
advances the lease generation and consumes one attempt. Scheduling a retry
preserves the current count. A settlement requires the original claim and a
live lease. At the exact expiry time another worker can take over with a
new generation. A recovery scan that encounters an expired claim at the
limit marks it `Failed` without running it again. Each `claim` call commits
at most 16 transitions and may return `None` after a recovery-only batch.
Keep polling for later deliveries. Expiry by itself leaves the stored state
`Claimed` until recovery.

With `jobs-runner` enabled, use `yetlet::jobs::retry::Handlers::new()` and
`register::<T, _>(&policy, handler)`. The handler takes `(&JobId, T)` and
returns a `Decision`. Start workers with `Runner::run_retry(handlers,
open_store)` and use the regular runner stop handle to close admission and
drain admitted work. The application supplies a fresh store per worker.

After a restart or an uncertain storage result, reopen the original store
and read `RetryStatus` by the original Job ID. Its `attempts`, `policy`,
and `state` fields give the committed count, saved limit and delay, and
current state including any retry deadline or lease expiry. The application
owns durable idempotency for business effects. Use the stable Job ID to
deduplicate or reconcile those effects. A lease only fences writes to job
state.

The [resilience helper](resilience.md) bounds calls within a single Tokio
future. Persistent job retry commits scheduling decisions to the store and
uses no Tokio runtime. If an application combines them, account for the
external calls possible within each persisted attempt.

Keep existing jobs on their v1 stores. The adapters validate their selected
format. To observe a v2 store, choose an explicit [retry grant](#retry-enabled-stores).
Retry uses a separate contract from v1 daily scheduling. Migration and manual
replay are outside the retry contract.

## Daily recurring schedules

Enable the optional `jobs-schedule` feature for
`yetlet::jobs::schedule::Daily`. The scheduler submits to `JobStore`
independently of the runner. The application owns when to tick, keeps
durable progress for each schedule and chooses how jobs are executed.
Cron expressions and a worker runtime are outside this scope.

Use `Daily::new(key, zone, hour, minute, missed, overlap)` with a stable
schedule key and explicit IANA timezone. The key follows the Job ID grammar
with a 44-byte maximum. Hours range from 0 to 23 and minutes from 0 to 59.
The local time resolves with bundled Jiff timezone
data. If the local time does not exist in a daylight-saving gap, skip that
date. If it occurs twice in a fold, use the earlier UTC instant once.

Choose how to handle late and overlapping work.

| Policy | Behavior |
| --- | --- |
| `Missed::Skip { grace_ms }` | Submit due slots up to and including the configured nonnegative grace age. Skip older slots. |
| `Missed::CatchUp` | Process due local dates chronologically. Advance through at most 32 dates per tick. Remaining dates stay in the checkpoint for later ticks. |
| `Overlap::Allow` | Submit an eligible occurrence even when previous work is active. |
| `Overlap::SkipWhileActive` | Skip while the last accepted job is `Pending` or `Claimed`, including a claimed job eligible for recovery after expiry. |

Initialize or restore progress with `daily.checkpoint(next_date, last_id)`.
Start with the first local date in `YYYY-MM-DD` format from 1970 onward
and `None` as the last ID.
Persist both `next_date()` and `last_id()` for that schedule. Pass trusted
nonnegative UTC milliseconds to
`daily.tick(&mut store, &mut checkpoint, now_ms, kind, &payload)`.
The `Tick` result counts `advanced`, `submitted`, `existing` and `skipped`.
The 32-date bound applies even when a date is skipped. A storage failure
leaves the failed date next and retains earlier decisions in the checkpoint.

An occurrence uses `<schedule-key>.<scheduled-utc-ms>` as its Job ID and
the scheduled UTC instant as `available_at_ms`. A replay of an older
checkpoint checks for the occurrence before applying grace or overlap rules.
The same ID is reused. A stored job, including an active lease or terminal
result, remains unchanged. With `SkipWhileActive`, the tick checks for later
stored occurrences in the same bounded 32-date window before admitting an
absent slot. A later stored occurrence, even a terminal one, preserves earlier
absent slots as skipped on replay. This check can see stored slots beyond a
rewound clock without admitting future work. A skip with no such evidence
may be reconsidered after a lost checkpoint. If `SkipWhileActive` needs a
previous ID whose record is missing, the tick fails instead of assuming
completion.

Use one serial owner per schedule, stable configuration and timezone rules
for each key, and retain the job records needed for replay. Durably save
both checkpoint fields together after each tick and before starting another
batch. Save any progress reached before an error. Restore the latest saved
pair so replay covers at most one unsaved batch. Stable IDs still deduplicate
retained jobs after an older restore, but overlap suppression is scoped to
the latest checkpoint and one serial owner. Application handlers still own
idempotency for their external effects.

### Schedule checkout qualification

Five tests passed with `jobs-schedule` alone and seven with SQLite enabled.
The synthetic cases covered a spring gap and an autumn fold, the inclusive
grace boundary, a bounded catch-up scan, missing or active previous work,
and a lost submit response. When a fold moved the civil clock back across
midnight, the scheduler checked eligibility by the UTC instant and submitted
the earlier slot once. In the SQLite process-restart test, replay from
the older checkpoint found the same stored Job ID and preserved its payload
and expired, unsettled claim. The overlap policy skipped the next occurrence.
Another claim settled the original job, and a later occurrence was admitted.
The stale-checkpoint regression kept an earlier skipped date absent while
recovering a later stored occurrence and its checkpoint position.
These checks used a controlled clock and a local database file.

## Optional read-only Jobs Dashboard

For a native application, enable the optional
`jobs-dashboard` and the selected `jobs-sqlite` or `jobs-postgres` feature.
An Axum 0.8 host mounts the dashboard with `Router::new().nest("/jobs", router())`.
The HTML page is `GET /jobs` (no trailing slash). The JSON routes are
`GET /jobs/api/jobs`, `GET /jobs/api/counts` and `GET /jobs/api/jobs/{id}`.
The page loads its same-origin stylesheet from `GET /jobs/dashboard.css`.

The application authenticates the principal and authorizes one application
or tenant scope on every request before inserting a clone of a server-owned
`Grant`. Each scope maps to a dedicated initialized SQLite file or PostgreSQL
schema. A shared store with mixed-tenant jobs is unsupported. Choose the
scope and grant from trusted application state. A Job ID grants no access.

This middleware example mounts one scope. The host authentication middleware
must run first and populate `Principal` from a verified identity and its
current permissions. The `scope` and `grant` arguments come from trusted host
configuration.

```rust
use axum::{Router, extract::{Request, State}, middleware::{Next, from_fn_with_state},
    response::Response};
use yetlet::jobs::dashboard::{router, Grant};

#[derive(Clone)]
struct Principal {
    jobs_read_scopes: Vec<String>,
}

async fn grant_jobs_read(
    State((scope, grant)): State<(String, Grant)>,
    mut request: Request,
    next: Next,
) -> Response {
    request.extensions_mut().remove::<Grant>();
    let allowed = request.extensions().get::<Principal>().is_some_and(|principal| {
        principal.jobs_read_scopes.contains(&scope)
    });
    if allowed {
        request.extensions_mut().insert(grant.clone());
    }
    next.run(request).await
}

fn jobs_routes(scope: String, grant: Grant) -> Router {
    Router::new().nest(
        "/jobs",
        router().layer(from_fn_with_state((scope, grant), grant_jobs_read)),
    )
}
```

Create a grant at startup with `Grant::sqlite(path)` or
`Grant::postgres(dsn, schema, tls)` for a v1 store. For v2, see
[retry-enabled stores](#retry-enabled-stores). Each grant checks its selected
store format when reading. A missing or incompatible store returns `503`.
The dashboard opens read-only connections to existing stores inside blocking
work. For PostgreSQL, use a limited reader role, a TLS connector that verifies
the server, and connection and statement timeouts. The application controls
request concurrency.

Dashboard responses set `Cache-Control: private, no-store`. A request without
a grant gets `403`. A valid ID absent from the authorized store gets `404`,
including an ID that exists only in another scope. Keep sensitive data out of
IDs and kinds. The dashboard withholds raw payloads, results, stack traces,
internal store identity and lease data. The routes provide read access only.

Pages accept `limit` from 1 through 100 (default 25) and an exclusive `after`
Job ID cursor in bytewise ID order. The list response contains `jobs` and
`next_after`. Use `next_after` as the next request's cursor or stop when it is
`null`. Pages and counts are live observations and can reflect different
points in time. The server-rendered summary, table and pagination work with
JavaScript disabled.

The v1 list items and ID lookup contain `id`, `kind` and `state`. The
`state` string is `pending`, `claimed`, `succeeded` or `failed`. The v1
counts response uses those four state names as keys.

### Retry-enabled stores

Also enable `jobs-retry` and construct
`Grant::sqlite_retry(path)` or `Grant::postgres_retry(dsn, schema, tls)` for
the corresponding initialized v2 store. Use the same routes and authorization
middleware. The server's choice of grant selects the store and response shape
for that scope.

The v2 list items and ID lookup retain `id`, `kind` and `state`, including
`waiting` for a scheduled retry. Each item also contains a `retry` object.

| Field | Meaning |
| --- | --- |
| `attempts` | Committed attempts so far, including the initial claim and any recovery that claimed the job again. |
| `max_attempts` | Attempt limit saved at submission. |
| `next_retry_at_ms` | The persisted retry time in Unix UTC milliseconds for `waiting`. This field is `null` in other states. |
| `exhausted` | `true` when the stored state is `failed` and all attempts were consumed. |

Exhaustion describes the attempt budget. It does not identify the cause or
retry classification of the last failure. A successful or still claimed job
at the limit is outside this subset. The v2 counts response adds `waiting`
and `exhausted` to the v1 keys. `failed` remains the total number of failed
jobs, including every exhausted job.
The v2 page shows attempts against the saved limit and the next retry time
in UTC. Its summary labels exhaustion as a subset of failures.

### Dashboard search and language

The HTML dashboard supports clickable status counts and exact Job ID search.
The HTML page and `GET /jobs/api/jobs` accept the same list parameters.

| Parameter | Meaning |
| --- | --- |
| `status` | Filter by `pending`, `claimed`, `succeeded`, `failed`, `waiting` or `exhausted`. Omit it for all statuses. |
| `id` | Match a full, case-sensitive [`JobId`](#submission-and-status). Omit it or leave it blank to clear the ID filter. |
| `after` | Use the exclusive bytewise Job ID cursor returned by the preceding page. Omit it to start at the beginning. |
| `limit` | Return 1 through 100 jobs per page. The default is 25. |

When both `status` and `id` are present, a job must match both. The `failed`
filter includes exhausted jobs. The `waiting` and `exhausted` filters return
empty lists for a v1 store. Summary counts cover the whole authorized scope.
For example, `/jobs/api/jobs?status=failed&id=batch-42` returns a list with
one matching item or an empty `jobs` array. Use `/jobs/api/jobs/batch-42`
when a missing job should return `404`. The list, counts and single-job JSON
response shapes stay the same for each store format.

The HTML page also accepts `lang=en` (default) or `lang=zh-TW`. For example,
`/jobs?lang=zh-TW&status=failed` opens the Traditional Chinese view of failed
jobs. Search and status selection start at the first page. Pagination
carries the filters, page size and language forward. The language link
keeps the current filters and cursor. Clear filters returns to the first
unfiltered page in the selected language. The page uses ordinary links and
GET forms so these controls work with JavaScript disabled. The application
still authorizes every request against its server-selected scope.

With JavaScript enabled, **Auto-refresh** offers 5, 10, 30 and 60 second
intervals. It starts off. The browser remembers the selection within the
current tab for this dashboard mount and pauses polling in hidden tabs.
Polling reads the current filtered page through the same authorized HTML
route. It keeps the search draft and focus in place. With JavaScript disabled,
reload the page to read current data.

### Dashboard checkout qualification

The YT-330 v1 checkpoint used Ubuntu 26.04.1 x86_64. Its scoped tests passed
on SQLite and on fresh, isolated databases running PostgreSQL 17.12, 18.7
and 19.0. They covered paging, counts, same-ID jobs in two scopes,
cross-scope denial, payload withholding, cache headers and HTTP
`400`, `403`, `404`, `405` and `503` responses. Chrome 159.0.8154.112
with JavaScript disabled rendered the HTML at 1280 and 390 pixels. Tab and
Enter activated Next page, and long IDs wrapped at 390 pixels. The HTML
response carried the default CSP header. This browser run verified the
declaration only.

### Dashboard v2 checkout qualification

The checkout was based on `c941d3e38acc76a71e6b7c6d656b04331e7abc52`. Its
141-file SDK source and test manifest retained SHA-256
`168798cfd9ea86807f0f91fd21a88a7311d0e13575220a373d7f8c9b4c9a0672`
before and after qualification.

On Ubuntu 26.04.1 LTS x86_64 with Rust 1.99, 11 focused native tests passed,
including v1 and v2 dashboard tests on SQLite 3.54.1. Five PostgreSQL tests
passed per isolated server version on 17.12, 18.7 and 19.0. They exercised
both dashboard formats, lease recovery with application data in the same
database, typed Settings and retry after restart. The dashboard tests covered
version mismatches, authorization and response projection, including payload
and internal identity withholding. Successful HTML and stylesheet responses
carried the default CSP header. A separate database reader role and TLS were
outside the loopback PostgreSQL test scope.

Native checks passed with each dashboard adapter, both with and without
`jobs-retry`. Default Core and default Browser Wasm checks and dependency
trees kept dashboard and job storage dependencies out of both builds.

A standalone synthetic loopback fixture served both formats, the same-origin
stylesheet, scoped counts and first and next pages with 25 and 11 records.
Default CSP headers were observed on HTTP responses. Responsive styles and
semantic markup were checked in source. Browser rendering, reflow, keyboard
interaction and active CSP enforcement remain unverified for this version.

### Dashboard search checkout qualification

YT-333 was tested on Ubuntu 26.04.1 LTS x86_64 with Rust 1.99.0, based on
`63e109e5897fd88752668e8e3df57b4bd30d9fc1`. The nine-file checksum list
includes the Cargo manifests and lockfile, Dashboard implementation and
focused tests. Its SHA-256 was
`8e84023868f7e38329bc66ab7b5d69f60499123dbf9b161ab75543cc469802fc`
before and after qualification.

Both Dashboard formats passed the scoped HTTP tests on SQLite and on each
isolated PostgreSQL 17.12, 18.7 and 19.0 server. The tests covered exact
case-sensitive ID matching, combined filters, status-filtered pagination,
retry subsets, authorization and unchanged JSON shapes. Strict Clippy and
the default Core and Browser Wasm isolation checks passed.

The refreshed Demo ran on private loopback with separate synthetic SQLite
v1 and v2 stores and enough pending jobs in each to page at the default
limit. Headless Google Chrome 159.0.8154.112 with Playwright Core 1.64.1
used Tab and Enter at 390 × 844 pixels with JavaScript disabled on both
formats. The keyboard sequence switched from English to Traditional
Chinese, selected Pending, followed Next page with the status, language
and limit preserved, and searched for `demo-004` to return to the first
page. Switching language kept the filters and clearing them restored the
unfiltered list. The checks confirmed the document language, visible focus
and no horizontal overflow or clipped controls.

All 28 HTML and stylesheet responses in the keyboard run returned `200`
with strict CSP and `Cache-Control: private, no-store`. Normal Pending page
loads on both formats at 1440 × 900 pixels with JavaScript enabled recorded
zero CSP violation events. Deliberate negative CSP enforcement remains
unverified. These results cover local checkout and synthetic Demo behavior.

## Checkout qualification

Four portable contract tests and four native SQLite adapter tests passed.
The restart test killed the first worker process after its claim committed.
A replacement reopened the same file, observed the original lease and
reclaimed the same Job ID at expiry with a new generation. The old claim
could no longer finish the job. Delayed work became claimable at its due
time and a final reopen found both original IDs in `Succeeded` state.
Two connections competing for one job produced one winning claim. The
tests used a controlled application clock and real processes and files.
Formatting and strict Clippy passed. Wasm checks for both feature selections
excluded the native adapter, and four existing feature graphs matched.

## PostgreSQL checkout qualification

Two integration cases passed on each of PostgreSQL 17.12, 18.7 and 19.0.
Each release used a fresh isolated database. The qualification covers fresh
database operation, with upgrades and data migration outside its scope.
The application schema and jobs schema shared one database. Application rows
were preserved and remained writable after the jobs operations. Competing
workers established one claim. A later generation reclaimed the original
Job ID at expiry and rejected both stale success and stale failure. Reopening
the store recovered the same ID and its terminal state.

The Settings exercise applied ordinary environment overrides to backend and
schema and resolved the bound DSN through the secret provider despite an
environment literal. The adapter received the resolved values through its
normal constructor. The original direct-submission `jobs-settings` sample
ran on SQLite and on each tested PostgreSQL release. Direct readback found
the original Job ID in `Succeeded` state at generation 1 with no active lease.
These results qualify the native checkout adapter in the isolated test scope.
