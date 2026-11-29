# Yetlet SDK 1.0.0-rc.2 — hosted evidence

The Experimental SDK release contains the matching packages `yetlet` and
`yetlet-browser`, with Rust 1.99 as the minimum supported toolchain.
Tag `v1.0.0-rc.2` points to product source
`84753258899585618d1f18f527d12df506062685` from
[PR #125](https://github.com/bohewu/yetlet/pull/125).
The [release readiness record](RELEASE-READINESS.md#sdk-100-rc2-hosted-qualification)
covers the unsigned build and encrypted evidence readback.

## Owner-approved publication and registry consumer — 2026-11-29

The [independent signature verification](https://github.com/bohewu/yetlet/actions/runs/46236623788)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/46236712075)
passed. The [GitHub pre-release](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.2)
and crates.io delivered the same approved archives. The
publication receipt artifact `15300342895` records Core upload and readback
before Browser, registry index and download checksums, and a fresh locked
consumer of both exact registry versions.
Both versions are non-yanked. GitHub marks the release as a prerelease.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.2](https://crates.io/crates/yetlet/1.0.0-rc.2) | `cd77a5650ea3416975a8276cb590907908008d37858f36354447f18042132aa2` |
| [yetlet-browser 1.0.0-rc.2](https://crates.io/crates/yetlet-browser/1.0.0-rc.2) | `9aae7284797a01e0c578daccfaabe3cfb3836c629417ab3f79cb5d463ec574d1` |

Independent public downloads matched the signed archive hashes. On Ubuntu
x86-64, the published CLI 0.4.2 selected RC.2 for a default Service app and
for an explicit Browser app. Both locked builds passed. Service returned
escaped SSR and successful liveness and readiness responses, then released its
listener on SIGTERM. Chrome loaded real Wasm, verified focus and selection
preservation with `moveBefore()` and verified keyed reordering with the
`insertBefore()` fallback. The test CSP blocked the inline script and event
handler. The [CLI publication record](CLI-042-HOSTED-RECORD.md) retains
the separate CLI archive and installation evidence.
