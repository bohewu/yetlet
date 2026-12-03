# Yetlet SDK 1.0.0-rc.4 hosted evidence

This Experimental SDK release pairs `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.4` points to product source
`0630738a8727267167714b76012fc213ad6b0e8d` from
[PR #148](https://github.com/bohewu/yetlet/pull/148). The
[release readiness record](RELEASE-READINESS.md#sdk-100-rc4-hosted-qualification)
records the unsigned build, source qualification, and package checks.

## Owner-approved publication and registry consumer — 2026-12-04

The [original custody verification](https://github.com/bohewu/yetlet/actions/runs/47142532049),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/47145295537),
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/47145835437)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.4)
and crates.io delivered the same approved archives. Publication receipt
artifact `15777675090` records accepted uploads and checksum readback for Core
followed by Browser, then a fresh locked consumer of both exact registry versions.
Both registry versions are non-yanked.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.4](https://crates.io/crates/yetlet/1.0.0-rc.4) | `b6f7c91249b24745127171407b10e211fb94935b1ab84ecaaddf9a7651678601` |
| [yetlet-browser 1.0.0-rc.4](https://crates.io/crates/yetlet-browser/1.0.0-rc.4) | `97a05621115a10c18999d99096bbb2c9f4ee03a66d2f0dd26c705b753d23074f` |

Independent downloads confirmed that the crates.io index, crates.io archives,
and GitHub assets match the signed archive hashes. On Linux x86-64, CLI 0.4.2
installed from crates.io generated a native app with an explicit RC.4 pin and a
Browser app with default SDK selection. The generated pins and locks matched
the released checksums. Both frozen builds passed. The native app returned
escaped SSR and the named route. Chrome loaded the Browser app's Wasm and
added a task. Both preview listeners closed after verification. The
[CLI publication record](CLI-042-HOSTED-RECORD.md) covers the separate
CLI 0.4.2 release.
