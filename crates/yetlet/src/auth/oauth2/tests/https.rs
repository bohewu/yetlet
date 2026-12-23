use super::*;
use crate::{
    HostGroup,
    composition::StartStatus,
    web::{WebDriver, WebHost, WebTls},
};
use axum::{Json, http::HeaderMap, routing::post};
use serde_json::Value;
use std::{future::poll_fn, sync::Mutex};

async fn provider(router: Router, exercise: impl AsyncFnOnce(String, String)) {
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let pem = cert.cert.pem();
    let tls = WebTls::fixed(pem.as_bytes(), cert.signing_key.serialize_pem().as_bytes()).unwrap();
    let web = WebHost::new(router)
        .with_tls(tls)
        .with_driver(WebDriver::CallerRuntime)
        .with_address("127.0.0.1:0");
    let handle = web.handle();
    let mut group = HostGroup::new().with_host(web).build().unwrap();
    let stop = group.shutdown_handle();
    tokio::time::timeout(Duration::from_secs(30), async {
        assert_eq!(
            poll_fn(|cx| group.poll_start(cx)).await,
            StartStatus::Running
        );
        let address = handle.local_addr().unwrap();
        let exchange = async {
            exercise(format!("https://{address}"), pem).await;
            stop.request_shutdown();
        };
        let (result, ()) = tokio::join!(group.run_async(), exchange);
        result.unwrap();
        assert!(!handle.is_admitting() && !handle.is_ready());
        std::net::TcpListener::bind(address).unwrap();
    })
    .await
    .unwrap();
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::test]
async fn service_grants_require_bearer_and_finite_lifetime() {
    let random_token = || ::oauth2::CsrfToken::new_random().into_secret();
    let access = random_token();
    let reply = Arc::new(Mutex::new(json!({
        "access_token":access,"token_type":"Bearer","expires_in":60,"scope":"read write",
        "refresh_token":random_token(), "id_token":random_token()
    })));
    let response = reply.clone();
    let router = Router::new().route(
        "/token",
        post(move |headers: HeaderMap, body: String| async move {
            assert_eq!(headers[header::AUTHORIZATION], "Basic aWQ6Zml4dHVyZQ==");
            assert_eq!(body, "grant_type=client_credentials&scope=read+write");
            Json(response.lock().unwrap().clone())
        }),
    );
    provider(router, async |origin, ca| {
        let config = serde_json::from_value(json!({
            "client_id":"id","client_secret_ref":"reference","token_endpoint":format!("{origin}/token"),
            "provider_ca_pem":ca,"scopes":["read","write"]
        })).unwrap();
        let client = ClientCredentials::new(config, &secrets()).await.unwrap();
        let started = Instant::now();
        let token = client.acquire().await.unwrap();
        assert!(token.secret() == access);
        assert!(token.expires_at() >= started + Duration::from_secs(60));
        assert!(token.expires_at() <= Instant::now() + Duration::from_secs(60));
        assert_eq!(format!("{token:?}"), "ServiceAccessToken([REDACTED])");
        let initial = reply.lock().unwrap().clone();
        for (name, value) in [
            ("expires_in",json!(0)),("expires_in",json!(null)),("expires_in",json!(u64::MAX)),
            ("access_token",json!("bad token")),("token_type",json!("MAC")),("scope",json!("one  two"))
        ] {
            let mut invalid = initial.clone();
            invalid[name] = value;
            *reply.lock().unwrap() = invalid;
            assert_eq!(client.acquire().await.unwrap_err(), InvalidToken);
        }
        *reply.lock().unwrap() = json!({"error":"invalid_client","error_description":"private"});
        assert_eq!(client.acquire().await.unwrap_err(), Unavailable);
    }).await;
}

fn metadata() -> Value {
    json!({"iss":"https://issuer.test","aud":["api","other"],"sub":"subject","client_id":"service",
        "iat":now()-10,"nbf":now()-10,"exp":now()+300,"scope":"read write"})
}

