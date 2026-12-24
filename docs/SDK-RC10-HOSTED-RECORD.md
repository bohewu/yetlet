# Yetlet SDK 1.0.0-rc.10 hosted evidence

This Experimental SDK release contains `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.10` identifies candidate
`d2b6103a2c5284e96f6da633981e8052227040fc` from [PR #177](https://github.com/bohewu/yetlet/pull/177).
The [qualification record](RELEASE-READINESS.md#sdk-100-rc10-hosted-qualification)
covers source checks, packaged Auth examples, and the known dependency audit
findings. Core defaults remain empty. Management decoding, bounded native HTTPS
reads, audit and configuration revision values, native OIDC and OAuth 2.0, and
native observability are available through explicit features.

## Owner-approved publication and registry consumer — 2026-12-24

Preparation, signing, independent result verification and publication used
reviewed workflow commit `f02e682d5993aac38b9f1df1c1b898f811d052db`.
[Original evidence readback](https://github.com/bohewu/yetlet/actions/runs/51515699714),
[preparation](https://github.com/bohewu/yetlet/actions/runs/51517397348),
[signing](https://github.com/bohewu/yetlet/actions/runs/51518149883),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/51518375567)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/51518604917)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.10)
has release ID `495657461` and was published at `2026-12-24T05:37:18Z`.
Independent anonymous readback verified the six public assets by size and
SHA-256. Both crates.io index entries and downloaded archives matched the signed
archives. Both versions were non-yanked at readback.

| Package | Bytes | SHA-256 |
| --- | ---: | --- |
| [yetlet 1.0.0-rc.10](https://crates.io/crates/yetlet/1.0.0-rc.10) | 604388 | `7160a86f22b67d68df9302d6e8f672188f87d84d7328e127e32fa6460e24a358` |
| [yetlet-browser 1.0.0-rc.10](https://crates.io/crates/yetlet-browser/1.0.0-rc.10) | 54301 | `30918095c273090a5e3e922d611935f8dda1058d8f6f051d20c32bb9deb0cad7` |

Publication result artifact `17739639060` has ZIP SHA-256
`d436c7269c8af17695468e5b729a30232e83c614057b05551685cf6a377f7402`.
It records Core published before Browser and a passing fresh `cargo check
--locked` consumer of both exact versions without source overrides or registry
credentials. The registry consumer lock SHA-256 is
`608a3e521502e3fcc828d9a7a6636035da3e033b5abf17a619a28d60d362b5d2`.

## Reader consumer verification

On Linux x86-64, Rust 1.99.0 and registry-installed CLI `0.4.4` created new
native and Browser apps using explicit SDK selection. Their manifests, locks
and resolver receipts selected the exact registry versions and checksums.
The native app served escaped HTML and the documented named route with
the default CSP. The Browser app passed the frozen Wasm build and TypeScript
check. Chrome 159.0.8154.112 loaded the Wasm asset and added a task. The run
observed zero console errors, failed responses or CSP violations. Both previews
stopped and released their ports.

The Wasm-enabled static reference exported ten public files. The local guide
exported fifteen files and verified 233 local link targets. The two example
lockfiles changed only the SDK versions and their registry checksums.
