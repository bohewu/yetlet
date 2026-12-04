# Yetlet SDK 1.0.0-rc.5 hosted evidence

This Experimental SDK release pairs `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.5` points to product source
`08ea723792d8390fb966ecfe5e5deb0bb7d508d3` from
[PR #151](https://github.com/bohewu/yetlet/pull/151). The
[release readiness record](RELEASE-READINESS.md#sdk-100-rc5-hosted-qualification)
records the unsigned build, source qualification, and package checks.

## Owner-approved publication and registry consumer — 2026-12-04

The [original custody verification](https://github.com/bohewu/yetlet/actions/runs/47281206411),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/47283787282),
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/47284061341)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.5)
and crates.io delivered the same approved archives. The publication receipt
artifact `15817461030` records accepted uploads and checksum readback for Core
followed by Browser and a fresh locked registry consumer of both packages.
Both registry versions are non-yanked.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.5](https://crates.io/crates/yetlet/1.0.0-rc.5) | `7892645fa7832b50e9eb61f822c18307f9cc5885f11a94735aaaaec4ad96cafb` |
| [yetlet-browser 1.0.0-rc.5](https://crates.io/crates/yetlet-browser/1.0.0-rc.5) | `2b4ffd6b28c1666662bb9c152d5c41601cc53e1b841883551e2f9146d91cf811` |

Independent downloads confirmed that the crates.io index, crates.io archives,
and GitHub assets match the signed archive hashes. On Linux x86-64, CLI `0.4.2`
installed from crates.io generated a Native app with an explicit RC.5 pin and a
Browser app with default SDK selection. The generated pins, locks, and resolution
receipts selected RC.5, and the locks matched the released checksums. Both frozen
builds passed. The Native app returned escaped SSR and the named route with
strict CSP. Chrome `158.0.8127.107` loaded Wasm and added a task under the
Browser app's production CSP. Both preview listeners closed after verification.
The [CLI publication record](CLI-042-HOSTED-RECORD.md) covers the separate
CLI `0.4.2` release.