#[tokio::test]
async fn opaque_introspection_is_per_request_and_application_policy_remains_required() {
    let mut initial = metadata();
    initial["active"] = json!(true);
    initial["token_type"] = json!("bearer");
    let reply = Arc::new(Mutex::new((StatusCode::OK, Json(initial.clone()))));
    let response = reply.clone();
    let router = Router::new().route("/introspect", post(move |headers: HeaderMap, body: String| async move {
        assert!(!headers.contains_key(header::AUTHORIZATION));
        assert_eq!(body,"token=opaque%2Btoken&token_type_hint=access_token&client_id=id&client_secret=fixture");
        response.lock().unwrap().clone()
    }));
    provider(router, async |origin, ca| {
        let config = serde_json::from_value(json!({
            "issuer":"https://issuer.test","audience":"api","provider_ca_pem":ca,
            "validation":{"mode":"introspection","endpoint":format!("{origin}/introspect"),
            "client_id":"id","client_secret_ref":"reference","client_auth":"client_secret_post"}
        }))
        .unwrap();
        let api = ResourceServer::new(config, &secrets()).await.unwrap();
        let token = api.validate("opaque+token").await.unwrap();
        assert_eq!(token.principal().issuer(), "https://issuer.test");
        assert_eq!(token.principal().subject(), "subject");
        assert_eq!(token.principal().authentication_name(), "oauth2");
        assert_eq!(token.principal().tenant(), None);
        assert_eq!(token.client_id(), "service");
        assert_eq!(token.scopes(), ["read", "write"]);
        assert!(token.expires_at() > SystemTime::now());
        assert_eq!(format!("{token:?}"), "VerifiedAccessToken([REDACTED])");
        let routes = api.protect(
            Router::new()
                .route(
                    "/api",
                    get(
                        |identity: Authenticated, token: VerifiedAccessToken| async move {
                            assert!(identity.principal().same_identity(token.principal()));
                            "ok"
                        },
                    ),
                )
                .route(
                    "/admin",
                    get(|token: VerifiedAccessToken| async move {
                        assert!(token.scopes().iter().any(|s| s == "write"));
                        StatusCode::FORBIDDEN
                    }),
                ),
        );
        let request = |path: &'static str| {
            routes.clone().oneshot(
                HttpRequest::get(path)
                    .header(header::AUTHORIZATION, "bEaReR opaque+token")
                    .body(Body::empty())
                    .unwrap(),
            )
        };
        let response = request("/api").await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 64)
                .await
                .unwrap(),
            "ok"
        );
        assert_eq!(
            request("/admin").await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        for (name, value) in [
            ("active", json!(false)),
            ("token_type", json!("refresh_token")),
            ("iss", json!("other")),
            ("aud", json!("other")),
            ("exp", json!(now())),
            ("iat", json!(now() + 60)),
            ("nbf", json!(null)),
            ("cnf", json!(null)),
            ("client_id", json!("")),
            ("scope", json!("read  write")),
        ] {
            let mut invalid = initial.clone();
            invalid[name] = value;
            *reply.lock().unwrap() = (StatusCode::OK, Json(invalid));
            assert_eq!(
                request("/api").await.unwrap().status(),
                StatusCode::UNAUTHORIZED,
                "{name}"
            );
        }
        for status in [StatusCode::UNAUTHORIZED, StatusCode::SERVICE_UNAVAILABLE] {
            *reply.lock().unwrap() = (status, Json(json!({"error":"private"})));
            let response = request("/api").await.unwrap();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert!(
                axum::body::to_bytes(response.into_body(), 64)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    })
    .await;
}

