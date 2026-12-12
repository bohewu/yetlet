# Yetlet SDK 1.0.0-rc.8 hosted evidence

This Experimental SDK release pairs `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.8` points to candidate
`f4d0b878f6825c0ca04213041a3fe56e448da573` from [PR #163](https://github.com/bohewu/yetlet/pull/163).
The [release readiness record](RELEASE-READINESS.md#sdk-100-rc8-hosted-qualification)
covers source qualification and the unsigned build. This release restores fresh
Serde resolution and adds opt-in TLS policy selection by SNI. See the
[per-name TLS policy guide](../crates/yetlet/guides/server-axum.md#choose-a-key-exchange-policy-per-dns-name).

## Owner-approved publication and registry consumer — 2026-12-13

The workflow commit for signing, independent verification and publication was
`52c6671b56f7c6737edfb4881ee167c6691eb197`. The
[original custody verification](https://github.com/bohewu/yetlet/actions/runs/48996513973),
[independent signature verification](https://github.com/bohewu/yetlet/actions/runs/49000361511)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/49000608632)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.8)
has release ID `479632665` and was published at `2026-12-12T17:10:35Z`.
Independent public readback checked all six GitHub assets and matched both
crates.io index checksums and downloaded archives to the signed release.
Both registry versions are non-yanked.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.8](https://crates.io/crates/yetlet/1.0.0-rc.8) | `6d2ddbb3e2f96fe2adff241b1c27cb18a4743f847c34bcfb667939a924782110` |
| [yetlet-browser 1.0.0-rc.8](https://crates.io/crates/yetlet-browser/1.0.0-rc.8) | `3bcea20146be66cd05029db2434a6091e089a92561403df519cd0753bdd53712` |

Publication result artifact `16627943480` has ZIP SHA-256
`039c59e1d20fe76b64fb4743556ce3e1baab7931f50be729c7bc78cc9a82582a`.
It records accepted registry uploads in Core-then-Browser order and a passing
fresh locked consumer against both public packages.

On Ubuntu 26.04.1 LTS x86-64 with Rust 1.99.0, CLI `0.4.2` was installed with
`cargo install --locked` from crates.io. `yetlet new` generated a Native project
with `--sdk-version 1.0.0-rc.8` and a Browser project whose default resolver
selected the same SDK. Both projects started without a lockfile. Cargo locks
and CLI resolution receipts recorded the exact registry pins and checksums.

The Native app built and served escaped SSR and a named route under strict CSP.
The Browser app passed the Wasm target check and production Vite build.
Google Chrome 159.0.8154.58 loaded Wasm and added a task under the generated
CSP with no observed console errors. Both loopback previews were stopped and
their ports released. The [CLI publication record](CLI-042-HOSTED-RECORD.md)
covers the independent release of CLI `0.4.2`.
