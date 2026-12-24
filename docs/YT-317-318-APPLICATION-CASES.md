# YT-318 / YT-317 — Independent application configuration and audit cases

**Source baseline:** `6834e5b03007e58dcfee584bba936ad0c49da2ee` on
`parallel/application-services`. **Scope:** application-consumer validation and
reassessment of SDK extraction admission. Independent review passed after
the compatibility repair.

The prior [Configuration evaluation](YT-318-CONFIGURATION-DESIGN.md) and
[Audit evaluation](YT-317-AUDIT-DESIGN.md) found insufficient demonstrated
reuse. The owner selected two independent working application consumers to
exercise configuration changes and committed audit history before selecting an
SDK API. These are new, deliberately selected repository cases with distinct
business rules, not a claim of independent external adoption or production use.

## Plan and delivered cases

1. Extend two existing native applications with a narrow, independently owned
   configuration object whose values change their regular business behavior.
2. Exercise typed draft input, deterministic preview, explicit local operator
   approval, scoped revision comparison, conflict rejection and adoption in the
   actual application transaction. Include committed audit evidence in the same
   write boundary and verify its safe readback.
3. Verify existing and selected-feature behavior, migrations, invalid input,
   competing edits, cross-store revisions, audit failure rollback and actual
   user-facing application behavior. Obtain independent review before
   reassessing extraction; leave global planning documents to integration.

