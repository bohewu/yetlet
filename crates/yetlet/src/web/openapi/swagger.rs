use crate::web::DEFAULT_CSP;
use axum::{
    Json, Router,
    extract::OriginalUri,
    http::{StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use serde_json::json;
use std::sync::Arc;
use utoipa_swagger_ui::{Config, serve};

const INDEX: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Swagger UI</title>
<link rel="icon" href="./favicon-32x32.png">
<link rel="stylesheet" href="./swagger-ui.css">
<link rel="stylesheet" href="./swagger-controls.css">
<script defer src="./swagger-ui-bundle.js"></script>
<script defer src="./swagger-initializer.js"></script>
</head>
<body><main id="swagger-ui"></main></body>
</html>"#;

/// Same-origin, vendored Swagger UI. No routes exist until explicitly mounted.
///
/// Merge [`super::json_router`] with [`Self::router`] under the same prefix.
/// Protect the entire scope with application middleware. Only serve trusted
/// documents and approved OAuth endpoints to interactive users.
#[derive(Default)]
pub struct SwaggerUi {
    try_it_out: bool,
    client_id: Option<String>,
}

impl SwaggerUi {
    /// Start with request submission disabled and no OAuth client.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allow users to select Try it out. The API must still authorize each request.
    pub fn try_it_out(mut self, enabled: bool) -> Self {
        self.try_it_out = enabled;
        self
    }

    /// Configure a public client for Swagger UI's Authorization Code flow with
    /// PKCE. Register the sibling `oauth2-redirect.html` as its exact redirect.
    /// A cross-origin token endpoint requires application approval in the
    /// index response's CSP `connect-src` and a compatible IdP CORS policy.
    pub fn oauth2_pkce(mut self, client_id: impl Into<String>) -> Self {
        self.client_id = Some(client_id.into());
        self
    }

    /// Serve the UI at `/index.html` and its local assets. The document remains
    /// a separate mount. Browser authorization is never persisted by this UI.
    pub fn router(self) -> Router {
        let config = Json(json!({
            "tryItOut": self.try_it_out,
            "clientId": self.client_id,
        }));
        let mut router = Router::new()
            .route("/", get(index))
            .route("/index.html", get(index))
            .route(
                "/swagger-config.json",
                get(([(header::CACHE_CONTROL, "no-store")], config)),
            )
            .route(
                "/swagger-initializer.js",
                get((
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("swagger-initializer.js"),
                )),
            )
            .route(
                "/swagger-controls.css",
                get((
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("swagger-controls.css"),
                )),
            );

        // Register only these exact paths, without a wildcard or a remote fallback.
        for name in [
            "swagger-ui-bundle.js",
            "swagger-ui.css",
            "favicon-32x32.png",
        ] {
            router = router.route(&format!("/{name}"), get(move || asset(name)));
        }
        if self.client_id.is_some() {
            router = router
                .route("/oauth2-redirect.js", get(|| asset("oauth2-redirect.js")))
                .route(
                    "/oauth2-redirect.html",
                    get(|| async {
                        (
                            [
                                (header::CONTENT_SECURITY_POLICY, DEFAULT_CSP),
                                (header::CACHE_CONTROL, "no-store"),
                                (header::REFERRER_POLICY, "no-referrer"),
                            ],
                            asset("oauth2-redirect.html").await,
                        )
                    }),
                );
        }
        router
    }
}

async fn index(OriginalUri(uri): OriginalUri) -> Response {
    // Axum's nested root can be reached without a trailing slash. Resolve
    // relative assets from the documentation directory in that case too.
    let last = uri.path().rsplit('/').next().unwrap_or_default();
    if !last.is_empty() && last != "index.html" {
        return Redirect::temporary(&format!("./{last}/index.html")).into_response();
    }
    (
        [
            (header::CONTENT_SECURITY_POLICY, DEFAULT_CSP),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(INDEX),
    )
        .into_response()
}

async fn asset(name: &'static str) -> Response {
    let Ok(Some(file)) = serve(name, Arc::new(Config::default())) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut response = ([(header::CONTENT_TYPE, file.content_type)], file.bytes).into_response();
    if file.gzpipped {
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, "gzip".parse().unwrap());
    }
    response
}
