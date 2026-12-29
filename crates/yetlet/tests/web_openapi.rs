#![cfg(not(target_arch = "wasm32"))]

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
    routing::get,
};
use serde_json::Value;
use tower::ServiceExt;
use yetlet::web::openapi::{OpenApiRouter, json_router, routes};

#[utoipa::path(get, path = "/ready", responses((status = 200, body = String)))]
async fn ready() -> &'static str {
    "ready"
}

async fn request(app: &Router, path: &str) -> Response {
    app.clone()
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn success(response: Response) -> Bytes {
    assert_eq!(response.status(), StatusCode::OK);
    to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap()
}

#[tokio::test]
async fn registration_documents_only_selected_handlers_and_serving_is_explicit() {
    let (api, document) = OpenApiRouter::new()
        .routes(routes!(ready))
        .route("/plain", get(|| async { "plain" }))
        .split_for_parts();
    assert_eq!(success(request(&api, "/ready").await).await, "ready");
    assert_eq!(success(request(&api, "/plain").await).await, "plain");
    let export: Value = serde_json::from_str(&document.to_json().unwrap()).unwrap();
    assert_eq!(export["openapi"], "3.1.0");
    let paths = export["paths"].as_object().unwrap();
    assert_eq!(paths.len(), 1);
    assert!(paths["/ready"]["get"]["responses"]["200"].is_object());
    assert_eq!(
        request(&api, "/openapi.json").await.status(),
        StatusCode::NOT_FOUND
    );

    let app = api.nest("/docs", json_router(document));
    let json = request(&app, "/docs/openapi.json").await;
    assert_eq!(json.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        serde_json::from_slice::<Value>(&success(json).await).unwrap(),
        export
    );
    for path in [
        "/openapi.json",
        "/docs/index.html",
        "/docs/swagger-ui-bundle.js",
    ] {
        assert_eq!(request(&app, path).await.status(), StatusCode::NOT_FOUND);
    }
}

#[cfg(feature = "swagger-ui")]
#[tokio::test]
async fn ui_assets_are_local_and_submission_and_oauth_require_opt_in() {
    use yetlet::web::{DEFAULT_CSP, openapi::SwaggerUi};

    let ui = Router::new().nest("/docs", SwaggerUi::new().router());
    assert_eq!(
        request(&ui, "/docs").await.headers()[header::LOCATION],
        "./docs/index.html"
    );
    let index = request(&ui, "/docs/index.html").await;
    assert_eq!(
        index.headers()[header::CONTENT_SECURITY_POLICY],
        DEFAULT_CSP
    );
    let html = String::from_utf8(success(index).await.to_vec()).unwrap();
    assert!(!html.contains("http:") && !html.contains("https:"));
    assert_eq!(html.matches("<script").count(), 2);
    for asset in [
        "swagger-ui-bundle.js",
        "swagger-initializer.js",
        "swagger-ui.css",
        "swagger-controls.css",
        "favicon-32x32.png",
    ] {
        assert!(html.contains(&format!("\"./{asset}\"")));
        assert!(
            !success(request(&ui, &format!("/docs/{asset}")).await)
                .await
                .is_empty()
        );
    }
    for path in [
        "/docs/openapi.json",
        "/docs/swagger-ui-es-bundle.js",
        "/docs/oauth2-redirect.html",
        "/docs/oauth2-redirect.js",
    ] {
        assert_eq!(request(&ui, path).await.status(), StatusCode::NOT_FOUND);
    }
    let config = success(request(&ui, "/docs/swagger-config.json").await).await;
    let config: Value = serde_json::from_slice(&config).unwrap();
    assert_eq!(config["tryItOut"], false);
    assert!(config["clientId"].is_null());

    let client = "public\"</script>";
    let ui = SwaggerUi::new()
        .try_it_out(true)
        .oauth2_pkce(client)
        .router();
    let config = success(request(&ui, "/swagger-config.json").await).await;
    let config: Value = serde_json::from_slice(&config).unwrap();
    assert_eq!(config["tryItOut"], true);
    assert_eq!(config["clientId"], client);
    let initializer = success(request(&ui, "/swagger-initializer.js").await).await;
    let script = std::str::from_utf8(&initializer).unwrap();
    assert!(!script.contains(client));
    assert!(script.contains("persistAuthorization: false"));
    assert!(script.contains("validatorUrl: null"));
    assert!(script.contains("usePkceWithAuthorizationCodeGrant: true"));
    assert!(script.contains("options.supportedSubmitMethods = []"));
    let callback = request(&ui, "/oauth2-redirect.html").await;
    assert_eq!(
        callback.headers()[header::CONTENT_SECURITY_POLICY],
        DEFAULT_CSP
    );
    let callback = String::from_utf8(success(callback).await.to_vec()).unwrap();
    assert!(callback.contains("<script src=\"oauth2-redirect.js\"></script>"));
    assert_eq!(callback.matches("<script").count(), 1);
    assert!(
        !success(request(&ui, "/oauth2-redirect.js").await)
            .await
            .is_empty()
    );
}

#[cfg(feature = "swagger-ui")]
mod mounted {
    use super::*;
    use axum::middleware::{Next, from_fn};
    use url::Url;
    use yetlet::web::{DEFAULT_CSP, openapi::SwaggerUi};

    #[tokio::test]
    async fn nested_scope_resolves_document_config_and_callback_and_accepts_one_policy() {
        let (api, document) = OpenApiRouter::new()
            .routes(routes!(ready))
            .split_for_parts();
        let docs = SwaggerUi::new()
            .try_it_out(true)
            .oauth2_pkce("books-ui")
            .default_scopes(["books.read", "catalog:search"])
            .mount("/developer/docs/", document)
            .unwrap();
        let callback = docs
            .callback_url("https://API.example.test:443/")
            .unwrap()
            .unwrap();
        assert_eq!(
            callback,
            "https://api.example.test/developer/docs/oauth2-redirect.html"
        );

        let scope = docs.into_router();
        let bare = Url::parse("https://api.example.test/developer/docs").unwrap();
        let redirect = request(&scope, bare.path()).await;
        assert_eq!(redirect.status(), StatusCode::TEMPORARY_REDIRECT);
        let index = bare
            .join(redirect.headers()[header::LOCATION].to_str().unwrap())
            .unwrap();
        assert_eq!(index.path(), "/developer/docs/index.html");
        for page in [index.clone(), index.join("./").unwrap()] {
            assert_eq!(
                request(&scope, page.path()).await.headers()[header::CONTENT_SECURITY_POLICY],
                DEFAULT_CSP
            );
            assert_eq!(
                page.join("./oauth2-redirect.html").unwrap().as_str(),
                callback
            );
        }
        let document =
            success(request(&scope, index.join("./openapi.json").unwrap().path()).await).await;
        assert!(
            serde_json::from_slice::<Value>(&document).unwrap()["paths"]["/ready"]["get"]
                .is_object()
        );
        let config = request(&scope, "/developer/docs/swagger-config.json").await;
        assert_eq!(config.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            serde_json::from_slice::<Value>(&success(config).await).unwrap(),
            serde_json::json!({"clientId": "books-ui", "scopes": ["books.read", "catalog:search"], "tryItOut": true})
        );
        let initializer =
            success(request(&scope, "/developer/docs/swagger-initializer.js").await).await;
        let script = std::str::from_utf8(&initializer).unwrap();
        assert!(script.contains("scopes: config.scopes"));
        assert!(script.contains(r#"url: "./openapi.json""#));
        assert!(script.contains(r#"new URL("./oauth2-redirect.html", location.href).href"#));
        let response = request(&scope, Url::parse(&callback).unwrap().path()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_SECURITY_POLICY],
            DEFAULT_CSP
        );

        let app = api.merge(scope.route_layer(from_fn(
            |_: axum::extract::Request, _: Next| async { StatusCode::UNAUTHORIZED },
        )));
        for suffix in [
            "",
            "/",
            "/index.html",
            "/openapi.json",
            "/swagger-config.json",
            "/swagger-initializer.js",
            "/swagger-ui-bundle.js",
            "/swagger-ui.css",
            "/swagger-controls.css",
            "/favicon-32x32.png",
            "/oauth2-redirect.html",
            "/oauth2-redirect.js",
        ] {
            assert_eq!(
                request(&app, &format!("/developer/docs{suffix}"))
                    .await
                    .status(),
                StatusCode::UNAUTHORIZED,
                "{suffix}"
            );
        }
        assert_eq!(success(request(&app, "/ready").await).await, "ready");
        assert_eq!(
            request(&app, "/openapi.json").await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn root_mount_keeps_submission_and_oauth_opt_in() {
        let docs = SwaggerUi::new().mount("/", Default::default()).unwrap();
        assert_eq!(docs.callback_url("https://api.example.test").unwrap(), None);
        let app = docs.into_router();
        for path in ["/", "/index.html", "/openapi.json"] {
            assert_eq!(request(&app, path).await.status(), StatusCode::OK);
        }
        for path in ["/oauth2-redirect.html", "/oauth2-redirect.js"] {
            assert_eq!(request(&app, path).await.status(), StatusCode::NOT_FOUND);
        }
        let config = success(request(&app, "/swagger-config.json").await).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&config).unwrap(),
            serde_json::json!({"clientId": null, "scopes": [], "tryItOut": false})
        );
    }

    #[test]
    fn mount_rejects_ambiguous_paths_and_invalid_oauth_settings() {
        for path in [
            "",
            "docs",
            "//host",
            "//",
            "/docs//",
            "/a//b",
            "/docs/index.html/",
            "/./docs",
            "/docs/..",
            "/%2e",
            "/a?b",
            "/a#b",
            "/a\\b",
            "/{docs}",
            "/{*tail}",
            "/:id",
            "/*rest",
            "/with space",
        ] {
            assert!(
                SwaggerUi::new().mount(path, Default::default()).is_err(),
                "{path}"
            );
        }
        for ui in [
            SwaggerUi::new().oauth2_pkce("  "),
            SwaggerUi::new().oauth2_pkce("a\nb"),
            SwaggerUi::new().default_scopes(["read"]),
            SwaggerUi::new().oauth2_pkce("ui").default_scopes([""]),
            SwaggerUi::new()
                .oauth2_pkce("ui")
                .default_scopes(["read write"]),
            SwaggerUi::new()
                .oauth2_pkce("ui")
                .default_scopes(["read\\"]),
        ] {
            assert!(ui.mount("/docs", Default::default()).is_err());
        }
    }

    #[test]
    fn callback_uses_only_the_supplied_http_origin_and_fixed_prefix() {
        let docs = SwaggerUi::new()
            .oauth2_pkce("ui")
            .mount("/api-v1.2/~dev_docs", Default::default())
            .unwrap();
        assert_eq!(
            docs.callback_url("http://[::1]:3013").unwrap().as_deref(),
            Some("http://[::1]:3013/api-v1.2/~dev_docs/oauth2-redirect.html")
        );
        for origin in [
            "",
            "example.test",
            "file:///docs",
            "ftp://example.test",
            "https://",
            "https:///example.test",
            "https://example.test:99999",
            "https://example.test:bad",
            "https://@example.test",
            "https://user@example.test",
            "https://example.test/extra",
            "https://example.test/..",
            "https://example.test//",
            "https://example.test#frag",
            "https://example.test/?q=1",
            "https://example.test\\",
            "https://ex\nample.test",
        ] {
            assert!(docs.callback_url(origin).is_err(), "{origin}");
        }
    }
}
