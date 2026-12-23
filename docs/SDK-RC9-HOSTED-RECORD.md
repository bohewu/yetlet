# Yetlet SDK 1.0.0-rc.9 hosted evidence

This Experimental release contains `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.9` identifies candidate
`a78d641843e77fd0256fc7dc88d3f30b86ce93c7` from [PR #174](https://github.com/bohewu/yetlet/pull/174).
The [qualification record](RELEASE-READINESS.md#sdk-100-rc9-hosted-qualification)
records the unsigned build and source validation. The opt-in
[management feature](../crates/yetlet/guides/management.md) provides checked
v1 provider responses. Existing default features and APIs retain their behavior.

## Owner-approved publication and registry consumer — 2026-12-23

Signing, independent verification and publication used workflow commit
`32c88230cc0304ec77275c97757697fdf066e2de`. The
[original custody verification](https://github.com/bohewu/yetlet/actions/runs/51275953524),
[signing](https://github.com/bohewu/yetlet/actions/runs/51279240605),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/51279550214)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/51280201587)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.9)
has release ID `494186829` and was published at `2026-12-23T07:56:16Z`.
Independent anonymous readback matched all six public assets, and both crates.io
index and download checksums matched the signed archives. Both registry
versions are non-yanked.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.9](https://crates.io/crates/yetlet/1.0.0-rc.9) | `ca1ea0b700364de3fd8648ad1a657d533efbdca1716da6a1b2448d0c75222b18` |
| [yetlet-browser 1.0.0-rc.9](https://crates.io/crates/yetlet-browser/1.0.0-rc.9) | `f49f8a6675553f60fffa4fbaa7c6e09b4cb5e7b9e2102bd4093e53e8a532f6ba` |

Publication result artifact `17640717259` has ZIP SHA-256
`02f015fea21dee24c0c89ee84d44cefc17a541949c2ceb0c89c11a3199bf7ee3`.
It records accepted Core-then-Browser uploads and a passing fresh locked
registry consumer, with both exact package checksums and no source overrides.

On Linux x86-64, Rust 1.99.0 and the previously registry-installed CLI `0.4.4`
created fresh native (explicit SDK) and Browser (default SDK resolution) apps.
Both generated exact registry pins and locks for SDK rc.9 with matching archive
checksums. The native app built and served escaped SSR and its named route
under strict CSP. The Browser app passed its Wasm production build and
TypeScript check. Chrome loaded the Wasm asset and added a task under the
generated CSP with no observed console errors or failed responses. Both
previews stopped and released their ports. This is Linux qualification of the
published pair; broader production qualification remains open.
