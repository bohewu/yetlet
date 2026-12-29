# API-only REST Sample

This native-only sample demonstrates typed JSON CRUD with ordinary Rust handlers, Axum extractors, Yetlet `App`, `RequestContext` middleware and opt-in request correlation. It contains no browser crate, DOM renderer, WASM target or generated asset.

## Run

From the repository root:

```bash
cargo run -p yetlet-rest-api
```

The default listener is `http://127.0.0.1:3001`; override it with `YETLET_REST_LISTEN`.

Inspect these routes:

- `http://127.0.0.1:3001/healthz` — typed health JSON;
- `http://127.0.0.1:3001/api/books` — list and create books;
- `/api/books/{id}` — read, versioned update and delete one book.

Example:

```bash
curl -i http://127.0.0.1:3001/api/books
curl -i -X POST http://127.0.0.1:3001/api/books \
  -H 'content-type: application/json' \
  -d '{"title":"The Rust Book","author":"Rust Project","year":2019}'
```

Mutations accept same-origin browser requests or non-browser clients without an `Origin` header. JSON bodies are limited to 8 KiB. The store is process-local and in-memory; this is not an authentication, persistence, distributed-concurrency or production proxy reference.
 Duplicate or malformed `Origin`/`Host` values fail closed. The comparison intentionally supports direct HTTP only; it is not a forwarded-header or trusted-proxy policy.

Validation, resource and middleware-policy failures on registered handlers use the documented JSON error envelope. Native Axum routing remains visible: an unsupported method on a registered `/api` route returns an empty `405` with API-version, no-store, nosniff and request-id headers; an unregistered path such as `/api/missing` returns an empty `404` with only the globally installed request-id header. Clients must not assume the JSON envelope or API headers for routes that were never registered.

## Export OpenAPI 3.1

```bash
cargo run --locked -p yetlet-rest-api --features openapi -- --export-openapi > openapi.json
```

The export describes `GET` and `POST` on `/api/books`. The sample registers
their handlers and operations together. Health and the individual book routes
remain ordinary Axum routes outside the export. Export mode prints JSON and
exits without opening a listener. Normal startup returns 404 for the docs and
spec paths, even when built with the documentation features.

## Use a custom Swagger prefix in your application

