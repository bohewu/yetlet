use super::*;
use DeviceAuthorizationError::{AccessDenied, Expired, InvalidResponse, RefreshUnavailable};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use tokio::time::{sleep, timeout};

fn random() -> String {
    ::oauth2::CsrfToken::new_random().into_secret()
}

fn config(origin: &str, ca: &str) -> DeviceAuthorizationConfig {
    serde_json::from_value(json!({
        "device_authorization_endpoint":format!("{origin}/device"),
        "token_endpoint":format!("{origin}/token"), "client_id":"terminal",
        "provider_ca_pem":ca, "scopes":["read","offline_access"]
    }))
    .unwrap()
}

fn details() -> Value {
    json!({
        "device_code":random(), "user_code":random(),
        "verification_uri":"https://provider.test/verify",
        "expires_in":25, "interval":1
    })
}

fn approved() -> Value {
    json!({"token_type":"Bearer", "access_token":random(), "expires_in":30, "scope":"read"})
}

#[tokio::test]
async fn public_device_paces_pending_and_slow_down_then_rotates_and_reuses_only_on_success() {
    let mut start = details();
    let code = start["user_code"].as_str().unwrap().to_owned();
    let complete = format!("https://provider.test/verify?code={code}");
    start["verification_uri_complete"] = json!(complete);
    let poll_form = format!(
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&device_code={}&client_id=terminal",
        start["device_code"].as_str().unwrap()
    );
    let initial = random();
    let replacement = random();
    let mut approved = approved();
    let access = approved["access_token"].as_str().unwrap().to_owned();
    approved["refresh_token"] = json!(initial);
    let renewed = random();
    let next = renewed.clone();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let times = calls.clone();
    let router = Router::new()
        .route(
            "/device",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                assert_eq!(body, "scope=read+offline_access&client_id=terminal");
                Json(start)
            }),
        )
        .route(
            "/token",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                let mut calls = times.lock().unwrap();
                calls.push(Instant::now());
                let index = calls.len();
                if index <= 3 {
                    assert!(body == poll_form);
                } else {
                    let expected = if index == 4 { &initial } else { &replacement };
                    assert!(
                        body == format!(
                            "grant_type=refresh_token&refresh_token={expected}&client_id=terminal"
                        )
                    );
                }
                match index {
                    1 => (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error":"authorization_pending"})),
                    ),
                    2 => (StatusCode::BAD_REQUEST, Json(json!({"error":"slow_down"}))),
                    3 => (StatusCode::OK, Json(approved)),
                    4 => (
                        StatusCode::OK,
                        Json(json!({"token_type":"Bearer", "access_token":next,
                    "expires_in":30, "refresh_token":replacement})),
                    ),
                    5 => (StatusCode::OK, Json(self::approved())),
                    6 => {
                        let mut invalid = self::approved();
                        invalid["refresh_token"] = Value::Null;
                        (StatusCode::OK, Json(invalid))
                    }
                    _ => panic!("credential reused after a malformed exchange"),
                }
            }),
        );
    provider(router, async |origin, ca| {
        let mut config = config(&origin, &ca);
        config.refresh_enabled = true;
        let client = DeviceAuthorizationClient::new(config, &secrets())
            .await
            .unwrap();
        let before = Instant::now();
        let pending = client.begin().await.unwrap();
        assert_eq!(pending.verification_uri(), "https://provider.test/verify");
        assert!(pending.user_code() == code);
        assert!(pending.verification_uri_complete() == Some(complete.as_str()));
        assert_eq!(
            format!("{pending:?}"),
            "PendingDeviceAuthorization([REDACTED])"
        );
        let mut grant = pending.poll().await.unwrap();
        assert_eq!(format!("{grant:?}"), "DeviceGrant([REDACTED])");
        assert!(grant.secret() == access && grant.can_refresh());
        {
            let times = calls.lock().unwrap();
            assert_eq!(times.len(), 3);
            assert!(times[0] >= before + Duration::from_secs(1));
            assert!(times[1] >= times[0] + Duration::from_secs(1));
            assert!(times[2] >= times[1] + Duration::from_secs(6));
            assert!(grant.expires_at() > times[2] + Duration::from_secs(29));
        }
        grant.refresh().await.unwrap();
        assert!(grant.secret() == renewed && grant.can_refresh());
        grant.refresh().await.unwrap();
        assert!(grant.can_refresh());
        assert_eq!(grant.refresh().await, Err(InvalidResponse));
        assert_eq!(grant.refresh().await, Err(RefreshUnavailable));
        assert_eq!(calls.lock().unwrap().len(), 6);
    })
    .await;
}

