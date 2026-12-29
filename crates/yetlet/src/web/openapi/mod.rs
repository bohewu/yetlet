//! Selected Axum handlers and their OpenAPI 3.1 description.
//!
//! Enable `openapi` and use Axum 0.8 and utoipa 6 in the application. The
//! upstream macros refer to `axum` and `utoipa` by name. Use [`routes!`] once
//! per path with [`OpenApiRouter::routes`]. Ordinary Axum routes are excluded.
//!
//! ```
//! use yetlet::web::openapi::{OpenApiRouter, json_router, routes};
//!
//! #[utoipa::path(get, path = "/ping", responses((status = 200, body = String)))]
//! async fn ping() -> &'static str { "ready" }
//!
//! let (api, document) = OpenApiRouter::<()>::new()
//!     .routes(routes!(ping))
//!     .split_for_parts();
//! let exported = document.to_json().unwrap();
//! let app = api.nest("/docs", json_router(document));
//! ```
//!
//! The optional `swagger-ui` feature adds a UI that can mount its own document.
//! Apply your application's access policy to all documentation routes.

use axum::{Json, Router, http::header, routing::get};
pub use utoipa;
pub use utoipa_axum::{router::OpenApiRouter, routes};

#[cfg(feature = "swagger-ui")]
mod swagger;
#[cfg(feature = "swagger-ui")]
pub use swagger::{SwaggerError, SwaggerMount, SwaggerUi};

/// Serve the supplied document at `GET /openapi.json` within the chosen scope.
pub fn json_router(document: utoipa::openapi::OpenApi) -> Router {
    Router::new().route(
        "/openapi.json",
        get(([(header::CACHE_CONTROL, "no-store")], Json(document))),
    )
}
