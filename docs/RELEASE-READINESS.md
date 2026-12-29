# Yetlet Prototype Release Readiness

**Current distribution (2026-12-27):** **Published SDK:** `1.0.0-rc.12` (`yetlet` / `yetlet-browser`).
**Published CLI:** `0.4.4` (`yetlet-cli`). The accepted
[SDK publication record](SDK-RC12-HOSTED-RECORD.md#owner-approved-publication-and-registry-consumer--2026-12-27)
and [CLI publication record](CLI-044-HOSTED-RECORD.md#owner-approved-publication-and-installed-consumer--2026-12-22)
record actual GitHub/crates.io delivery, exact archives, signatures and consumer limits.
The published SDK includes empty-default Core composition, optional View/HTML, the
Web namespace, and opt-in hybrid TLS 1.3 key agreement. Managed HTTPS
enforces configurable connection and HTTP/1 request-header limits.
The `acme` feature offers an opt-in HTTP-01 issuer that hands off verified,
persisted identities to application-owned HTTPS alongside manual identities.
The experimental build-time `sfc` feature adds typed View slots. The
[paged table source example](../examples/sfc-paged-table/README.md) uses
them with native paging and optional app-owned Wasm and Vue trackers.
SDK rc.9 adds opt-in [checked management provider responses](../crates/yetlet/guides/management.md).
SDK rc.10 adds [optional native identity and application capabilities](API-REFERENCE.md#application-apis-added-for-sdk-rc10).
CLI 0.4.4 builds against SDK `1.0.0-rc.8` and resolves each app's SDK separately
with exact pins and locks. Both published distributions passed
their registry consumers. The Reader Edition selects SDK `1.0.0-rc.12`
and CLI `0.4.4`. The [live guide](https://bohewu.github.io/yetlet/) labels its
deployed SDK/CLI edition and source commit.
The support scope remains Experimental.

## SDK 1.0 release candidate acceptance

**Status:** The published SDK `1.0.0-rc.12` passed its registry consumer.
The RC.1 source-freeze rehearsal started from
verified Git commit `f3920d45b0c071976163aa8fa09c5719643262dd`. The two SDK
packages inherit `0.9.0-alpha.9` at that commit. The release source adds the SDK
version synchronization, including the exact Browser-to-Core pin, affected
lock entries and release documentation required by the version change. The
rehearsal record identifies the tested delta and rehearsal archive digests. The
owner approved the 1.0 compatibility scope below and the local release commit.
The [accepted publication record](SDK-RC1-HOSTED-RECORD.md) records the completed
owner gate, registry delivery and public consumer results for RC.1. The
[RC.12 publication record](SDK-RC12-HOSTED-RECORD.md#owner-approved-publication-and-registry-consumer--2026-12-27) retains the current archive and consumer results.

The published alpha.9 pair is the migration baseline. The independent CLI
0.4.4 release covers the current SDK consumer path.

### Hosted RC source and package evidence

The immutable product source is `45ee6b3d7990ba106f03a74a5be7cbf90e6668f3`
from [PR #122](https://github.com/bohewu/yetlet/pull/122). Tag
`v1.0.0-rc.1` points to that commit. Master CI and the unsigned
[package build](https://github.com/bohewu/yetlet/actions/runs/46145102924/attempts/1)
passed. The protected [custody readback](https://github.com/bohewu/yetlet/actions/runs/46145436791/attempts/1)
verified the original encrypted inventory and private manifest.

| Unsigned package | Bytes | SHA-256 |
|---|---:|---|
| `yetlet-1.0.0-rc.1.crate` | 347034 | `72d9fbdcf7cf0c8a029ab2ac83f6c33759fb3b19d12586057311fced5740531a` |
| `yetlet-browser-1.0.0-rc.1.crate` | 53787 | `53201337df415b80b717337988014c271326cf5c360dcd0672e8fb6a70d3419b` |

The merged source tree matches the reviewed local source used for Linux Chrome
and CLI verification. The hosted archive omits local VCS metadata. Browser's
packaged lock carries the exact hosted Core checksum. After accounting for
those two packaging differences, all other archive members matched the local
pair. The original provenance binds the hosted packages to the merged source.

The Chrome runs exercised actual Wasm loading, focused keyed moves, fallback
reordering and CSP enforcement. Released CLI 0.4.2 selected the RC for explicit
and default Native, Service and Browser requests in an isolated offline
registry fixture. The three default scaffolds built. The later registry results
are recorded in the accepted publication record.

### SDK 1.0.0-rc.2 hosted qualification

The RC.2 source is `84753258899585618d1f18f527d12df506062685` from
[PR #125](https://github.com/bohewu/yetlet/pull/125).
Tag `v1.0.0-rc.2` resolves to that source. Exact-source
[Rust CI](https://github.com/bohewu/yetlet/actions/runs/46232221061),
[CodeQL](https://github.com/bohewu/yetlet/actions/runs/46232221103), and
[documentation CI](https://github.com/bohewu/yetlet/actions/runs/46232221038)
passed. The [unsigned package build](https://github.com/bohewu/yetlet/actions/runs/46234269391/attempts/1)
produced these two archives.

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.2.crate` | 350947 | `cd77a5650ea3416975a8276cb590907908008d37858f36354447f18042132aa2` |
| `yetlet-browser-1.0.0-rc.2.crate` | 54113 | `9aae7284797a01e0c578daccfaabe3cfb3836c629417ab3f79cb5d463ec574d1` |

The merged source tree matches the independently reviewed local candidate.
Hosted archives omit local VCS metadata and Browser's packaged lock binds the
actual hosted Core digest. The other archive members match the local pair.
Released CLI 0.4.2 passed six offline exact and default SDK selections across
Native, Service, and Browser. Native and Service smoke tests and the Wasm
production build passed on Linux x86-64. Master CI exercised Chrome.
The [protected custody readback](https://github.com/bohewu/yetlet/actions/runs/46234560363/attempts/1)
verified the original encrypted inventory and private manifest. The RC.2
archives above were unsigned at this checkpoint. The
[RC.2 publication record](SDK-RC2-HOSTED-RECORD.md) links the subsequent signing,
independent verification, and registry consumer results.

### SDK 1.0.0-rc.3 hosted qualification

The RC.3 source is `a8051f502291c8c265f46cb8c7cf7f75a6338924` from
[PR #141](https://github.com/bohewu/yetlet/pull/141). The remote tag
`v1.0.0-rc.3` resolves to that commit. Master
[Rust CI](https://github.com/bohewu/yetlet/actions/runs/47007202667),
[CodeQL](https://github.com/bohewu/yetlet/actions/runs/47007202664), and
[documentation CI](https://github.com/bohewu/yetlet/actions/runs/47007202725)
passed. The [unsigned package build](https://github.com/bohewu/yetlet/actions/runs/47008510428/attempts/1)
produced these archives.

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.3.crate` | 365439 | `ada5afb713f5528ae23468256da71170a66429ede86f70941d7697ef3bb8e570` |
| `yetlet-browser-1.0.0-rc.3.crate` | 54111 | `f76dd73dd58717a748dbe89aed854e194fb880ab23378fc047bf850dad3ef661` |

Compared with the local archive rehearsal after the final Axum guide edit,
Core differs only in VCS metadata. Browser differs in VCS metadata and the Core
checksum in its packaged lock, which binds the exact hosted Core archive.
RustSec audits of both hosted package locks passed with zero vulnerabilities
and zero warnings.

The offline rehearsal used earlier archive digests for released CLI `0.4.2`
explicit and default SDK selection, Native and Service smoke tests, Chrome
Wasm, CSP and keyed reordering checks, and the alpha.9 upgrade. The final
source edit was confined to the Axum guide. The
[RC.3 publication record](SDK-RC3-HOSTED-RECORD.md) links the later signature
verification, publication, and public consumer checks.

### SDK 1.0.0-rc.4 hosted qualification

The RC.4 candidate is `0630738a8727267167714b76012fc213ad6b0e8d` from
[PR #148](https://github.com/bohewu/yetlet/pull/148). Its tree matches the
reviewed PR head. The remote tag `v1.0.0-rc.4` resolves to that commit.
[PR CodeQL](https://github.com/bohewu/yetlet/actions/runs/47135472119) and the
exact candidate's [master Rust CI](https://github.com/bohewu/yetlet/actions/runs/47139704890)
and [documentation CI](https://github.com/bohewu/yetlet/actions/runs/47139704242)
passed.

The [unsigned package build](https://github.com/bohewu/yetlet/actions/runs/47141658015/attempts/1)
produced both archives. The [original custody readback](https://github.com/bohewu/yetlet/actions/runs/47142532049/attempts/1)
verified the encrypted evidence and its complete inventory.

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.4.crate` | 369815 | `b6f7c91249b24745127171407b10e211fb94935b1ab84ecaaddf9a7651678601` |
| `yetlet-browser-1.0.0-rc.4.crate` | 54107 | `97a05621115a10c18999d99096bbb2c9f4ee03a66d2f0dd26c705b753d23074f` |

Both archives match the local RC.4 package rehearsal apart from Cargo's local
VCS metadata and the Browser lock's checksum of the exact hosted Core archive.
RustSec reported zero known vulnerabilities in both hosted locks and retained
the existing yanked `pin-project-lite` entry as a warning.

[PR #147](https://github.com/bohewu/yetlet/pull/147) records the original
hybrid TLS runtime checks on Linux and Windows MSVC and the live Redis and
Valkey checks on Linux. The unpacked local RC.4 Core archive passed the
Linux WebHost and Redis configuration tests with hybrid TLS, HTTP/2, and
Redis TLS enabled together. Browser runtime coverage comes from the candidate's
master Chrome CI. The [RC.4 publication record](SDK-RC4-HOSTED-RECORD.md)
links the later signature verification, publication, and public consumer checks.

### SDK 1.0.0-rc.5 hosted qualification

The RC.5 candidate is `08ea723792d8390fb966ecfe5e5deb0bb7d508d3` from
[PR #151](https://github.com/bohewu/yetlet/pull/151). The tag `v1.0.0-rc.5`
resolves to this commit, and the candidate tree matches the reviewed PR tree.
[PR CodeQL](https://github.com/bohewu/yetlet/actions/runs/47277092638),
[master Rust CI](https://github.com/bohewu/yetlet/actions/runs/47279573490),
and the [documentation build](https://github.com/bohewu/yetlet/actions/runs/47279573509)
passed. The candidate's master CI covers native tests, samples, Rust 1.99,
and Chrome runtime tests.

The [unsigned package build](https://github.com/bohewu/yetlet/actions/runs/47280618673/attempts/1)
produced the following archives. The
[original evidence readback](https://github.com/bohewu/yetlet/actions/runs/47281206411/attempts/1)
verified the encrypted build evidence and its complete inventory.

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.5.crate` | 371802 | `7892645fa7832b50e9eb61f822c18307f9cc5885f11a94735aaaaec4ad96cafb` |
| `yetlet-browser-1.0.0-rc.5.crate` | 54105 | `2b4ffd6b28c1666662bb9c152d5c41601cc53e1b841883551e2f9146d91cf811` |

The archive member comparison found two differences from the local rehearsal.
The local archives include Cargo VCS metadata, and each Browser lock records
the checksum of the Core archive from its own build. RustSec found zero known
vulnerabilities and zero warnings in both hosted locks. The hosted Core lock
includes Hyper `1.13.0`, and both hosted locks include pin-project-lite
`0.2.19`.

The Linux package rehearsal passed managed HTTPS tests for admission, the
HTTP/1 request-header deadline, HTTP/2, and combined post-quantum TLS and ACME
features. It also passed the native consumer tests and built the Wasm consumer.
The published CLI 0.4.2 resolved the two exact candidate archives through a
local test catalog. The [RC.5 publication record](SDK-RC5-HOSTED-RECORD.md)
links the later signature verification, publication, and public consumer checks.

### SDK 1.0.0-rc.6 hosted qualification

The `v1.0.0-rc.6` tag resolves to candidate
`57a82c4d2aab319f8d8937cb44c3bd64c4e1871b`, whose tree matches the reviewed
head of [PR #154](https://github.com/bohewu/yetlet/pull/154). Rust CodeQL passed
on the PR. The candidate's master Rust CI passed native tests, samples, Rust
1.99 MSRV and Chrome runtime tests. Its master documentation build also passed.
[PR CodeQL](https://github.com/bohewu/yetlet/actions/runs/47307301522) ·
[Master Rust CI](https://github.com/bohewu/yetlet/actions/runs/47310154787) ·
[Master documentation build](https://github.com/bohewu/yetlet/actions/runs/47310154903)

The unsigned build produced the two archives below. The original evidence
verifier completed successfully and verified the encrypted build evidence and
its complete inventory. The archive hashes match the unsigned provenance
subjects, and the hosted Browser lock pins the hosted Core archive checksum.
[Unsigned package build](https://github.com/bohewu/yetlet/actions/runs/47311525546/attempts/1) ·
[Original evidence verification](https://github.com/bohewu/yetlet/actions/runs/47312153908/attempts/1)

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.6.crate` | 375402 | `cf9f842873e10abf5a48ebdeeaef91186fe39482a967f11497f7107e1675caf4` |
| `yetlet-browser-1.0.0-rc.6.crate` | 54106 | `579de8a31ad6e56798a246ffcc34425a12d9f7294a4006a3b75d428f1133fcb2` |

The local rehearsal archives contain Cargo VCS metadata. The Browser lock
records the Core checksum from its respective build. These account for the
archive member differences between the rehearsal and hosted builds. RustSec
reported zero known vulnerabilities and zero warnings in both hosted locks
against advisory database revision `5cbfe494a310f0527586e8caed26224659dc12c5`.

The locked local archive rehearsal on Ubuntu 26.04.1 LTS x86-64 with Rust
1.99.0 passed 19 ACME-enabled Core library tests and 11 TLS integration tests
with ACME, HTTP/2 and post-quantum TLS enabled together. The default Browser
DOM consumer passed a `wasm32-unknown-unknown` compile check against the local
RC.6 archive pair. Browser runtime coverage comes from the candidate's master
Chrome CI.

The Linux loopback Pebble run covered the opt-in HTTP-01 identity handoff to
an application-owned HTTPS listener with mixed manual and ACME SNI identities,
a cached restart, and a separate managed HTTP-01 issuance smoke test. The
relevant implementation files match the candidate byte for byte, and the Core
manifest and root lock match after normalizing the SDK version. This fixture
used a local CA and a source build. Signing, registry consumer verification,
and publication are recorded in the [RC.6 publication record](SDK-RC6-HOSTED-RECORD.md).
Production qualification remains open.

### SDK 1.0.0-rc.7 hosted qualification

The `v1.0.0-rc.7` tag resolves to candidate
`8a8e28582b85f50c0be9fe4c05dd0bcfd12fcec0`, whose tree matches the reviewed
head of [PR #158](https://github.com/bohewu/yetlet/pull/158). Rust CodeQL passed
on the PR. The candidate's master Rust CI passed native tests, samples, Rust
1.99 MSRV and Chrome runtime suites. Its master documentation build also passed.
[PR CodeQL](https://github.com/bohewu/yetlet/actions/runs/47529597322) ·
[Master Rust CI](https://github.com/bohewu/yetlet/actions/runs/47532062665) ·
[Master documentation build](https://github.com/bohewu/yetlet/actions/runs/47532062645)

The unsigned build verified Core and Browser in dependency order. The hashes
below match the checksum manifest and unsigned provenance subjects. The hosted
Browser lock records the hosted Core archive checksum. The independent original
readback verified the encrypted inventory and complete private manifest.
[Unsigned package build](https://github.com/bohewu/yetlet/actions/runs/47532840496/attempts/1) ·
[Original evidence verification](https://github.com/bohewu/yetlet/actions/runs/47533367550/attempts/1)

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.7.crate` | 376960 | `7d8f564bf4a0cad75b5a8f49fdc7fc49de97c279c1414a9b7f806e8c3cf91203` |
| `yetlet-browser-1.0.0-rc.7.crate` | 54308 | `5cc1569ab74000bd2aa99feb1c0261126104b81db0a54d6299483355fcbb4671` |

The rehearsal archives include Cargo VCS metadata, and the Browser lock in each
build records that build's Core checksum. All other archive members match.
RustSec reported zero vulnerabilities and zero advisory warnings in both hosted
locks, with no exclusions, at advisory database revision
`7720381ba9643c278c87f0a39c94c5e129d1522d`. The Browser audit could not look up
the unpublished Core candidate's yank status in the crates.io index.

The local rehearsal at `b61ac820be3eef8d53da8330da451d4868073910` used the same
tree on Ubuntu 26.04.1 LTS x86-64 with Rust 1.99.0. Nine Core SFC tests passed.
A local Core archive consumer compiled an SFC at build time and verified typed
slot order, escaped text and empty output in the HTML table. A local Browser
archive consumer compiled the DOM adapter with the packaged Core `View` for
`wasm32-unknown-unknown`. Browser runtime coverage comes from the candidate's
master Chrome CI. The [RC.7 release record](SDK-RC7-HOSTED-RECORD.md)
records the publication at workflow commit
`dbffab1ad0ea489a75ed9260296de3db886ab5d0` and the exact registry consumer
results. [Publication run 47535259523](https://github.com/bohewu/yetlet/actions/runs/47535259523)
produced result artifact `15938379750` with ZIP SHA-256
`54011791f1a4e94cb2cad88c28602eba292d43d33b2238dd8397ae7c74a82d61`.

### Approved 1.0 compatibility scope

Apply SemVer to the documented Rust APIs and behavior below for the `yetlet`
and `yetlet-browser` package pair. Retain Rust 1.99 as the minimum supported
version. The initial target is `x86_64-unknown-linux-gnu` for native
Core, View/HTML, Reactive and Web, and `wasm32-unknown-unknown` in Chrome on
Linux for portable Core, View/HTML, Reactive and Browser DOM. Other target and
browser support requires separate qualification. The approved scope follows the
current Core/View/Web sections of [Compatibility](COMPATIBILITY.md) and the
implementation checkpoints in [ADR 0014](adr/0014-layered-host-resource-lifecycle.md).

| Package and feature | Commitment |
|---|---|
| `yetlet` Core (`default = []`) | Built-in `HostGroup`, `Host` and `ResourceGroup` composition with caller-owned drive. Retain startup and observed readiness, rollback, stop/drain, completion and final release, including the retained owner's ability to resume cleanup after a cancelled borrowing drive. Core starts no runtime. |
| `yetlet/view` and `yetlet/html` | Shared `View`, `Element`, `Attribute`, typed tags and binding APIs. `html` enables `view` and adds escaped HTML serialization. View and HTML remain independent of HTTP and Browser. |
| `yetlet/web` | Native API-only HTTP and managed `App`/`WebHost` startup and shutdown. Retain `App::into_router()` and the documented Axum/Tower interoperability boundary. Axum, Tower and Tokio own their upstream APIs and runtime policies. `web` works independently of HTML. Adding `html` enables page and document rendering with usable server-rendered output when JavaScript or Wasm is unavailable. |
| `yetlet/reactive` | The Browser starter uses the optional `LocalGraph` API. Retain synchronous reducer/commit ordering, snapshots, weak handles and owned subscriptions for local updates. |
| `yetlet-browser/dom` (default) and `yetlet-browser/dom-keyed` | Retain shared View reexports, subtree mount and DOM admission/URL policies with `dom`, and keyed reconciliation, retained entry ownership and listener cleanup with `dom-keyed`. Both independently enable `yetlet/view`. Reordering uses `moveBefore()` where available and retains the `insertBefore()` fallback, which can interrupt focus or selection. |

Other opt-ins remain experimental under this scope. For `yetlet`, these are
`sfc`, `actions`, `actions-http`, `command-bridge`, `udp`, `native-winit`,
`renderer-wgpu`, `web-tls`, `web-http2`, `acme`, `request-id`, `session`, `auth`,
`auth-session`, `session-redis`, `session-redis-tls`, `config`, `secrets`,
`secret-provider`, `signing` and `rate-limit`. For `yetlet-browser`, they are
`actions`, `wgpu` and `wgpu-browser`.

| Area | Required acceptance evidence |
|---|---|
| Public contract | Compare the candidate manifests and documented API paths with the approved feature boundaries and minimum Rust version above. |
| Lifecycle and service | Verify readiness, rollback, draining and resource release for the documented Host paths. The [external Web Host consumer](../examples/external-consumers/web-hosts/README.md) covers shutdown with an active SSE stream and a task awaiting a TCP receipt. Use the [Production Starter controlled-arrival scenario](../examples/production-starter/deployment/performance/README.md) for bounded load and recovery evidence, with the workload, limits and observed errors recorded. |
| Clean consumers and upgrade | Build the `yetlet` archive first, then `yetlet-browser` against that exact Core archive and checksum. Build clean Native, Service and Browser consumers from the pair. Migrate an existing alpha.9 app, recording changed imports, features and lock entries. Check the published CLI with explicit `--sdk-version` and its default resolver against the candidate metadata. A higher non-yanked prerelease can become the default selection, so verify the chosen version and generated locks. |
| Browser and native targets | On a supported browser, verify the generated Wasm app, the no-JS SSR path, CSP and keyed reordering. Qualify native behavior on the platforms in the selected support scope. Reuse exact-source results where they cover the same contract and record unverified limits in the [qualification matrix](QUALIFICATION-MATRIX.md). |

Before selecting the candidate commit or packaging, run the
[release documentation gate](RELEASING.md#release-documentation-gate) and review
the package guides, capability map and upgrade instructions against the selected
scope. Use [the per-version publication procedure](RELEASE-PUBLICATION.md#each-version)
for exact-source CI, artifact verification and owner approval. Record the commit,
toolchain, archive digests and consumer outcomes together. Public registry
consumers and the Reader Edition update follow verified publication.

### SDK 1.0.0-rc.8 hosted qualification

The `v1.0.0-rc.8` tag resolves to candidate
`f4d0b878f6825c0ca04213041a3fe56e448da573`, whose tree matches the reviewed
head of [PR #163](https://github.com/bohewu/yetlet/pull/163). Candidate master
CI passed Rust 1.99 MSRV, native tests, samples, Chrome runtime suites,
documentation and Rust CodeQL.
[Master Rust CI](https://github.com/bohewu/yetlet/actions/runs/48993395639) ·
[Master documentation](https://github.com/bohewu/yetlet/actions/runs/48993395612) ·
[Master CodeQL](https://github.com/bohewu/yetlet/actions/runs/48993395680)

The unsigned build verified Core and Browser in dependency order. The archive
hashes match the checksum manifest and unsigned provenance. The Browser lock
records the hosted Core archive checksum. The independent original readback
verified the encrypted inventory and complete private manifest.
[Unsigned package build](https://github.com/bohewu/yetlet/actions/runs/48994274870/attempts/1) ·
[Original evidence verification](https://github.com/bohewu/yetlet/actions/runs/48996513973/attempts/1)

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.8.crate` | 382169 | `6d2ddbb3e2f96fe2adff241b1c27cb18a4743f847c34bcfb667939a924782110` |
| `yetlet-browser-1.0.0-rc.8.crate` | 54298 | `3bcea20146be66cd05029db2434a6091e089a92561403df519cd0753bdd53712` |

The local rehearsal at `2f864960aacbd368d9fd14a3a5e22a3f24234743` used the same
source tree on Linux x86-64 with Rust 1.99.0. Its archives include Cargo VCS
metadata. The lock in each Browser build references its corresponding Core
checksum. All other archive members match. Thirteen tests passed from the
unpacked Core archive with `web-tls-post-quantum,web-http2`, including per-name
negotiation, certificate rotation and SSE continuity. An external consumer
compiled the packaged Browser DOM adapter with the packaged Core `View` for
`wasm32-unknown-unknown`. Two source-level Web API compatibility tests passed.

RustSec reported zero vulnerabilities and warnings in both hosted package locks
at advisory database revision
`9af89d8dc6de67777f9d58b78106c8add835ea2b`. The repository config
excludes `RUSTSEC-2023-0071` for an example dependency. Neither packaged lock
contains `rsa`, so this exclusion does not change those results. The Browser
audit could not look up the unpublished Core candidate's yank status. Public
readback later confirmed both versions are non-yanked. The
[RC.8 publication record](SDK-RC8-HOSTED-RECORD.md) retains the signed
publication and the Native and Browser CLI consumer results.

### SDK 1.0.0-rc.9 hosted qualification

The `v1.0.0-rc.9` tag resolves to candidate
`a78d641843e77fd0256fc7dc88d3f30b86ce93c7`, tree
`927b0a49ed89b018393ce30bff89da109bbd2e77`, matching the independently
reviewed head of [PR #174](https://github.com/bohewu/yetlet/pull/174).
The additive Experimental `management` feature provides checked v1 provider
responses with an optional Serde dependency. Existing Core and Browser defaults
and public APIs retain their prior behavior. Application authorization,
transport, sampling and lifecycle remain application-owned.

Candidate master CI passed Rust 1.99 MSRV, native tests, samples, Chrome
runtime suites, documentation and Rust CodeQL.
[Master Rust CI](https://github.com/bohewu/yetlet/actions/runs/51271926671) ·
[Master documentation](https://github.com/bohewu/yetlet/actions/runs/51271926469) ·
[Master CodeQL](https://github.com/bohewu/yetlet/actions/runs/51271926507).
The PR's Rust CodeQL job succeeded. Its aggregate code-scanning summary was
neutral because three non-Rust configurations from the base were absent.

The unsigned build verified the two SDK packages in dependency order. The
byte digests match the unsigned provenance and checksum manifest. The
independent original evidence verifier confirmed decryption, inventory and
the complete original private manifest.
[Unsigned package build](https://github.com/bohewu/yetlet/actions/runs/51275044980/attempts/1) ·
[Original evidence verification](https://github.com/bohewu/yetlet/actions/runs/51275953524/attempts/1).

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.9.crate` | 397510 | `ca1ea0b700364de3fd8648ad1a657d533efbdca1716da6a1b2448d0c75222b18` |
| `yetlet-browser-1.0.0-rc.9.crate` | 54299 | `f49f8a6675553f60fffa4fbaa7c6e09b4cb5e7b9e2102bd4093e53e8a532f6ba` |

The pre-commit local rehearsal used the same reviewed package inputs on
Ubuntu x86-64 with Rust 1.99.0. Its archives differ from the hosted archives
only in Cargo VCS metadata and the Browser lock's corresponding Core checksum.
Nine unpacked Core `management` tests passed, and an external consumer
compiled the packaged Browser DOM adapter with Core View for
`wasm32-unknown-unknown`. Earlier checked-source integration trials demonstrated
two independent providers, mixed versions and rollback with an unchanged
consumer. The final namespace validation correction received focused tests
and independent re-review; the previous provider trials covered unchanged
baseline capabilities. The nineteen source lock updates preserve registry
versions, checksums and dependency edges.

Both hosted package locks reported zero RustSec vulnerabilities and warnings
using advisory database revision `e333f6553aec20a43f15246f83b2054bc0b64ca2`.
The existing example-dependency exclusion does not cover any packaged `rsa`
dependency. The candidate Core yank status was checked after registry publication. The
[RC.9 publication record](SDK-RC9-HOSTED-RECORD.md) records signing, independent
verification, publication, non-yanked registry packages and consumers. The
accepted support scope remains Experimental.

### SDK 1.0.0-rc.10 hosted qualification

Tag `v1.0.0-rc.10` resolves to
`d2b6103a2c5284e96f6da633981e8052227040fc`, tree
`35ea4d569f993e06eab491bc56bd59f9ee823c13`. The tree matches the
independently reviewed head of [PR #177](https://github.com/bohewu/yetlet/pull/177).
The package pair includes opt-in native OIDC and OAuth 2.0 integrations,
Management v1 decoding and bounded HTTPS reads, structured audit and portable
configuration revision values, and native logging, metrics, health and trace
propagation. The Core and Browser default selections and the approved 1.0
compatibility scope retain their existing behavior. The OTLP exporter belongs
to the Observability Sample.

[Candidate master Rust CI](https://github.com/bohewu/yetlet/actions/runs/51513996171)
passed Rust 1.99 MSRV, native and Chrome suites. [Master documentation CI](https://github.com/bohewu/yetlet/actions/runs/51513996136)
passed. [Rust CodeQL on the matching PR tree](https://github.com/bohewu/yetlet/actions/runs/51510502961/job/159190582537)
passed. Both auth feature profiles, six packaged examples, 205 combined
feature tests, nine provider tests, public Web API checks, and clean local
native and Wasm consumers passed in the pre-commit archive rehearsal. The
hosted archives match the rehearsal source files. Cargo VCS metadata and
the Browser lock's corresponding Core archive checksum account for the
archive differences.

The [unsigned build](https://github.com/bohewu/yetlet/actions/runs/51515181683/attempts/1)
verified Core before Browser. The independent [original evidence verifier](https://github.com/bohewu/yetlet/actions/runs/51515699714/attempts/1)
passed decryption, inventory and complete private-manifest verification.

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.10.crate` | 604388 | `7160a86f22b67d68df9302d6e8f672188f87d84d7328e127e32fa6460e24a358` |
| `yetlet-browser-1.0.0-rc.10.crate` | 54301 | `30918095c273090a5e3e922d611935f8dda1058d8f6f051d20c32bb9deb0cad7` |

Unfiltered audits of the hosted locks used cargo-audit 0.23.0 and advisory
database revision `e333f6553aec20a43f15246f83b2054bc0b64ca2`. The Core lock
reported `RUSTSEC-2023-0071` for `rsa` 0.9.10 and a maintenance warning
`RUSTSEC-2026-0543` for `chrono` 0.4.45. The Browser lock reported neither
vulnerabilities nor warnings. The archive audit ran before the candidate Core
version was indexed. The [publication readback](SDK-RC10-HOSTED-RECORD.md)
verified both versions as non-yanked and both downloads as byte-identical to the signed archives.
The committed [workspace audit policy](CI-SECURITY-REVIEW.md#dependency-audits-in-current-ci)
covers the scoped RSA public-key verification path. Downstream audits and
production deployment decisions remain application-owned.

### SDK 1.0.0-rc.11 hosted qualification

Tag `v1.0.0-rc.11` resolves to
`d63f12ba5bae258c09ad5793451425302359d02e`, tree
`3c00d6956ef5fef1f5cafc4b3811687014e64876`. It matches the reviewed head
of [PR #180](https://github.com/bohewu/yetlet/pull/180), including a test-only
local-pinning correction for hosted Clippy. The package pair adds opt-in
Management v1 operation and Managed Node checks, resilience, and background jobs
with SQLite, PostgreSQL, a worker runner and daily schedules. At qualification, the published Reader still selected rc.10.

[Master Rust CI](https://github.com/bohewu/yetlet/actions/runs/52064241787)
passed Rust 1.99 MSRV, native and Chrome suites, and
[master documentation CI](https://github.com/bohewu/yetlet/actions/runs/52064241778)
passed. The matching PR's [Rust CodeQL analysis](https://github.com/bohewu/yetlet/actions/runs/52061798502/job/160976427490)
completed. [Alert 29](https://github.com/bohewu/yetlet/security/code-scanning/29)
was independently assessed as a false positive: its reported dataflow carries
the validated schema identifier into a status query. The protected DSN is used
for the PostgreSQL connection. The job store does not encrypt application payloads.

The [unsigned hosted build](https://github.com/bohewu/yetlet/actions/runs/52065309696/attempts/1)
verified Core before Browser. The [original evidence readback](https://github.com/bohewu/yetlet/actions/runs/52065798804/attempts/1)
verified decryption, inventory and the complete private manifest. Tracked
package contents match the candidate source. Clean path consumers of the two
downloaded archives passed a native Jobs and Daily smoke test and a frozen Wasm
check using Rust 1.99. Focused candidate-source tests also passed with SQLite and
PostgreSQL 17.12, including same-ID process replay.

| Unsigned package | Bytes | SHA-256 |
| --- | ---: | --- |
| `yetlet-1.0.0-rc.11.crate` | 660774 | `381cfd89696cf1b0e32c66e7a7bf5da5e0cca61c1c7bf3bd4279233d74a4451a` |
| `yetlet-browser-1.0.0-rc.11.crate` | 54301 | `63992409647635142475b2498359f660afab0808210d38dce45e9b5b741092e5` |

Unfiltered archive audits used cargo-audit 0.23.0 and advisory database revision
`3efcfee55d810116c8a14adfd04077b56cf006b0`. Core reported
`RUSTSEC-2023-0071` for `rsa` 0.9.10 and the `RUSTSEC-2026-0543`
maintenance warning for `chrono` 0.4.45. Browser reported no vulnerabilities
or warnings. The unpublished Core version had no registry yank status to read.
The existing [workspace OIDC verification scope](CI-SECURITY-REVIEW.md#dependency-audits-in-current-ci)
and application-owned downstream audit decisions still apply.

### SDK 1.0.0-rc.12 candidate qualification

Tag `v1.0.0-rc.12` selects `9c9bf2f034256016ec7ad4ba8e9f232ad0bbbcff`, whose tree matches the independently
reviewed [preparation PR #184](https://github.com/bohewu/yetlet/pull/184).
The opt-in Jobs Dashboard and persistent retry features are part of the
two-package SDK candidate. At qualification, the published Reader Edition still selected rc.11.

[Master Rust CI](https://github.com/bohewu/yetlet/actions/runs/52096839849) and
[documentation CI](https://github.com/bohewu/yetlet/actions/runs/52096839836) passed for the candidate.
The [unsigned hosted build](https://github.com/bohewu/yetlet/actions/runs/52097733798/attempts/1) verified
`yetlet` before `yetlet-browser`. The
[protected readback](https://github.com/bohewu/yetlet/actions/runs/52098208237/attempts/1)
verified the original ciphertext, inventory and complete private manifest.

| Hosted package | Bytes | SHA-256 |
|---|---:|---|
| `yetlet-1.0.0-rc.12.crate` | 692619 | `24fcc86bc4f606ce503651c38ba611fdae436dc8996dfb484cbc4a1505f9145e` |
| `yetlet-browser-1.0.0-rc.12.crate` | 54312 | `12995abec437ad830aabfef4184baec0925dc67d983636fe42429d43263ef203` |

Clean consumers built the hosted archives on Rust 1.99 for native SQLite
and Browser Wasm. The localhost Dashboard exercised both SQLite store formats
with 72 HTTP reads. Anonymous, unprivileged and cross-tenant scope requests
returned 54 responses with HTTP 403. Two IDs outside the authorized store
returned HTTP 404. There were 16 successful reads inside the selected scope.
The test used synthetic host authentication. Application deployment identity
and PostgreSQL TLS remain separate qualification scopes.

The unfiltered Core archive scan reported the same `rsa` advisory
(`RUSTSEC-2023-0071`) and `chrono` maintenance warning
(`RUSTSEC-2026-0543`) as rc.11. The Browser archive reported no advisories or
warnings. The source PR's CodeQL Rust workflow passed on the matching tree.
The [accepted publication record](SDK-RC12-HOSTED-RECORD.md#owner-approved-publication-and-registry-consumer--2026-12-27) covers signing, independent verification and delivery.

### SDK 1.0.0-rc.13 candidate qualification

Tag `v1.0.0-rc.13` selects `ba70cb17f1378ec2aa6ae6a21192eae637e42d92`. Its tree matches the independently
reviewed [preparation PR #190](https://github.com/bohewu/yetlet/pull/190), which
passed [Rust CodeQL](https://github.com/bohewu/yetlet/actions/runs/52455520981).
[Master Rust CI](https://github.com/bohewu/yetlet/actions/runs/52458284511) and
[documentation CI](https://github.com/bohewu/yetlet/actions/runs/52458284513)
passed. The published Reader Edition still selects rc.12.

The [unsigned hosted build](https://github.com/bohewu/yetlet/actions/runs/52459272971/attempts/1)
verified `yetlet` before `yetlet-browser`. The
[protected readback](https://github.com/bohewu/yetlet/actions/runs/52459802712/attempts/1)
verified the original ciphertext, inventory and complete private manifest.
Archive source files match the selected commit, and the Browser archive lock
binds the exact Core archive checksum.

| Hosted package | Bytes | SHA-256 |
|---|---:|---|
| `yetlet-1.0.0-rc.13.crate` | 702795 | `60d6b202ec725ab9c4d42b3c9680ad77ef2c5d422a45d01822be8412b6642cfe` |
| `yetlet-browser-1.0.0-rc.13.crate` | 54310 | `cef066b71acd517989b2bd1db9ee80b7aca2f43992d619b3bcef70133302a4a9` |

On Linux x86-64 with Rust 1.99, clean projects built the hosted archives for
native REST and Browser Wasm. The native consumer passed eight REST tests,
and its dependency tree resolved `openidconnect 4.1.1` and `rsa 0.10.0`.
Chrome 159 and a disposable Keycloak 26.8.4 realm verified anonymous docs
denial, OIDC sign-in, the Swagger Authorize dialog and CSP. Normal browser
execution showed zero CSP violations, and an inline script probe was blocked.
A separate live S256 exchange used the same public client, callback and
scopes. The API accepted authorized reads and writes, denied missing scopes,
and rejected an invalid request and a request without a bearer token.

Unfiltered scans of both archive locks reported zero vulnerabilities. The
Core archive reported the existing `chrono` maintenance warning
(`RUSTSEC-2026-0543`). The Browser archive reported zero warnings.

## CLI 0.4.4 hosted qualification

Tag `yetlet-cli-v0.4.4` resolves to `9a6e181330189e4f8a74ec8df646bd1871603cb4`.
Its tree matches the reviewed head of [PR #171](https://github.com/bohewu/yetlet/pull/171),
which passed CodeQL, the Rust baseline and documentation CI. Candidate master
passed [Rust 1.99, native and Chrome CI](https://github.com/bohewu/yetlet/actions/runs/51031474166)
and the [documentation workflow](https://github.com/bohewu/yetlet/actions/runs/51031473995).

The [hosted unsigned build](https://github.com/bohewu/yetlet/actions/runs/51033144304/attempts/1)
produced `yetlet-cli-0.4.4.crate` (555781 bytes), SHA-256
`8e6a9ae1b186e3474a76cac7c93f310d4dcd327e978b8a653829162566a09424`.
A normal local package verification at the exact clean tagged source produced
the same archive member payloads, with the additional local Cargo VCS metadata.
The earlier dirty rehearsal also contained a local Python bytecode file, which
is absent from the clean local and hosted archives. Both original local records
are retained. The [original custody verifier](https://github.com/bohewu/yetlet/actions/runs/51034056966/attempts/1)
verified decryption, the inventory and the complete original private manifest.

This patch preserves SDK `1.0.0-rc.8` as the CLI build dependency and retains
`sdk-latest-v2` for generated applications. The packaged Plain and Tailwind
manifests and lockfiles pin Vite 8.3.7 to address GHSA-p4f5-76q4-ffq7. Their
bytes match the [reviewed security change](https://github.com/bohewu/yetlet/pull/170),
including the actual Linux Chrome HMR, CSP, WebSocket and shutdown evidence.
The candidate CLI version/help and affected local CLI and release-tool tests
passed. The hosted CLI lock matches the reviewed lock and passed RustSec audit
without vulnerabilities or warnings (advisory database
`e333f6553aec20a43f15246f83b2054bc0b64ca2`). This patch changes no native
Windows-specific implementation or process supervision. The new candidate's
local archive build and executable evidence is Linux x86-64; the previous
Windows source qualification retains its original scope. Distribution and
Reader Edition continue to follow the separate accepted publication record.

## CLI 0.4.3 hosted qualification

Tag `yetlet-cli-v0.4.3` resolves to `de456136f72b3c5ab193a23ce16b638c4af4db01`.
Its source tree matches the reviewed head of [PR #166](https://github.com/bohewu/yetlet/pull/166).
The PR passed CodeQL, and the candidate master commit passed
[Rust 1.99, native and Chrome CI](https://github.com/bohewu/yetlet/actions/runs/49007376512)
and the [documentation build](https://github.com/bohewu/yetlet/actions/runs/49007376525).

The [hosted unsigned build](https://github.com/bohewu/yetlet/actions/runs/49008212737/attempts/1)
produced `yetlet-cli-0.4.3.crate` (553710 bytes), with SHA-256
`a72e6de6f194c10d020106c891769aae2d0325acf2ed6010ea6608f9f09140c4`.
All archived files match the locally tested archive from `4f8f3743edf5fc293992cd42eef954118da273b9`;
the local archive additionally includes Cargo VCS metadata.
The [original custody verifier](https://github.com/bohewu/yetlet/actions/runs/49008639283/attempts/1)
verified decryption, the complete inventory and the private manifest for the build.

The CLI compiles against the published Core SDK `1.0.0-rc.8`. Application
creation still selects an independent SDK through `sdk-latest-v2` and writes
exact pins, a lock and a resolution receipt. The alpha.8 source snapshot
and resolver policy retain their recorded hashes.

On Linux x86-64 with Rust 1.99.0, CLI installation from the rehearsal archive
passed six project selections against the public rc.8 registry, including
Native Style and Browser Style runtime checks. A separate fresh resolver
cache verified Native Style, Settings and Vite with non-yanked Serde. A
plain Service project generated Docker, Compose and Kubernetes configuration
without changing its lockfile. The [Windows x64 MSVC qualification](https://github.com/bohewu/yetlet/actions/runs/49004834482/job/150729856482)
ran the CLI Style unit and scaffold tests at the reviewed PR head.
It covers Windows source qualification. The installed archive runtime
checks were on Linux.

The exact hosted lock had zero RustSec vulnerabilities and warnings
with advisory database commit `9af89d8dc6de67777f9d58b78106c8add835ea2b`.
The repository configuration excludes `RUSTSEC-2023-0071` for an example
dependency. The CLI lock contains no `rsa`. The historical alpha.8
generator fixture's fresh lock still fails on yanked Serde 1.0.229 at
both the baseline and candidate. The tested rc.8 registry generator uses
the application's fresh accepted lock.

## M28 release preparation — 2026-11-22

At the 2026-11-22 checkpoint, the local SDK `0.9.0-alpha.9` and CLI `0.4.2`
had passed scoped archive checks. The rollout planned CLI first, then SDK
Core and Browser. The accepted records above document the subsequent
publication and registry verification.
[Release handoff and notes](ALPHA9-RELEASE-PREPARATION.md).

For a new release, use [RELEASING.md](RELEASING.md), including its current
version-binding/tooling gaps. This page retains historical readiness decisions,
not a runnable release sequence. The dated Pending/FAIL/unpublished states below
remain true for their original checkpoints; they do not describe current
distribution or transfer qualification to another source.

**CLI 0.3.1 release (YT-250):** The
[preparation record](CLI-031-RELEASE-PREPARATION.md) tracks the Owner-corrected
`sdk-latest-v2` default and retained exact pins/locks/provenance.

Independent semantic/source-freeze review and local consumers passed for the
original candidate. Windows Browser Style shutdown has since been corrected and
verified on the same MSVC runner. The replacement completed fresh hosted build,
custody, frozen preparation, signing and independent verification under the
approved unpublished-candidate tag transition.
The [hosted record](CLI-031-HOSTED-RECORD.md) retains both candidates and the
Owner-approved publication of the replacement. Anonymous GitHub and crates.io
readback confirmed the same archive, and the installed consumer passed Native
and Browser Style runtime checks.

### Historical source-only package inventory versus current publication

The 2026-10-26 YT-199 documentation-only review compared the fixed nine-library
`0.1.0` candidate with seven additional source-only opt-in workspaces. All sixteen
were unpublished then, YT-020 was Blocked and YT-096 trust gates incomplete.
Exact local Git `42d8856b9acf5ddddab9a4b998b5bdd4c5e59210` retains that dated
comparison, with remote reachability unverified. It selected no archives,
registry consumer or new candidate. Current publication is the two-package
SDK rc.12 / independent CLI 0.4.4 above. Optional app-owned Auth/Session/cache/
renderer source proof and earlier signing cannot qualify another checkout,
browser/platform or production deployment.
[Compatibility](COMPATIBILITY.md) and [release SOP](RELEASING.md).

## Historical release and hosted source checkpoints

These are dated results, not the current published pair above or renewed
execution authority. The eighteen original Z11 Markdown records and heading/blob
identities are locally recoverable at Git
`c440c4542c888671750738a5908a667d2124db15`; their GitHub SHA reachability is
unverified. Original logs, signatures and receipts remain in their recorded
ignored/external stores, whose continued byte availability is not guaranteed by
Git. Current operating rules belong to [RELEASING](RELEASING.md),
[publication](RELEASE-PUBLICATION.md) and the retained normative trust contracts.

| Date / immutable scope | Actual result and surviving limit |
|---|---|
| 2026-10-20, nine unpublished experimental 0.1.0 packages, C `ce56e0814e5423782440acd2c959ca777d572cd4`, Rust1.99.0 | Nine normally verified archives and four directory-source consumer tests PASS; this was a local prepublication simulation, not registry ownership/download proof. Native/wasm/browser/inventory results are separated in the [qualification matrix](QUALIFICATION-MATRIX.md#historical-nine-package-candidate-platform-and-builder-evidence) |
| Same C, final security/release review | **FAIL / release-ready NO** despite accepted bounded technical/security evidence and no new material defect found in the inspected delta. Five conditions were unmet: formal integrity/trust, support/inventory disposition, actual registry proof, public activation/reporting and concrete final maintainer approval. After report commit `2118495`, owner acceptance resolved only support/inventory disposition; four conditions remained open. Chrome exact-candidate binding and complete compiled/system inventory stayed Not verified; later releases do not retrospectively pass this candidate |
| 2026-10-27, sixteen unpublished 0.1.0 packages | At `a2d6474a72d5a4f6a56c19195a348c1d648b32ae`, ten changed-Tokio-lock normal package checks plus six exact compilation reuses, one consumer, eight rustdoc commands/22 entries and fourteen affected inventory cells PASS. Twenty-eight inventories were retained. Initial checkpoint and GNU-delta reviews both PASS but explicitly `item_can_be_done:false`; MSVC/current-source CI/rebuild and two package-guide corrections were still open |
| 2026-10-27, successor C `118f3d0f496b487ef20fe243f4e73179f9eadc43` | CI40473956480 PASS on synthetic merge `d53a0f6830e3c31ed8a00a9278dd8577f9e859b6` with complete tree equal C; hosted40475829522/1 and matching local Git-archive recipe each pass33 phases, all16 archives byte-identical. Two affected MSVC consumers and46 reader manuscripts reconcile. Independent PASS closes YT-205 technical/reader scope; D1–D6 remained Pending at that checkpoint, with no signing/publication approval |
| 2026-10-28, historical unsigned `v0.1.0`, C `3eacfe31f5e3281411d3bc4653a6baccab668b30` | Build40628943583/1, protected verifier40631789238/1 and local correspondence PASS. Actual owner-approved readback reports complete preparation/full manifest; owner-host custody51 files/129,846,094 bytes recorded12:25:12 UTC+08. Seven-day artifacts expiring11-04 were transport only; no offsite/indefinite availability, signing or registry claim |
| 2026-10-28, alpha.1 C `bf3363801132f4481263ceb411d9bba3349df86d` | PR14 tree equality/source selection and master CI40654332287/1 PASS after retained format failure40651836854. Build40669449040/1 PASS initially left readback Pending/Not verified. Separately authorized verifier40688772221/1 and owner approval later PASS full manifest; distinct custody57 files/130,178,085 bytes, index `426c4d0252a92cb5a39a658c7d3d95734d802dcbb431554b7954b64c41b62405`. Original0.1.0 custody is unchanged |
| 2026-10-29, alpha.1 signer failures then distinct accepted S | Prepare40717870186/1 at S87d24e9 failed read-only preflight, protected work skipped; prepare40789535074/1 at S0e8fb60 failed Draft metadata HTTP403. At Se2d4a9f,40795794183/1 froze/uploaded data but final Go-cache cleanup failed: overall **FAIL**, ineligible for signing. Local handoff/diagnostic/cleanup fixes did not convert those runs to PASS |
| 2026-10-29, alpha.1 S `d65e3180ad3076659f03c069fc71cd0e7e3f0518` | New authorized prepare40806988578/1 and sign40811275645/1 PASS. Independent public/private verification binds16 subjects/all117 entries; single-use local custody exception and final Reviewer PASS0 activate exact-output owner acceptance. D6 Complete/YT-096 Done at accepted source-package signing/integrity scope. Separate owner approval then publishes alpha.1 GitHub Experimental pre-release with20 public files, not Latest, anonymous readback PASS; no registry upload at that checkpoint |

The original direct planned-input tag Guard screen failed with13 historical
findings across two commits/six files (23 commits/1,760 scan operations).
It was not native-hook execution. Design Reviewer P2 FAIL then focused PASS
corrected that distinction. Later authorized Guard0.44 native one-use tag Push
passed with zero outgoing commits; findings remained accepted-existing debt.
An after-Push stdout/stderr wrapper failure was corrected by observing the same
successful Push, without repush/rearm. Guard0.45 used-binding retirement was
metadata-only and preserved the exact archived used record, not a new grant.
These dated results do not authorize Guard installation, remote access or work
in another repository. Preserve [current source/tag and freeze rules](RELEASING.md#release-identities-and-freeze-order).

Detailed original alpha failure/custody identities remain in the retained
[signer contract](RELEASE-SUPPLY-CHAIN.md#two-payloads-complete-assembly-and-independent-verification); the original
[alpha checkpoint](https://github.com/bohewu/yetlet/blob/c440c4542c888671750738a5908a667d2124db15/docs/YT-096-ALPHA-HOSTED-PLAN.md#actual-alpha-protected-verifier-and-retention--pass)
is locally verified history, with remote reachability unverified. Failure
stores include `target/yt096-alpha-hosted-*20261028/`,
`target/yt209-delivery-20261029/` and the recorded repository-external custody
indexes; no raw store is moved or claimed newly verified by consolidation.

## Historical readiness checkpoints

The dated progression below preserves unresolved and accepted states separately.
Exact source/test/platform evidence belongs to the linked canonical guides.
The [alpha.1 frozen inputs and signatures](#alpha1-frozen-inputs-signatures-and-acceptance--2026-10-29)
record the later D6 acceptance. Current publication remains the pair above.

| Checkpoint | State and remaining source-bound gates |
|---|---|
| 2026-10-28, alpha.1 selection | Owner selected 59-path5d7b91842f8188d45e5af22367245aebec7ca7d1/tree6adff26fc4fec65e9aa8f40d7172ff266b7e500d for sixteen alpha.1 packages. Fixed-binding patch, consumed Guard disposition, execution S/tag/payload hashes and separate authorization were still pending. Earlier C3eacfe3/v0.1.0 custody stayed distinct; D6 Pending/YT-096 In progress/YT-020 Blocked. [Original version preflight](https://github.com/bohewu/yetlet/blob/849c5894f73d9732db9c2ccaa765385dc9d8a819/docs/YT-096-ALPHA-VERSION-PREFLIGHT.md) |
| 2026-10-27, YT-205 a2d6474 | Guarded28-path local commit selected sixteen0.1.0 libraries,10 new changed-lock package checks/six compilation reuses, external integration consumer, eight rustdoc commands and14 inventory cells.28 inventories and prior proof retained. Current-source CI/rebuild, affected MSVC evidence and C-versus-draft guidance stayed open. [Historical consolidation](RELEASE-SUPPLY-CHAIN.md#historical-candidate-inventory-and-technical-consolidation) |
| 2026-10-27, YT-205118f3d0 | Guarded10-path source/tree equality selected new C118f3d0f496b487ef20fe243f4e73179f9eadc43. Exact-source CI, explicit sixteen-cohort hosted/local comparison, affected14-package MSVC and final review were ordered gates. Their later PASS closed only technical/reader scope, preserving earlier item_can_be_done:false and D1–D6 Pending. [Actual CI/rebuild/acceptance](#historical-release-and-hosted-source-checkpoints) |
| 2026-10-26, YT-202 | Four source-bound GNU default graphs/two Ubuntu24/OpenSSL3.5.9 consumers passed. Windows lacked toolchain/VC Tools/SDK then; YT-202 Blocked, independent review accepted GNU/documentation only. Local8fd8751/same-tree74f53fe were stopped by both full-history Push Guard routes. [Native source/transfer/failure history](QUALIFICATION-MATRIX.md#historical-sixteen-package-qualification-and-wasm-proof) |
| 2026-10-26, YT-201 | Publication metadata/versioned dependencies/license/guides, sixteen normal packages and two isolated native consumers passed local preflight/review on Ubuntu26.04.1. Hash-bound uncommitted inputs selected no C or registry activation; ce56e08/YT-096/D1–D6/YT-020 gates remained. [Sixteen-package proof](QUALIFICATION-MATRIX.md#historical-sixteen-package-qualification-and-wasm-proof) |
| 2026-10-26, YT-199/200 | Source64a6d1c versus unchanged nine-packagece56e08 and sixteen-library co-release planning had independent PASS only at documentation scope. YT-201–205 were registered Todo, with version/source/qualification/signing/public activation unselected. [Original199 comparison](https://github.com/bohewu/yetlet/blob/42d8856b9acf5ddddab9a4b998b5bdd4c5e59210/docs/YT-199-CURRENT-DELIVERY-READINESS.md), [original200 plan](https://github.com/bohewu/yetlet/blob/849c5894f73d9732db9c2ccaa765385dc9d8a819/docs/YT-200-SIXTEEN-PACKAGE-RELEASE-PLAN.md) |

Intermediate selection, no-execution/source-freeze and independent-review
boundaries remain at the locally verified
[original readiness checkpoint heading](https://github.com/bohewu/yetlet/blob/8d6fad7e95ee25849872b974f922d10c71b70a95/docs/RELEASE-READINESS.md#historical-readiness-checkpoints).
Remote reachability and raw ignored/external evidence availability are unverified.

**Date:** 2026-10-10
**Decision:** **M0–M9 are demonstrable and independently reviewed at prototype scope; public package publication and production deployment remain blocked.**

**Private preparation update (2026-10-11):** The maintainer selected experimental `0.1.0` and the original nine library candidates. [YT-020 preparation](QUALIFICATION-MATRIX.md#private-nine-package-preparation-and-verifier-fixtures--2026-10-11-and-12) records the prepared compatibility/maintenance scope, package metadata, actual local preflight and remaining activation gates. YT-020 remains Blocked; this is not publication approval or a visibility change.

**Integrity update (2026-10-12):** The maintainer selected Rust 1.99 before any publication. [Private integrity preparation](QUALIFICATION-MATRIX.md#private-nine-package-preparation-and-verifier-fixtures--2026-10-11-and-12) records two-host source-package rebuilding, inventories, unsigned provenance and public-fixture signature verification. This is still preparation under shared maintainer/agent control, not trusted release activation. No commit, push, tag, signing request, publication or visibility change is authorized for this follow-up.

**Explicit trust/registry decision (2026-10-12):** [Private trust policy](RELEASE-SUPPLY-CHAIN.md#private-maintainer-key-preparation-policy-and-historical-signatures) selects Cosign public-key preparation and future crates.io distribution. Key custody/fingerprint and actual signing/registry verification remain pending. Public-key preparation cannot satisfy or weaken the formal OIDC, certificate/chain, transparency/inclusion and authenticated-source/builder gates. This follow-up authorizes documentation and independent review only; YT-020 remains Blocked.

**Later authorized execution (2026-10-12):** [Private signing evidence](RELEASE-SUPPLY-CHAIN.md#private-maintainer-key-preparation-policy-and-historical-signatures) now records key/fingerprint enrollment, three preparation signatures and separate verification of 37 artifacts and six negative cases. Formal log-required verification correctly rejects this bundle. Earlier pending-key/signing statements describe their policy checkpoints; formal release guarantees and registry activation remain open. The policy was locally committed; subsequent execution documentation remains unstaged and no push/publication/visibility change occurred.

This document separates bounded repository evidence from a support or security commitment. See [M9 final evidence](API-CONTRACTS.md#original-inventory-acceptance-and-review-limits), [API contract classification](API-CONTRACTS.md) and the [post-M9 CI/security review](CI-SECURITY-REVIEW.md).

## Current candidate selection and local preflights (2026-10-20)

The owner selected C `ce56e0814e5423782440acd2c959ca777d572cd4`, nine experimental
`0.1.0` libraries and Rust1.99/1.99.0. Local Ubuntu26.04.1 normal archive and
four-test directory-source consumer checks passed. Twenty-three scoped SBOMs
with dev-feature over-inclusion,23 license/source checks, nine fresh-database
RustSec scans and the36-entry unsigned bundle retained their original inputs.
[Candidate inventory and technical consolidation](RELEASE-SUPPLY-CHAIN.md#historical-candidate-inventory-and-technical-consolidation).

Distinct platform lanes later passed 83 native tests/four doctests in
Ubuntu24.04.5 userspace on a shared kernel, five packaged wasm builds, the
source-reconciled Linux Firefox workflow and resumed Windows MSVC standalone
packages. Initial Windows cache failures remained. Windows/Linux source
archives matched, with shared controller/staged-dependency trust limits.
Azure SSH attempts failed before transfer; the separately authorized private
Blob/Run Command lane passed native/wasm/empty-cache rebuild and removed all
resources. GitHub39418279958 then rebuilt nine byte-identical archives from
63 source/lock/epoch/tool bindings. Source-package equality did not establish
compiled-binary/system inventory or authenticated builder trust.
[Exact environments, failed lanes and builder evidence](QUALIFICATION-MATRIX.md#historical-nine-package-candidate-platform-and-builder-evidence).

Reconciliation retained 133 browser inputs/eight assets, known dev-only and
non-Cargo inventory omissions, and exact-candidate Chrome **Not verified**.
Final independent review was **FAIL / release-ready NO**, with no new material
source defect found in the inspected delta. Five unmet gates were formal trust,
support/inventory disposition, registry proof, public activation/reporting and
concrete maintainer release approval. Owner acceptance after report2118495
resolved only support/inventory disposition. Missing Chrome/complete compiled
inventory stayed Not verified, and four gates remained open. Update0bd7596
recorded that decision. The later GitHub OIDC/Sigstore proposal was research,
with future source/disclosure/workflow approval still pending. YT-096 stayed
In progress and YT-020 Blocked at this date. The later alpha.1 acceptance and
current publications have distinct identities above.
[Original final verdict](#historical-release-and-hosted-source-checkpoints) ·
[Historical trust proposal](https://github.com/bohewu/yetlet/blob/66de5b5794ee9587dfbfe5e5c629c572e1af7b8a/docs/YT-096-FORMAL-TRUST-PROPOSAL.md#historical-nine-package-proposal--2026-10-20).

## Current documentation and package boundary (2026-10-12)

YT-068 completes the developer entry, exactly nine package guides, evidence-preserving navigation and [T08 Private preparation reconciliation](RELEASE-SUPPLY-CHAIN.md#current-preparation-source-boundary-2026-10-12) at bounded documentation scope. The five research items YT-029/YT-021/YT-024/YT-022/YT-023 are Done with their linked [actual evidence and decisions](README.md#completed-research-prototypes), without supported-core promotion. T07's nine package-list checks passed; they establish README inclusion only. The independent delivery gate/result is recorded separately in the run; documentation-stage checks do not attest that gate.

Signed source `8e557e760407a3d4b3f5a8b8f833748946be1387`, policy HEAD `abb2cce1253afe1d87a97e0a50f3f47efffe7280` and the current HEAD-plus-dirty preparation checkout are distinct. The historical three signatures and 37-artifact set remain valid historical Private evidence; they do not attest new candidate READMEs, root manifest/lock changes or research. Historical compiler/browser/CSP/CI and audit results below retain their original identities; they are not fresh qualification or an audit of the current research dependency graph. New-source package preflight, rebuild/provenance, selected SBOM/license evidence and signing verification require a separately approved immutable candidate and execution authority. No such rebuild/signing or broad qualification is run for this documentation phase. YT-020 remains Blocked and a later local commit alone does not activate release.

## M11 planning boundary (2026-10-12)

[M11](ARCHITECTURE.md#m11-product-and-renderer-decisions) separately proposes product-readiness and an official opt-in Experimental `yetlet-wgpu` line. This documentation filing does not implement a product/renderer, expand the original nine release candidates, change YT-020 or qualify an operating environment. Current source inspection starts from clean `c7ecc49eeb667e145cfb7e764c10b72ba104bbee`; historical dirty/signing/CI statements retain their original checkpoints. Lack of public publication does not itself prevent an explicitly approved immutable-source private deployment, and publication/signatures do not establish runtime correctness. [Product research](ARCHITECTURE.md#m11-product-and-renderer-decisions) defines the finite application evidence and owner responsibilities required before such a scoped claim.

## Implemented behavior and retained validation

- Twelve runnable samples cover native SSR, typed APIs, opt-in Session/CSRF, middleware, files, direct SQLite, SSE, multiple browser islands, synthetic authorization and modular composition.
- Handler-first `App`, `RequestContext`, Tower interoperability and renderer-neutral core values are classified as Stable Candidates, not stable APIs.
- Complete M9 evidence retained 190 Rust tests, five doctests, 11 native smokes, eight wasm32 packages, Chrome and Firefox suites, dependency isolation and byte-identical production assets.
- Strict CSP, escaping, body/media limits, parameterized SQL, transactional rollback, bounded providers and application-level authorization have negative-test evidence.
- The declared minimum is now Rust 1.99, with development pinned to 1.99.0. Historical Rust 1.88 tests remain source-bound evidence. Retained stable CI on `633db585` already used Rust 1.99; new local compiler/package checks cover the metadata/toolchain update without repeating sufficient runtime/browser/Docker suites.
- `cargo-audit 0.22.2` reports zero vulnerabilities and warnings for the patched lockfile.
- The updated GitHub Actions workflow uses read-only permissions, full-SHA action pins, an MSRV job, RustSec audit, native sample smokes and three Chrome release suites.

## Standard development and validation commands

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129 --locked

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo test --workspace --doc --locked
cargo xtask check docs
cargo xtask check samples

cargo xtask build browser --release
cargo build --release --locked -p yetlet-todo-server
cargo xtask smoke browser-chrome --profile release
```

The complete sample/browser matrix is recorded in M9 evidence and the checked-in workflow. Firefox needs geckodriver. Informational latency and renderer benchmarks are not CI performance thresholds.

## Readiness and unresolved gates

The table records both framework evidence and application deployment concerns.
TLS/ACL deployment policy, backup protection, business RPO/RTO, on-call ownership
and real production rollout are application/operator responsibilities, not
prerequisites for bounded YT-066 framework completion. See the [responsibility
boundary](https://github.com/bohewu/yetlet/blob/4ad0978f8a70b36c307f5e538aa1a3aa496a7403/docs/YT-066-PERSISTENCE-RECOVERY-PLAN.md). YT-020 remains Blocked for its
separate framework publication/activation gates; no release is authorized here.

| Gate | State | Detail |
|---|---|---|
| M0–M9 prototype contracts | Verified locally | Per-stage evidence and independent reviewers |
| Rust 1.99 minimum | Selected pre-release; local and first-candidate hosted checks pass | Development/packaging/compiler pins agree on 1.99.0. First-candidate run `38193149046` passes both jobs; protection now requires `Rust 1.99 MSRV` plus the unchanged Stable check. Historical 1.88 identities remain accurate; later candidate updates require their own actual CI |
| Retained stable Rust checks | Verified locally at recorded source | Format, strict Clippy, tests, doctests, smokes and wasm32 |
| Historical dependency vulnerability audit | Passing after repair at recorded lockfile | `RUSTSEC-2026-0009` fixed by `time 0.3.47`; Dependabot alerts/security fixes and per-CI `cargo-audit` are enabled, but no scheduled version-update PR configuration or broader continuous monitor exists |
| Hosted GitHub Actions | **Delivered baseline and first Rust 1.99 candidate verified** | PR #5 and master `633db585` retain runs `38144070219` / `38145022739`. PR #6 first-head run `38193149046` passes on actual synthetic `cdc67bb6`, tree-equal to candidate `9ec9b7b`. Later candidate/workflow updates are not claimed as execution of that first-head run; exact final delivery evidence is retained separately |
| Platform/browser compatibility | **YT-065 automated scope complete; optional coverage unverified** | Hosted Linux, Windows MSVC, macOS ARM64 and Firefox four-suite execution PASS; local Windows GNU and offline Docker PASS. WebKit/mobile, real IME, screen readers and zoom remain explicitly Not verified and are not supported-platform claims |
| Accessibility | **Partial** | Actual Tab/Enter/Unicode, labels/errors/focus and root-language checks pass; real IME, screen readers, zoom and conformance are not verified |
| Authentication/authorization | **Threat model specified; implementation prototype only** | M10d requires external OIDC plus server-side resource authorization; Auth Notes remains synthetic and is not an IdP/password/passkey/MFA design |
| Credentialed CSRF/Session | **Prototype; single-host limitation observed** | Bounded in-memory Session/CSRF works. YT-066a three-instance Docker execution proves stateless routing but also proves Memory Session is rejected cross-instance and lost on issuer restart; final independent review passed. The separate experimental Redis provider has reviewed b2 implementation and [b3](QUALIFICATION-MATRIX.md#historical-session-auth-oidc-and-cross-host-evidence) passing single-host/no-persistence execution, cleanup and final independent review; broader deployment durability/recovery is unverified and application-specific, not a bounded YT-066 completion prerequisite |
| HTTPS/reverse-proxy trust and rate limiting | **Specified, not implemented** | M10d defines the trusted-edge/header and layered limiting contract; a selected deployment and abuse/load evidence remain required |
| Persistence/transactions | **Local qualification only** | Actual two-process local WAL conflict, online backup, exact isolated restore and corrupt candidate rejection PASS; encryption/retention, off-host durability and distributed production operations remain unqualified |
| Observability/load/cancellation | **Partial** | Lifecycle/cancellation tests exist; no production tracing, SLO, soak or incident evidence |
| Repository security controls | **Partial, private-state configured** | Collaborator-only PRs, protected `master`, required CI, SHA-pinned GitHub-owned Actions and Dependabot enabled; private vulnerability reporting, secret scanning and CodeQL unavailable until Public/current-plan support |
| Package license and vulnerability policy | **Selected and independently reviewed** | `MIT OR Apache-2.0`, `SECURITY.md` and maintainer-directed/no-external-PR policy PASS; GitHub private reporting must be enabled at Public transition |
| Stable API/SemVer/support policy | **Experimental policy prepared; activation missing** | Original nine candidates, coordinated `0.1.x`, patch API/MSRV preservation and best-effort maintenance are selected privately. API classifications stay intact; no released supported version, SLA or production stability is claimed |
| Source-package metadata | **Private preflight verified; crates.io selected for future activation** | Compatible `0.1.0` dependencies retain paths. Retained native package builds pass; future destination is crates.io, original nine names, intended owner `bohewu`. Real account/name rights, exact uploaded/downloaded digests and clean-consumer registry resolution remain unverified. Package disclosure and repository visibility require separate approvals |
| Artifact integrity/release supply chain | **Private maintainer-key signing/verification complete; formal trust missing** | Hosted run `38195517029` and primary archives retain immutable `8e557e7` identities. Three preparation signatures and their 37-artifact set pass separate public-only verification; six negative cases pass, including rejection with log verification required. This does not authenticate an OIDC builder or provide certificate/log proofs; formal release trust, approvals and immutable promotion remain gates |
| Codex-assisted internal security assessment | **Done at internal source/fix scope** | Official Standard scan on pre-patch `25bff77` reviewed 227/227 regular files and found one Low issue; local control-character guard, Rust/MSRV/WASM/Chrome regressions and independent reviewer PASS. Original older-source scan incomplete; patched tree not rescanned; no external audit/certification |

## Decisions before publication

1. **Maintainer `bohewu`:** Activate only the selected experimental `0.1.0`/nine-library scope after its concrete gates pass. The prepared [compatibility policy](COMPATIBILITY.md) preserves API/MSRV in patches, limits maintenance to the latest approved experimental patch and retains source-aware qualification. No stable API or production support is declared.
2. **Release approver `bohewu`:** Approve a clean reviewed immutable source/tag, registry name/ownership and resolution, selected-target inventory/license evidence, independent rebuild, trusted provenance/signatures, exact digests and rollback target. The existing [supply-chain requirements](RELEASE-SUPPLY-CHAIN.md) are not replaced by local checksums or green CI.
3. **Public-transition owner `bohewu`:** After separate authorization, verify a reachable private reporting route/fallback and enable/verify GitHub Private Vulnerability Reporting, secret scanning/push protection and CodeQL. Preserve collaborator-only PRs, protected `master` and the current sole-maintainer approval rule. Migrate the selected MSRV check name without bypass or weaker protection and retain `Stable native, samples, and Chrome`; revisit governance only if another maintainer is added.
4. **Security acceptance owner `bohewu`:** Record acceptance of the concrete release source delta and findings/residual risks while retaining the YT-067 scan/fix identity boundary. Retain scheduled evidence; optional IME/AT/device/WebKit/mobile/zoom work is required only by a separately selected support/application scope. No automatic full rescan or paid external assessment is required by this preparation.

Application deployment owners apply the [M10d Threat Model](THREAT-MODEL.md) to their chosen proxy/IdP/Session/limiter/secrets/storage products. Production TLS/ACL, backups, RPO/RTO, staffing, durability/HA and rollout are not framework source-package publication prerequisites.

## Scope protection

Yetlet keeps native HTTP, renderer, browser and optional provider dependencies separable. Auth, Session, database, files, SSE, tracing, CORS, rate limiting and deployment capabilities remain explicit opt-ins. The SQLite examples do not introduce an ORM, `DbContext`, repository framework or default data provider.

**Backlog status:** M0–M9 and YT-060–YT-065 are Done at their bounded prototype/policy/design/automated-qualification scopes. YT-065's real-device/IME/assistive-technology/WebKit/mobile/zoom cells remain explicit optional unknowns; YT-066 is Done at single-host Docker multi-instance and selected Redis-provider scope; broader deployment durability/recovery remains Not verified. Application TLS/ACL policy, backup protection, RPO/RTO and operational staffing are not framework completion prerequisites. Revised YT-067 is Done at internal pre-patch source-scan and independently reviewed local Low finding correction scope. The earlier scan of an older snapshot remains incomplete, and no post-fix repository-wide rescan or production certification is claimed. YT-068 and the five authorized research studies are Done at their bounded documentation/prototype scopes: at the pre-M11 checkpoint, 67 of 68 backlog items were Done and YT-020 alone remained Blocked. M11 now files additional work without changing those historical completion results; current counts belong to Backlog/Kanban. The independent delivery gate/result is recorded separately in the run; documentation-stage checks do not attest that gate. No historical signature, local commit, review, license, checksum or green CI automatically authorizes current-artifact assurance, production or publication.

**YT-202 dated native-route progression (2026-10-27).** Reconnection established
Rust1.99MSVC/VC14.44/SDK26100 prerequisites while both14-package consumers were
still Not run. The earlier source-read policy rejection and unavailable admin
trace remained real blockers. PR12/4e5ef64 Linux CI PASS did not replace Windows
execution or select C. The owner then selected a task-owned Git clone fixed at
74f53fe/tree2faa, matching YT-201, without transferring the rejected artifact.
Both default and integrated consumers subsequently passed, covering Auth/session,
Config/secret-provider, missing-Memory refusal and CPU-only wgpu. Forty package
hashes reconciled to CRLF checkout and100 external lock identities stayed bound,
without Linux archive-byte equality. Fixture dependency-preparation failure and
environment-observation correction remained, with no passing-suite replay.
Six owned directories were removed. Separate final independent Reviewer PASS,
zero issues/followups, verified 4docs/30 new/32 retained records and24 ZIP members,
closing only selected native/MSRV/feature scope. Generic non-Git freshness and
directory-source/CRLF limits remained. At completion YT-203 was next, with
YT-204/205/YT-096/D1–D6/YT-020 gates separate.
[Native sources, refusals, execution and acceptance](QUALIFICATION-MATRIX.md#historical-sixteen-package-qualification-and-wasm-proof) ·
[Original dated scope history](https://github.com/bohewu/yetlet/blob/8d6fad7e95ee25849872b974f922d10c71b70a95/docs/RELEASE-READINESS.md#scope-protection).

**YT-203 source-bound browser continuation (2026-10-27):** [WASM/DOM/optional GPU inventory](QUALIFICATION-MATRIX.md#historical-sixteen-package-qualification-and-wasm-proof) reuses accepted CI4e5ef64 original-five/MSRV/Chrome evidence, unchanged DOM contracts and YT-081 actual crate GPU inputs; Lab and Tasks remain separate application evidence. Only missing normalized six-package WASM default/browser compile and current-package Firefox154 DOM cells execute: both Cargo checks and23new controls/navigation/CSP/atomic-refusal observations PASS. Source/lock/assets,34-node default isolation and owned cleanup are retained; directory-source/old-GPU-lock/compile-only and unavailable historical tmp limits remain explicit. Final independent Reviewer is pending before YT-203 Done. No new runtime/sample, old suite replay, new-change Commit/Push/Merge or release activation.

**YT-203 final browser acceptance (2026-10-27):** [Independent Reviewer PASS](QUALIFICATION-MATRIX.md#historical-sixteen-package-qualification-and-wasm-proof), zero issues/required followups, closes the selected packaged WASM/DOM/optional GPU evidence gaps. All4 candidate docs,37 evidence/fixture files,17 protected inputs and6 packaged-source comparisons verify; original GPU result/review and28 retained inputs reconcile to the six disclosed changed wrappers. New default Wasm build, browser-feature compile and23 Firefox observations pass with owned cleanup; accepted Chrome/GPU/BFCache proof is reused without replay or scope expansion. Completion metadata alone follows acceptance. Four YT-203 documents remain uncommitted; no Push/Merge, runtime feature or release activation. YT-204 remains Todo and is next; YT-205, YT-096/D1–D6 and YT-020 gates remain separate.

**YT-204 inventory/security continuation (2026-10-27):** After strict/builtin guarded YT-203 commitf31eed7 without Push, [current selected coverage](RELEASE-SUPPLY-CHAIN.md#historical-license-and-advisory-qualification) records42 cells:6 exact-input inventories retained without replay and36 new library SBOM closures matching metadata.31 new license/source cells pass;5 fail unchanged policy for Zlib/BSL-1.0/ISC.16 current-db package-lock audits report0 vulnerabilities/exit0 while10 retain Tokio informational warning; no ignore/upgrade. Scoped Standard source scan63212d73 completes120 regular files/18 aliases with0 reportable findings, preserving old Low/remediation/Auth identities and application/system limits. Delivery review is pending; YT-204 stays In progress for an authorized narrow license decision and successful affected checks. No runtime/lock/policy change, old qualification replay or new-change Commit/Push/Merge; YT-205 is unopened and formal release gates remain separate.

**YT-204 bounded delivery acceptance (2026-10-27):** [Independent Reviewer PASS](RELEASE-SUPPLY-CHAIN.md#historical-license-and-advisory-qualification), zero issues/required followups, verifies4docs/5canonical/6supplemental/138source bindings, sixteen archives, six retained cells and all36 new closures. It accepts truthful inventory/gap reporting and explicitly keeps YT-204 In progress for the five failed license-policy checks; no policy amendment or release approval is implied. Four owned extraction/cache/database directories are removed after review, raw inert evidence and sealed bindings retained. Four task documents remain uncommitted, staged0; no Push/Merge or old qualification replay. YT-205 and formal release gates remain unchanged.

**YT-204 authorized policy followup (2026-10-27):** The owner approves only Zlib/BSL-1.0/ISC additions to the license allowlist, notice preservation and the five failed checks. [All five reruns PASS](RELEASE-SUPPLY-CHAIN.md#historical-license-and-advisory-qualification), zero license/source errors,39 retained input and10 notice hashes unchanged; six unused-allowance warnings remain. All other policy fields, manifests/locks/runtime and prior failures/scan/advisory evidence stay intact.42/42 selected coverage combines prior passes and these five outcomes; no other successful check is replayed. Policy-wide versus per-component distribution scope is documented without relicensing Yetlet. YT-204 remains In progress pending final independent review; no ignore, upgrade or Commit/Push/Merge.

**YT-204 final policy acceptance (2026-10-27):** [Independent Reviewer PASS](RELEASE-SUPPLY-CHAIN.md#historical-license-and-advisory-qualification), zero issues/required followups, closes the authorized license blocker and marks YT-204 Done at selected inventory/security scope. Six candidates/five followup evidence bindings,39 inputs/10 notices/138 source-and-alias bindings and prior canonical/supplemental records verify; all five affected checks pass under the sole three-ID allowlist delta. Other policy, dependency/runtime and historical warning/failure identities remain intact. Restored package trees and owned Cargo home are removed, raw evidence preserved. Six paths stay uncommitted/staged0; no other passed-check replay, Commit/Push/Merge or release activation. YT-205 is next but unopened; formal release gates remain separate.

**YT-205 independent checkpoint acceptance (2026-10-27):** [Read-only Reviewer PASS](https://github.com/bohewu/yetlet/blob/c440c4542c888671750738a5908a667d2124db15/docs/YT-205-RELEASE-EVIDENCE-CONSOLIDATION.md#independent-checkpoint-acceptance--2026-10-27), zero issues/packet repair requirements, verifies10document/185evidence/1179protected bindings,16clean C archives and their retained/new proof distinctions. The reviewer explicitly keeps item_can_be_done:false for current-source CI/rebuild, affected native dependency evidence and reader-source disposition; YT-205 remains In progress. Owned caches/extracted packages are removed; archives, failure logs, SBOMs and rustdoc remain. No product replay or new-change Commit/Push/Merge, and D1-D6 remain Pending.

**YT-205 current-lock GNU delta (2026-10-27):** [One additional Ubuntu24/OpenSSL3.5.9 integration run](https://github.com/bohewu/yetlet/blob/c440c4542c888671750738a5908a667d2124db15/docs/YT-205-RELEASE-EVIDENCE-CONSOLIDATION.md#once-only-current-lock-ubuntu24-continuation) PASS at C/Tokio1.53.3 with unchanged source/lock and observed Rust1.99/glibc2.39. It closes only this selected native dependency gap; no old suite is replayed. Owned image/container/vendor/build inputs are removed and all raw evidence retained. The earlier checkpoint PASS remains intact; separate independent GNU delta review PASS0 verifies10docs/12additional records, original185records unchanged, and explicitly keeps item_can_be_done:false. Current-source hosted CI/sixteen-package rebuild, MSVC dependency evidence and reader-source disposition keep YT-205 In progress; no Commit/Push/Merge or formal decision.

**YT-205 rebuild preparation (2026-10-27):** After strict/builtin guarded ten-document commit012ecb3 without Push, [the bounded builder extension](https://github.com/bohewu/yetlet/blob/849c5894f73d9732db9c2ccaa765385dc9d8a819/docs/YT-205-SIXTEEN-PACKAGE-REBUILD.md) preserves original-nine mode and adds explicit sixteen selection, six manifest/lock roots, separate bootstrap/normal verification and conditional pinned OpenSSL3.5.9 preparation. Five focused tests, native compile/lint/format and static manual-workflow checks PASS; expected fixture compile rejection retained and old product proofs not replayed. Independent review is pending. No hosted workflow/OpenSSL setup execution, successor candidate, new-change Commit/Push/Merge or D1-D6 decision; whole YT-205 remains In progress.

**YT-205 rebuild extension acceptance (2026-10-27):** [Independent Reviewer PASS](https://github.com/bohewu/yetlet/blob/849c5894f73d9732db9c2ccaa765385dc9d8a819/docs/YT-205-SIXTEEN-PACKAGE-REBUILD.md#independent-acceptance-and-remaining-gate), zero issues/required followups, verifies10candidate/28evidence/1181protected hashes and18 unchanged symlink targets. Five focused controls and compile/lint/format/workflow/docs checks pass; fixtures are removed and intentional rejection logs retained. Acceptance is local preparation only: actual hosted CI/rebuild, MSVC and final reader/source conditions remain open, so wholeYT205_can_be_done:false. New code/docs remain uncommitted/staged0; no Push/Merge/dispatch, candidate change or D1-D6 disposition.

**YT-205 current-C technical execution (2026-10-27):** Authorized strict/builtin
Push updates PR12 to118f3d0 after5commits/56file operations/0findings and native
hook PASS. [New execution evidence](RELEASE-READINESS.md#historical-release-and-hosted-source-checkpoints)
records both required CI jobs PASS with a C-equivalent synthetic merge tree,
explicit sixteen hosted/local rebuilds with all33 phases PASS each and all16
archives byte-identical, and two affected current-lock MSVC consumer PASS.
Forty-six reader sources now match the accepted draft at C; prior input-bound
proof is retained without manual replay. Owned scratch is removed. Windows
original text evidence remains readable at its source; a denied local ZIP transfer
is preserved without alternate transfer or a local-receipt claim. Final independent
Reviewer PASS0 accepts the actual local/remote evidence and closes YT-205 at
selected technical/reader scope. Seven document paths stay
uncommitted/staged0; no Merge/signing/publication and D1–D6 Pending.

## Alpha.1 frozen inputs, signatures and acceptance — 2026-10-29

This historical sixteen-source-package acceptance precedes the later published
SDK alpha.8 / CLI 0.4.1 pair. The adopted
[two-payload contract](RELEASE-SUPPLY-CHAIN.md#two-payloads-complete-assembly-and-independent-verification)
preserves independent builder/signer identities and all earlier failures.

| Immutable input | Actual identity |
|---|---|
| Build C/tree | `bf3363801132f4481263ceb411d9bba3349df86d` / `c4ee13aa558489ba3962874dbf5e0a0a1bc99605` |
| Product/build | Unsigned immutable `v0.9.0-alpha.1`, release.yml,40669449040/1, protected verifier40688772221/1 |
| Signer S/tree | `d65e3180ad3076659f03c069fc71cd0e7e3f0518` / `5812dcfbc9e50a76c4d230bd5d32a336568db12a`, matching reviewed a29796b |
| Successful prepare | 40806988578/1, preflight123228194489, protected123228240593, sign123228242222 skipped |
| Preparation artifact | 12867774698, `signing-inputs-40806988578-1`,74,815,047bytes, ZIP `bee5cb493b35ea681a20054e7a095b13989d523c3f7a8dd17a4c3cbd9c8d23c8` |
| Raw safe preparation receipt | `f7a0cc5df0f471f3d47526fb8e41822a647e51519124ec43fddd338f5e9570a9` |
| Frozen ciphertext | `89cbc583a9c27f4cd4c1c3350ae3c1cd47ca241458b1920adac237adc2143e52` |
| Closure map | `a13ccb85554d4ab68f7aaf95bd151758841a03392496a59685a4adf1bce2760c` |
| Public raw provenance | 9,158bytes, `4d4de1a8ce9cc077c0aa62a1aafb3ab9799eed312deddb66d9e6f8fc6fef2d68` |
| Final raw private manifest | `e0921075e47a5c2f16948dde94bf006ec8afac14c8730ba68b22d28d0533d93f` |
| Original private build manifest | `9585635674d073b740b83ccd4d1e7edf1e60aab52e1b0a7efff8102a911cc4ec`, separately authenticated input |

Old0.1.0 C `3eacfe31f5e3281411d3bc4653a6baccab668b30`, tree
`86385d60cb4c3e595c670dbacce117ebeeb1a993`, build40628943583/1 and verifier40631789238/1
retain distinct unsigned provenance9,022bytes,
`b3a1e66a34d316c6513ff4e0b9c8055c37b8f81daa598a8110f867e911a400fc`.
The earlier118f3d0 baseline archive table cannot identify either later output set.
Original sixteen archive sizes/digests and proposal evidence hashes remain in the
[fixed original D1–D5 source](https://github.com/bohewu/yetlet/blob/66de5b5794ee9587dfbfe5e5c629c572e1af7b8a/docs/YT-096-D1-D5-RELEASE-TRUST-PLAN.md#d3--candidate-source-and-exact-package-scope).
This Git object/heading is locally verified. Remote GitHub reachability is
unverified. Git cannot recover separately ignored/external raw signatures.

The successful prepare passed authenticated tools, original bindings, owner
Environment25580949441 approval by user35250002, isolated handoff/decryption,
full checksum/subject checks, encrypted freeze/upload and final cleanup.
Owner-local readback matched both transport files and every safe binding without
local decryption. Custody42files/168,101,480bytes had index
`46eb08c7cbccac1f569d0505c6fad7749e5166cb3b20958622c40c27370f0140`.
The artifact's recorded expiry was2026-11-05 10:35:06 Asia/Taipei. Retention proved
that owner-local copy at observation time. It granted no later resurrection or
indefinite/off-host availability. Only after successful retention was temporary
qualification asset685300857 deleted with204/zero-assets Draft readback.
Original encrypted copies and failed-run records remained.

The owner accepted the exact D6 packet by reference and personally approved one
sign dispatch40811275645/1 at unchanged S. Preflight123241908097 and protected
job123241955416 passed tool authentication, exact frozen inputs, identity removal
before OIDC, both signatures, normal verification, encrypted upload and cleanup.
Prepare123241956871 was skipped. There was no signing retry or new product build.

| Actual signed output | SHA-256 |
|---|---|
| Artifact12870551335, `signing-results-40811275645-1`,20,484-byte ZIP | `27ea5d5315f17ca9728943c944db653b6f56e2297a4efded76ded4b7c170eef7` |
| Raw `SIGNING-EXECUTION.json` | `8a7648ed0fd13c8fa065289514b84a10299c9394bc0b27e5d1c4b92d94e6f2ac` |
| Public provenance bundle | `524c4f2aa6c611959d3c3b6acf6e27dce3e0a55cc58c68a80513345d20434a21` |
| Encrypted private manifest bundle | `37608522d8c8162d62052b7d3fe918ae1d1ac5014c148564fabf36923d4700b8` |
| Transient raw private bundle | `8a365ad5c7f530e98b08b5a26aa70c0d1d0db764bbc701d571f525b70c6618e0` |
| Public certificate | `b490d4b3a134c3191a573b7ad386dd326826f8b48b54d172c5b151a610f6c12e` |
| Private-signature certificate | `5fce264e6b9f2a66437d10fc572a5fa4c334d5213a429e825d7f425744dd249a` |

Independent public verification checked chain/CT/log/timestamp, exact
issuer/SAN/S/source-config/repository/owner/Environment/invocation, original DSSE
bytes and all16archives. A missing interpreter interrupted only a not-started
certificate wrapper, completed with system cryptography without replaying passes.
Private verification used one explicitly authorized owner-local identity read,
300seconds maximum. It passed all117complete-manifest entries. A bookkeeping
`name` versus `path` KeyError occurred afterward. One correction continued
not-started checks within the same146.12-second phase, checking closure/subjects
and independent private Cosign signature/claims. Both temporary plaintext
directories were removed, identity metadata unchanged. No key copy/export/upload,
retained private plaintext or repeated successful cryptographic check occurred.
Rekor indices174117699/174117716 and one RFC3161 timestamp per bundle were verified.

Final Reviewer PASS0 activated the owner's conditional acceptance of the already
fixed public/encrypted-private output hashes. D6 Complete/YT-096 Done covered
only these Experimental source-package signing/integrity outputs. The local-key
exception was spent. Future D2 custody uses the approved protected-job policy.
Original issuance receipts' Pending fields stayed immutable. Final acceptance
and review were external records. Final custody36files/134,686bytes had index
`e940be86c4d121696c93a4465593624c01208306e336cedfc3bb6a2946952d9d`,
preserving earlier30-file index
`704c41a65f8db02012b798530486cd4180a4c9fc2572f9d8d480d5ba595dd439`.

Separate owner approval published Release426670086 at2026-10-29 12:09:39
Asia/Taipei, draft=false/prerelease=true/make_latest=false, unchanged C/tag/S.
Exactly20public attachments totaled358,948bytes, comprising16archives, original
public provenance/checksum, public bundle and reduced `SIGNING-APPROVAL.json`.
Private manifest/body/bundle and raw receipts were excluded. Generated GitHub
source archives were outside signed subjects. Approved note hash was
`f16a974b7136e27202db42c7eca7b6c4f4b201069c5bfc9f85caac2bcd04c6ce`.
Authenticated/anonymous API and actual bundle download matched all names/sizes/
digests. Initial draft update omitted tag_name and asset lookup failed before
uploads. Exact tag/C correction reused the same Release, uploaded each asset
once and made one publication PATCH. No credential/permission change or re-signing
occurred. Publication custody56files/572,686bytes had index
`677f68d2eb14e0b23b432d1025b6f3b8a33927848f66c9c73adb20c4d1aba63e`.
No crates.io upload occurred at this checkpoint. YT-020 remained Blocked then.
This history cannot undo later independently accepted registry publications.

Full dated preflight, approval, failure and custody provenance remains in the
[original signer source](https://github.com/bohewu/yetlet/blob/66de5b5794ee9587dfbfe5e5c629c572e1af7b8a/docs/YT-096-SIGNER-CONTRACT.md#actual-signing-independent-verification-and-owner-acceptance--2026-10-29),
locally verified with unverified remote reachability. Raw logs/signatures remain
under recorded `target/yt096-*` and repository-external owner custody. Markdown
recovery provides their references and historical claims, without new raw-byte
availability verification or renewed execution authority.

## Public reader acceptance boundaries

YT-217's selected API comments and local mdBook0.5.4 preview passed at
Chromium/emulated-mobile scope. YT-218 separately accepted the first Pages
publication at 64d1074, and YT-226 accepted the Yetlet-built/Wasm-search cutover
at 0ae6b93 with run41289520993/1 and actual public-byte/MIME/reader observations.
Original failed/stopped harness and later passing proof retain their own
sources in [Pages history](GITHUB-PAGES-PUBLICATION.md#public-guide-architecture-and-original-local-acceptance).
They qualify neither physical mobile, other browsers, hosted rustdoc nor a new
product release. The current reader pair is selected in protected
site/pages.toml; live Pages require their own readback. Local documentation consolidation does not
advance the edition or replace live Pages.