#[tokio::test]
async fn confidential_device_accepts_access_only_and_retires_cancelled_refresh() {
    let calls = Arc::new(AtomicUsize::new(0));
    let requests = calls.clone();
    let secret = random();
    let settings = SettingsSecrets::new([("reference".into(), secret.clone().into())].into());
    let suffix = format!("&client_id=terminal&client_secret={secret}");
    let token_suffix = suffix.clone();
    let router = Router::new()
        .route(
            "/device",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                assert!(body.ends_with(&suffix));
                Json(details())
            }),
        )
        .route(
            "/token",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                assert!(body.ends_with(&token_suffix));
                let mut response = approved();
                match requests.fetch_add(1, SeqCst) {
                    0 => (),
                    1 | 2 => response["refresh_token"] = json!(random()),
                    3 => {
                        assert!(body.starts_with("grant_type=refresh_token&"));
                        sleep(Duration::from_secs(1)).await;
                    }
                    _ => panic!("unexpected token request"),
                }
                Json(response)
            }),
        );
    provider(router, async |origin, ca| {
        for index in 0..3 {
            let mut config = config(&origin, &ca);
            assert!(!config.refresh_enabled);
            config.client_secret_ref = Some("reference".into());
            config.client_auth = ClientAuthMethod::ClientSecretPost;
            config.refresh_enabled = index != 1;
            let client = DeviceAuthorizationClient::new(config, &settings)
                .await
                .unwrap();
            let mut grant = client.begin().await.unwrap().poll().await.unwrap();
            if index == 2 {
                assert!(grant.can_refresh());
                assert!(
                    timeout(Duration::from_millis(300), grant.refresh())
                        .await
                        .is_err()
                );
            }
            assert!(!grant.can_refresh());
            assert_eq!(grant.refresh().await, Err(RefreshUnavailable));
        }
        assert_eq!(calls.load(SeqCst), 4);
    })
    .await;
}

#[tokio::test]
async fn terminal_errors_delayed_poll_inflight_expiry_and_drop_stop_requests() {
    let calls = Arc::new(AtomicUsize::new(0));
    let requests = calls.clone();
    let start = Arc::new(Mutex::new(details()));
    let reply = start.clone();
    let router = Router::new()
        .route(
            "/device",
            post(move || async move { Json(reply.lock().unwrap().clone()) }),
        )
        .route(
            "/token",
            post(move || async move {
                match requests.fetch_add(1, SeqCst) {
                    0 => (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error":"access_denied","error_description":random()})),
                    ),
                    1 => (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error":"expired_token"})),
                    ),
                    2 => (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({"error":"authorization_pending"})),
                    ),
                    3 => (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error":"authorization_pending"})),
                    ),
                    4 => {
                        sleep(Duration::from_secs(2)).await;
                        (StatusCode::OK, Json(approved()))
                    }
                    _ => panic!("unexpected retry"),
                }
            }),
        );
    provider(router, async |origin, ca| {
        let client = DeviceAuthorizationClient::new(config(&origin, &ca), &secrets())
            .await
            .unwrap();
        for error in [AccessDenied, Expired, InvalidResponse] {
            assert_eq!(
                client.begin().await.unwrap().poll().await.unwrap_err(),
                error
            );
        }
        let pending = client.begin().await.unwrap();
        assert!(
            timeout(Duration::from_millis(1500), pending.poll())
                .await
                .is_err()
        );
        assert_eq!(calls.load(SeqCst), 4);
        {
            let mut start = start.lock().unwrap();
            start.as_object_mut().unwrap().remove("interval");
            start["expires_in"] = json!(1);
        }
        let pending = client.begin().await.unwrap();
        sleep(Duration::from_millis(1100)).await;
        assert_eq!(pending.poll().await.unwrap_err(), Expired);
        assert_eq!(calls.load(SeqCst), 4);
        {
            let mut start = start.lock().unwrap();
            start["interval"] = json!(1);
            start["expires_in"] = json!(2);
        }
        assert_eq!(
            client.begin().await.unwrap().poll().await.unwrap_err(),
            Expired
        );
        assert_eq!(calls.load(SeqCst), 5);
    })
    .await;
}

