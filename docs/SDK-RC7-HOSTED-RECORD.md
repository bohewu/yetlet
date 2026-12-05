# Yetlet SDK 1.0.0-rc.7 hosted evidence

This Experimental SDK release pairs `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.7` points to product candidate
`8a8e28582b85f50c0be9fe4c05dd0bcfd12fcec0` from
[PR #158](https://github.com/bohewu/yetlet/pull/158). The
[release readiness record](RELEASE-READINESS.md#sdk-100-rc7-hosted-qualification)
records the unsigned build and source qualification. This release adds typed
View placements to the experimental build-time `sfc` feature. Its source tag
includes an app-owned [paged table example](https://github.com/bohewu/yetlet/blob/v1.0.0-rc.7/examples/sfc-paged-table/README.md)
with optional Wasm and Vue trackers.

## Owner-approved publication and registry consumer — 2026-12-05

The workflow commit for signing, independent verification and publication was
`dbffab1ad0ea489a75ed9260296de3db886ab5d0`. The
[original custody verification](https://github.com/bohewu/yetlet/actions/runs/47533367550),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/47534925225)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/47535259523)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.7)
has release ID `470408742` and was published at `2026-12-05T15:22:38Z`.
Independent public readback verified all six GitHub assets and matched the
approved package checksums to both the crates.io index and downloaded archives.
Both registry versions are non-yanked.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.7](https://crates.io/crates/yetlet/1.0.0-rc.7) | `7d8f564bf4a0cad75b5a8f49fdc7fc49de97c279c1414a9b7f806e8c3cf91203` |
| [yetlet-browser 1.0.0-rc.7](https://crates.io/crates/yetlet-browser/1.0.0-rc.7) | `5cc1569ab74000bd2aa99feb1c0261126104b81db0a54d6299483355fcbb4671` |

Publication result artifact `15938379750` has ZIP SHA-256
`54011791f1a4e94cb2cad88c28602eba292d43d33b2238dd8397ae7c74a82d61`.
It records accepted registry uploads in Core-then-Browser order and a passing
fresh locked consumer check against both exact versions from crates.io.

On Ubuntu 26.04.1 LTS x86-64 with Rust 1.99.0, CLI `0.4.2` installed from
crates.io generated a Native project with `--sdk-version 1.0.0-rc.7` and a
Browser project whose default resolver selected the same SDK. The generated
locks and SDK receipts recorded the exact registry selection. The native
build and the Browser production Wasm/Vite build passed. The Native app
served escaped SSR and a named route under strict CSP. Chrome
`158.0.8127.107` loaded Wasm and added a task under the Browser app's
production CSP with no console errors. Both preview listeners closed after
verification. A separate Core registry consumer compiled a trusted SFC at
build time and verified slot order, escaped cell text and empty rows.
The [CLI publication record](CLI-042-HOSTED-RECORD.md) covers the independent
release of CLI `0.4.2`.
