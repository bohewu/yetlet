use crate::web::DEFAULT_CSP;
use axum::{
    Json, Router,
    extract::OriginalUri,
    http::{StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use serde_json::json;
use std::{fmt, sync::Arc};
use url::Url;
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
/// Use [`Self::mount`] for a combined UI and JSON scope, or merge
/// [`super::json_router`] with [`Self::router`] under the same prefix.
/// Protect the entire scope with application middleware. Only serve trusted
/// documents and approved OAuth endpoints to interactive users.
#[derive(Default)]
pub struct SwaggerUi {
    try_it_out: bool,
    client_id: Option<String>,
    scopes: Vec<String>,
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

    /// Preselect individual OAuth scope tokens in the authorization dialog.
    /// Defaults to none. The application owns the advertised scopes and API checks.
    pub fn default_scopes(mut self, scopes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.scopes = scopes.into_iter().map(Into::into).collect();
        self
    }

    /// Mount the UI, document and optional PKCE callback together. Supply the
    /// full public path, such as `/developer/docs`, with an optional trailing slash.
    /// Use `/` or literal URL-unreserved segments without dot segments or a
    /// final `index.html`. Merge the resulting router at the application root.
    pub fn mount(
        self,
        prefix: &str,
        document: utoipa::openapi::OpenApi,
    ) -> Result<SwaggerMount, SwaggerError> {
        let path = prefix.strip_suffix('/').unwrap_or(prefix);
        if prefix != "/"
            && (!path.starts_with('/')
                || path.ends_with("/index.html")
                || path[1..].split('/').any(|segment| {
                    matches!(segment, "" | "." | "..")
                        || !segment.bytes().all(|b| {
                            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')
                        })
                }))
        {
            return Err(SwaggerError("expected a fixed Swagger UI directory path"));
        }
        if self
            .client_id
            .as_ref()
            .is_some_and(|id| id.trim().is_empty() || id.contains(char::is_control))
            || (self.client_id.is_none() && !self.scopes.is_empty())
        {
            return Err(SwaggerError("expected a nonempty public OAuth client ID"));
        }
        // RFC 6749 section 3.3: each entry must be one scope-token.
        if self.scopes.iter().any(|scope| {
            scope.is_empty()
                || !scope
                    .bytes()
                    .all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
        }) {
            return Err(SwaggerError("expected individual OAuth scope tokens"));
        }

        let callback = self
            .client_id
            .as_ref()
            .map(|_| format!("{path}/oauth2-redirect.html"));
        let scope = self.router().merge(super::json_router(document));
        let router = if path.is_empty() {
            scope
        } else {
            // Axum nests the inner root at the bare prefix only.
            Router::new()
                .nest(path, scope)
                .route(&format!("{path}/"), get(index))
        };
        Ok(SwaggerMount { router, callback })
    }

    /// Serve the UI at `/index.html` and its local assets. The document remains
    /// a separate mount. Browser authorization is never persisted by this UI.
    pub fn router(self) -> Router {
        let config = Json(json!({
            "tryItOut": self.try_it_out,
            "clientId": self.client_id,
            "scopes": self.scopes,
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

/// Configuration error from [`SwaggerUi::mount`] or [`SwaggerMount::callback_url`].
#[derive(Debug)]
pub struct SwaggerError(&'static str);

impl fmt::Display for SwaggerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for SwaggerError {}

/// A complete documentation scope with its optional OAuth callback.
#[derive(Debug)]
pub struct SwaggerMount {
    router: Router,
    callback: Option<String>,
}

impl SwaggerMount {
    /// Return the exact redirect URI for registration, or `None` without PKCE.
    /// Pass the trusted HTTP(S) origin from which the browser loads this scope,
    /// without credentials, path, query or fragment. No request headers are used.
    pub fn callback_url(&self, public_origin: &str) -> Result<Option<String>, SwaggerError> {
        let Some(path) = &self.callback else {
            return Ok(None);
        };
        const INVALID: SwaggerError = SwaggerError("expected a public HTTP(S) origin");
        // Reject paths and userinfo before browser-style parsing can normalize
        // them away (for example, a dot segment or an empty username).
        let (scheme, authority) = public_origin
            .strip_suffix('/')
            .unwrap_or(public_origin)
            .split_once("://")
            .ok_or(INVALID)?;
        if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
            || authority.contains(['/', '\\', '@', '?', '#'])
            || authority.ends_with(':')
            || authority.contains(char::is_control)
            || authority.contains(char::is_whitespace)
        {
            return Err(INVALID);
        }
        let origin = Url::parse(public_origin)
            .map_err(|_| INVALID)?
            .origin()
            .ascii_serialization();
        Ok(Some(format!("{origin}{path}")))
    }

    /// Apply application middleware to this router before merging it into the app.
    pub fn into_router(self) -> Router {
        self.router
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
