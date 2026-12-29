# Yetlet Kanban

Derived from [`todo-ledger.json`](todo-ledger.json). The project backlog source is [`docs/BACKLOG.md`](docs/BACKLOG.md).

**Items:** 112 — 104 Done, 1 Blocked, 7 Todo.

Non-GPU YT-070–YT-074 are complete at selected scopes. YT-074 has real Chewing IME, repaired Firefox/Orca speech and final Chrome/Firefox PASS. The owner-amended full 62-minute mixed-load run passed with 45,000 measured requests and zero errors, followed by fresh independent review PASS. The original synchronized-burst failure remains a limitation. GPU is unactivated. See [qualification](examples/lab-operations-board/README.md#historical-board-desktop-and-sqlite-concurrency-evidence), [desktop acceptance](examples/lab-operations-board/README.md#historical-board-desktop-and-sqlite-concurrency-evidence) and [handoff](docs/PRODUCTION-READINESS-PHASE2.md#m11-board-acceptance-and-original-blocked-journeys).

## Blocked

| ID | Priority | Work item | Depends on | Evidence |
|---|---|---|---|---|
| `YT-020` | medium | Build/run docs and release readiness | YT-019 | [Private preparation](docs/QUALIFICATION-MATRIX.md#private-nine-package-preparation-and-verifier-fixtures--2026-10-11-and-12)<br>[hosted rebuilding](https://github.com/bohewu/yetlet/blob/849c5894f73d9732db9c2ccaa765385dc9d8a819/docs/YT-020-HOSTED-REBUILD.md)<br>[trust/registry policy](docs/RELEASE-SUPPLY-CHAIN.md#private-maintainer-key-preparation-policy-and-historical-signatures)<br>[actual Private signing](docs/RELEASE-SUPPLY-CHAIN.md#private-maintainer-key-preparation-policy-and-historical-signatures) |

## Todo — remaining M11 work

| ID | Priority | Work item | Depends on | Plan |
|---|---|---|---|---|
| `YT-075` | medium | Browser WebGPU island and SSR fallback | YT-069, YT-023 | [GPU plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |
| `YT-076` | medium | GPU lifecycle/resource ownership | YT-075 | [GPU plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |
| `YT-077` | medium | Matched dynamic renderer measurements | YT-076 | [GPU plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |
| `YT-078` | medium | Picking and semantic accessibility alternative | YT-077 | [GPU plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |
| `YT-079` | medium | Approved opt-in yetlet-wgpu candidate | YT-078 | [GPU plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |
| `YT-080` | medium | Selected renderer target qualification | YT-079 | [GPU plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |
| `YT-081` | medium | Selected M11 closeout and unmet gates | YT-074, YT-080 | [M11 plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |

## Done

| ID | Priority | Work item | Depends on | Evidence |
|---|---|---|---|---|
| `YT-330` | medium | Add an opt-in read-only Jobs Dashboard | YT-326, YT-327 | [Dashboard checkout qualification](crates/yetlet/guides/jobs.md#dashboard-checkout-qualification) passed SQLite and PostgreSQL 17.12, 18.7 and 19.0 scoped reads, cross-scope denial, payload withholding and JavaScript-disabled Chrome keyboard pagination at desktop and narrow widths. Publication remains separate. |
| `YT-331` | medium | Add persistent job retry | YT-326, YT-327, YT-328 | [Required implementation evidence](docs/YT-331-JOB-RETRY-DESIGN.md#required-implementation-evidence): SQLite 3.54.1 and isolated PostgreSQL 17.12, 18.7 and 19.0 qualified same-ID re-open after SIGKILL, bounded exhaustion, and stale/foreign lease rejection. Detailed private evidence: `/data/yetlet-verification/yt331-delivery-20261227/qualification`. Publication and migration remain separate. |
| `YT-332` | medium | Add Jobs Dashboard v2 for persistent retry stores | YT-330, YT-331 | [Dashboard v2 checkout qualification](crates/yetlet/guides/jobs.md#dashboard-v2-checkout-qualification): SQLite 3.54.1 and isolated PostgreSQL 17.12, 18.7 and 19.0 passed scoped v1/v2 HTTP and feature-isolation checks. Synthetic demo HTTP, stylesheet and paging checks passed; browser host unavailable, with no rendered-browser claim. Publication remains separate. |
| `YT-333` | medium | Add Jobs Dashboard search and language | YT-332 | [Dashboard search and language](crates/yetlet/guides/jobs.md#dashboard-search-and-language): SQLite and PostgreSQL 17.12, 18.7 and 19.0 v1/v2 checks passed. Real Chrome 159 with Playwright Core 1.64.1 verified JavaScript-disabled keyboard filters, exact ID lookup and paging at 390x844 in English and Traditional Chinese for both stores. Publication remains separate. |
| `YT-334` | medium | Add opt-in OpenAPI 3.1 and Swagger UI for selected REST routes | YT-319 | [OpenAPI checkout qualification](examples/rest-api/README.md#openapi-checkout-qualification): explicit opt-ins, selected route registration, scoped mounts, typed REST validation and Core/Browser isolation passed. Chrome with local Keycloak verified anonymous denial, authorized documentation, public-client PKCE, bearer permissions, zero normal CSP violations and a separately blocked inline script. Redacted local evidence: `artifacts/verification/yt334-keycloak/qualification.txt`. Publication remains separate. |
| `YT-329` | medium | Evaluate recurring job schedules | YT-326 | [Daily checkout scheduler](crates/yetlet/guides/jobs.md#schedule-checkout-qualification) passed standalone and SQLite checks, including DST, bounded catch-up and checkpoint replay of the same stored Job ID. |
| `YT-328` | medium | Add an optional background job runner | YT-326 | [Native checkout runner](crates/yetlet/guides/jobs.md#runner-checkout-qualification) passed standalone and SQLite checks, including bounded concurrent claims and original-ID completion during drain. |
| `YT-327` | medium | Add optional PostgreSQL job storage | YT-326 | [Native checkout qualification](crates/yetlet/guides/jobs.md#postgresql-checkout-qualification) passed two live PostgreSQL tests and the Settings sample on both stores. Publication remains separate. |
| `YT-326` | medium | Evaluate opt-in background jobs and selectable storage | — | [First checkout slice](crates/yetlet/guides/jobs.md#checkout-qualification) qualified the portable contract and native SQLite with same-ID crash recovery. Later backend and operator workflows remain separate. |
| `YT-325` | medium | Add optional caller-classified retry | — | [Checkout helper](crates/yetlet/guides/resilience.md) passed nine focused native tests and native/Wasm feature isolation. Publication remains separate. |
| `YT-324` | medium | Assess common Management v1 operation extraction | YT-312, YT-321 | [Checkout checkpoint](docs/YT-324-MANAGEMENT-EXTRACTION-DESIGN.md#checkout-implementation-checkpoint) adds optional operation checks and local SDK-free provider verification. [Managed Node readback](docs/YT-324-MANAGEMENT-EXTRACTION-DESIGN.md#managed-node-checkout-checkpoint) passed scoped local qualification. Publication remains separate. |
| `YT-323` | high | Extend the observability sample with distributed tracing | YT-316, YT-322 | Local app-owned Collector evidence and passing sample tests are recorded in [verification](examples/observability-sample/OTLP-VERIFICATION.md). Remote Collector deployment remains separate. |
| `YT-321` | medium | Evaluate an optional management v1 consumer contract | YT-315, YT-312 | Source-only scope; reviewed decoder/HTTPS reader tests passed. Registry cutover, production use and deployment writes remain separate. |
| `YT-320` | medium | Evaluate reusable application-owned Admin UI patterns | YT-315 | 22 native tests and JavaScript-disabled Chrome checks passed for both callers; independent implementation review passed. Dialogs and public SDK widgets remain deferred. |
| `YT-319` | medium | Revisit optional OIDC integration | YT-315, YT-116 | Reviewed native OIDC/OAuth integrations and Ubuntu/Chrome Keycloak/Hydra flows passed; WAF migration, authorization policy and production deployment remain separate. |
| `YT-318` | medium | Evaluate revision-aware typed configuration | YT-315 | Checkout-only native/Wasm values and five public tests passed; startup validation, approval, authority and persistence remain application-owned. |
| `YT-317` | medium | Revisit audit event and replaceable sink design | YT-315, YT-118 | Checkout-only native/Wasm structured events and six public tests passed; replaceable delivery awaits shared acknowledgment and recovery needs. |
| `YT-311` | high | Add opt-in per-SNI TLS policies to the SDK | YT-304 | [Choose a key exchange policy per DNS name](crates/yetlet/guides/server-axum.md#choose-a-key-exchange-policy-per-dns-name); multiple TLS groups on one listener, delayed ClientHello snapshot timing and existing SSE behavior verified; feature tests and independent review passed. |
| `YT-310` | high | Restore fresh SDK dependency resolution after the `serde 1.0.229` yank | — | Five lockfiles resolve `serde 1.0.228`; config/Wasm/consumer checks passed. Linux and Windows x64 MSVC used the same unpublished SDK archive pair with unchanged CLI 0.4.2; fresh scaffolds produced identical lockfile SHA-256 and HTTP 200. No publication. |
| `YT-306` | high | Qualify an independent CLI candidate archive for authored `*.yetlet` watch | YT-310 | Unpublished CLI candidate installed with `--locked` on Linux and Windows x64 MSVC; `.yetlet` edits triggered rebuilds and same-session recovery passed. YT-310 fresh scaffolds with the repaired unpublished SDK had identical unseeded locks and HTTP 200. Public SDK registry recheck remains separate after authorized publication. |
| `YT-304` | high | Review feasibility of selecting an opt-in TLS configuration by SNI | — | Isolated Ubuntu x86_64 experiment passed 11 baseline and 12 experimental tests; distinct SNI configs, explicit default, rotation and existing SSE behavior verified. Ring defaults/listener limits stayed intact; the bounded-deadline prototype exposed callback and snapshot timing limits. Recommended prepared-config table design remains untested and needs independent SDK API review. |
| `YT-307` | high | Demonstrate application-owned outbound HTTPS forwarding for two synthetic Hosts | — | [Loopback sample](examples/https-forwarding/README.md): both configured Hosts returned expected bytes; unknown Host returned 421; untrusted-CA and hostname-mismatch cases returned 502. Backpressure, 64 MiB completion after resume, 300 ms deadline and listener shutdown passed on Ubuntu x86_64. |
| `YT-308` | medium | Review optional opaque `X-Request-ID` propagation across a trusted gateway boundary | YT-307 | [Request ID guide](crates/yetlet/guides/request-id.md#forwarding-opaque-gateway-ids); 14 simulated loopback cases and seven numeric provider tests passed. Application-owned forwarding; documentation only. |
| `YT-309` | medium | Document a private readiness pattern for a managed Web Host | — | [Private readiness sample](examples/private-readiness/README.md); normal and overload probes returned 200, ordinary work overload returned 429, and a drain probe returned 503 while held work completed 200; test and SIGINT smoke released both listeners. |
| `YT-299` | high | Requalify the stable SDK candidate after API repairs and Page assets | YT-298, YT-302, YT-303, YT-301 | Frozen local `734b4dab` Core/Browser 1.0.0 archives; release docs, six CLI selections, migrations, Linux Chrome checks, Host/SSE shutdown, both recoveries, 14,004 valid measured responses with zero errors/drops; independent review approved the stable API baseline for the local Linux and Chrome scope (2026-11-29) |
| `YT-074` | medium | Owner-amended full mixed load, IME, spoken AT, Chrome/Firefox and independent review PASS | YT-073 | [Current results and retained failures](examples/lab-operations-board/README.md#historical-board-desktop-and-sqlite-concurrency-evidence) |
| `YT-301` | medium | Same-origin stylesheet and script support to Page | YT-303 | 52 tests; Chrome form submission with JavaScript off/on, enabled preview, default CSP and zero normal violations; independent review passed |
| `YT-300` | high | Deployment generation for Web service scaffolds | YT-293, YT-295 | Fresh RC Web/HTML service; Docker build, readiness/liveness HTTP 200 and clean SIGTERM; Compose and offline Kubernetes validation; independent review passed |
| `YT-259` | high | CLI new scaffolds aligned with M26 startup at tested platform scope | YT-250, YT-253, YT-254 | [Contract and qualification](docs/CLI-GUIDE.md#generated-startup-profiles) |
| `YT-303` | high | Correct current compatibility and keyed DOM guidance | YT-297 | Published RC archive/DOM and existing Chrome evidence readback; scoped checks and independent review passed |
| `YT-298` | high | Align SSR error responses and Rust error traits | YT-297 | Source checks, 8 Web/HTML tests, 21 native Browser DOM tests and independent review passed |
| `YT-302` | medium | Preserve Reactive error chains | YT-297 | 17 Reactive tests passed on Linux with Rust 1.99; Wasm library check and independent review passed |
| `YT-073` | medium | Persisted Board, repaired native login and Chrome/Firefox journeys | YT-071, YT-072 | [Current evidence](docs/PRODUCTION-READINESS-PHASE2.md#m11-board-acceptance-and-original-blocked-journeys), [screenshots](docs/screenshots/m11-board/README.md) |
| `YT-070` | medium | Native form and existing-CSS proof | YT-069 | [Native and Chrome proof](docs/ASSETS.md#m11-native-css-proof-and-retained-wrapper-decision) |
| `YT-071` | medium | Selected native/application-owned form contract | YT-070 | [Bounded decision and limits](docs/ASSETS.md#m11-native-css-proof-and-retained-wrapper-decision) |
| `YT-072` | medium | Retain application stylesheet wrappers | YT-070 | [Consumer evidence](docs/ASSETS.md#m11-native-css-proof-and-retained-wrapper-decision) |
| `YT-001` | high | Repository docs / ADR / roadmap / backlog | — | — |
| `YT-002` | high | Cargo workspace + native/WASM targets | YT-001 | — |
| `YT-003` | high | Minimal shared `Component/View` model | YT-002 | — |
| `YT-004` | high | HTML renderer with safe escaping | YT-003 | — |
| `YT-005` | high | Axum/Tower server adapter | YT-004 | — |
| `YT-006` | high | Static SSR demo at `GET /` | YT-005 | — |
| `YT-007` | high | Native checks and CI baseline | YT-002 | — |
| `YT-008` | high | Browser WASM build pipeline | YT-003 | — |
| `YT-009` | high | DOM mount and local state updates | YT-008 | — |
| `YT-010` | high | Shared TodoList across targets | YT-006, YT-009 | — |
| `YT-011` | medium | Tiny external JS loader and hashed assets | YT-008 | — |
| `YT-012` | medium | Island mount boundary | YT-010, YT-011 | — |
| `YT-013` | medium | Search island at `GET /search` | YT-012 | — |
| `YT-014` | medium | Typed actions and LocalExecutor | YT-003 | — |
| `YT-015` | medium | HttpExecutor / explicit remote boundary | YT-014, YT-005 | — |
| `YT-016` | medium | `/api/todos` JSON handlers | YT-005, YT-015 | — |
| `YT-017` | medium | Island state schema/version/security | YT-012 | — |
| `YT-018` | medium | Strict CSP and browser security verification | YT-013, YT-016, YT-017 | — |
| `YT-019` | medium | Cross-target/E2E tests and performance baseline | YT-006, YT-010, YT-013, YT-016, YT-018 | [M5 verification](docs/QUALIFICATION-MATRIX.md#early-ssr-and-handler-measurements) |
| `YT-021` | low | Streaming SSR benchmark | YT-006 | [Bounded incremental SSR research](docs/HTTP-PIPELINE.md#application-owned-deadlines-streaming-and-admission-timing) |
| `YT-022` | low | Serializable handler/resumability spike | YT-017 | [resumability architecture decision](docs/ARCHITECTURE.md#research-only-handler-resumption-and-native-composition) |
| `YT-023` | low | Independent WebGPU scene renderer spike | YT-009 | [Bounded native scene research](docs/ARCHITECTURE.md#experimental-scene-browser-gpu-and-physics-lab-boundaries) |
| `YT-024` | low | Custom action executor transport | YT-015 | [Bounded custom transport research](docs/EXTENSIONS.md#application-owned-action-transport) |
| `YT-025` | low | Static-template IR versus VDOM benchmark | YT-009 | [M7a evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-026` | high | RequestContext ownership and typed request/app state | YT-005 | — |
| `YT-027` | high | Native Tower global/group/route composition | YT-026 | — |
| `YT-028` | high | API/SSR integration and request isolation/streaming proof | YT-027, YT-018 | — |
| `YT-029` | medium | Optional HTTP providers, deadlines and overhead measurements | YT-028 | [Bounded deadline research](docs/HTTP-PIPELINE.md#application-owned-deadlines-streaming-and-admission-timing) |
| `YT-030` | high | Minimal App/group/route facade over Axum/Tower | YT-027, YT-016 | [M6a verification](docs/QUALIFICATION-MATRIX.md#early-ssr-and-handler-measurements) |
| `YT-031` | high | Handler/typed result ergonomics with minimal boilerplate | YT-030, YT-004 | [M6 evidence](docs/QUALIFICATION-MATRIX.md#early-ssr-and-handler-measurements) |
| `YT-032` | high | Explicit opt-in capability registration and typed access contract | YT-030, YT-026 | — |
| `YT-033` | medium | Verify one independent optional capability in isolation | YT-032 | — |
| `YT-034` | medium | Todo demo migration and baseline regression | YT-030, YT-031, YT-033 | [measured M5 and before/after comparison](docs/QUALIFICATION-MATRIX.md#early-ssr-and-handler-measurements) |
| `YT-035` | medium | Keyed binding/static-slot component authoring prototype | YT-025 | [M7b evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-036` | medium | Browser-local reactive update graph | YT-035 | [M7c evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-037` | medium | Keyed lifecycle, focus and form-state preservation | YT-036 | [M7d evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-038` | medium | SSR/WASM renderer regression and production bundle review | YT-036, YT-037 | [M7e evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-039` | medium | Renderer-neutral identity, key and safe slot contracts | YT-038 | [M7f evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-040` | medium | Extract synchronous local graph into an optional production crate | YT-039 | [M7g evidence](docs/M7G-VERIFICATION.md) |
| `YT-041` | medium | General keyed DOM reconciliation and binding ownership primitive | YT-039 | [M7h evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-042` | medium | Migrate production Todo Browser local list to promoted M7 primitives | YT-040, YT-041 | [M7i evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-043` | medium | Final M7 regression, architecture decision and evidence freeze | YT-042 | [M7j evidence](docs/QUALIFICATION-MATRIX.md#keyed-renderer-and-lifecycle-evidence) |
| `YT-044` | medium | Standardize runnable sample structure, catalog and documentation | YT-043 | [M8a evidence](docs/SAMPLES.md#catalog-and-planning-acceptance) |
| `YT-045` | medium | API-only REST sample with typed CRUD and HTTP errors | YT-044 | [M8b evidence](docs/SAMPLES.md#rest-api-acceptance) |
| `YT-046` | medium | SSR shopping cart with explicit opt-in Session provider | YT-045 | [M8c evidence](docs/M8C-VERIFICATION.md) |
| `YT-047` | medium | Developer-experience and boilerplate audit across Todo, REST and Cart | YT-045, YT-046 | [M8d evidence](docs/SAMPLES.md#dx-audit-and-final-freeze) |
| `YT-048` | medium | Full M8 regression, dependency/bundle review and evidence freeze | YT-047 | [M8e evidence](docs/QUALIFICATION-MATRIX.md#sample-and-api-freeze-evidence) |
| `YT-049` | medium | Plan, document and independently review M9 before code | YT-048 | [Planning evidence](docs/SAMPLES.md#catalog-and-planning-acceptance) |
| `YT-050` | medium | Promote `hello-world` to verified runnable catalog | YT-049 | [M9a evidence](docs/SAMPLES.md#hello-world-acceptance) |
| `YT-051` | medium | Build `middleware-lab` | YT-050 | [M9b evidence](docs/SAMPLES.md#middleware-lab-acceptance) |
| `YT-052` | medium | Build `forms-validation` | YT-051 | [M9c evidence](docs/SAMPLES.md#forms-validation-acceptance) |
| `YT-053` | medium | Build `file-server` | YT-052 | [M9d evidence](docs/SAMPLES.md#file-server-acceptance) |
| `YT-054` | medium | Build SQL-first, opt-in `sqlite-crud` without ORM | YT-053 | [M9e evidence](docs/SAMPLES.md#sql-first-data-access-and-sqlite-acceptance) |
| `YT-055` | medium | Build `sse-notifications` | YT-054 | [M9f evidence](docs/SAMPLES.md#sse-notifications-acceptance) |
| `YT-056` | medium | Build `multi-island-dashboard` | YT-055 | [M9g evidence](docs/SAMPLES.md#multi-island-dashboard-acceptance) |
| `YT-057` | medium | Build security-bounded `auth-notes` | YT-056, YT-046 | [M9h evidence](docs/SAMPLES.md#auth-notes-acceptance) |
| `YT-058` | medium | Build `modular-shop` reference application | YT-057, YT-054, YT-056 | [M9i evidence](docs/SAMPLES.md#modular-shop-acceptance) |
| `YT-059` | medium | Audit API friction, classify contracts and freeze M9 evidence | YT-058 | [M9j evidence](docs/API-CONTRACTS.md#original-inventory-acceptance-and-review-limits) |
| `YT-060` | high | Choose repository/crate licenses and vulnerability-reporting policy | YT-059 | [M10a evidence](docs/CI-SECURITY-REVIEW.md#m10-policy-governance-and-scan-evidence) |
| `YT-061` | high | Protect `master` and enable repository security automation | YT-059 | [M10b evidence](docs/CI-SECURITY-REVIEW.md#m10-policy-governance-and-scan-evidence) |
| `YT-062` | medium | Define SemVer/API compatibility and document metadata contract | YT-059 | [M10c evidence](docs/COMPATIBILITY.md#m10-metadata-compatibility-evidence) |
| `YT-063` | high | Produce production edge/authentication threat model | YT-057, YT-059 | [M10d evidence](docs/THREAT-MODEL.md#m10-threat-model-acceptance-and-corrected-boundaries) |
| `YT-064` | medium | Design reproducible release artifacts and supply-chain evidence | YT-060, YT-062 | [M10e evidence](docs/RELEASE-SUPPLY-CHAIN.md#m10-unsigned-supply-chain-preflight-evidence) |
| `YT-065` | medium | Add scheduled platform/browser/accessibility qualification | YT-059 | [M10f evidence](docs/QUALIFICATION-MATRIX.md#m10-native-browser-and-delivery-reconciliation) |
| `YT-066` | medium | Qualify distributed providers and operational behavior | YT-046, YT-054, YT-057, YT-059 | [M10g evidence](docs/PROVIDER-OPERATIONS.md#m10-local-operations-and-bounded-framework-closeout)<br>[YT-066b1](https://github.com/bohewu/yetlet/blob/4ad0978f8a70b36c307f5e538aa1a3aa496a7403/docs/YT-066B1-VERIFICATION.md)<br>[YT-066b2](docs/PROVIDER-OPERATIONS.md#bounded-provider-bursts-and-http-attribution)<br>[YT-066b3](docs/QUALIFICATION-MATRIX.md#historical-session-auth-oidc-and-cross-host-evidence) |
| `YT-067` | high | Perform Codex-assisted internal security scan | YT-063, YT-064 | [M10h evidence](docs/CI-SECURITY-REVIEW.md#m10-policy-governance-and-scan-evidence) |
| `YT-068` | medium | Refresh developer entry, candidate documentation and evidence-preserving navigation/status | YT-067 | [Documentation-stage record](docs/README.md#historical-documentation-delivery-status--yt-068)<br>[final Private source/package boundary](docs/RELEASE-SUPPLY-CHAIN.md#current-preparation-source-boundary-2026-10-12) |
| `YT-069` | medium | Integrated M11 documentation and permitted self-review | YT-068, YT-023 | [Plan](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions), [documentation-only self-review](docs/ARCHITECTURE.md#m11-product-and-renderer-decisions) |
