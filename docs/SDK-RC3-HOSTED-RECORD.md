# Yetlet SDK 1.0.0-rc.3 hosted evidence

This Experimental SDK release pairs `yetlet` and `yetlet-browser` and requires
Rust 1.99 or newer. Tag `v1.0.0-rc.3` points to product source
`a8051f502291c8c265f46cb8c7cf7f75a6338924` from
[PR #141](https://github.com/bohewu/yetlet/pull/141). The
[release readiness record](RELEASE-READINESS.md#sdk-100-rc3-hosted-qualification)
records the unsigned build and scope of the earlier consumer rehearsal.

## Owner-approved publication and registry consumer — 2026-12-03

The [original custody verification](https://github.com/bohewu/yetlet/actions/runs/47010556028),
[signature verification](https://github.com/bohewu/yetlet/actions/runs/47012414468),
and [owner-approved publication](https://github.com/bohewu/yetlet/actions/runs/47012938919)
passed. The [GitHub prerelease](https://github.com/bohewu/yetlet/releases/tag/v1.0.0-rc.3)
and crates.io delivered the same approved archives. Publication receipt
artifact `15677071098` records accepted uploads and checksum readback for Core
followed by Browser, then a fresh locked consumer of both exact registry versions.
Both registry versions are non-yanked.

| Package | SHA-256 |
| --- | --- |
| [yetlet 1.0.0-rc.3](https://crates.io/crates/yetlet/1.0.0-rc.3) | `ada5afb713f5528ae23468256da71170a66429ede86f70941d7697ef3bb8e570` |
| [yetlet-browser 1.0.0-rc.3](https://crates.io/crates/yetlet-browser/1.0.0-rc.3) | `f76dd73dd58717a748dbe89aed854e194fb880ab23378fc047bf850dad3ef661` |

Independent downloads confirmed that the crates.io index, crates.io archives,
and GitHub assets match the signed archive hashes. On Linux x86-64, CLI 0.4.2
installed from crates.io created a native app with an explicit RC.3 pin and a
Browser app with default SDK selection. Both locked builds passed using the
published checksums. The native app returned escaped SSR and the named route.
Chrome loaded the Browser app's Wasm and added a task. Both preview listeners
closed after the checks. The
[CLI publication record](CLI-042-HOSTED-RECORD.md) covers the separate
CLI 0.4.2 release.