With `swagger-ui` enabled, use the [unified mount](../../crates/yetlet/guides/server-axum.md#mount-swagger-ui-with-oauth)
to serve the UI, OpenAPI JSON and OAuth callback at a common prefix. This
application setup illustrates a loopback origin on port 3013.

```rust
use yetlet::web::openapi::SwaggerUi;

let docs = SwaggerUi::new()
    .oauth2_pkce("books-swagger")
    .default_scopes(["books.read"])
    .try_it_out(true)
    .mount("/developer/docs", document)?;
let callback = docs.callback_url("http://127.0.0.1:3013")?;
let docs_router = docs.into_router();
```

Register `http://127.0.0.1:3013/developer/docs/oauth2-redirect.html` as the
exact callback for the public client. Use `http://127.0.0.1:3013` for the
browser origin if a local test provider requires a Web Origin for CORS. Apply
your application access middleware to `docs_router`, then merge it into your
app. The OpenAPI document advertises the OAuth endpoints and available scopes.
In this example the dialog preselects `books.read` and Try it out is available.
The provider grants scopes and the API checks permission on each request.

## Run Swagger UI with local Keycloak

The checked-in `--keycloak` mode below uses port 3012 and the `/docs` prefix.

Follow [Prepare the issuer](../../crates/yetlet/examples/keycloak/README.md#prepare-the-issuer)
to start the disposable `yetlet` realm on `https://localhost:8443` with a
synthetic `reader` account. Trust the generated CA in the disposable browser
profile and pass its PEM to the sample. The issuer uses HTTPS on `localhost`
and the sample uses HTTP on the fixed IPv4 loopback address.

Set up three OpenID Connect clients in the `yetlet` realm.

| Client | Purpose and settings |
|---|---|
| `yetlet-web` | Confidential client for application sign-in. Use the imported standard flow and the exact redirect URI `http://127.0.0.1:3012/auth/callback`. |
| `books-swagger` | Public client with standard flow and required S256 PKCE. Disable implicit and direct access grants. Use the exact redirect URI `http://127.0.0.1:3012/docs/oauth2-redirect.html` and exact Web Origin `http://127.0.0.1:3012`. |
| `books-api` | Confidential client for token introspection. Disable interactive and direct access grants. |

Keep Keycloak's `basic` default client scope on `books-swagger`. Create
`books.read` and `books.write` as optional client scopes assigned to
`books-swagger`, with **Include in token scope** enabled. Add an audience
mapper to the client's dedicated scope with `books-api` as the included
client audience. Enable it for access tokens and token introspection, and
leave it off for ID tokens.

In the Bash terminal used for issuer setup, enter the `reader` user ID from
Keycloak and the two confidential client secrets at the prompts.

```bash
read -rp 'Reader user ID: ' YT_REST_SUBJECT
read -rsp 'Web client secret: ' YT_OIDC_CLIENT_SECRET
echo
read -rsp 'Introspection client secret: ' YT_OAUTH_INTROSPECTION_SECRET
echo
YETLET_REST_LISTEN=127.0.0.1:3012 \
  YT_REST_ISSUER=https://localhost:8443/realms/yetlet \
  YT_OIDC_PROVIDER_CA="$demo/ca.pem" YT_REST_SUBJECT="$YT_REST_SUBJECT" \
  YT_OIDC_CLIENT_SECRET="$YT_OIDC_CLIENT_SECRET" \
  YT_OAUTH_INTROSPECTION_SECRET="$YT_OAUTH_INTROSPECTION_SECRET" \
  cargo run --locked -p yetlet-rest-api --features swagger-ui -- --keycloak
unset YT_OIDC_CLIENT_SECRET YT_OAUTH_INTROSPECTION_SECRET
```

Visit `http://127.0.0.1:3012/docs/index.html` and choose **Sign in**. The
application sign-in admits the mapped subject to the JSON, UI, assets and
OAuth callback under `/docs`. The books API separately requires a bearer
token from `books-swagger` for the same subject and the scope for each method.
Choose **Authorize**, select only `books.write`, then use **Try it out**.
GET returns 403. POST with the generated example JSON returns 201, and a
blank title returns 422. Reload to clear Swagger authorization. An API request with just
the application session cookie or an invalid bearer token returns 401.

The application serves all UI assets locally. Only the interactive index
allows the exact Keycloak token endpoint in `connect-src`. The OAuth callback
keeps the default CSP. Stop the app with Ctrl+C and follow the issuer guide's
cleanup steps for the container, CA and disposable profile.

## Verify

```bash
cargo test --locked -p yetlet-rest-api --all-targets
cargo test --locked -p yetlet-rest-api --all-targets --features openapi
cargo test --locked -p yetlet-rest-api --all-targets --features swagger-ui
cargo build --locked -p yetlet-rest-api
cargo xtask smoke rest-api
```

Retained scope and dependency evidence is recorded in [M8b verification](../../docs/SAMPLES.md#rest-api-acceptance).

### OpenAPI checkout qualification

On Ubuntu 26.04.1 x86_64, REST tests passed in default, OpenAPI and Swagger UI
configurations (7, 8 and 8). Focused SDK tests passed with OpenAPI and Swagger
UI (1 and 2), and the OpenAPI doctest passed. Feature graph checks covered
native Web, default Core and the Browser target. The REST body limit and
mutation origin policy passed regression coverage.

Chrome 159.0.8154.112 with Keycloak 26.8.4 qualified the local checkout over
`efc30ae5` (REST binary SHA-256
`bf55df8b2009184f40814f7b061ad60258a05292a78a66c3b4b14f808b7126c8`).
Anonymous requests to ten protected documentation paths returned 303. After
sign-in, the UI and OpenAPI 3.1.0 JSON returned 200. Tab navigation reached
**Authorize** and the write scope checkbox, and the public client completed
the S256 token exchange (200). The API returned 403 for insufficient scope,
201 for a valid creation, 422 for an invalid request and 401 for cookie-only
or invalid-token requests. The UI used memory-only token state and the first
API request after reload returned 401. Assets stayed same-origin. The normal
UI and callback flow recorded zero CSP violations. A separate deliberate
inline script probe was blocked. This evidence covers the local checkout.
Registry publication and deployed verification remain separate.