| Independent application | Configuration purpose | Normal application consumer and evidence |
| --- | --- | --- |
| [Issue Tracker production starter](../examples/production-starter/README.md#opt-in-issue-intake-configuration-and-audit-yt-318--yt-317) | `intake-configuration`: open/paused intake and optional active-issue threshold | Existing issue create SSR form and Bearer API use `Store::create`. The threshold counts open/in-progress issues when admitting a new issue; status changes remain independent. A paused or full intake returns HTTP 409. Existing native settings select the database; startup credentials are not editing inputs. |
| [Modular Shop](../examples/modular-shop/README.md#optional-checkout-configuration-and-audit-yt-318--yt-317) | `checkout-configuration`: optional total-unit and total-value-in-cents limits | Existing authenticated cart/checkout uses `Database::place_order`. The current committed limits are checked against actual transactional quantity and pricing. Rejected checkout leaves cart, inventory and orders intact. A retry of an already committed checkout key returns that order under its existing idempotency contract. |

Both examples add opt-in application features while retaining their original
default schemas and behavior. The starter feature upgrades schema 1/2 to 3;
the shop feature upgrades schema 1 to 2. Migrations preserve existing domain
data and initialize unlimited/default-open settings. Stop and drain old writers
before migrating a selected database; older binaries reject the newer schema
at startup. Historical deployment and recovery receipts remain bound to their
original schema and executable. Default schema and SDK contracts remain
independent of these cases.

## Configuration behavior in the two applications

The [starter implementation](../examples/production-starter/src/intake_configuration.rs)
uses a typed open/paused value and an optional bounded active-item count. Its
[startup and operator entry point](../examples/production-starter/src/main.rs)
retain the existing settings loader and app-selected database path. The
[store](../examples/production-starter/src/store.rs) checks the policy inside
its issue creation transaction and the
[existing web routes](../examples/production-starter/src/web.rs) propagate a
bounded business conflict.

The [shop implementation](../examples/modular-shop/src/checkout_configuration.rs)
uses two typed optional numeric limits with different domains and a distinct
revision representation. The [shop database](../examples/modular-shop/src/database.rs)
checks them within the same checkout transaction as order/inventory writes
after the existing idempotency lookup. The
[order handler](../examples/modular-shop/src/orders.rs) retains the existing
customer identity, CSRF and order ownership boundaries.

Both normal binaries expose explicit feature-selected local operator commands
with `show`, `preview`, `apply` and `audit`. See the application guides for the
manual journeys. `preview` creates a typed proposal against the current
authoritative revision and returns a deterministic, allowlisted comparison.
It reads an initialized database through a read-only SQLite connection; it
performs no configuration writes, migrations, audit appends or service
adoption. Normal application startup initializes or upgrades the database.

The local command operator explicitly approves the base revision and proposed
values by supplying both to `apply`. No persisted draft, signed preview token
or approval lifetime is implemented. An operator who changes the proposal
must preview it again; an apply cannot prove a prior preview occurred. Both
applications revalidate typed arguments and check the exact authoritative
scope and generation inside a SQLite Immediate transaction. Each successful
non-no-op change advances the generation once; equal current plans return
unchanged with no audit append. Reversal to an earlier value still advances
the generation. Separate freshly initialized database instances have distinct
generated scopes. Revision exhaustion rejects a changed apply. The scope
survives normal close/reopen. Restored backups, copied identities and direct
out-of-band SQL changes are outside the freshness guarantee; discard pending
plans before such recovery and do not treat timestamps, content equality or a
revision token as proof of authorization. A local process with database
filesystem authority owns the operation. There are no new network configuration
endpoints and no customer/editor-supplied operator identity.

Application-specific storage errors remain local. Invalid typed plans and stale
revisions have finite, separate diagnostic categories; SQL errors and source
paths are not projected. A successful commit returns its authoritative new
revision. Commit errors are treated conservatively as unconfirmed. Output
failure can also leave a committed change; reconcile with the app-owned show
and history readback before additional mutations. The two cases do not claim
durable approval storage, distributed concurrency, multi-source coherence,
secret rotation, a general hot-reload system or a production operator identity
provider.

## Audit behavior and privacy

The [starter migration](../examples/production-starter/migrations/0003_intake_configuration.sql)
and [shop migration](../examples/modular-shop/migrations/0002_checkout_configuration.sql)
own different policy and history tables. Each persists a structured committed
event using application-controlled actor (`local_operator` authority class),
action, target, outcome, scoped revision correlation and database time, plus
the selected typed changes. A revision correlation denotes this configuration
operation, not a request identity, human identity or session credential. The
starter projects before/after policy values; the shop projects its changed
fields. Both expose at most the latest 50 durable records as JSON and validate
the event labels and correlation against the store identity before export.

An audit insertion failure rolls back the policy mutation. Stale, invalid and
current no-op applies do not append a committed-effect event. Attempts and
denials remain ordinary safe command outcomes under each app's authority
policy. The readback excludes API tokens, customer login codes, credentials,
full settings, business content, raw input and upstream error chains. Neither
operator command takes an arbitrary actor, event payload or sink address.
Retention, backup, access control and external delivery are app/operator
decisions. JSON readback is an observation of committed SQL history rather
than a separate required durable destination acknowledgment.

## Reuse reassessment

The cases demonstrate real use of the edited configuration in their existing
independent business transactions, and exercise the same categories of edit
and audit outcomes under different domain validation rules. They intentionally
do not share a helper implementation. Similarity imposed by the selected
experiment is weaker evidence than unrelated external application adoption;
the actual duplicate code and tested business effects make it useful for
evaluating a narrow next slice.

| Candidate | New evidence | Reviewed admission assessment |
| --- | --- | --- |
| Startup typed validation convenience | Existing loader is used to select starter settings while Shop has native path selection; new policy parsing/validation derives distinct types, bounds and diagnostic categories. | Keep app-specific typed validation. No generic validation trait or new Loader callback needed. |
| Scoped revision value and exact comparison | Starter validates a hexadecimal store scope and integer revision in `valid_scope`/`valid_revision`/`token`; Shop implements the same invariants with a typed `Revision`, different encoding and generation handling. Both test cross-store, concurrent stale, semantic reversal and exhaustion behavior. | Concrete reuse evidence now supports a narrow SDK API design review for a pure scoped-revision value and immutable typed intent/preview binding. Select representation and freshness semantics in that review. |
| Draft/Preview/Apply and safe change projection | Starter `changes` emits typed boolean/count variants; Shop `compare` emits bounded quantity/value field differences. Both derive deterministic preview from a revision, recheck at apply, handle no-op and map commit uncertainty. | A small transport-independent plan/comparison helper is a credible candidate if its API removes the demonstrated duplicate orchestration without requiring arbitrary serialization or owning the app transaction. Approval proof, revision issuance, auth and persistence remain app-owned. No generic editor, storage trait or automatic apply. |
| Structured audit event metadata | Both have actual required committed events with actor/action/target/outcome/correlation and time, but authority class and effect purpose are locally selected. Before/after and changes projections differ. | Candidate minimal metadata may be revisited alongside the configuration helper. Current fixed app-owned fields and typed payloads are sufficient; a general event API still needs concrete reuse beyond the constrained local operator case. |
| Replaceable audit sink and delivery contract | Both deliberately require their own SQL history in the mutation transaction. Both use bounded JSON readback but neither requires alternative durable destination admission, acknowledgment or recovery. | Retain application-owned audit. No replaceable durable sink, queue, outbox or delivery trait is admitted by this evidence. |

The original implementation admission required independent design review and
demonstrated demand for the specific slice. The source evaluations and new
application cases support revisiting the configuration revision/plan subset.
The implementation gate for an SDK helper needs a concrete API decision and
independent API design review, including proof that the helper preserves
existing `config`/`secrets`, does not assume an authority/store, and does not
copy server settings into Core or Browser. The owner has already conditionally
authorized a first-stage implementation when both gates pass. This case
delivery changes application examples, and leaves the shared SDK API
unselected. General mutable configuration, external delivery and generic
validation remain deferred. See the design review and final evidence receipt
below for the accepted conclusion.

## Acceptance and evidence

The real case tests invoke the operator binaries and existing application
routes. The starter tests are in [existing HTTP integration tests](../examples/production-starter/tests/http.rs)
and the [store upgrade tests](../examples/production-starter/src/store.rs).
The shop tests are in [checkout configuration integration tests](../examples/modular-shop/tests/checkout_configuration.rs)
and [existing shop tests](../examples/modular-shop/src/tests.rs). They exercise
migration preservation, preview/no-op/stale/conflict, cross-store mismatch,
competing writers, semantic reversal, revision exhaustion, rollback on failed
audit insertion, safe handling of invalid audit correlation, API/customer
behavior, persistence, and the shop's idempotent checkout behavior across a
limit change.

### Native qualification

Linux x86_64, Cargo 1.99.0, SQLite bundled in each application. The two
application caches and temporary build directory were kept on the selected
verification volume apart from the ignored run-local logs.

| Verification | Result |
| --- | --- |
| Starter default `cargo test --locked --manifest-path examples/production-starter/Cargo.toml --all-targets -- --test-threads=1` | PASS, 28 tests |
| Starter `cargo test --locked --manifest-path examples/production-starter/Cargo.toml --all-features --all-targets -- --test-threads=1` | PASS, 32 tests; final added paused SSR form assertion passed in a focused rerun |
| Shop default `cargo test --locked -p yetlet-modular-shop --all-targets -- --test-threads=1` | PASS, 13 tests after review repair |
| Shop `cargo test --locked -p yetlet-modular-shop --all-features --all-targets -- --test-threads=1` | PASS, 24 tests after review repair |
| Strict Clippy with `--locked --all-features --all-targets -- -D warnings` for each application | PASS, including recheck after the final starter test addition |
| Scoped Cargo formatting, Git whitespace, `cargo xtask check docs` and `cargo xtask check samples` | PASS; 29 required documents, 319 backlog items, 17 catalog samples |
| SDK isolation | No changes to either SDK crate, workspace manifest or lockfile. Core normal no-default-feature tree contains only `yetlet`; Browser's equivalent tree contains `yetlet-browser` and `yetlet`. |

The initial native compile failed because the C compiler exhausted its `/tmp`
quota. Selecting a task-owned temporary directory on the verification volume
recovered it without source changes. An initial concurrent all-feature Starter
suite observed one 503 in the existing normal-load test; an isolated rerun and
the serial full suite passed. The cause was not established conclusively, and
this run is not a capacity/production qualification. One later test-fixture
attempt violated the audit correlation uniqueness constraint when corrupting
two records with the same marker; the focused correction targeted one record
and both focused and complete feature verification passed. All original
nonzero results are retained alongside the accepted logs in the ignored
application-cases run directory.

The initial independent review found one material compatibility issue: Shop
startup could persist WAL mode on a database whose newer schema it would then
reject. A regression test reproduced the unexpected DELETE-to-WAL change.
The repair restores the schema-version refusal before the persistent mode
change while retaining the in-transaction version recheck. The regression now
passes in default and all-feature verification; both full Shop suites and
strict Clippy passed again. The reviewer also independently confirmed that the
controlled cases justify a concrete scoped revision and typed intent/preview
API design review, with generic validation and replaceable durable audit sink
remaining deferred. The independent re-review passed with zero issues and
zero required followups. It verified all 22 changed source/document files
against manifest SHA-256
`1cfef1bc3650287093bf88a6f2708a9827ee952ad2cb600713664cb19b47b5c6`,
confirmed that only the Shop compatibility repair, its regression and this
report changed since initial review, and accepted the reuse assessments.
This final status and receipt follow review without semantic design changes.

No SDK feature or API is changed. The default example features remain independent.
Native Windows, real browser/CSP enforcement, external delivery, distributed
coordination, recovery/restore and production qualification are outside this
application-case verification.

## Subsequent scoped revision implementation

The [concrete YT-318 API design](YT-318-SCOPED-REVISION-API-DESIGN.md) follows
these reviewed cases, and records the independent design admission and
checkout adoption of the pure scoped revision and typed intent/preview helper.
The original verification and extraction assessments above retain their
source-bound scope. The application-owned audit tables and delivery decisions
remain separate.

## Subsequent structured audit event implementation

The [structured event API design](YT-317-STRUCTURED-AUDIT-EVENT-API-DESIGN.md)
records the first-stage extraction and adoption by these two native cases. Each
configuration feature selects the opt-in `yetlet/audit` feature, now available
on native and Wasm targets.
The applications share bounded event metadata, exact outcome codes, typed
payload ownership and field comparison. Each retains its own original history
schema, correlation encoding, explicit JSON projection, authority and
same-transaction append. Replaceable delivery remains deferred.

## Subsequent Wasm application case

The [local preferences example](../examples/configuration-audit-wasm/README.md)
adds a third consumer of both shared value APIs with only the portable
`config-revision,audit` features. It owns in-memory preview, version checks,
local mutation and latest committed audit history without native loading or
secret providers. The [revision design continuation](YT-318-SCOPED-REVISION-API-DESIGN.md#portable-revision-and-combined-wasm-application-case)
records the scope and verification. The earlier two native cases retain their
original transactions and source-bound evidence.
