# Yetlet CLI 0.4.4 hosted evidence

This independent Experimental CLI release requires Rust 1.99 or newer. Tag
`yetlet-cli-v0.4.4` resolves to `9a6e181330189e4f8a74ec8df646bd1871603cb4`
from [PR #171](https://github.com/bohewu/yetlet/pull/171). The
[qualification record](RELEASE-READINESS.md#cli-044-hosted-qualification) covers
the reviewed source, template compatibility and packaged dependency audit.
The CLI builds against published SDK `1.0.0-rc.8`. Generated applications
resolve their own SDK. This patch ships Vite 8.3.7 and its reviewed locks in
the formal Vite templates, retains the exact Rust dependency lock, and keeps
the existing scaffold and resolver interfaces.

## Owner-approved publication and installed consumer — 2026-12-22

The signing, independent verification and publication workflow commit was
`c67638f6e07853a608751f522edc3ee9a334a55c`.
[Signature and archive verification](https://github.com/bohewu/yetlet/actions/runs/51038242286)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/51041488098)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/yetlet-cli-v0.4.4)
has release ID `492634221` and was published at `2026-12-22T11:12:27Z`.
Independent anonymous readback matched all five public GitHub assets to the
publication plan. The [crates.io package](https://crates.io/crates/yetlet-cli/0.4.4)
is non-yanked. Its index checksum and downloaded archive matched the signed
555781-byte archive with SHA-256
`8e6a9ae1b186e3474a76cac7c93f310d4dcd327e978b8a653829162566a09424`.

Publication result artifact `17540089347` has ZIP SHA-256
`c97c1fc7f1695bce216ffcffe104a0fdd3ca7f33e35bb0deee927e09661431a9`.
It records a successful registry upload and locked CLI consumer. Default,
explicit Native and Browser, both Style templates and offline Browser Style
all selected SDK `1.0.0-rc.8`. The generated manifests, locks and resolution
receipts agreed on the package pins and checksums. Native Style served escaped
SSR and its generated stylesheet. Chrome ran the production Browser Style
Wasm app with no observed console errors or failed responses. Both servers
stopped and released their ports.

A separate locked installation from crates.io on Linux x86-64 with Rust
1.99.0 returned `yetlet 0.4.4`. The explicit first-app recipe generated the
selected SDK pin, preserved the lock during fetch/build/run, served both
documented SSR routes with escaped content and CSP, and released the
loopback listener after cancellation. Installed-runtime qualification is
Linux; the published SDK and CLI support scope remains Experimental.