#[tokio::test]
async fn verification_instructions_require_safe_bounded_values() {
    let initial = details();
    let fields = Arc::new(Mutex::new(initial.clone()));
    let reply = fields.clone();
    let router = Router::new().route(
        "/device",
        post(move || async move { Json(reply.lock().unwrap().clone()) }),
    );
    provider(router, async |origin, ca| {
        let client = DeviceAuthorizationClient::new(config(&origin, &ca), &secrets())
            .await
            .unwrap();
        for (key, value) in [
            ("user_code", json!("line\nbreak")),
            ("user_code", json!("x".repeat(129))),
            ("user_code", initial["device_code"].clone()),
            ("device_code", json!("")),
            ("verification_uri", json!("http://provider.test/")),
            ("verification_uri", json!("https://user@provider.test/")),
            ("verification_uri", json!("https://provider.test/\nverify")),
            ("interval", json!(0)),
            ("interval", Value::Null),
            ("expires_in", json!(u64::MAX)),
        ] {
            let mut invalid = initial.clone();
            invalid[key] = value;
            *fields.lock().unwrap() = invalid;
            assert_eq!(client.begin().await.unwrap_err(), InvalidResponse);
        }
        for uri in [
            "https://elsewhere.test/",
            "https://user@provider.test/",
            "http://provider.test/",
        ] {
            let mut response = initial.clone();
            response["verification_uri_complete"] = json!(uri);
            *fields.lock().unwrap() = response;
            assert!(
                client
                    .begin()
                    .await
                    .unwrap()
                    .verification_uri_complete()
                    .is_none()
            );
        }
    })
    .await;
}

#[tokio::test]
async fn device_revocation_uses_original_post_registration_and_attempts_both() {
    let access = random();
    let refresh = random();
    let response = json!({"token_type":"Bearer", "access_token":access, "refresh_token":refresh, "expires_in":30});
    let router = Router::new()
        .route("/device", post(|| async { Json(details()) }))
        .route("/token", post(move || async move { Json(response) }))
        .route(
            "/revoke",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                let suffix = "&client_id=terminal&client_secret=fixture";
                if body == format!("token={refresh}&token_type_hint=refresh_token{suffix}") {
                    StatusCode::BAD_REQUEST
                } else {
                    assert!(body == format!("token={access}&token_type_hint=access_token{suffix}"));
                    StatusCode::OK
                }
            }),
        );
    provider(router, async |origin, ca| {
        let mut config = config(&origin, &ca);
        config.client_secret_ref = Some("reference".into());
        config.client_auth = ClientAuthMethod::ClientSecretPost;
        config.refresh_enabled = true;
        let client = DeviceAuthorizationClient::new_with_revocation(
            config,
            &secrets(),
            Some(format!("{origin}/revoke")),
        )
        .await
        .unwrap();
        let grant = client.begin().await.unwrap().poll().await.unwrap();
        let report = grant.revoke(RevocationTarget::Both).await;
        assert_eq!(report.refresh, Some(Err(RevocationError::Rejected)));
        assert_eq!(report.access, Some(Ok(())));
    })
    .await;
}
