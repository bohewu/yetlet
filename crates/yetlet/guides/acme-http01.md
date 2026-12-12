# Automatic certificates with ACME

The experimental feature `acme` enables `web-tls` and
manages DNS identities through HTTP-01. An optional external account binding
(EAB) supplies an account key identifier and decoded MAC key bytes during
account registration.

## Compose the site

Pass explicit HTTP and HTTPS routers. `AcmeHost::http01` reserves
`/.well-known/acme-challenge/{token}` on the plaintext router and returns the
plaintext Web Host and the ACME Host. Add both to the same async `HostGroup`
on a Tokio runtime with I/O and time enabled.

```rust,no_run
use axum::{Router, routing::get};
use yetlet::{HostGroup, acme::{AcmeConfig, AcmeHost}};

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let config = AcmeConfig::new(
        "service.example.test",
        "https://ca.example.test/directory",
        "private-acme-state",
    )?;
    let plaintext = Router::new().route("/health", get(|| async { "ready" }));
    let secure = Router::new().route("/", get(|| async { "hello over HTTPS" }));
    let (http, acme) = AcmeHost::http01(
        config,
        plaintext, "127.0.0.1:8080".parse()?,
        secure, "127.0.0.1:8443".parse()?,
    );
    let status = acme.handle();
    let mut group = HostGroup::new().with_host(http).with_host(acme).build()?;
    assert!(status.status().https_address.is_none());
    group.run_async().await.map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(())
}
```

The CA must be able to fetch the challenge from the requested name. Point
public HTTP port 80 at the plaintext listener when using a public CA.
See the [HTTP-01 specification](https://www.rfc-editor.org/rfc/rfc8555.html#section-8.3).

The state directory contains the account credential, certificate private key,
and durable retry state. Give the application a dedicated, private directory
with an existing parent. Unix directories are created with mode 0700. A
directory is exclusive to one running ACME Host, DNS name and directory URL.
Changing the CA or DNS name requires a different state directory.

The plaintext Host starts serving before issuance. HTTPS starts after a stored
or newly issued identity verifies against the configured name and trust roots.
Renewal replaces the identity for new TLS handshakes. Active connections keep
their established sessions. If an automatic attempt fails, the last failure
category and next retry deadline persist, including before the first successful
issuance. A still-valid certificate can load while the Host waits to retry.
On restart, an expired certificate remains ineligible for HTTPS.

## Serve multiple ACME domains on one HTTPS listener

Use `AcmeHost::http01_sni` with one `AcmeConfig` and private state directory
per name. It returns one plaintext `WebHost` and one certificate Host.
Both belong to the same async `HostGroup`, as in the single-site example.
Forward the original HTTP authority on port 80 to the plaintext router.
HTTP-01 selects the challenge slot by host name before matching its token.

```rust,no_run
use axum::Router;
use std::net::SocketAddr;
use yetlet::{acme::{AcmeConfig, AcmeHost}, web::{WebError, WebHost}};

fn sites(
    a: AcmeConfig,
    b: AcmeConfig,
    http: SocketAddr,
    https: SocketAddr,
    routes: Router,
) -> Result<(WebHost, AcmeHost), WebError> {
    AcmeHost::http01_sni([a, b], Router::new(), http, routes, https)
}
```

The first verified certificate starts the shared listener. Each subsequent
certificate adds or replaces just its own SNI identity. Every name has an
independent issuance timer, account and durable retry deadline. A rejected
order for one name leaves the other sites available and retains any
previously installed certificate. Local state or listener errors fail the
HostGroup. Existing connections keep their negotiated TLS sessions.

`acme.handle_for(name)` reports that site's expiry and most recent failure
and retry deadline. Its HTTPS address appears once the site has an identity
and the shared listener is bound. Clients still verify the validity of the
certificate. `acme.handle()` observes the first configuration. HTTPS routes
are shared, so applications use their Router for HTTP authority routing and
authorization.

## Serve manual and ACME identities on an application-owned listener

`AcmeHost::http01_issuer` is available since SDK `1.0.0-rc.6` under the `acme` feature.
Use it when the application owns the HTTPS listener and needs to add ACME
identities alongside manually provisioned certificates.

1. Start the application's HTTPS listener with its manual identities.
   With `WebTls::reloadable_sni`, keep the reloader in the application code
   that owns the complete SNI map.
2. Call `AcmeHost::http01_issuer(configs, Router::new(), http_address)` with
   unique DNS names and private state directories. An empty router leaves the
   plaintext listener dedicated to HTTP-01. Forward the original HTTP
   authority so the challenge matches both the configured name and its token.
3. Obtain `acme.identity_for(name)` before moving the issuer into the Tokio
   `HostGroup` with the returned plaintext `WebHost`. Only configured names
   in issuer-only mode have an identity handle.
4. Read `current()` for the latest snapshot or await `changed()` for updates.
   Use `domain()`, `certificate_chain_pem()` and `private_key_pem()` to
   add or replace that name in the application's complete SNI map. Submit the
   full map when calling `WebTlsSniReloader::reload` so the manual identities
   stay available. Use `expires_at()` to track the leaf's validity in the
   application.

The first handoff waits for a verified, persisted identity. The issuer checks
the configured DNS name, trust chain, validity period and matching private
key. On restart it rechecks those properties before handing off a cached
identity. A valid cache can supply the identity while the CA is unavailable.
An invalid or expired cache produces no handoff.

`current()` is empty until the first handoff. `changed()` marks the snapshot
seen for that handle, can coalesce updates and returns `None` after issuer
shutdown once the final update is seen. A retained snapshot can outlive the
issuer or the certificate's validity period. Restrict identity handles and PEM
keys to trusted TLS configuration code. The separate status handle carries
expiry, failure category and retry deadline. Its HTTPS address stays empty
because the application owns HTTPS readiness and shutdown.

## Run the example

Build `cargo build -p yetlet --features acme --example acme_http01 --locked`.
The example reads `ACME_DOMAIN`, `ACME_DIRECTORY` and `ACME_STATE_DIR` and
prints public status observations. Set `ACME_HTTP_BIND` and `ACME_HTTPS_BIND`
to select the listen addresses. The defaults are loopback ports 8080 and 8443.
For a private CA, set `ACME_DIRECTORY_ROOT_PEM` and
`ACME_ISSUANCE_ROOT_PEM` to the respective transport and issuance roots.
The platform's trusted roots are the defaults. Set `ACME_EAB_KEY_ID` and
`ACME_EAB_KEY_FILE` together when the CA requires EAB. The file contains
decoded MAC key bytes. For a CA with subscriber terms, set
`ACME_AGREE_TO_TERMS=1` after accepting them.

Run the example with
`cargo run -p yetlet --features acme --example acme_http01 --locked`.
Use `AcmeConfig::with_renew_before` and `with_retry_policy` to select the
renewal lead and retry delays independently. The default backoff starts at
one minute and doubles up to 24 hours.
