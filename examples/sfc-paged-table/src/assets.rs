//! Read an optional build once at startup. Only the named files get routes.
use std::{fs, path::Path};

use axum::{Router, body::Bytes, http::header, routing::get};
use sha2::{Digest, Sha256};

pub fn bundle(root: &Path, kind: &str, names: &[&str]) -> Option<(String, Router)> {
    let directory = root.join(kind);
    let version = fs::read_to_string(directory.join("manifest")).ok()?;
    let version = version.trim_end();
    if version.len() != 64 || !version.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let base = format!("/assets/{kind}/{version}");
    let mut hash = Sha256::new();
    let mut router = Router::new();
    for name in names {
        let bytes = Bytes::from(fs::read(directory.join(version).join(name)).ok()?);
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(&bytes);
        let mime = match name.rsplit('.').next()? {
            "wasm" => "application/wasm",
            "js" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            _ => return None,
        };
        router = router.route(
            &format!("{base}/{name}"),
            get(move || async move {
                (
                    [
                        (header::CONTENT_TYPE, mime),
                        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                    ],
                    bytes,
                )
            }),
        );
    }
    (format!("{:x}", hash.finalize()) == version).then_some((base, router))
}
