//! Revisioned configuration values on native and Wasm targets.
//!
//! Select the independent `config-revision` feature for pure scoped revision,
//! typed intent and preview operations. Native startup loading and secret
//! binding require their existing native capabilities.

#[path = "revision.rs"]
pub mod revision;
