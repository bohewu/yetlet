# Issue Tracker production starter (YT-092)

A small, copyable native Rust SSR/API reference application. Create an issue,
read its list/detail, change its status, then restart the process: SQLite retains
committed issues. All pages/forms work without JavaScript, WASM, Vite or a browser
server circuit. This application explicitly selects SQLite, settings, anonymous
CSRF sessions and request IDs; none becomes a framework default.

This is an experimental reference, not supported hosting, HA, OIDC or security
qualification. The anonymous operator pages bind **127.0.0.1 only** in every
profile. Run locally or behind an operator-managed access-controlled boundary.
The command API has a separate shared Bearer token; it does not authenticate the
anonymous SSR pages and is not a user/role system. Do not expose this board as a
public service. Sessions are process-local and expire on restart; issue data is
persistent.

## Run with existing tools

Requires Rust 1.99+ and a native C compiler for bundled SQLite. The repository
CLI is unpublished; use its locally built executable directly. From this
directory, prepare the CLI and app's dependency cache once. On Linux, the app directory
and CLI inputs must be owned by you and not group/world-writable, as required
by the existing [CLI filesystem contract](../../tools/yetlet-cli/README.md):

```bash
cargo build --locked
cargo build --locked --manifest-path ../../tools/yetlet-cli/Cargo.toml
```

Create a private `.env.development` containing `APP_SERVICE__API_TOKEN=` followed
by your unique 64-character lowercase hexadecimal secret. For example, with an
existing OpenSSL executable on Unix, create the file once without overwriting:

```bash
(
  umask 077
  set -C
  {
    printf '%s' 'APP_SERVICE__API_TOKEN='
    openssl rand -hex 32
  } > .env.development
)
```

Select the existing Development secret source, then invoke only the Yetlet CLI:

```bash
export APP_ENVIRONMENT=Development
export YETLET_DEV_SECRETS="$PWD/.env.development"
../../tools/yetlet-cli/target/debug/yetlet run
```

On Windows PowerShell, prepare the same private secret file, protect it with
an operator-owned ACL, then set `$env:APP_ENVIRONMENT = 'Development'` and
`$env:YETLET_DEV_SECRETS = (Join-Path $PWD '.env.development')`. Run the same
locally built CLI with `& ..\..\tools\yetlet-cli\target\debug\yetlet.exe run`.
Python and an outer `cargo run` are not required to launch the application.
If the CLI is already on PATH, the launch command is simply `yetlet run`.

Open <http://127.0.0.1:3010/>. Ctrl-C closes admission and drains work for up to ten seconds.
`yetlet watch --manifest-path <absolute-app-directory>/Cargo.toml` selects the existing Watchexec
watch/rebuild/restart path; Watchexec must already be installed. `yetlet build`
uses the app-owned lockfile and offline Cargo cache:

```bash
../../tools/yetlet-cli/target/debug/yetlet build
```

The existing CLI reads `[cli]` in the same base/profile settings; Vite is disabled.
There are no new CLI options. CLI generators still accept only their declared
scaffolds: this edited reference app does not extend `new --service`, Docker,
Compose or Kubernetes generation. See [CLI contract](../../docs/CLI-CONTRACT.md).

## Manual acceptance

Use this short journey to check the application yourself. Keep the CLI terminal
open so you can stop and restart the same app with the same settings/database.

| Step | Action | Expected result |
|---|---|---|
| 1 | Create an issue with a recognizable title and description | The detail page shows your exact text, status `open` and version 1 |
| 2 | Follow "All issues", then reopen your issue | The list and detail show the same saved issue |
| 3 | Select "In progress" and submit "Update status" | The detail shows `in_progress` and version 2 |
| 4 | Refresh the browser page | The same issue, status and version remain |
| 5 | Press Ctrl-C in the CLI terminal, run the same `yetlet run` command, then refresh | The committed issue remains after restart |

The automated tests separately cover stale-write conflicts, invalid input/body
limits, CSRF rejection, escaping/CSP, configuration precedence and secret-safe
errors/logs. This journey checks visible functionality; formal visual,
accessibility and cross-browser qualification remain separate work.

