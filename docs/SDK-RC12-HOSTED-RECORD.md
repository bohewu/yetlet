# Yetlet SDK 1.0.0-rc.12 hosted evidence

This Experimental SDK includes `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.12` identifies candidate
`9c9bf2f034256016ec7ad4ba8e9f232ad0bbbcff` from [PR #184](https://github.com/bohewu/yetlet/pull/184).
The [qualification record](RELEASE-READINESS.md#sdk-100-rc12-candidate-qualification)
covers the opt-in Jobs Dashboard, persistent job retry and their authorization and storage scope.

## Owner-approved publication and registry consumer — 2026-12-27

The accepted signer and publication source is `4d58c82d6be18bc6aebd314624b6e6e45992c744`.
[Original evidence readback](https://github.com/bohewu/yetlet/actions/runs/52098208237),
[frozen preparation](https://github.com/bohewu/yetlet/actions/runs/52099075799),
[signing](https://github.com/bohewu/yetlet/actions/runs/52099449885),
[independent verification](https://github.com/bohewu/yetlet/actions/runs/52099640407)
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/52099848003)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.12)
has release ID `499447843` and was published at `2026-12-27T11:14:28Z`.

Independent anonymous downloads verified all six GitHub assets. Both crates.io
index entries were non-yanked and the registry archives matched the verified
GitHub bytes and signed package subjects.

| Package | Bytes | SHA-256 |
| --- | ---: | --- |
| [yetlet 1.0.0-rc.12](https://crates.io/crates/yetlet/1.0.0-rc.12) | 692619 | `24fcc86bc4f606ce503651c38ba611fdae436dc8996dfb484cbc4a1505f9145e` |
| [yetlet-browser 1.0.0-rc.12](https://crates.io/crates/yetlet-browser/1.0.0-rc.12) | 54312 | `12995abec437ad830aabfef4184baec0925dc67d983636fe42429d43263ef203` |

Publication result artifact `17971773639` has ZIP SHA-256
`48ad0a947a23e4c58a0514681c92e4e4d326d572c78fdfe1eb003bcc655f66b9`.
The publisher's registry-only consumer passed with both exact SDK versions and
lock SHA-256 `2c9091b04098dc7b52cfb86058cb09d4dae447a024842487a552ed8e72b1e91b`.
A separate project with a fresh Cargo home resolved both exact index checksums,
ran a Native SQLite Jobs consumer and built a Browser Wasm consumer.

## Reader consumer verification

On Linux x86-64 with Rust 1.99.0, the registry-installed CLI `0.4.4`
created native and Browser apps with explicit SDK rc.12 pins. Its default
resolver also selected rc.12. The generated locks and resolution receipts
matched the published crates.io checksums.
The Native preview served escaped SSR and its named route with strict CSP.
The Browser app passed the frozen Wasm build and TypeScript check. Chrome
loaded Wasm and added a task with zero observed console errors or failed
responses. Both previews and Chrome exited and released their ports.

The separate static reference exported ten files including its Wasm island.
The local Reader preview exported fifteen files. The Reader and static
reference locks changed only the two SDK versions and registry checksums.
