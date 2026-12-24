use super::*;
use crate::secrets::SettingsSecrets;
use axum::{body::Body, http::Request as HttpRequest, routing::get};
use serde_json::json;
use tower::ServiceExt;

fn secrets() -> SettingsSecrets {
    SettingsSecrets::new([("reference".into(), "fixture".into())].into())
}

#[tokio::test]
async fn trust_and_secret_are_fixed_at_setup() {
    for value in [
        "http://provider.test",
        "https://user@provider.test",
        "https://@provider.test",
        "https://provider.test/path#one",
        "https://provider.test/path?one",
        "https:provider.test",
    ] {
        assert_eq!(endpoint(value), Err(InvalidConfiguration));
    }
    let config = json!({"client_id":"example", "client_secret_ref":"reference", "token_endpoint":"https://provider.test/token"});
    let parse = || serde_json::from_value::<ClientCredentialsConfig>(config.clone()).unwrap();
    assert_eq!(parse().client_auth, ClientAuthMethod::Auto);
    assert!(matches!(
        ClientCredentials::new(parse(), &SettingsSecrets::new(Default::default())).await,
        Err(SecretUnavailable)
    ));
    assert!(matches!(
        ClientCredentials::new_with_trust(parse(), &secrets(), None, ProviderTrust::ExclusivePem)
            .await,
        Err(InvalidConfiguration)
    ));
    let mut invalid = parse();
    invalid.scopes = vec!["one two".into()];
    assert!(matches!(
        ClientCredentials::new(invalid, &secrets()).await,
        Err(InvalidConfiguration)
    ));
    assert!(serde_json::from_value::<AccessTokenValidation>(json!({
        "mode":"jwt", "jwks_uri":"https://provider.test/keys","endpoint":"https://other.test/introspect"
    })).is_err());
    assert!(bearer("value._~+/-=="));
    assert!(!bearer("value=other"));
    assert!(!bearer(&"x".repeat(MAX_TOKEN + 1)));
    assert!(!valid_scopes(["ok", "bad\\scope"]));
}

#[tokio::test]
async fn invalid_mapping_is_rejected_before_introspection_secret_lookup() {
    struct NoLookup;
    impl SecretProvider for NoLookup {
        fn get<'a>(&'a self, _: &'a str) -> crate::secrets::SecretFuture<'a> {
            panic!("unexpected secret lookup")
        }
    }

    let config = json!({
        "issuer":"https://issuer.test", "audience":"api",
        "validation":{"mode":"introspection","endpoint":"https://provider.test/introspect",
            "client_id":"service","client_secret_ref":"reference"}
    });
    let parse = || serde_json::from_value(config.clone()).unwrap();
    assert!(matches!(
        ResourceServer::new_with_trust(
            parse(),
            &NoLookup,
            ClaimMappingConfig::default(),
            ProviderTrust::ExclusivePem
        )
        .await,
        Err(InvalidConfiguration)
    ));
    let mapping = ClaimMapping {
        roles_claim: Some(" ".into()),
        ..Default::default()
    };
    assert!(matches!(
        ResourceServer::new_with_claim_mapping(parse(), &NoLookup, mapping).await,
        Err(InvalidConfiguration)
    ));
    let mapping = ClaimMappingConfig {
        roles_claim_pointer: Some("/realm_access/~roles".into()),
        ..Default::default()
    };
    assert!(matches!(
        ResourceServer::new_with_claim_mapping_config(parse(), &NoLookup, mapping).await,
        Err(InvalidConfiguration)
    ));
}

#[tokio::test]
async fn jwt_requires_builtin_aws_lc_and_authentication_even_without_extractors() {
    use jsonwebtoken::crypto::{CryptoProvider, aws_lc};
    assert!(std::ptr::eq(
        CryptoProvider::try_get_default().unwrap(),
        &aws_lc::DEFAULT_PROVIDER
    ));
    let config = serde_json::from_value(json!({
        "issuer":"https://issuer.test", "audience":"api",
        "validation":{"mode":"jwt", "jwks_uri":"https://provider.test/keys"}
    }))
    .unwrap();
    let api = ResourceServer::new(config, &SettingsSecrets::new(Default::default()))
        .await
        .unwrap();
    let router = api
        .protect(Router::new().route("/api", get(|| async { "protected" })))
        .route("/public", get(|| async { "public" }));
    for headers in [
        vec![],
        vec!["Basic example"],
        vec!["Bearer invalid token"],
        vec!["Bearer one", "Bearer two"],
        vec!["Bearer not-a-jwt"],
    ] {
        let mut request =
            HttpRequest::get("/api?access_token=unused").header(header::COOKIE, "token=unused");
        for value in &headers {
            request = request.header(header::AUTHORIZATION, *value);
        }
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            response.headers()[header::WWW_AUTHENTICATE],
            if headers.is_empty() {
                "Bearer"
            } else {
                "Bearer error=\"invalid_token\""
            }
        );
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    let response = router
        .oneshot(HttpRequest::get("/public").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[cfg(feature = "web-tls")]
mod https;