## Settings and secrets

`yetlet::config` loads `base.toml` → selected `development.toml`, `staging.toml` or
`production.toml` → explicitly selected Development secret file → `APP_*` OS
overrides. `APP_ENVIRONMENT` accepts exactly `Development`, `Staging`,
`Production`; omission selects Production. Every application settings structure
rejects unknown fields. There is no automatic `.env` discovery.

- `YETLET_CONFIG_ROOT`: optional absolute settings directory; parent traversal is
  rejected. Copy all four TOML files there for runtime deployment. It also anchors
  relative database paths, independently of the process working directory.
- `YETLET_DEV_SECRETS`: absolute dotenv file, read only in Development. Staging
  and Production do not inspect even a selected missing secret file.
- `APP_SERVICE__API_TOKEN`: required 64-character lowercase hexadecimal value.
  No usable credential is shipped. Use a unique secret for each installation.
- `APP_DATABASE__PATH`: persistent database path. Default `data/issues.sqlite3`
  is relative to the selected configuration root; an absolute operator-owned
  volume path is supported. Parent traversal, `:memory:` and Windows drive-relative/root-only paths are rejected.
- `APP_SERVER__PORT`: integer 1–65535 (default 3010). Host remains loopback-only.
- `APP_LOGGING__LEVEL`: `error`, `warn`, `info` (default), or `debug`.
- `APP_METRICS__ENABLED`: boolean, default `false`; opt-in app-owned Prometheus
  collection at `GET /metrics`. Older settings without this table remain valid.
  See [YT-128 implementation status and limits](https://github.com/bohewu/yetlet/blob/be337ff02826978a9baa1b88ddf85696cb4406b4/docs/YT-128-OBSERVABILITY.md).

For Staging/Production, supply the API secret through the process environment
from the operator's secret manager. Never copy `.env.development` into images,
public assets or version control. The server does not serialize settings, tokens,
paths or database diagnostics. Configure the selected settings root explicitly
when moving the built executable: its default is the original manifest directory.

## HTTP contract

| Route | Behavior |
|---|---|
| `GET /` | Latest 100 issues and create form |
| `POST /issues` | CSRF-protected create; 303 redirect to detail |
| `GET /issues/{id}` | Detail and status form |
| `POST /issues/{id}/status` | CSRF-protected versioned status update; 303 redirect |
| `GET /api/issues` | Latest 100 issues as JSON |
| `GET /api/v2/issues?status=open` | Latest 100 matching issues; required status is `open`, `in_progress` or `closed` |
| `POST /api/issues` | JSON `{title, body}`; 201 with issue/location |
| `GET /api/issues/{id}` | JSON issue |
| `PATCH /api/issues/{id}` | JSON `{status, expected_version}` |
| `GET /health/live` | Process liveness independent of database |
| `GET /health/ready` | Lifecycle readiness and real schema/connection probe |

All `/api` routes require `Authorization: Bearer <token>` and reject browser
`Origin` headers. They are command-oriented; there is no CORS or browser token
injection. Status values are `open`, `in_progress`, `closed`. An issue contains
`id`, `title`, `body`, `status`, `version`. Both forms and JSON cap request bodies
at 16 KiB, title at 120 characters and body at 4,000. Concurrent updates use the
expected version: a stale write returns 409 without changing stored data.
Invalid requests return bounded errors; unknown database failures return generic
500, busy/unavailable storage returns 503, missing issues return 404.

Pages use the existing escaped renderer, English document metadata and strict
CSP. Anonymous sessions use HttpOnly/SameSite cookies, explicit local HTTP mode
and hidden CSRF tokens. API credentials never enter HTML or session state.

## Single-instance reference and schema recovery boundaries

This optional production **starter** is still an application-owned private
single-instance reference, not a certified public deployment recipe.
The historical 2026-10-23 YT-133 checked a trusted workstation →
verified SSH host/key → local forward → bounded loopback reverse proxy →
the existing `127.0.0.1` application. A tunnel is *access transport*,
not user authentication; SSR uses anonymous Memory Session for CSRF
rather than operator identity, while the JSON API requires its separate
configured literal Bearer token and rejects Origin-bearing calls.
Keep the canonical Host restriction, security headers, Cookie/Vary,
no-store, CSRF and API credential boundary; never remove Origin to
make a reverse proxy appear to work. `/health/live`,
`/health/ready`, and enabled `/metrics` bypass business admission
and have no independent auth; expose only under a protected local
operator surface. A browser outside trusted loopback/SSH or a public
HTTPS service requires **new** Auth, cookie, trust and deployment
qualification. The documented reference uses an optional **2vCPU/2GiB
persistent local SSD starting point**, not guaranteed hardware.

Startup must open, migrate and **verify the current schema/data** before
listening; never automatically create a new empty database in place of
unexpectedly missing, empty, replaced or corrupt persistent storage.
Liveness is not SQL correctness; readiness is a one-second guarded
schema/query probe sharing the four SQL permits, so it can return 503
on saturation. A selected operator implementation used a bounded 60s
startup gate and periodic protected probes; **no automatic restart,
watchdog, protection against an untrusted local user or production SLO**
is selected by that local fixture. Graceful withdrawal stops new
HTTP/SQL admission and drains started work, including a write that may
commit after a caller loses its response. Never retry an uncertain
create without reconciliation.

For a matching **schema-2** backup and recovery, remove/drain old
writers, bind a consistent selected source snapshot and private
configuration, verify exact schema/status index/data/acknowledged
effects, and rehearse rejection of invalid restore inputs before
making a fresh candidate eligible. A v1 process already serving must
be stopped before schema-2 migration; after new-schema writes,
forward-fix is safer than a blind schema-1 rollback. Reopen with the
correct binary, verify integrity, liveness/readiness, protected API,
SSR/session/CSRF and actual business history, and only then admit
traffic. A historical local YT-135 rehearsal measured a **113.14ms
withdrawal-to-complete-eligibility RTO proxy**, including deliberate
refusal; it is **not** a consumer RPO/RTO, HA, power-loss durability,
remote traffic cutover or DR certificate. Raw inputs/logs are
task-owned, while the full original report and failures are
recoverable through local Git `99906e421c0510231291bf527e2cbd2e7ad0ffda`
without claiming remote availability. Historical v1 B2 recovery,
current schema2 recovery and YT-134 local/Azure throughput are
**distinct** fixtures. For their actual rejected points see
[Qualification Matrix](../../docs/QUALIFICATION-MATRIX.md#historical-operations-capacity-and-recovery-cohorts)
and [Deployment Profiles](../../docs/PRODUCTION-DEPLOYMENT-PROFILES.md#bounded-private-and-azure-operations).

## Operate, copy and extend

The app initializes and checks its versioned SQL schema before binding. SQLite
uses WAL, a two-second busy timeout, and at most four dispatched blocking
operations, with **zero permit waiters**. Excess SQL work immediately returns
503. Each operation opens/closes a connection on Tokio's blocking pool; the
closure owns its permit until the connection closes, even if its caller leaves.
Startup rejects unsupported or malformed schemas.

V2 adds an application-owned status index and upgrades schema 1 to 2 in one
startup transaction; issue fields and existing routes remain compatible.
Retained v1 binaries refuse schema 2 at startup. Stop/drain v1 before upgrade;
an already-running v1 can still serve legacy requests despite failing readiness.
Reload held pages to obtain fresh process-local CSRF sessions. Stale expected
versions return 409. The [YT-131 compatibility record](https://github.com/bohewu/yetlet/blob/be337ff02826978a9baa1b88ddf85696cb4406b4/docs/YT-131-MIXED-VERSION-COMPATIBILITY.md)
contains actual old/new HTTP/data evidence and the upgrade/rollback procedure.
Rollback requires a verified schema-1 backup and no unaccounted later writes;
preserve schema-2 data and forward-fix after new writes. The B2 runbook's schema-1
commands and measurements describe v1; current backups require schema-2/index
checks and a matching binary. Bounded local C1 verification received independent reviewer PASS and controller acceptance.

### Opt-in issue intake configuration and audit (YT-318 / YT-317)

The native application feature `intake-configuration` is a configuration
consumer study. The default binary and its schema-2 deployment qualification
remain applicable to their existing scope. The selected feature migrates an
existing schema-1 or schema-2 issue database to schema 3 on startup, preserving
issue rows and the status index. Stop and drain all older writers, select a
disposable database or an appropriate verified backup, and start the feature
binary before operating on its settings. An older binary refuses schema 3 on
startup. The historical schema-2 deployment preflight and recovery receipts
do not qualify this experimental schema-3 path.

Use the existing application settings and private API token configuration. In
two local operator terminals, select the same separate database and compile
the same feature. Start the ordinary server in the first terminal.

```sh
export APP_DATABASE__PATH=data/intake-configuration-case.sqlite3
cargo run --locked --features intake-configuration
```

In the other terminal, with the same configuration and environment, inspect
and preview a new policy.

```sh
cargo run --locked --features intake-configuration -- intake show
cargo run --locked --features intake-configuration -- intake preview paused 10
```

The preview displays the current scoped revision, proposed typed policy and
changed fields. Substitute the displayed `base_revision` for `REVISION` in the
following command to approve those exact values.

```sh
cargo run --locked --features intake-configuration -- intake apply 'REVISION' paused 10
cargo run --locked --features intake-configuration -- intake audit
```

New issue creation through the existing SSR form and Bearer API now returns
409 while paused. Preview and apply `open 10` to reopen intake. `unlimited`
removes the active-issue threshold. The threshold (1–100000) counts open and
in-progress issues when a new issue would be created. It does not limit status
changes or mutate existing issues. The default migrated policy preserves the
original unlimited, open behavior. Changes take effect at the next creation
transaction, with no restart or resource acquisition required.

The command opens only an existing database, and preview/show/audit use a
read-only connection. The application owns the private local operator
boundary through filesystem access. No anonymous SSR user, API bearer or
browser input grants configuration authority. The operator explicitly approves
the typed values and scoped revision in `apply`; drafts and approvals are
not separately persisted. Re-preview after modifying the proposed values.
Applying a stale revision returns a conflict. A current no-op preserves the
revision and skips history. A successful change advances the revision and
appends the structured committed event in the same Immediate transaction.

Audit readback returns the latest 50 durable events with a classified local
operator actor, action, target, committed outcome, revision-based correlation,
timestamp and allowlisted before/after settings. It excludes API credentials,
issue content and raw error payloads. The actor identifies the local operator
authority class rather than an individual OS identity. If audit append fails,
the settings write rolls back. Output loss or an unconfirmed commit requires
authorized `show`/`audit` readback before retry. Direct database edits,
untrusted local users, backup rollback and separate copies that preserve the
same store identity are outside the revision guarantees. Discard pending
plans after restoration. Retention and backup remain application-owned.

Focused verification of the case and existing routes:

```sh
cargo test --locked --features intake-configuration --all-targets
```

See the [application case assessment](../../docs/YT-317-318-APPLICATION-CASES.md)
for the shared-demand evaluation with Modular Shop.
The [scoped revision and typed intent API](../../docs/YT-318-SCOPED-REVISION-API-DESIGN.md),
published in SDK rc.10,
now supplies the shared pure value and preview operations while retaining the
original operator token, projection and transaction-owned audit history.
The intake feature also selects the published `yetlet/audit`
structured event value for its metadata and typed policy transition. The
[structured event design](../../docs/YT-317-STRUCTURED-AUDIT-EVENT-API-DESIGN.md)
describes the shared write and readback checks. The existing schema-3 history,
colon-delimited correlation, JSON fields and same-transaction append remain
application-owned.

Application routes also admit at most 32 active HTTP handler futures with zero
waiters and a five-second request deadline. Capacity rejection is 503, separate
from rate-limit quotas/429. The deadline returns 504 with an explicit warning
that a submitted write may still complete. It covers awaited body parsing and
handler work until Response creation, not socket/header arrival or response
transmission. Both API JSON and browser text errors retain security headers and
request IDs. Health routes and the explicitly enabled metrics endpoint bypass HTTP admission: liveness
performs no SQL; readiness uses the same four SQL permits and a one-second probe
budget, so saturation or shutdown returns 503. There are no streaming/SSE routes.
`web::app` keeps its signature and selects these defaults; consumers can select
`web::app_with_admission` with `Admission` (1–1024 requests, positive deadline up
to 60 seconds). Existing settings files need no new keys.

This checkout also provides an optional `sdk-health` build selection for the
same readiness route. It declares one required `storage` dependency with a
1,000 ms freshness TTL and continues to use the app-owned SQL probe, deadline,
admission and drain. The default uses the direct application-local evaluator.
Both selections preserve the existing liveness and readiness HTTP contracts.
Run `cargo test --locked --manifest-path examples/production-starter/Cargo.toml
--features sdk-health` from the repository root to exercise the optional path.
The Starter selection uses the `health` feature available in published SDK
`1.0.0-rc.10`. See the [health guide](../../docs/HEALTH.md).

The SQLite busy timeout bounds lock waits, not the whole operation or filesystem
IO. Dropping a request before SQL dispatch starts no work; once dispatched,
blocking work may run or commit after a 504, disconnect or shutdown signal.
**Do not blindly retry a timed-out create:** it has no idempotency key. Inspect
current persisted issues and reconcile uncertain outcomes; a list read racing
an unfinished write is not proof that it failed. Versioned status updates retain
their expected-version check; reload before deciding whether to retry. A lost
response, 503 or 504 is not evidence of rollback.

The separately activated [YT-137 contract research](https://github.com/bohewu/yetlet/blob/be337ff02826978a9baa1b88ddf85696cb4406b4/docs/YT-137-WRITE-OUTCOME-IDEMPOTENCY.md)
reviews this unknown-outcome risk alongside other consumers' retry/replay
behavior, operation identity, authorization, atomicity, retention and recovery.
The accepted decision retains no automatic mutation retry and makes unresolved
identity/late-write ambiguity explicit; independent Reviewer PASS, zero issues
and required followups. This research is Done at documentation-only scope and
does not add an idempotency key, automatic mutation retry or runtime middleware.

Shutdown registers native signals before bind, marks the process unready, closes
SQL/new HTTP admission, then drains Axum handlers **and detached SQL work**.
Only complete draining emits `stopped` and exits successfully. A ten-second grace
expiry emits `shutdown_incomplete` and exits with status 1 without waiting for
Tokio runtime destruction. Remaining writes have unknown outcomes; process exit
is not an application rollback. Reopen/check the database before reconciliation.
The grace is a cooperative runtime deadline, not an OS watchdog against a stalled
runtime. Linux SIGINT/SIGTERM and Windows Ctrl-C/Ctrl-Break are handled. The new
shutdown behavior has local Linux evidence; Windows execution is not rerun here.

See [YT-127 admission evidence](https://github.com/bohewu/yetlet/blob/be337ff02826978a9baa1b88ddf85696cb4406b4/docs/YT-127-ADMISSION-OVERLOAD.md) for normal
load, overload/recovery, late writes, shutdown and operating limits. TCP connection,
header/transport and downstream body limits remain deployment responsibilities;
this application policy is not network DoS protection or a capacity benchmark.

Logs are JSON tracing events containing a fixed event name, process-local numeric
request ID, method, status and duration. No request URI/query, bodies, headers,
secret values or raw error chains are logged. `x-yetlet-request-id` is generated
by the server, overwrites inbound IDs, and resets on process restart. Configure
log collection/rotation outside this application. Native request spans now carry
local correlation into blocking SQL diagnostics. Optional app-owned Prometheus
collection exposes finite method/status, admission, SQL and sampled readiness
signals without a global recorder or background exporter. `GET /metrics` uses
the same loopback-only operator boundary as health, excludes scrapes from HTTP
counts and stays available during application saturation. SQL permit queue wait
is explicitly zero, not SQLite lock or blocking-pool wait. HTTP timing ends at
response creation; detached SQL remains active until its closure finishes.
Neither measurement proves durable writes. Startup/shutdown remain JSON events.

The [YT-128 record](https://github.com/bohewu/yetlet/blob/be337ff02826978a9baa1b88ddf85696cb4406b4/docs/YT-128-OBSERVABILITY.md) lists exact signals,
configuration, privacy, collection and lifetime limits. This implementation is
accepted at bounded local A2 scope after concurrent tests, actual localhost fault
collection and independent Reviewer PASS with zero issues or required followups. No distributed
tracing or persistent sessions are provided.

The separately activated [YT-136 bounded collection reference](https://github.com/bohewu/yetlet/blob/be337ff02826978a9baa1b88ddf85696cb4406b4/docs/YT-136-TELEMETRY-COLLECTION.md)
adds [optional CLI snapshot/log guidance](deployment/telemetry/README.md), reusing
the accepted metrics/logging and private-edge evidence. Focused enabled, stopped
and disabled collection, last-good preservation, correlated log projection and
oversize refusal passed; owned cleanup is complete with independent Reviewer
PASS, zero issues and required followups, completing YT-136 at bounded optional
reference scope. Collection must distinguish a fresh
valid sample from disabled/down/failed collection and a retained last-good
snapshot. No collector service, sink, alert, log rotation or new runtime is
installed by default; production retention and operations remain consumer choices.

Keep the database and its WAL/SHM siblings on writable persistent local storage.
Use SQLite's supported backup workflow or stop the process before copying the
complete database; do not copy only a live main file or delete WAL files. Restore
into a separate local directory and verify the application can open it before
switching an instance. This example does not qualify network filesystems,
multiple replicas, migration rollback, long-load performance or HA.

Copy this directory and retain its `Cargo.lock`. This sample uses the current
source checkout: adjust the `yetlet` dependency path in `Cargo.toml` to your
framework checkout. Its `web` and `html` features provide `yetlet::web` and SSR;
other native capabilities remain explicitly selected. Published SDK alpha.8 is
unchanged by this source migration. Application-specific SQL lives in `migrations/`, settings in
`src/config.rs`, handlers/views in `src/web.rs`, persistence in `src/store.rs`,
and startup/signal ownership in `src/main.rs`. There is no ORM, DI container or
required Controller. Authentication, pagination and deletion are later app choices.

```bash
cargo test --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
cargo fmt --check
```

See [YT-092 verification](https://github.com/bohewu/yetlet/blob/b610acc7e098020b6b59dfa0d1ab2b75b059e656/docs/YT-092-STARTER-VERIFICATION.md) for actual
platform evidence, limitations and the lessons that should inform later
scaffolding work.

The [YT-129 local load/soak/recovery record](../../docs/QUALIFICATION-MATRIX.md#historical-operations-capacity-and-recovery-cohorts)
reports one predeclared synthetic run on the retained v1 debug binary and temporary
**tmpfs** SQLite data. Passing paced normal points span 43.64–467.01 requests/second;
two clients sustained 153.08 requests/second for 45 seconds with zero errors or
rejections and p99 5.80 ms. The eight-client step failed the declared rejection
and CPU thresholds. Forced SQLite-lock overload recovered and owned resources
were cleaned. YT-129 is Done after independent Reviewer PASS at this bounded local scope;
these measurements do not qualify persistent storage, release builds, long soak
or deployment capacity.


The [YT-134 release/storage capacity reference](../../docs/QUALIFICATION-MATRIX.md#historical-operations-capacity-and-recovery-cohorts)
records 23,549 predeclared direct-loopback requests against the accepted release
executable and disposable schema-2/ext4 data. The highest tested passing point
was 452.48 req/s for about ten seconds; two workers sustained 153.65 req/s for
20 seconds. Step 8 failed with 27.5568% 503 and two readiness 503 samples; lower
loads recovered, acknowledged writes reconciled and owned resources were cleaned.
YT-134 is Done at bounded optional reference scope after independent Reviewer
PASS, zero issues and required followups. These measurements do not
qualify SSH/proxy throughput,
consumer hardware/SLO, long soak, crash durability or production deployment.
The separately authorized [ephemeral Azure supplement](../../docs/PRODUCTION-DEPLOYMENT-PROFILES.md#bounded-private-and-azure-operations)
uses separate app/load VMs and a managed data disk. Its 34,329-request workload,
write reconciliation, ordinary reboot/readback and full deletion are complete,
with separate independent Reviewer PASS, zero issues and required followups.
Failed cloud load points and probe/clock limits remain explicit; local PASS
keeps its own scope.

The separately activated [YT-135 current-schema recovery reference](../../docs/PRODUCTION-READINESS-PHASE2.md#current-schema-recovery-and-starter-ownership)
targets the accepted release binary and schema 2, including the status index,
complete business rows/sequence, safe fresh restore and explicit loss accounting.
The three-row snapshot restored exactly; two deliberately excluded source
acknowledgments were reconciled, zero unknown outcomes remained, a missing-index
candidate was refused, and an accounted postrestore create plus same-release
restart preserved all four rows. Owned cleanup is complete; independent Reviewer
PASS has zero issues and required followups, completing YT-135 at bounded optional reference scope. Historical YT-130/131 results below retain their original binary/schema scopes. The separately activated
[YT-141 performance reference](../../docs/QUALIFICATION-MATRIX.md#historical-operations-capacity-and-recovery-cohorts) compares
community tools before a bounded new controlled-arrival read-only API workload.
Independent contract review passed; the [optional k6 script and guidance](deployment/performance/README.md)
produced 14,006 measured valid-200 responses plus 501 warmup at fixed 100/500/s,
zero drops/errors, p50/p95 1/2 ms and p99 2–4 ms. Both repetitions/recovery
met the investigation bounds; no saturation maximum is established. Twenty
acknowledged rows/schema/index/sequence were unchanged, and native stop/owned
cleanup completed. YT-141 is Done at bounded optional local reference scope after final independent
Reviewer PASS, zero issues and required followups; eight hashes matched.
No benchmark dependency or bypass is added to the app.
The separately activated [YT-142 saturation/recovery follow-up](https://github.com/bohewu/yetlet/blob/1d0eabcb99eeeb681795c1db3e27b2a5b47e0bcb/docs/YT-142-SATURATION-RECOVERY.md)
has initial contract PASS and new isolated measurement/cleanup. The first
1,000/s point failed with five SQL-admission 503 responses among 10,001 requests
(~0.05%), without CPU or generator saturation. Immediate 250/s recovery completed
7,501 valid HTTP 200 responsess, all 30 bins healthy; full 20-row/schema/index/sequence unchanged.
The ladder stopped before 2,000/s and higher; no new matched passing bracket or maximum is
established. YT-142 is Done at bounded optional observation scope after final independent
Reviewer PASS, zero issues/required followups; eight hashes matched. The load
point remains FAIL. No app
optimization or old passing-proof replay is selected.

The [YT-130 backup/restore runbook](https://github.com/bohewu/yetlet/blob/be337ff02826978a9baa1b88ddf85696cb4406b4/docs/YT-130-BACKUP-RESTORE.md) records
a supported SQLite backup, fresh local restore with exact schema/business-data
checks, measured RPO/RTO, process-local Session loss, and actual startup refusal
for an unsupported-schema candidate. Local recovery took 52.36 ms; backup-start
recovery-point age at outage was 41.30 ms, with two deliberately later acknowledged
mutations excluded. These are historical v1/schema-1 synthetic debug/ext4 observations; external
cutover, storage-loss durability and deployment recovery objectives are unqualified.
YT-130 is Done at bounded local B2 scope after independent Reviewer PASS, zero issues and required followups;
YT-131 is Done at bounded local C1 scope after independent Reviewer PASS and controller acceptance. Follow
the version-specific preflight before startup: a missing path
can initialize an empty database, and readiness alone cannot prove recovery.
