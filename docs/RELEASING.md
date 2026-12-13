# Maintainer release workflow

Use this SOP to prepare a new Yetlet version and promote its verified artifacts.
Development/PR steps live in [DEVELOPMENT.md](DEVELOPMENT.md); actual work and
decisions live in [Backlog](BACKLOG.md) and [Roadmap](ROADMAP.md). The current owner-selected automation policy is in
[Release automation and registry promotion](RELEASE-PUBLICATION.md). This guide
is not itself authority for Git, hosted/key/signing or publication actions.

Before the next delivery, read the [release retrospective](RELEASE-RETROSPECTIVE.md)
for retained failures, their concrete prevention steps and the successful CLI
0.1.1 reference execution. Batch incidental documentation updates as described in
[Development](DEVELOPMENT.md#batch-small-documentation-changes).

## Current two-package development boundary — YT-211

The SDK cohort contains exactly `yetlet`, then `yetlet-browser`. The independent
CLI is a separate schema3/`cli` cohort with exactly one `yetlet-cli` archive;
its version and SDK dependency come from its own reviewed manifest. Use the
selected versioned release record and actual GitHub/crates.io publication receipts
for version/status, rather than a version copied into this SOP. A development
manifest or proposed Roadmap version does not establish registry availability.
Existing token policy stays in force. crates.io **OIDC Trusted Publishing**
was an unadopted alternative in the dated YT-227 planning checkpoint, not
an activated issuer/owner capability, release permission or token
migration. Future changes need a separate source-specific policy decision;
the original proposal remains at fixed local Git `ad564ad1ef07e5fca063ae88587c0f21e6edb5b1`.
Schema2/`consolidated` is the closed two-package record;
schema1/`sixteen` remains for earlier artifacts at their matching source.
The library count is derived only from that validated cohort throughout build,
provenance, signing, result verification, public planning and registry promotion.
There is no arbitrary package-list input. The [alpha.5 qualification record](ALPHA5-RELEASE-PLAN.md#actual-qualification-results--yt-212)
and [completed hosted record](ALPHA5-HOSTED-RECORD.md) retain their actual
candidate, execution and publication evidence.

Normal packaging verifies the final base archive, stages its exact checksum,
then verifies the Browser archive against it. No reverse development edge,
bootstrap crate or `--no-verify` is used. Old sixteen-package records below
remain historical instructions for their own checkouts, not an instruction to
publish removed crates from this tree. The old one-plus-fifteen alpha.4 registry
continuation remains paused and is explicitly invalid for schema2.

The final publication Environment requires the owner's approval for each
selected cohort. A new plan does not authorize hosted jobs, signing or upload.

## Read this before starting another version

Select actual changes, cohort, version and missing qualification through the
[Backlog](BACKLOG.md), [Roadmap](ROADMAP.md) and their versioned release records.
At the dated YT-227 checkpoint, SDK alpha.6 and CLI 0.2.0 were proposed
for separate publication, with Reader edition held until verified consumer
and Pages closeout; neither plan nor a development manifest constituted
release approval. [Actual SDK alpha.6](ALPHA6-RELEASE-PREPARATION.md#owner-approved-publication-and-registry-consumer--2026-11-01)
and [CLI 0.2.0 publication](CLI-020-RELEASE-PREPARATION.md#owner-approved-publication-and-installed-consumer--2026-11-02)
are independently verified. The [CLI 0.1.1 consumer](COMPATIBILITY.md#historical-first-cli-releases-and-consumer-failures)
is an earlier fixed execution, not a fallback version for a new release.
The [alpha.4 record](ALPHA4-HOSTED-RECORD.md) retains its one-of-sixteen partial
publication and paused continuation; it does not describe a new cohort.

Current-source tests and fixtures must derive versions, tags and SDK expectations
from the selected canonical manifest/record. Keep explicit literals only when
representing a deliberate historical release, negative fixture or immutable
policy binding. Do not fix a stale current-version assertion by replacing its
number with another duplicated number. Preserve actual-binary checks and
independent checks of identity, namespace, dependency and public/private scope.

### Version authorities and documentation synchronization

| Value | Authority | Meaning |
|---|---|---|
| SDK source/package version | Root `Cargo.toml` → `[workspace.package].version` | Shared version of `yetlet` and `yetlet-browser` in the current source tree |
| Browser's base SDK path dependency | Same root workspace version | The `yetlet-browser` path dependency must match the workspace SDK version |
| CLI source/package version | `tools/yetlet-cli/Cargo.toml` → `[package].version` | Independent CLI release version |
| CLI build SDK | `tools/yetlet-cli/Cargo.toml` → `[dependencies].yetlet.version` | Fixed SDK used to compile this CLI release, separate from generated apps |
| Generated app SDK | Installed CLI resolver, packaged compatibility policy and selected registry metadata | Explicit `--sdk-version` or the packaged `sdk-latest-v2` selection policy: highest available non-yanked SemVer including prereleases, then selected-version checks without fallback. The app receives exact manifest pins, Cargo.lock and a resolution receipt. |
| Actually published SDK/CLI versions | Accepted publication sections in the versioned SDK and CLI release records | Distribution truth; never infer publication from a development manifest |
| Public reader edition | `site/pages.toml` → `[edition]` | Verified published pair selected during each publication closeout; development manifests alone do not promote it |

Run `python3 scripts/release_docs.py sync` to render current package, consumer and
reader documentation from their distinct authorities. It synchronizes SDK path
dependencies in tracked/untracked Cargo manifests only when their exact TOML table,
alias, package identity and resolved `path` identify one of the two SDK crates;
unsupported or ambiguous dependency forms fail closed. It updates package README
versions; the CLI README and generated SDK pin; module-guide SDK labels/examples;
and reader-facing first-app text from `site/pages.toml`. Docs-site SDK registry
pins are read-only inputs checked against that edition; a mismatch fails the gate
rather than rewriting `examples/docs-site/Cargo.toml`. It also updates current
published-version labels and publication-record links from accepted release
records, including README and the selected Pages input chapters. The Reader
Edition banner/install pins still derive independently from `site/pages.toml`.

The sync leaves the CLI's independently selected SDK dependency, the docs-site
registry manifest, accepted publication records, `site/pages.toml`, historical
feature-introduction versions and dated evidence untouched. It does not rewrite
Cargo.lock files; run the normal
locked metadata/lock reconciliation after any manifest version change. Then run
the read-only `python3 scripts/release_docs.py check` gate.
The historical alpha.3 published baseline is the Experimental
[v0.9.0-alpha.3 GitHub pre-release](https://github.com/bohewu/yetlet/releases/tag/v0.9.0-alpha.3):
sixteen source packages and signed provenance. The
[actual record](ALPHA3-HOSTED-RECORD.md#signing-independent-verification-and-publication--2026-10-30)
binds C `557ab76`, S/V `30baf25`, both verified signatures, all sixteen package
subjects and the private112-entry manifest, owner acceptance and exact20 public
files. It is a prerelease, not Latest. Alpha.1 and failed alpha.2 evidence remain
historical; none of their run IDs or signatures is a new-version template.
At that alpha.3 checkpoint, crates.io was a separate, unexecuted YT-020 gate;
the alpha.4 record above supersedes only that distribution status.

**YT-209 now has positive protected result-verification and public-delivery
evidence.** Its first Python upload failed before creating assets; accepted
recovery used `gh api` for uploads and the same exact-plan/readback/publication
checks. The current maintenance correction makes that successful upload
transport canonical; local checks do not claim another live release.
Before another release, review its
source/record, applicable version changes and missing qualification, then use the
[versioned interfaces](RELEASING.md#versioned-record-and-receipt-contract). No version change alone
authorizes a dispatch. Historical tagged workflows retain their original guarded
interfaces; never pass invented new inputs to those old sources. Local tooling
acceptance does not qualify a new candidate or grant key/signing/publication
permission.

## Release documentation gate

Before selecting C or packaging, run:

```sh
python3 scripts/release_docs.py sync
python3 scripts/release_docs.py check
```

The sync step renders the current CLI version and generated SDK pin from the CLI
manifest, SDK package versions from the workspace manifest, and reader-facing
first-app text from `site/pages.toml`. The checker contains no selected release
number and verifies the Browser path dependency and docs-site registry pins against
the explicit reader edition; the registry manifest remains a read-only input.
Affected current guides, capability/API maps, examples and the index still need
semantic review. Unchanged documents need no cosmetic edit.

The bounded current-reader inventory is `CURRENT_DOCS` in
[release_docs.py](../scripts/release_docs.py). It rejects known stale availability
wording and selected-version pending/unreleased paragraphs. Explicit
`## Historical` sections and dated task/evidence records retain their meaning.
Architecture and Release Readiness distribution fields are checked against the
explicit accepted SDK/CLI publication sections, independently of development
versions. Current module-guide availability boilerplate is checked before its
explicit historical heading or historical delivery disclosure. The Compatibility
and Documentation Scope reader-edition paragraphs must match `site/pages.toml`.
These are bounded checks of known drift, not a semantic audit of all Markdown.
The root quickstart and first-app commands must match the separately selected
`site/pages.toml` edition. The gate also requires that pair to match both accepted
publication records, so a published SDK or CLI cannot silently leave the reader
on an older version. A development source version alone does not promote it.

Package READMEs use release-neutral wording such as "This release includes…".
Registry recipes state the version they install and require its availability;
they must not assert a future upload succeeded. Historical "since version…"
feature notes can remain at their original versions. Document review must verify
other prose, feature scope and current distribution claims; regex checks cannot
establish arbitrary sentence truth or prove every guide is complete.

The three package READMEs are rendered by crates.io; their Markdown links must
use public URLs or local heading anchors, not repository-relative file links.
Package-carried library guides may use relative links only within the same crate;
links to another crate, repository documents or examples must use public URLs.
Links to `blob/master` identify the moving maintainer source, **not** the immutable
versioned package; consumers needing exact release code should use the selected
tag or its `.crate` contents. The existing release documentation gate checks these
local link boundaries, while live HTTP link availability needs separate evidence.

Enforcement for current CLI/schema3 and two-package SDK/schema2 releases:

- Required PR/master CI runs the source check in both the full and bounded lanes.
- The existing source/record gate runs it before hosted packaging, before tool
  installation or native compilation. A failure stops that build.
- Registry planning, used by publication preflight and the approved publisher,
  checks the README parsed from each exact hash-bound `.crate` before creating
  upload envelopes or changing GitHub/crates.io. A later repo-only README fix
  cannot repair already frozen package bytes.

Historical schema1/sixteen execution retains its original contract; this gate
does not claim new coverage for old tagged workflows or authorize a continuation.
No tag, signature, archive, version or publication is rewritten by these checks.
After verified publication, update current distribution/reader status using the
actual receipts before closing the item; retain dated failures and preparation
checkpoints. Those post-publication corrections do not alter C or its archives.

### Required reader update after every SDK or CLI publication

After GitHub/crates.io identity and the registry consumer are verified, reconcile
the accepted publication authority, then select that published pair in
`site/pages.toml`. Update the docs-site and static-site registry SDK pins and
reconcile only their SDK lock entries with normal Cargo commands; preserve every
third-party lock entry and registry checksum. Run `python3 scripts/release_docs.py
sync` and `check`, and review installation/output, explicit `new --sdk-version`,
generated Cargo.lock/receipt and frozen build instructions for actual CLI behavior.

Use the already published CLI to verify the changed first-app path and the
native/Wasm guide and static reference. Reuse accepted package-install and
unaffected platform evidence at their original scope. Require independent review,
strict/builtin Guard, PR exact-head CI, merge, master CI and the existing Pages
deployment; read back all selected live files against the accepted export before
closing the release. A compatibility or verification failure leaves this closeout
open and must be reported; do not invent compatibility, relabel a failed run,
republish immutable packages or deploy unverified reader inputs. This is the
owner-selected default for subsequent SDK and CLI publication closeouts, not an
automatic hosted publication or a change to release workflow permissions.
[YT-249](DOCUMENTATION-SCOPE.md#historical-reader-source-and-rollover-evidence) records its first application.

After live Pages readback, stop release-owned processes and inventory the
current release's unneeded rebuildable caches. Remove the owner-authorized
release-only output and record the reclaimed space. Preserve accepted receipts,
frozen release material and shared or mixed caches. Follow
[the development artifact rules](DEV-ARTIFACTS.md).

## Separate one-time setup from each release

| When | Required work |
|---|---|
| Initial setup, or an explicitly reviewed policy change | Protected branches/check names, trusted workflow permissions, Environment reviewers/ref restrictions, age recipient/identity custody, authenticated tool/root configuration, operator Guard installation and artifact-retention procedure |
| Each version | Version/package/feature/platform scope, affected verification and evidence reconciliation, immutable source/tag, new artifact/run/hash bindings, frozen signing inputs, actual signatures/independent verification, concrete result/publication approval and distribution readback |
| Each protected execution | Recheck source, Environment, identity and input bindings; authenticate the pinned tools/trust material as the implemented workflow requires; honor that execution's approval and time/attempt limit |
| Only when evidence calls for it | Key rotation, environment repair, failed-job disposition, changed trust/disclosure policy or additional platform coverage; none is a routine version-bump prerequisite |

Do not repeat the first release's policy research, host provisioning or completed
unaffected product qualification on every version. Do not reuse old signatures,
source-bound PASS labels or expired artifacts for new bytes. Tool/root configuration
is reusable setup; its current authentication/validity checks are not waived.

## Release identities and freeze order

| Name | Meaning |
|---|---|
| C | Immutable product/build source, selected after the intended version/package inputs and necessary verification are ready |
| S | Separately approved signer workflow/code commit, distinct from C under [ADR0009](adr/0009-release-build-and-signer-identities.md); not an alias for a mutable branch |
| Release dossier | Reviewed scope, source/evidence/approval documents and receipts: version/cohort/C/tag, feature/target limits, S/identity/tool pins, original runs/digests, closure, both raw signing hashes, approvals and destinations |
| Schema-1 release record | Strict data-only input implemented by YT-209: core version/C/cohort, then exact build, custody verifier, S, raw public provenance identity and Release ID; extra fields are rejected |

The [implemented record schema](RELEASING.md#versioned-record-and-receipt-contract)
is the workflow input, not the complete release dossier. Keep additional scope,
trust pins, later results and approvals in their defined external records/trusted
code. Populate inputs from actual outputs and retain each snapshot; never overwrite
an earlier record or place approval/result receipts inside its frozen assembly.

Prepare the build workflow's version/ref bindings **before selecting C and
creating its immutable tag**. Obtain build/readback IDs and reconcile the
evidence next. Prepare/review the signer input bindings before selecting S.
Freeze the complete assembly before asking for exact signing approval. After
that approval, do not rebuild, reassemble or edit either payload.

The current signer checks require checkout/event/workflow SHA = S and protected
master = S. From selecting S through prepare/sign execution, buffer master
merges; feature branches may continue. Keep result-documentation commits on a
separate branch until signing finishes. After successful signing, later master
commits do not invalidate its immutable certificate/source identity. If master
advances before a pending gated execution, stop for source disposition rather
than silently choosing another S or refreezing outputs.

For a new lightweight tag at an already-remote C, inspect the actual planned
ref update and installed Guard protocol before creation. Its explicit
existing-remote-tag path binds the live accepted branch tip, canonical push
endpoint, C, exact new tag and strict/builtin policy under owner history
acceptance. A read-only plan does not arm it. The normal native pre-push check
consumes an armed binding once; verify the remote tag, preserve the record and
retire a used binding only under the approved metadata authority. Never rearm
a consumed binding, force a tag, treat history acceptance as full-history
cleanliness, or reinstall hooks as routine release work. Tool/platform support
and a passing Guard do not themselves authorize a tag or Push.

## Versioned record and receipt contract

Release inputs are closed JSON data, not executable commands, paths or URLs.
The validated cohort determines package names, counts, order and tag derivation:
schema1/`sixteen` is historical; schema2/`consolidated` selects the two SDKs;
schema3/`cli` selects only the independent CLI. Use the matching source's parser,
not a later interface against an old tag. Version is canonical SemVer without
build metadata; source and signer are full lowercase commit hashes. Reject
unknown/duplicate fields, invalid types, oversized data and arbitrary cohorts.
Repository/owner identities, endpoints, workflow paths and trust pins stay in
reviewed code, outside caller-controlled data.

| Record stage | Required data and binding |
|---|---|
| Core | `schema`, `version`, `source` C, `cohort`; tag derives from version/cohort |
| Build readback | Core plus `build`: positive decimal `run`, `attempt`, `artifact`, and original ZIP `sha256` |
| Complete, before prepare | Preserve build unchanged; add `custody_verifier` (`run`, `attempt`, `environment_id`), distinct `signer_commit` S, `provenance` (raw `sha256`, integer `size`), `release_id` |
| Independent result request | `verifier_commit` V, original `signing_request`, `sign_run`, `sign_attempt`, `sign_artifact`, `sign_digest`, raw `execution_sha256` |
| Local public plan | `schema`, `record_sha256`, `release_id`, `name`, `notes_sha256`, exact `assets` (name/size/SHA), `verification_sha256`, `approval_sha256` |

Retain every snapshot and its canonical digest in custody. Corrections produce
a separately reviewed snapshot, never overwrite an accepted record. Canonical
JSON hashes use sorted keys, ASCII escapes, compact separators and a trailing
newline; payload/file hashes cover original bytes. Sign request `digest` and
`sign_digest` identify Actions ZIPs, `receipt_sha256` identifies raw
`SIGNING-INPUTS.json`, and `execution_sha256` identifies raw
`SIGNING-EXECUTION.json`. These digests are not interchangeable. Later results,
signature bundles and approvals remain external to the frozen record/manifest.

The no-OIDC result verifier at V checks exact-source CI, protected master=V,
original successful prepare/sign runs at S, exact artifacts, approved Environment
and authenticated tools before isolated decryption. It checks both raw payloads,
all selected subjects, the complete manifest and every entry, both original
bundles and S/run/attempt certificate/CT/log/timestamp claims. Public DSSE must
contain the original statement, not a reconstruction. Partial/failure artifacts,
private bundle mismatch or failed plaintext/key cleanup fail verification.
Only the reduced result receipt and allowlisted public files leave that job;
the private manifest, bundle, raw logs and identity remain private.

## Encrypted preparation and evidence custody

Build/capture receives only the pinned public age recipient. The private identity
belongs only in the isolated approved readback/preparation phases, outside Git,
build jobs, logs and artifacts; remove it before OIDC. Authenticate pinned tools
before key access. Capture only the explicit private assembly and known OpenSSL
extras, never all runner temporary files, Cargo home or environment dumps.
Freeze raw records/inventory first, provenance second, complete manifest last;
put encryption/transport/readback receipts outside the assembly to avoid cycles.
Preparation-manifest completeness does not automatically close the final reused
qualification/security/support evidence required for signing.

Success requires the original native exit0, `PREPARATION_SUCCESS`, `complete=true`,
exact source/recipe/tools/locks/subjects, full manifest/inventory verification and
independent public-byte correspondence. `FAILED_INCOMPLETE` preserves the original
failure and partial records; green readback of failure evidence is not successful
preparation. Capture/encryption/upload failure, cancellation or runner loss may
mean `NOT SAVED`. No plaintext fallback or guaranteed cancellation capture exists.

Download within the planned 24-hour window and before seven-day Actions expiry.
Retain successful and failed ciphertext, original receipts, public bytes and
necessary old tools/bindings outside Git through explicit owner disposition.
Record actual decrypt/full-entry verification and durable custody separately from
upload/readback. Owner-host 0700 directories/0600 files, flush and reread receipts
prove that recorded local copy, not offsite replication, HA or indefinite host
availability. Git recovers tracked Markdown and recorded identities; it does not
guarantee the original ignored/external logs, signatures or receipts. Preserve
their recorded stores under [DEV-ARTIFACTS](DEV-ARTIFACTS.md).

## Baseline release checklist

The detailed [custody, handoff and manual rotation procedures](#custody-handoff-and-manual-key-lifecycle)
apply alongside the [two-payload trust contract](RELEASE-SUPPLY-CHAIN.md#two-payloads-complete-assembly-and-independent-verification).

This is the accepted alpha.3/manual-signing sequence. For the newly selected
combined GitHub/crates.io path, use the [single publication checklist](RELEASE-PUBLICATION.md#each-version).
The candidate, payload, identity and independent-verification requirements below
continue to apply; its per-stage human approvals are historical.


| Stage | Action | Required evidence before continuing |
|---|---|---|
| 1. Scope/version | Choose Experimental/stable intent, exact library cohort, semantic version and feature/platform limits; update all affected manifests, internal dependency requirements and independent locks | Reviewed version/package diff and migration notes; examples/CLI do not silently become released libraries |
| 2. Qualify/select C | Complete affected package/security/consumer/target checks and exact-source reconciliation; deliver via the normal PR/CI lane | Exact C and tree, CI and accepted reused/new evidence; explicit source selection, not floating HEAD |
| 3. Tag/build | Authorize the new immutable tag and one bounded build; use strict/builtin Guard and native hooks for Git operations | Live tag points exactly at C; original build run/attempt and actual archive/inventory/provenance identities |
| 4. Readback/retain | Use the separately approved protected verifier; verify input ZIP/ciphertext, complete manifest and public allowlist; retain outside transient CI storage | Actual verifier/owner gate, checksum/receipt correspondence, durable owner-local index and recorded expiry/backup limits |
| 5. Select S/prepare | Review code/source/input bindings, select exact S, run no-OIDC preparation on original inputs; freeze complete evidence and encrypt it | Successful overall preparation including cleanup, exact frozen artifact/receipt, closure and both raw payload SHA-256 values |
| 6. Approve/sign | Present one concrete exact-input packet; owner authorizes one sign attempt and personally approves its Environment | Same frozen bytes verified before OIDC, key removed from signing phase, exact C/S/issuer/SAN/run/certificate/log bindings, retained real bundles/failures |
| 7. Independently verify/accept | Verify both bundles, all source-package subjects and complete private-manifest entries; obtain required independent review and actual-output owner acceptance | Actual bundle/manifest digests, normal chain/CT/log/timestamp checks, plaintext cleanup and scoped final acceptance; same-job PASS alone is not independent verification |
| 8. Publish/read back | Prepare exact public attachments/notes, authorize the selected destination, publish once and verify public delivery | Exact names/sizes/hashes, unchanged tag/C, publication flags and anonymous reader/download correspondence; no private evidence attachment |
| 9. Close out | Retain immutable outputs, approvals, failed attempts and final custody; update item/roadmap and current entry points | Done only at accepted scope; commit result documents only with Git authority |

For the historical sixteen-package cohort, the maintained source was sixteen libraries;
the original nine-package records and old `0.1.0` artifacts remain historical.
The fixed workflow/cohort is not evidence of uniform support across all sixteen.

## Keep owner decisions concrete and batched

The exact-input manual signing decisions below describe the original policy.
Under the [new policy](RELEASE-PUBLICATION.md), the assistant freezes and verifies
those inputs under standing automation authority; only the final joined
GitHub/crates.io publication request needs the owner at its Environment gate.
Git delivery authority remains separate.


Avoid asking for permission for every tool call. Before requesting an action,
finish the already-authorized work needed to make its scope reviewable. A normal
owner decision can cover a bounded sequence, its CI/merge condition, per-stage
attempt/time limits and cleanup. Reuse it throughout that exact sequence.

| Decision | What the owner must be able to review |
|---|---|
| Source/build batch | Version/cohort/targets, actual candidate when selected, Git/ref operations, intended hosted stages and budgets; no automatic retries |
| Exact signing-input approval | C/S, both raw payload hashes, frozen artifact/receipt and identity/tool/disclosure policy; one signing attempt, with actual Environment gate still required |
| Final result and distribution | Actual verified bundle/output hashes, review/cleanup outcome, exact public notes/attachments and destination. Final acceptance and GitHub publication may be approved together when those results already exist |

An earlier approved D1–D5 policy need not be researched/adopted again if unchanged.
Changed identity/disclosure/roots/custody/scope needs review. Approval of preparation
does not permit signing; a green signature job does not permit publication. GitHub
Release publication does not permit crates.io upload. For the latter, resolve
YT-020's explicit registry/credential/order/readback requirements separately.

## Historical deployed human gates — alpha.3

The owner subsequently selected **one final publication gate**, with automated
build/readback/prepare/sign/independent verification. The local implementation and
one-time rollout are in [the current policy](RELEASE-PUBLICATION.md). Until that
code and Environment change are delivered, the following deployed baseline still
applies; local implementation does not silently remove GitHub protections.


These are the existing GitHub settings, not a new approval policy. The alpha.3
execution had **four** protected-job approval occurrences:

| Phase | GitHub Environment | Reason for the gate |
|---|---|---|
| Original evidence readback | `release-evidence-verify` | Formal age identity decrypts original build evidence |
| Frozen-input preparation | `release-sign` | Formal identity verifies evidence and freezes the complete assembly; no OIDC |
| Exact-payload signing | `release-sign` | Issues public signing identity for approved hashes; the decryption identity is removed first |
| Independent result readback | `release-result-verify` | Separate no-OIDC job verifies both bundles and every frozen entry using isolated decryption |

Ordinary development PR CI and unsigned builds have no Environment approval.
Synthetic/disposable-key checks belong before real-key execution; do not use a
protected production-key job as the first transport test. This does not authorize
a parallel validation framework or replay of unchanged qualification.

Git operations, source selection and execution budgets can be covered by a
concrete bounded owner batch. Exact signing needs two actual frozen hashes;
final publication acceptance needs verified outputs, notes and the public list.
Routine preparation, copies and uploads inside that grant need no additional
conversational permission. Preserve failures and follow the granted recovery
limits. Publication itself has no Environment gate: exact-plan owner acceptance
can authorize staging, readback and publication together.

Reducing or combining real-key gates changes Environment/custody policy and
needs a separate explicit decision after the technical path is stable. This
maintenance work does not remove reviewers or enable bypass.

## Existing workflow map and limits

This is the checked-in implementation baseline, not permission to dispatch it.
[YT-209](RELEASING.md#versioned-record-and-receipt-contract) defines the versioned input and operator
interfaces; focused local checks and independent implementation review PASS.
Tooling integration, Environment installation and alpha.3 positive protected
verification are recorded in the actual execution record. Historical Pending
statements retain their original checkpoints.

| Carrier | Role and timeout |
|---|---|
| [rust.yml](../.github/workflows/rust.yml) | Unprivileged development PR/master CI; MSRV45 minutes, Stable60 minutes |
| [release.yml](../.github/workflows/release.yml) | Manual unsigned closed-cohort preparation at reviewed C/tag, using a versioned core record;45 minutes |
| [evidence-verify.yml](../.github/workflows/evidence-verify.yml) | Original encrypted build-evidence readback, versioned record plus exact original build identity; preflight5 / protected15 minutes |
| [release-sign.yml](../.github/workflows/release-sign.yml) | Closed prepare/sign modes at approved S on protected master; complete record plus exact request, preflight5 / protected30 minutes |
| [release-result-verify.yml](../.github/workflows/release-result-verify.yml) | Separately protected independent signing-result readback at reviewed V, no OIDC/signing; preflight5 / protected30 minutes |
| [release-publish.yml](../.github/workflows/release-publish.yml) | New combined path: no-secret preflight10 minutes, owner-gated publication60 minutes, GitHub first then exact registry bytes and fresh consumer; rollout Pending |
| [release-public.py](../scripts/release-public.py) | Explicit local stage/readback/publish by Release ID and closed twenty-file plan; no automatic trigger or registry support |
| [private-rebuild.yml](../.github/workflows/private-rebuild.yml), [qualification.yml](../.github/workflows/qualification.yml) | Historical rebuilding/qualification scopes; not substitutes for current cohort/source approval |

The source-manifest version and a strict [release record](../scripts/release_record.py)
replace scattered alpha C/tag/run/artifact constants in new workflow execution.
Keep core, build-readback and complete snapshots separately; freeze the complete
record before prepare and preserve its digest through signing and independent
readback. Original tagged workflows and accepted alpha results retain their old
interfaces and identities. Do not dispatch a new interface against an old source.

The [minimum hosted/Environment plan](https://github.com/bohewu/yetlet/blob/849c5894f73d9732db9c2ccaa765385dc9d8a819/docs/YT-209-HOSTED-VERIFICATION-PLAN.md) lists
the observed configuration, legacy receipt limits and ready-to-authorize steps.
The `release-result-verify` Environment and existing `AGE_IDENTITY` provisioning
are [installed and read back](CI-SECURITY-REVIEW.md#versioned-release-automation-integration-history):
required owner reviewer, master only, no admin bypass. Installation/name readback
does not yet qualify actual decryption; each approved execution must recheck its
settings and original input bindings. It verifies actual original signing bundles
and all frozen entries without signing permission. The
first release's one-time local-key exception remains spent.

Local implementation checks do not qualify a hosted job or authorize a release.
Long-term/off-host retention remains operator-owned. Under the historical deployed policy, Draft creation, key/tool
rotation, source/tag selection, each hosted phase, owner acceptance and publication
still require their applicable explicit authority. No default framework dependency,
automatic signing, mutable tag or registry publication is introduced.

## Public attachments and publication mechanics

The local operator tool requires Python and authenticated GitHub CLI `gh`;
`GH_TOKEN` comes from the existing credential environment, never a command
argument or tracked file. Asset POSTs use only `gh api` with a JSON response and
raw binary stdin (`--input -`). Python keeps the fixed record, closed20-file
allowlist, exact size/SHA checks and authenticated/anonymous full readbacks.
Metadata reads and publication PATCH retain their bounded HTTP path. Do not use
a directory glob, clobber assets or skip downloaded-byte checks.

Upload failure exits once, retains a FAIL receipt and reports only operation,
bounded error class and HTTP status when available. Timeout can leave partial
remote state: inspect it before an authorized continuation. Raw CLI stderr,
tokens, provider bodies and signed URLs are never reported as diagnostics.

The combined publisher retains these bounded details with a fixed phase such as
`github-stage` or `registry-publish` in `PUBLICATION-RESULT.json`. HTTP query
failures preserve their numeric status without the provider body. Raw binary
stdin uploads explicitly set `Content-Length` to the verified byte length;
stdin alone does not establish that header. See the retained
[alpha.4 failure and local correction](ALPHA4-HOSTED-RECORD.md#owner-approved-publication-failure-and-local-repair).

If GitHub publication succeeded but registry delivery is partial, preserve both
the public release and every existing immutable crate version. The explicit
[registry-only continuation](RELEASE-PUBLICATION.md#registry-only-continuation-contract--2026-10-30)
binds the original failed result and unchanged archive plan. Reconcile published
bytes/owner and remaining-version absence before a separately authorized attempt;
do not rerun GitHub publication, resend existing versions or re-sign. The known
one-plus-fifteen path still needs a reviewed new P, green CI, adequate first-name
capacity and its actual owner gate. For the owner-selected conservative path,
the registry-only job waits11minutes before each unique PUT, including the first:
165minutes scheduled waiting for fifteen names, within a210minute job bound.
After every wait it rechecks P/CI, owner approval and unchanged Release/assets,
then checks target-version absence. Keep master=P until completion. Unknown
account limits can still reject a write; HTTP429 stops without retry. The normal
publication job retains its60minute bound. It is not an automatic/general resume.

Use the adopted [D1/D2 field/attachment policy](RELEASE-SUPPLY-CHAIN.md#adopted-release-trust-and-disclosure-policy--yt-096)
and a closed exact list. The first alpha has twenty public files: sixteen `.crate`
archives, original provenance/public checksum, public DSSE bundle and a reduced
owner-acceptance summary. This is a historical count, not a future directory glob.
Never attach private evidence, full private manifest/body, private bundle or raw
logs/findings merely because they are in the same working directory. Public
identity/log disclosure can occur at signing before Release publication.

Identify a Draft by its returned **Release ID**, not a published-tag lookup.
When updating it, explicitly preserve `tag_name`, `target_commitish` = C, name,
body, draft and pre-release selection. Record notes SHA and every asset's
name/size/digest/ID. Upload each intended file without clobber; inspect partial
state instead of automatically repeating writes. Before publication, verify the
existing tag still resolves to C and the Draft exactly matches the approved list.

Publish with explicit full bindings and the approved pre-release/Latest choice;
do not let an omitted field select a default or create/move a tag. For an
Experimental alpha, retain `prerelease=true`, `make_latest=false`. Read back
published state and asset digests through owner and anonymous access, and verify
an actual public bundle download. GitHub-generated source ZIP/tar downloads are
not signed subjects unless explicitly included in the signed statement.

The public package-set checksum is not the signed complete private manifest.
Retain original signed payloads and immutable issuance receipts; record later
verification/owner acceptance separately. Keep signatures, approval and retention
indexes outside the frozen manifest to avoid hash cycles. Indexes exclude themselves.

## Failure and recovery

- Inspect an uncertain run/ref/upload before any repeat; observation failure is
  not evidence that an action never happened. Never redispatch a run merely because
  its list entry has not propagated yet.
- Preserve a real failed/partial run and any public issuance. Overall cleanup
  failure remains FAIL; do not relax the signing input gate or use `continue-on-error`.
- Correct a demonstrated wrapper/interface error at its smallest seam, retaining
  the original error and completed proof. Continue only authorized, not-started
  steps within the original phase/deadline. Reacquiring data is not permission
  to replay accepted qualification, use a new key scope or reset a budget.
- If the original phase is closed/exhausted, a real check fails or a signature/
  allocation limit is spent, stop for a concrete remaining-scope decision. No
  automatic retry, re-signing, source replacement or artifact resurrection follows.
- Do not rotate the age key just to bump a version. Record recipient/custody and
  retention; rotate under its existing incident/loss/change policy. CI expiry is
  not durable custody, and local custody is not an off-host-backup guarantee.

Consult the dated records only for diagnosis and evidence. Do not copy an old
run ID, local key exception, candidate or successful result into a new release.

## Publishing to crates.io is a separate operation

GitHub Release attachments are not a registry upload. This section includes
**historical sixteen-package YT-020 / alpha.3 registry planning**, whose formal
trust/first-publication gate was Blocked at that checkpoint; it is not the
current two-library SDK publishing cohort. For a new release, select the
manifest-derived closed cohort, exact version and source under the current
[SDK/CLI release contract](#current-two-package-development-boundary--yt-211),
confirm every actual name/owner right and dependency order, and verify the
specific published registry bytes/resolution. Original nine and sixteen-package
records cannot grant a new SDK or CLI publication or token scope.

The [original sixteen-package readiness inventory](https://github.com/bohewu/yetlet/blob/849c5894f73d9732db9c2ccaa765385dc9d8a819/docs/YT-020-REGISTRY-READINESS.md)
records a **2026-10-30 read-only** not-found observation, public account and
unverified publishing rights. Those sixteen names' earlier normal/build layers,
Config/Secrets versioned development-dependency bootstrap and five independent
workspaces are **historical source-specific concerns**, not requirements to
publish sixteen crates from the current two-package SDK. Recheck current
availability and rights at the actual authorized version/source; the original
inventory does not reserve names, justify upload or prove current resolution.

The subsequent [Config/Secrets contract and dry-runs](RELEASE-PUBLICATION.md#dated-local-evidence-and-remaining-provenance)
verify the pair normally with accepted local package sources and unchanged
manifests. Actual registry availability/acceptance is not simulated. Their
generated archives differ from the signed set in internal packaged-lock
checksums; resolve the sixteen-package artifact/checksum contract before
uploading or claiming existing signatures cover a repackaged registry set.

The [formal registry contract](RELEASE-PUBLICATION.md#first-registry-publication-and-immutable-artifact-contract) now selects
the first-name dependency correction and exact-byte promotion of sixteen newly
prepared artifacts. It requires a separately selected immutable R/V, artifact
freeze and reviewed transport. Current alpha.3 archives have a Config/Secrets
development-name cycle and are not approved initial registry inputs. The
isolated prototype and offline envelopes do not activate a publisher.

If registry credentials are not configured, sign in to crates.io with GitHub, verify the account
email and create a token permitted to publish the selected names. Enter it with
`cargo login`; reuse an existing installation rather than creating another token.
Keep token values out of repo files, shell arguments and reports. The
[Cargo publishing guide](https://doc.rust-lang.org/cargo/reference/publishing.html)
documents account setup, names, metadata and ownership.

Cargo source-preflight illustration for the dependency-free foundation crate,
after clean-source selection; this is not frozen-artifact promotion:

```sh
cargo publish --manifest-path crates/yetlet-core/Cargo.toml --registry crates-io --locked --dry-run
```

The [publish command](https://doc.rust-lang.org/cargo/commands/cargo-publish.html)
packages and verifies before upload; `--dry-run` performs checks without an
upload. Do not use a verification bypass. First-publication ordering includes
versioned development dependency names as well as normal/build/optional/target
declarations. Wait for each prerequisite's actual index entry. A downstream registry
dry-run may remain blocked while its selected sibling versions are unpublished;
local directory-source/package proof is not registry proof.

`cargo publish` packages source. The selected frozen-artifact method uses the
official upload protocol after normal verification and separate transport review;
it never regenerates or patches a frozen archive during transmission. Inspect
prepared archives and compare intended payload/digests,
then download every accepted name/version and test a clean consumer resolving
from crates.io, without local path patches. Do not claim the GitHub signatures
attest different registry bytes. An index-wait timeout does not prove upload
failure: inspect the registry before another attempt. A published version cannot
be overwritten; yanking is distinct from replacing its contents.

For subsequent CI publishing, prefer configured crates.io Trusted Publishing
with short-lived OIDC credentials rather than a long-lived registry Secret.
The [official introduction](https://blog.rust-lang.org/2025/07/11/crates-io-development-update-2025-07/)
and [current enhancements](https://blog.rust-lang.org/2026/01/21/crates-io-development-update/)
describe that model. Registry publisher configuration/credentials are separate
from GitHub Release rights and Sigstore identity. No crates.io token, publisher
workflow, registry Environment, name claim or upload is installed by this work.

## Custody, handoff and manual key lifecycle

### Capture and protected readback

The adopted D2 ciphertext scheme uses the public recipient in
`.github/release-evidence-recipient.txt`, pinned SHA-256
`b861a3c7e2abf3caf4c7071c045f6114704db94e8cc39ce010e7fa10711ff506`.
The original bootstrap pins age1.3.2, Sigsum0.13.1 and Go1.27.3, verifies archive/
proof hashes and the `sigsum-generic-2025-1` two-of-three witness quorum before age
execution. Official Go HTTPS/checksum and module sumdb are its trust roots.
This provides neither TUF bootstrap nor independently reproduced binaries.
Use authenticated tools and exact approved bindings through the existing CLI.
All variables below are operator placeholders and require existing authority.

```sh
cargo run --locked --manifest-path xtask/Cargo.toml -- release custody capture \
  --age "$AGE" --recipient .github/release-evidence-recipient.txt \
  --source "$SOURCE" --run "$RUN" --attempt "$ATTEMPT" \
  --private "$PRIVATE_ASSEMBLY" --extras "$OPENSSL_EXTRAS" \
  --exit "$ORIGINAL_EXIT" --output "$NEW_TRANSPORT"

cargo run --locked --manifest-path xtask/Cargo.toml -- release custody verify \
  --age "$AGE" --recipient .github/release-evidence-recipient.txt \
  --source "$SOURCE" --run "$RUN" --attempt "$ATTEMPT" \
  --transport "$TRANSPORT" --identity "$IDENTITY" --output "$NEW_READBACK"
```

Capture accepts the flat private assembly and only `openssl-3.5.9.tar.gz`,
`openssl-build.log`, `openssl-build-result.json` extras. Transport contains only
`private-evidence.tar.age` and `transport-receipt.json`. Its encrypted inventory
binds source/workflow/run/attempt, recipient, exact members/digests, original
native exit and completeness. New private readback outside Git contains `private/`,
`extras/`, inventory and `local-readback-receipt.json`. Reject unsafe members,
binding/authentication/digest failures, overwrites and plaintext fallback.
The generic diagnostic is `custody NOT SAVED or readback rejected; private diagnostics suppressed`.
Full original private-manifest verification remains required. A valid failure
inventory stays `FAILED_INCOMPLETE` with its original exit.

The original manual verifier used Environment `release-evidence-verify`, sole
reviewer `bohewu`, self-approval under the single-owner policy, disabled admin
bypass and exact custom **tag** policy `v0.1.0`. `AGE_IDENTITY` was an Environment
Secret restricted to isolated verification. The current versioned record selects
the approved tag. The later [automation policy](RELEASE-PUBLICATION.md#separation-of-privileges)
supersedes repeated reviewer clicks only for reviewed future executions.
Environment administrators remain trusted policy roots. A document or Secret
name cannot prove runtime protections or grant key access.

Before protected work and again before key use, require checkout/event/workflow/
peeled tag agreement and approved source membership in origin/master. The
original manual inputs were `expected_commit`, `build_run`, `build_attempt`,
`artifact_id` and raw `artifact_sha256`. Source-specific parsers still govern old
tagged runs. REST readback must establish original completed release workflow/
run/attempt/repository/source, exact artifact name/ID/digest/size/unexpired state,
Environment reviewer/ref policy and exact two-file ZIP. Never forward GitHub
credentials to storage redirects. Build is contents-read. Verifier has contents/
actions read, without OIDC/write. Unavailable metadata/permissions fail closed
before key access. Documented runtime Environment approval supplies the approval
boundary where APIs expose no current-approval or bypass proof field.

Keep key access step-scoped in ephemeral0700/0600 storage. Authenticate tools
before key access. Remove identity/plaintext and unset key variables before OIDC,
including failure cleanup. Upload only safe receipts and encrypted allowed data.
Runner loss/cancellation may prevent capture or cleanup. Seven-day transport/
receipt retention and planned24-hour download do not prove durable custody.
Preserve failed and successful original bytes outside Git through disposition.

### Supplemental ciphertext and short-lived intake

Review a flat external qualification selection and `QUALIFICATION-CLOSURE.json`
with exact unique names/sizes/hashes, original sources, roles and limitations.
Run normal checksum create/verify before `scripts/release-sign.py pack` using
authenticated `SIGN_AGE`. Its new output `qualification-inputs.zip` contains only
age ciphertext and a safe receipt. The helper has no upload command or recursive
discovery. Remove its temporary plaintext TAR on failure as well as success.
Actual attachment to a Draft requires its own authority and exact asset binding.

After the original read-only Draft API403, the adopted handoff reuses a stored
encrypted asset through a narrowly bound download capability. The owner-local
`handoff` command uses existing gh authentication for exactly github.com API,
checks master/S, Draft/tag/C, asset ID/name/size/hash, then retrieves the original
ZIP unauthenticated and checks its two-file shape/hash/qualification receipt.
Only HTTPS `release-assets.githubusercontent.com` URLs under this repository's
asset prefix are accepted, without port/userinfo/fragment/redirects. Require
read-only capability permissions. The earlier SAS expiry or unverified download
JWT `exp` only shortens validity. TLS/provider authorization and immutable hashes
remain required. Direct-stream/unsupported responses fail closed.

Encrypt the capability with the pinned public recipient without owner-key access.
New external0700/0600 output is `request.json` and `HANDOFF-RECEIPT.json`.
Remove temporary URL plaintext. No owner token or plaintext URL reaches CI input,
logs, receipts or provenance. The original five-field prepare template contains
`mode`, `signer_commit`, `qualification_asset`, `qualification_sha256` and
`qualification_manifest_sha256`. Hosted preparation additionally requires
`qualification_handoff`, its SHA-256 and `qualification_expires`. A bare template
is rejected. Generate only after S selection, immediately before dispatch.

The original20/5-minute freshness thresholds and roughly30-minute provider life
are historical. The 2026-10-31 alpha.5 correction handles an actual five-minute
capability. Local handoff/preflight require120seconds remaining. The isolated
`qualification_intake` job authenticates SHA-pinned age before key access,
rechecks source/CI/Environment, and requires60seconds at actual URL use. It
decrypts the bounded URL, retrieves ciphertext without credentials/redirects,
verifies ZIP/hash/receipt, then removes key and URL plaintext. Upload only original
qualification ciphertext/receipt plus safe closed intake receipt to seven-day
Actions storage. Intake has no OIDC or repository write authority.

Fresh-runner preparation authenticates the full toolchain before key use and
accepts only its successful dependency's original artifact ID/digest. Match
repository/S/run/attempt/name, full record/request hashes, original ZIP/manifest
and ciphertext. Late decryption rechecks the intake receipt without URL retrieval.
Missing/stale data or late scheduling fails closed. Structure validation after
expiry does not authorize URL use. Preflight5minutes, intake3 and prepare27
preserve the original protected30-minute total. Sign mode consumes frozen bytes
and does not retrieve qualification data. No expired-URL fallback, automatic
refresh/retry, new credential or padded artifact is permitted.

Sign requests bind `mode`, `signer_commit`, `run`, `attempt`, `artifact`, raw ZIP
`digest`, raw `receipt_sha256`, `provenance_sha256`, `manifest_sha256` and exact
policy-specific `d6`. IDs are positive decimal strings and SHAs full lowercase
hex. Original manual `approve-exact-signing-inputs` and current
`reviewed-automation` remain source-specific policies. A text field alone cannot
grant owner authority. Preflight rejects unknown fields/modes and implicit S.
Closed phase/class/status diagnostics may show an HTTP400–599 integer. Never
emit URLs, raw exceptions/bodies/headers, tokens or private paths. Failures seal
available partial bundles as FAIL, without automatic signing retries.

### Manual custody review, rotation and retirement

Review custody periodically and replace for identified leakage/access changes.
There is no automatic30/90-day schedule. Record recipient fingerprint/version
per ciphertext. New encryption requires a reviewed source-pinned recipient and
matching versioned Environment Secret. GitHub does not synchronize custom age
rotation. Retain old decrypt keys while old ciphertext is needed, or re-encrypt
and independently verify a new external receipt without changing original frozen
manifest/provenance. Re-encryption cannot revoke previously copied ciphertext.
Never overwrite/delete a still-needed old key.

`scripts/release-evidence-rotation.py prepare` accepts exact repository HEAD and
new public recipient, compares operational Git bytes and emits only
`rotation.patch`/`manifest.json`, without identity input or apply operation.
Bind all four sites coherently, namely the recipient file, `RECIPIENT_SHA`, the
literal encryption recipient in `xtask/src/release/custody.rs`, and release.yml's
independent file-hash check. Reject missing/duplicate/inconsistent expected-old
anchors and changed baseline before output. The manifest binds old/new recipient,
files, patch and retained tools. Shape validation alone cannot approve a key.
Application must recheck expected-old bindings and create a complete new isolated
snapshot without overwrites or partial state. Never apply to the live checkout
as part of the local drill.

`drill` uses authenticated cached age/age-keygen and retained authentication
evidence, fresh LOCAL test A/B identities, isolated baseline snapshots and locked
offline xtask builds. Preserve full original LOCAL manifest and compare every
restored member. Require actual A→A/B→B success, wrong-key and new-pin/old-transport
rejection, retained A tooling→A readback, actual A rollback capture/readback,
and test-copy loss/failure/restoration/readback. Retain old helper/binary/public
file/bindings and key while needed. Key retention alone cannot make a new-pin
verifier accept old transport. LOCAL recovery does not prove owner-key or GitHub
Secret recovery. No real identity is read/copied or current recipient changed.
Handled refusal exits1, invalid usage exits2, and failed started drills retain
FAILED proof and private diagnostics. Use the existing tool's exact CLI help.
The [dated local drill evidence](QUALIFICATION-MATRIX.md#custody-and-local-rotation-evidence--2026-10-27-and-28)
retains original failures and limits.

## Reader and API publication separation

The [public guide architecture](GITHUB-PAGES-PUBLICATION.md#public-guide-architecture-and-original-local-acceptance)
preserves the initial mdBook preview/publication and later Yetlet-built cutover
as source-pinned accepted events. A local nonpublishing preview can validate
selected source/output hashes and links using a dirty documentation checkout.
Only accepted publication/consumer evidence promotes the edition through the
required reader-update procedure above. Same-version rustdoc links retain
native/browser target and feature labels, with no implied hosted rustdoc build.
The current pair is selected in [the reader manifest](../site/pages.toml). Website source/Pages authority,
SDK/CLI signing/registry authority and local preview results are independently
recorded. Historical proof is locally Git-recoverable, with remote SHA access
unverified until separately authorized delivery/readback.

## Historical alpha.2 version, package and release gates — 2026-10-29

The following records the original local sixteen-library preflight and its
then-pending gates. Current cohort rules are above. The accepted alpha.8 SDK and
CLI 0.4.0 publications have their own Hosted Records in
[Readiness](RELEASE-READINESS.md). The original source is locally recoverable at
Git `8d6fad7e95ee25849872b974f922d10c71b70a95`, blob
`b18838aa009fc3d528c7de3dbee83ba5a2e6bad8`, SHA256
`e3010095e7e02dc04df6dfd9ad2fb7f827d2ef937cf2eb3e812ed22c8a561641`.
Remote GitHub reachability and raw ignored evidence availability are unverified.
[Original authority and source](https://github.com/bohewu/yetlet/blob/8d6fad7e95ee25849872b974f922d10c71b70a95/docs/ALPHA2-VERSION-PREFLIGHT.md#authority-and-source).

### Alpha.2 authority and source

The owner approved synchronizing all sixteen libraries to `0.9.0-alpha.2`,
internal dependency requirements, affected locks and outdated current documents,
with no third-party upgrade. Only affected package/external-consumer checks are
selected; accepted behavior/platform/security evidence is retained.

The clean baseline is merged master
`c2d4bd085682cf86748bdd3ff18d6ca9f26534fc`, tree
`32ad5a974f8de1cd405bbc96fa37c731bbb7d9fd`. Both required jobs in automatic
[master CI40884588178/1](https://github.com/bohewu/yetlet/actions/runs/40884588178)
PASS before this migration. PR21's original CI40883138343/1 and squash/tree
readback remain recorded. This uncommitted preflight does not select a new C,
S or V, create a tag, execute hosted release work, sign or publish.

The published baseline remains Experimental
[v0.9.0-alpha.1](https://github.com/bohewu/yetlet/releases/tag/v0.9.0-alpha.1)
at `bf3363801132f4481263ceb411d9bba3349df86d`, with its accepted signatures,
D6 decision and public assets unchanged. YT-020 remains Blocked.

### Alpha.2 package and compatibility contract

Eleven library versions inherit the root; five retain explicit isolated-workspace
versions. All sixteen and eighteen versioned normal/optional/dev sibling edges
move to alpha.2. Paths, optional features, targets, API/runtime behavior,
Rust1.99 and the coordinated Experimental compatibility policy are unchanged.
Inherited versions also move twenty-six unpublished workspace examples; those
examples do not join the sixteen-library distribution cohort. Independent
tool/example/vendor versions remain unchanged.

Thirteen current package READMEs update usage requirements. Nineteen locks change
only 112 unsourced local version fields. Reversing alpha.2 to alpha.1 reproduces
the original bytes of every changed manifest, package README and lock. All 2,372
sourced package blocks across the twenty-one tracked locks retain exact bytes,
including third-party names, versions, sources, checksums and dependency records.
No dependency upgrade, ignore, feature expansion or registry claim is introduced.

The current compatibility/release guides distinguish the published alpha.1 from
the alpha.2 checkout and record completed YT-209 Environment installation versus
Pending positive schema-1 hosted qualification. The hosted plan gains a current
disposition while retaining its dated pre-installation inventory/proposals.
Historical candidate decisions, failures, original qualification, old archive
names and signed payloads retain their original version/source identities.

### Alpha.2 independent review and remaining gates

`cargo xtask check docs` PASS: 75 required documents, 209 backlog items, links,
Markdown structure, whitespace and dependency DAG. Changed/new Markdown link
and whitespace inspection also PASS. Independent Reviewer
`/root/alpha2_version_independent_review_20261029` PASS, zero issues/required
followups. All 53 source and 125 evidence hashes matched before/after review;
sixteen archive hashes, 132 current payload and 181 final vendor correspondences
were verified read-only. Native reviewer/model/actual high effort are verified.
Only review-completion metadata follows this frozen source boundary.
Review targets are the actual version/document diff,
original commands/archives, unchanged-dependency evidence and preserved source
boundary; a local PASS does not qualify new hosted output.

The next Git action requires separate authority. After delivery/required CI,
select exact C before any separately approved tag/build/readback. The new
schema-1 prepare/sign/result/public sequence still needs actual new record,
run/artifact/payload hashes, concrete owner approvals, cleanup and retained
outputs. It cannot reuse/edit old receipts lacking `record_sha256`.

The three existing Environments and age identity are not changed or read here.
Future exact evidence-tag policy rollover is separate from current version
editing. Alpha.1 D6 stays Complete; future signing/publication is not authorized,
and no local private-key exception is renewed. No Commit/Push, tag, hosted
dispatch, signing or publication occurs in this slice.
