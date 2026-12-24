#![cfg(not(target_arch = "wasm32"))]
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Request,
    http::{StatusCode, header, request::Parts},
    middleware::from_fn_with_state,
    response::IntoResponse,
    routing::get,
};
use tower::ServiceExt;
use yetlet::auth::{
    Authenticated, Authentication, InvalidAuthenticationInput, MAX_AUTHENTICATION_NAME_BYTES,
    Principal, ResolveFuture, authenticate,
};

fn resolve<'a>(_parts: &'a mut Parts, name: &'a &'static str) -> ResolveFuture<'a> {
    Box::pin(async move {
        Ok(Some(
            Principal::from_verified("urn:test:accounts", "subject", name, None).unwrap(),
        ))
    })
}

#[test]
fn authentication_name_preserves_verified_input_and_redacts_identity() {
    let construct: fn(
        &str,
        &str,
        &str,
        Option<&str>,
    ) -> Result<Principal, InvalidAuthenticationInput> = Principal::from_verified;
    let principal = construct(
        " issuer ",
        " subject ",
        " App registration ",
        Some(" tenant "),
    )
    .unwrap();
    assert_eq!(MAX_AUTHENTICATION_NAME_BYTES, 64);
    assert_eq!(principal.authentication_name(), " App registration ");
    assert_eq!(principal.issuer(), " issuer ");
    assert_eq!(principal.subject(), " subject ");
    assert_eq!(principal.tenant(), Some(" tenant "));
    let other = construct(" issuer ", " subject ", "other", None).unwrap();
    assert!(principal.same_identity(&other));
    assert_eq!(
        format!("{principal:?}"),
        "Principal { identity: [REDACTED] }"
    );

    let configuration: Result<Authentication<&'static str>, InvalidAuthenticationInput> =
        Authentication::new(" App registration ", " App registration ", resolve, || {
            StatusCode::FORBIDDEN.into_response()
        });
    assert!(configuration.is_ok());
}

#[test]
fn construction_retains_shape_bounds_and_redacted_errors() {
    let maximum = "a".repeat(MAX_AUTHENTICATION_NAME_BYTES);
    assert!(Principal::from_verified("issuer", "subject", &maximum, None).is_ok());
    assert!(
        Authentication::new(&maximum, "name", resolve, || {
            StatusCode::FORBIDDEN.into_response()
        })
        .is_ok()
    );
    for invalid in [
        String::new(),
        " ".into(),
        "rejected\n".into(),
        "rejected\0".into(),
        "a".repeat(MAX_AUTHENTICATION_NAME_BYTES + 1),
        "é".repeat(MAX_AUTHENTICATION_NAME_BYTES / 2 + 1),
    ] {
        let principal: Result<Principal, InvalidAuthenticationInput> =
            Principal::from_verified("issuer", "subject", &invalid, None);
        let configuration: Result<Authentication<&'static str>, InvalidAuthenticationInput> =
            Authentication::new(&invalid, "name", resolve, || {
                StatusCode::FORBIDDEN.into_response()
            });
        let Err(InvalidAuthenticationInput) = principal else {
            panic!("invalid authentication name accepted by Principal");
        };
        let Err(InvalidAuthenticationInput) = configuration else {
            panic!("invalid authentication name accepted by Authentication");
        };
        assert_eq!(
            InvalidAuthenticationInput.to_string(),
            "invalid principal or authentication scheme"
        );
    }
    for values in [
        ("", "subject", None),
        ("issuer", "", None),
        ("issuer", "subject", Some("")),
    ] {
        let error = Principal::from_verified(values.0, values.1, "name", values.2).unwrap_err();
        assert_eq!(error, InvalidAuthenticationInput);
    }
}

#[tokio::test]
async fn configured_authentication_name_matching_remains_exact_and_fail_closed() {
    for (resolved_name, status, body) in [
        (" App ", StatusCode::OK, " App "),
        (
            "App",
            StatusCode::INTERNAL_SERVER_ERROR,
            "Authentication configuration error",
        ),
        (
            " app ",
            StatusCode::INTERNAL_SERVER_ERROR,
            "Authentication configuration error",
        ),
    ] {
        let authentication = Authentication::new(" App ", resolved_name, resolve, || {
            StatusCode::FORBIDDEN.into_response()
        })
        .unwrap();
        let app = Router::new()
            .route(
                "/",
                get(|identity: Authenticated| async move {
                    identity.principal().authentication_name().to_owned()
                }),
            )
            .route_layer(from_fn_with_state(
                authentication,
                authenticate::<&'static str>,
            ));
        let response = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(to_bytes(response.into_body(), 128).await.unwrap(), body);
    }
}

#[test]
fn attributes_preserve_identity_and_support_exact_membership() {
    let original = Principal::from_verified("issuer", "subject", "app", Some("one")).unwrap();
    assert_eq!(original.username(), original.subject());
    assert!(original.roles().is_empty());
    let mapped = original
        .clone()
        .with_attributes(
            " Display ",
            &[
                "Editor".into(),
                "reader".into(),
                "Editor".into(),
                "editor".into(),
            ],
        )
        .unwrap();
    assert!(mapped.same_identity(&original));
    assert_eq!(mapped.authentication_name(), "app");
    assert_eq!(mapped.tenant(), Some("one"));
    assert_eq!(mapped.username(), " Display ");
    assert_eq!(mapped.roles(), ["Editor", "reader", "editor"]);
    assert!(mapped.has_role("Editor"));
    assert!(!mapped.has_role("EDITOR"));
    assert!(!mapped.has_role(" reader"));
    assert!(mapped.has_any_role(&["owner", "reader"]));
    assert!(!mapped.has_any_role(&["owner"]));
    assert!(mapped.has_all_roles(&["reader", "Editor"]));
    assert!(!mapped.has_all_roles(&["reader", "owner"]));
    assert!(!mapped.has_any_role(&[]));
    assert!(!mapped.has_all_roles(&[]));
    assert_eq!(format!("{mapped:?}"), "Principal { identity: [REDACTED] }");
    assert!(
        mapped
            .with_attributes("other", &[])
            .unwrap()
            .roles()
            .is_empty()
    );
}

#[test]
fn attributes_bound_raw_values_before_deduplication() {
    let principal = Principal::from_verified("issuer", "sub", "app", None).unwrap();
    for invalid in [String::new(), " ".into(), "a\n".into(), "é".repeat(128)] {
        assert!(principal.clone().with_attributes(&invalid, &[]).is_err());
        assert!(
            principal
                .clone()
                .with_attributes("user", &[invalid])
                .is_err()
        );
    }
    let mut roles = vec!["r".repeat(128); 128];
    let exact = principal
        .clone()
        .with_attributes(&"u".repeat(255), &roles)
        .unwrap();
    assert_eq!(exact.roles().len(), 1);
    roles[0].push('r');
    assert!(principal.clone().with_attributes("user", &roles).is_err());
    assert!(
        principal
            .with_attributes("user", &vec!["r".into(); 129])
            .is_err()
    );
}
