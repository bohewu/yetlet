# Yetlet SDK 1.0.0-rc.11 hosted evidence

This Experimental SDK release contains `yetlet` and `yetlet-browser` and
requires Rust 1.99 or newer. Tag `v1.0.0-rc.11` identifies candidate
`d63f12ba5bae258c09ad5793451425302359d02e` from [PR #180](https://github.com/bohewu/yetlet/pull/180).
The [qualification record](RELEASE-READINESS.md#sdk-100-rc11-hosted-qualification)
covers the eight added opt-in features, source checks, package audits and
archive consumers. Core remains empty-default and Browser retains its DOM default.

## Owner-approved publication and registry consumer — 2026-12-27

The accepted release uses the signer and publication source
`6f595979eb3a2c0befb7c72a3d74190e73a85788`. [Original evidence readback](https://github.com/bohewu/yetlet/actions/runs/52065798804),
[frozen preparation](https://github.com/bohewu/yetlet/actions/runs/52066431308),
[signing](https://github.com/bohewu/yetlet/actions/runs/52066761209),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/52066892907)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/52067047997)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.11)
has release ID `499227257` and was published at `2026-12-27T06:12:20Z`.

Independent anonymous downloads verified all six GitHub assets. Both crates.io
index entries were non-yanked, and their downloaded archives matched the
GitHub release bytes and the verified signed subjects.

| Package | Bytes | SHA-256 |
| --- | ---: | --- |
| [yetlet 1.0.0-rc.11](https://crates.io/crates/yetlet/1.0.0-rc.11) | 660774 | `381cfd89696cf1b0e32c66e7a7bf5da5e0cca61c1c7bf3bd4279233d74a4451a` |
| [yetlet-browser 1.0.0-rc.11](https://crates.io/crates/yetlet-browser/1.0.0-rc.11) | 54301 | `63992409647635142475b2498359f660afab0808210d38dce45e9b5b741092e5` |

Publication result artifact `17958363171` has ZIP SHA-256
`4ddd0730ca506422e98c5d47b806b3db7efa4cc914c22e630c4ed044c53bac12`.
It records Core published before Browser and a passing fresh registry-only
consumer with both exact versions. The consumer used no path overrides or
forwarded registry credentials. Its lock SHA-256 is
`38cb25bfed73ce5accfdfabc0816ceca79bf37a4a7a56d10608a0d1358bb8f1c`.

## Reader consumer verification

On Linux x86-64 with Rust 1.99.0, registry-installed CLI `0.4.4` created
native and Browser apps with the explicit SDK version. Its default resolver
also selected rc.11. The generated manifests, locks and resolver receipts
selected the published packages and checksums. The native preview served
escaped HTML and the named route with its CSP. The Browser app passed the
frozen Wasm build and TypeScript check. Chrome loaded Wasm and added a task
without observed console exceptions or failed responses. The owned previews
and browser exited and released their ports.

The independent static reference exported ten public files with its Wasm
island. The local Reader export built fifteen files. The Reader and static
reference locks changed only the two SDK versions and registry checksums.
