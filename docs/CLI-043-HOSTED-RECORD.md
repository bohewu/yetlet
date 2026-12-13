# Yetlet CLI 0.4.3 hosted evidence

This independent Experimental CLI release requires Rust 1.99 or newer. Tag
`yetlet-cli-v0.4.3` resolves to `de456136f72b3c5ab193a23ce16b638c4af4db01`
from [PR #166](https://github.com/bohewu/yetlet/pull/166). The
[qualification record](RELEASE-READINESS.md#cli-043-hosted-qualification) covers
the reviewed source tree, its packaged lock and Windows x64 MSVC source tests.
The CLI builds against published SDK `1.0.0-rc.8`. Generated applications
resolve their own SDK. This release adds authored `.yetlet` watch, clearer
`doctor` diagnostics, and LF template output on Windows. Modern Native Style,
Settings and Vite scaffolds use a compatible Serde requirement for fresh locks.

## Owner-approved publication and installed consumer — 2026-12-13

The signing, independent verification and publication workflow commit was
`1ff6d6526409003b2bc54d1e22306f69ba769399`.
[Signature and archive verification](https://github.com/bohewu/yetlet/actions/runs/49009739922)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/49010011898)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/yetlet-cli-v0.4.3)
has release ID `479711837` and was published at `2026-12-13T00:44:05Z`.
Independent readback matched all five public GitHub assets to the publication
plan. The [crates.io package](https://crates.io/crates/yetlet-cli/0.4.3) is
non-yanked. Its index checksum and downloaded archive matched the signed
553710-byte archive with SHA-256
`a72e6de6f194c10d020106c891769aae2d0325acf2ed6010ea6608f9f09140c4`.

Publication result artifact `16647678677` has ZIP SHA-256
`b7a93a7a5bc5ed4790ccce3d47fb3526e1b1a59605adc394b892d7d207918acd`.
It records a successful registry upload and locked CLI consumer.

A separate locked installation from crates.io on Ubuntu x86-64 with Rust
1.99.0 returned `yetlet 0.4.3`. Default, explicit Native and Browser, both
Style templates, and offline Browser Style all selected SDK `1.0.0-rc.8`.
The generated manifests, lockfiles and receipts agreed on the package pins
and checksums. Native Style served escaped SSR and its generated stylesheet.
Chrome ran the production Browser Style Wasm app with no observed console
errors or failed responses. Both loopback servers stopped and released their
ports. The installed-runtime scope is Linux. The Windows source checks are
recorded in the [release qualification](RELEASE-READINESS.md#cli-043-hosted-qualification).
