# Container delivery for @NAME@

The plain Web/HTML service uses its exact crates.io SDK and generated Cargo.lock.
Generation checks the plain service sources, public settings, SDK resolution
receipt and locked dependency identities. Run the image build separately.

1. Freeze writers and use two protected, physically separate directories for
   the generated configuration (DIR) and a new empty app export (APP_EXPORT).
   Keep both outside the live project. Never recursively copy the project.
2. For every entry in `app-src-source-paths` in `build-context-inventory.json`,
   copy only the mapped project file to its named app-src destination. Copy
   DIR/app-src.dockerignore to APP_EXPORT/.dockerignore. Keep the original
   lock bytes. The generated manifest in DIR/cargo-overlay retains the exact
   registry declaration. All SDK sources come from the locked registry build.
3. Physically enumerate each context including hidden entries. Check every file
   against its inventoried byte count and SHA-256, including
   `generated_files_except_inventory` in DIR. In APP_EXPORT allow only the exact
   `app-src` files and their parent directories. Keep only generated files in
   DIR. Reject links, special files and untrusted writable files or ancestry.
   The receipt, live checkout, credentials, dotenv files and build caches stay
   outside both contexts. Regenerate if any inspected input changes.
4. Replace the placeholders with verified local paths and an explicit image tag.

```text
docker buildx build --platform linux/amd64 --build-context "app-src=APP_EXPORT" --file "DIR/Dockerfile" --tag "LOCAL_IMAGE:TAG" --load "DIR"
```

The builder runs Cargo metadata and a release build with `--locked`. Base images
and crates.io downloads may require network access. The runtime uses a non-root
exec entrypoint on port 8080, serves readiness at `/health/ready` and handles
SIGTERM. Use this image for Compose or Kubernetes configuration.
