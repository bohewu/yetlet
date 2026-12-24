use super::*;
use crate::auth::RevocationError;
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
    let expected = format!("token={access}&token_type_hint=access_token");
    let router = Router::new()
        .route(
            "/revoke",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(headers[header::AUTHORIZATION] == "Basic aWQ6Zml4dHVyZQ==");
                assert!(body == expected);
                StatusCode::OK
            }),
        )
        .route(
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
        let client = ClientCredentials::new_with_revocation(config, &secrets(), Some(format!("{origin}/revoke"))).await.unwrap();
        let started = Instant::now();
        let token = client.acquire().await.unwrap();
        assert!(token.secret() == access);
        assert!(token.expires_at() >= started + Duration::from_secs(60));
        assert!(token.expires_at() <= Instant::now() + Duration::from_secs(60));
        assert_eq!(format!("{token:?}"), "ServiceAccessToken([REDACTED])");
        let report = token.revoke(RevocationTarget::Both).await;
        assert_eq!(report.access, Some(Ok(())));
        assert_eq!(report.refresh, Some(Err(RevocationError::MissingToken)));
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

const LITERAL_ROLES: &str = "resource_access.api.roles";

fn metadata() -> Value {
    json!({"iss":"https://issuer.test","aud":["api","other"],"sub":"subject","client_id":"service",
        "login":"reader",(LITERAL_ROLES):["admin","audit","admin"],
        "profile":{"login":"writer"},"resource_access":{"api":{"roles":["editor"]}},
        "tenant":"external","roles":["admin"],"provider":{"region":4,"other":null},
        "access_token": ::oauth2::CsrfToken::new_random().into_secret(),
        "iat":now()-10,"nbf":now()-10,"exp":now()+300,"scope":"read write"})
}

async fn check_mapping(
    config: Value,
    secrets: &dyn SecretProvider,
    original: &Value,
    issue: impl Fn(&Value) -> String,
) -> ResourceServer {
    let default = ResourceServer::new(serde_json::from_value(config.clone()).unwrap(), secrets)
        .await
        .unwrap();
    let token = default.validate(&issue(original)).await.unwrap();
    assert_eq!(token.principal().username(), "subject");
    assert!(token.principal().roles().is_empty());

    let nested = ResourceServer::new_with_claim_mapping_config(
        serde_json::from_value(config.clone()).unwrap(),
        secrets,
        ClaimMappingConfig {
            username_claim_pointer: Some("/profile/login".into()),
            roles_claim_pointer: Some("/resource_access/api/roles".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let observe = async |claims: &Value| {
        let credential = issue(claims);
        let start = SystemTime::now();
        let verified = nested.validate(&credential).await.unwrap();
        let observed = verified.claims().observed_at();
        assert!((start..=SystemTime::now()).contains(&observed));
        assert_eq!(verified.principal().claims_updated_at(), Some(observed));
        assert!(verified.principal().same_identity(token.principal()));
        assert_eq!(verified.scopes(), token.scopes());
        verified
    };
    let first = observe(original).await;
    assert_eq!(first.principal().username(), "writer");
    assert_eq!(first.principal().roles(), ["editor"]);
    let mut changed = original.clone();
    changed["profile"]["login"] = json!("former-writer");
    changed["resource_access"]["api"] = json!({});
    let next = observe(&changed).await;
    assert_eq!(next.principal().username(), "former-writer");
    assert!(next.principal().roles().is_empty());
    for (name, value) in [
        ("profile", json!({})),
        ("profile", json!({"login":false})),
        ("resource_access", json!({"api":null})),
        ("resource_access", json!({"api":{"roles":["editor",42]}})),
    ] {
        let mut invalid = original.clone();
        invalid[name] = value;
        assert_eq!(
            nested.validate(&issue(&invalid)).await.unwrap_err(),
            InvalidToken
        );
    }

    let mapping = ClaimMapping {
        username_claim: "login".into(),
        roles_claim: Some(LITERAL_ROLES.into()),
    };
    let api = ResourceServer::new_with_claim_mapping(
        serde_json::from_value(config).unwrap(),
        secrets,
        mapping,
    )
    .await
    .unwrap();
    let mut claims = original.clone();
    claims[LITERAL_ROLES] = json!("one role");
    let single = api.validate(&issue(&claims)).await.unwrap();
    assert_eq!(single.principal().roles(), ["one role"]);
    claims.as_object_mut().unwrap().remove(LITERAL_ROLES);
    let absent = api.validate(&issue(&claims)).await.unwrap();
    assert!(absent.principal().roles().is_empty());
    claims.as_object_mut().unwrap().remove("login");
    assert_eq!(
        api.validate(&issue(&claims)).await.unwrap_err(),
        InvalidToken
    );
    for (name, value) in [
        (LITERAL_ROLES, json!(["admin", null])),
        ("login", json!(42)),
    ] {
        let mut invalid = original.clone();
        invalid[name] = value;
        assert_eq!(
            api.validate(&issue(&invalid)).await.unwrap_err(),
            InvalidToken
        );
    }
    let mapped = api.validate(&issue(original)).await.unwrap();
    assert!(mapped.principal().same_identity(token.principal()));
    assert_eq!(mapped.principal().authentication_name(), "oauth2");
    assert_eq!(mapped.principal().username(), "reader");
    assert_eq!(mapped.principal().roles(), ["admin", "audit"]);
    assert_eq!(
        mapped.claims().get(LITERAL_ROLES),
        Some(&original[LITERAL_ROLES])
    );
    api
}

fn check_claims(token: &VerifiedAccessToken, source: ClaimSource, original: &Value) {
    assert_eq!(token.principal().tenant(), None);
    assert_eq!(format!("{token:?}"), "VerifiedAccessToken([REDACTED])");
    let claims = token.claims();
    assert_eq!(claims.source(), source);
    for key in ["iss", "sub", "aud", "exp", "scope", "tenant", "provider"] {
        assert_eq!(claims.get(key), Some(&original[key]));
    }
    assert_eq!(
        claims.get_as::<Vec<String>>("roles").unwrap().unwrap(),
        ["admin"]
    );
    assert!(claims.get_as::<String>("roles").is_err());
    assert!(claims.get("access_token").is_none());
}

#[tokio::test]
async fn opaque_introspection_is_per_request_and_application_policy_remains_required() {
    let mut initial = metadata();
    initial["active"] = json!(true);
    initial["token_type"] = json!("bearer");
    let opaque = format!("{}+test", ::oauth2::CsrfToken::new_random().secret());
    let expected = format!(
        "token={}&token_type_hint=access_token&client_id=id&client_secret=fixture",
        opaque.replace('+', "%2B")
    );
    let reply = Arc::new(Mutex::new((StatusCode::OK, initial.to_string())));
    let response = reply.clone();
    let router = Router::new().route(
        "/introspect",
        post(move |headers: HeaderMap, body: String| {
            assert!(!headers.contains_key(header::AUTHORIZATION));
            assert!(body == expected);
            let (status, data) = response.lock().unwrap().clone();
            async move { (status, [(header::CONTENT_TYPE, "application/json")], data) }
        }),
    );
    provider(router, async |origin, ca| {
        let config = json!({
            "issuer":"https://issuer.test","audience":"api","provider_ca_pem":ca,
            "validation":{"mode":"introspection","endpoint":format!("{origin}/introspect"),
            "client_id":"id","client_secret_ref":"reference","client_auth":"client_secret_post"}
        });
        let api = check_mapping(config, &secrets(), &initial, |claims| {
            *reply.lock().unwrap() = (StatusCode::OK, claims.to_string());
            opaque.clone()
        })
        .await;
        let token = api.validate(&opaque).await.unwrap();
        assert_eq!(token.principal().issuer(), "https://issuer.test");
        assert_eq!(token.principal().subject(), "subject");
        assert_eq!(token.principal().authentication_name(), "oauth2");
        check_claims(&token, ClaimSource::OAuth2Introspection, &initial);
        assert_eq!(token.claims().get_as::<bool>("active").unwrap(), Some(true));
        assert_eq!(token.client_id(), "service");
        assert_eq!(token.scopes(), ["read", "write"]);
        assert!(token.expires_at() > SystemTime::now());
        let routes = api.protect(
            Router::new()
                .route(
                    "/api",
                    get(
                        |identity: Authenticated, token: VerifiedAccessToken| async move {
                            assert!(identity.principal().same_identity(token.principal()));
                            for principal in [identity.principal(), token.principal()] {
                                assert_eq!(principal.username(), "reader");
                                assert_eq!(principal.roles(), ["admin", "audit"]);
                            }
                            "ok"
                        },
                    ),
                )
                .route(
                    "/admin",
                    get(|token: VerifiedAccessToken| async move {
                        assert!(token.principal().has_role("admin"));
                        assert_eq!(token.claims().get("roles"), Some(&json!(["admin"])));
                        if token.scopes().iter().any(|s| s == "admin") {
                            StatusCode::OK
                        } else {
                            StatusCode::FORBIDDEN
                        }
                    }),
                ),
        );
        let request = |path: &'static str| {
            routes.clone().oneshot(
                HttpRequest::get(path)
                    .header(header::AUTHORIZATION, format!("bEaReR {opaque}"))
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
        let mut allowed = initial.clone();
        allowed["scope"] = json!("admin");
        *reply.lock().unwrap() = (StatusCode::OK, allowed.to_string());
        assert_eq!(request("/admin").await.unwrap().status(), StatusCode::OK);
        for invalid in [
            initial
                .to_string()
                .replacen('{', r#"{"tenant":"duplicate","#, 1),
            initial.to_string().replacen(
                '{',
                r#"{"realm_access":{"roles":[],"roles":["admin"]},"#,
                1,
            ),
            format!("{initial} {{}}"),
        ] {
            *reply.lock().unwrap() = (StatusCode::OK, invalid);
            assert_eq!(api.validate(&opaque).await.unwrap_err(), InvalidToken);
        }
        for (name, value) in [
            (LITERAL_ROLES, json!(null)),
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
            *reply.lock().unwrap() = (StatusCode::OK, invalid.to_string());
            assert_eq!(
                request("/api").await.unwrap().status(),
                StatusCode::UNAUTHORIZED,
                "{name}"
            );
        }
        for status in [StatusCode::UNAUTHORIZED, StatusCode::SERVICE_UNAVAILABLE] {
            *reply.lock().unwrap() = (status, json!({"error":"private"}).to_string());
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
        let config = json!({
            "issuer":"https://issuer.test","audience":"api","provider_ca_pem":ca,
            "validation":{"mode":"jwt","jwks_uri":format!("{origin}/keys")}
        });
        let mut header = Header::new(Algorithm::RS256);
        header.typ = Some("application/AT+JWT".into());
        header.kid = Some("current".into());
        let mut claims = metadata();
        claims["jti"] = json!("example");
        let api = check_mapping(
            config,
            &SettingsSecrets::new(Default::default()),
            &claims,
            |data| encode(&header, data, &first).unwrap(),
        )
        .await;
        let token = encode(&header, &claims, &first).unwrap();
        let verified = api.validate(&token).await.unwrap();
        assert_eq!(verified.client_id(), "service");
        assert_eq!(verified.scopes(), ["read", "write"]);
        check_claims(&verified, ClaimSource::OAuth2Jwt, &claims);
        assert_eq!(verified.claims().get("jti"), Some(&claims["jti"]));
        #[derive(Serialize)]
        struct Duplicate<'a> {
            #[serde(flatten)]
            original: &'a Value,
            roles: &'a str,
        }
        let duplicate = Duplicate {
            original: &claims,
            roles: "duplicate",
        };
        let ambiguous = encode(&header, &duplicate, &first).unwrap();
        assert_eq!(api.validate(&ambiguous).await.unwrap_err(), InvalidToken);
        #[derive(Serialize)]
        struct NestedDuplicate<'a> {
            #[serde(flatten)]
            original: &'a Value,
            realm_access: Duplicate<'a>,
        }
        let nested = NestedDuplicate {
            original: &claims,
            realm_access: Duplicate {
                original: &json!({"roles":[]}),
                roles: "admin",
            },
        };
        let ambiguous = encode(&header, &nested, &first).unwrap();
        assert_eq!(api.validate(&ambiguous).await.unwrap_err(), InvalidToken);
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
        check_claims(
            &api.validate(&new_token).await.unwrap(),
            ClaimSource::OAuth2Jwt,
            &claims,
        );
        *reply.lock().unwrap() = (StatusCode::SERVICE_UNAVAILABLE, Json(json!({})));
        assert_eq!(api.validate(&new_token).await.unwrap_err(), Unavailable);
    })
    .await;
}

mod code;
mod device;