// The SDK's optional signing feature supplies ephemeral test keys only.
#[cfg(feature = "signing")]
#[tokio::test]
async fn jwt_checks_access_profile_signature_and_fresh_unique_provider_keys() {
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, jwk::Jwk};
    fn keypair() -> (EncodingKey, Value) {
        let rsa = openssl::rsa::Rsa::generate(2048).unwrap();
        let key = EncodingKey::from_rsa_der(&rsa.private_key_to_der().unwrap());
        let mut public = json!(Jwk::from_encoding_key(&key, Algorithm::RS256).unwrap());
        public["kid"] = json!("current");
        public["use"] = json!("sig");
        public["key_ops"] = json!(["verify"]);
        (key, public)
    }
    let (first, jwk) = keypair();
    let (second, rotated) = keypair();
    let reply = Arc::new(Mutex::new((StatusCode::OK, Json(json!({"keys":[jwk]})))));
    let response = reply.clone();
    let router = Router::new().route(
        "/keys",
        get(move || async move { response.lock().unwrap().clone() }),
    );
    provider(router, async |origin, ca| {
        let config = serde_json::from_value(json!({
            "issuer":"https://issuer.test","audience":"api","provider_ca_pem":ca,
            "validation":{"mode":"jwt","jwks_uri":format!("{origin}/keys")}
        }))
        .unwrap();
        let api = ResourceServer::new(config, &SettingsSecrets::new(Default::default()))
            .await
            .unwrap();
        let mut header = Header::new(Algorithm::RS256);
        header.typ = Some("application/AT+JWT".into());
        header.kid = Some("current".into());
        let mut claims = metadata();
        claims["jti"] = json!("example");
        let token = encode(&header, &claims, &first).unwrap();
        let verified = api.validate(&token).await.unwrap();
        assert_eq!(verified.client_id(), "service");
        assert_eq!(verified.scopes(), ["read", "write"]);
        for (name, value) in [
            ("iss", json!("other")),
            ("aud", json!("other")),
            ("sub", json!("")),
            ("client_id", json!("")),
            ("jti", json!("")),
            ("exp", json!(now())),
            ("iat", json!(now() + 60)),
            ("nbf", json!(now() + 60)),
            ("iat", json!(1.5)),
            ("nbf", json!(null)),
            ("cnf", json!({})),
            ("scope", json!("read  write")),
        ] {
            let mut invalid = claims.clone();
            invalid[name] = value;
            assert_eq!(
                api.validate(&encode(&header, &invalid, &first).unwrap())
                    .await
                    .unwrap_err(),
                InvalidToken,
                "{name}"
            );
        }
        for name in ["iat", "exp", "client_id", "jti"] {
            let mut invalid = claims.clone();
            invalid.as_object_mut().unwrap().remove(name);
            assert_eq!(
                api.validate(&encode(&header, &invalid, &first).unwrap())
                    .await
                    .unwrap_err(),
                InvalidToken
            );
        }
        let mut bad = header.clone();
        bad.typ = Some("JWT".into());
        assert_eq!(
            api.validate(&encode(&bad, &claims, &first).unwrap())
                .await
                .unwrap_err(),
            InvalidToken
        );
        let mut bad = header.clone();
        bad.jku = Some(format!("{origin}/unused"));
        assert_eq!(
            api.validate(&encode(&bad, &claims, &first).unwrap())
                .await
                .unwrap_err(),
            InvalidToken
        );
        for (name, value) in [
            ("alg", json!("RS384")),
            ("use", json!("enc")),
            ("key_ops", json!(["sign"])),
            ("kid", json!("other")),
        ] {
            let mut invalid = jwk.clone();
            invalid[name] = value;
            *reply.lock().unwrap() = (StatusCode::OK, Json(json!({"keys":[invalid]})));
            assert_eq!(api.validate(&token).await.unwrap_err(), InvalidToken);
        }
        *reply.lock().unwrap() = (StatusCode::OK, Json(json!({"keys":[jwk,rotated]})));
        assert_eq!(api.validate(&token).await.unwrap_err(), InvalidToken);
        *reply.lock().unwrap() = (StatusCode::OK, Json(json!({"keys":[rotated]})));
        assert_eq!(api.validate(&token).await.unwrap_err(), InvalidToken);
        header.kid = None;
        header.typ = Some("at+jwt".into());
        claims["aud"] = json!("api");
        let new_token = encode(&header, &claims, &second).unwrap();
        assert!(api.validate(&new_token).await.is_ok());
        *reply.lock().unwrap() = (StatusCode::SERVICE_UNAVAILABLE, Json(json!({})));
        assert_eq!(api.validate(&new_token).await.unwrap_err(), Unavailable);
    })
    .await;
}

mod device;
