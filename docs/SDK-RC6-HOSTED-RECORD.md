# Yetlet SDK 1.0.0-rc.6 hosted evidence

This Experimental SDK release pairs `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.6` points to product source
`57a82c4d2aab319f8d8937cb44c3bd64c4e1871b` from
[PR #154](https://github.com/bohewu/yetlet/pull/154). The
[release readiness record](RELEASE-READINESS.md#sdk-100-rc6-hosted-qualification)
records the unsigned build, package checks, and source qualification. The Linux
loopback Pebble fixture exercised the opt-in HTTP-01 identity handoff to an
application-owned HTTPS listener with mixed manual and ACME SNI identities,
a cached restart, and a separate SDK-managed HTTP-01 issuance smoke test.

## Owner-approved publication and registry consumer — 2026-12-04

The [original custody verification](https://github.com/bohewu/yetlet/actions/runs/47312153908),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/47316422263),
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/47317007687)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.6)
has release ID `468976130` and was published at `2026-12-04T10:54:59Z`.
Independent public readback verified all six GitHub release assets and matched
the approved package checksums to both the crates.io index and downloaded
archives. Both registry versions are non-yanked.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.6](https://crates.io/crates/yetlet/1.0.0-rc.6) | `cf9f842873e10abf5a48ebdeeaef91186fe39482a967f11497f7107e1675caf4` |
| [yetlet-browser 1.0.0-rc.6](https://crates.io/crates/yetlet-browser/1.0.0-rc.6) | `579de8a31ad6e56798a246ffcc34425a12d9f7294a4006a3b75d428f1133fcb2` |

Publication receipt artifact `15833515633` records accepted uploads and
checksum readback for Core followed by Browser. A fresh locked registry
consumer checked both packages at their exact published versions without local
SDK overrides.

On Linux x86-64, CLI `0.4.2` installed from crates.io generated a Native app
with an explicit RC.6 pin and a Browser app with default SDK selection. Both
resolved to RC.6 and their locks matched the published package checksums. Both
frozen builds passed. The Native app served escaped SSR and a named route with
strict CSP. Chrome `158.0.8127.107` loaded Wasm and added a task under the
Browser app's production CSP. Both preview listeners closed after verification.
The [CLI publication record](CLI-042-HOSTED-RECORD.md) covers the independent
release of CLI `0.4.2`.
