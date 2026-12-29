# Yetlet SDK 1.0.0-rc.13 hosted evidence

This Experimental SDK includes `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.13` identifies candidate
`ba70cb17f1378ec2aa6ae6a21192eae637e42d92` from [PR #190](https://github.com/bohewu/yetlet/pull/190).
The [qualification record](RELEASE-READINESS.md#sdk-100-rc13-candidate-qualification)
covers OpenAPI 3.1, Swagger UI with S256 PKCE, the OIDC dependency update,
archive audits and clean candidate consumers.

## Owner-approved publication and registry consumer — 2026-12-29

The signer, verifier and publication source is `27c264178b1946583843908389923cc5d4e25b84`.
[Original evidence readback](https://github.com/bohewu/yetlet/actions/runs/52459802712),
[frozen preparation](https://github.com/bohewu/yetlet/actions/runs/52461822167),
[signing](https://github.com/bohewu/yetlet/actions/runs/52462780498),
[independent verification](https://github.com/bohewu/yetlet/actions/runs/52462992493)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/52463233440)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.13)
has release ID `501930828` and was published at `2026-12-29T06:21:08Z`.

Independent anonymous requests downloaded all six GitHub assets. The crates.io
index entries were non-yanked. Both registry archives match the frozen signed
package subjects and the downloaded GitHub archives.

| Package | Bytes | SHA-256 |
| --- | ---: | --- |
| [yetlet 1.0.0-rc.13](https://crates.io/crates/yetlet/1.0.0-rc.13) | 702795 | `60d6b202ec725ab9c4d42b3c9680ad77ef2c5d422a45d01822be8412b6642cfe` |
| [yetlet-browser 1.0.0-rc.13](https://crates.io/crates/yetlet-browser/1.0.0-rc.13) | 54310 | `cef066b71acd517989b2bd1db9ee80b7aca2f43992d619b3bcef70133302a4a9` |

Publication result artifact `18119109407` has ZIP SHA-256
`b8170dda89cccd101eec7c6af894df8bd10025e81df5c78dd00216891cff9a27`. The publisher's registry-only consumer passed with
both exact SDK versions and lock SHA-256 `aa92b780334cc40774991feeb5a59596502ad07be4346ae72823404efdb4b111`.
A separate project with a fresh Cargo home fetched both packages from crates.io
and matched their checksums. The native consumer ran an OpenAPI and Swagger mount
check and constructed SQLite Jobs values. The Browser consumer built for
`wasm32-unknown-unknown`. The native OIDC dependency tree resolved `rsa 0.10.0`.

## Reader consumer verification

The registry-installed CLI `0.4.4` created Native and Browser applications
with explicit SDK rc.13 pins. Its default resolver also selected rc.13.
Generated locks and SDK resolution receipts matched the published checksums.
The Native preview served escaped SSR and its named route with CSP. The Browser
app passed its frozen Wasm build and TypeScript check. Chrome loaded Wasm and
added a task without observed console errors or failed responses.

The static reference exported ten files including its Wasm island. The local
Reader preview exported fifteen files. The Reader and static reference locks
changed only the two SDK versions and registry checksums.
