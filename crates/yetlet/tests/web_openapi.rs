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
