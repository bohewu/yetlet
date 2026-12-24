use super::*;
use ::oauth2::{CsrfToken, PkceCodeChallenge, PkceCodeVerifier, reqwest, url::form_urlencoded};
use AuthorizationCodeError::{AccessDenied, Expired, InvalidResponse, RefreshUnavailable};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
};
use tokio::time::{sleep, timeout};

const REDIRECT: &str = "https://app.test/auth/callback";
const WINDOW: Duration = Duration::from_secs(5);

fn random() -> String {
    CsrfToken::new_random().into_secret()
}

fn config(origin: &str, ca: &str) -> AuthorizationCodeConfig {
    serde_json::from_value(json!({
        "authorization_endpoint":format!("{origin}/authorize"),
        "token_endpoint":format!("{origin}/token"), "client_id":"id",
        "revocation_endpoint":format!("{origin}/revoke"),
        "expected_issuer":origin, "provider_ca_pem":ca, "refresh_enabled":true,
        "scopes":["read","project:write","read"]
    }))
    .unwrap()
}

fn callback(start: &AuthorizationCodeStart, origin: &str) -> AuthorizationCodeCallback {
    AuthorizationCodeCallback {
        state: start.state().to_owned(),
        code: Some(random()),
        iss: Some(origin.into()),
        error: None,
    }
}

fn parameters(url: &str) -> BTreeMap<String, String> {
    Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

#[tokio::test]
async fn fixed_code_uses_exact_redirect_pkce_and_explicit_auth_without_id_or_refresh() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let received = requests.clone();
    let access = random();
    let reply = json!({"access_token":access,"token_type":"Bearer","expires_in":60});
    let router = Router::new().route(
        "/token",
        post(move |headers: HeaderMap, body: String| async move {
            let fields: BTreeMap<_, _> = form_urlencoded::parse(body.as_bytes())
                .into_owned()
                .collect();
            received.lock().unwrap().push((headers, fields));
            Json(reply)
        }),
    );
    provider(router, async |origin, ca| {
        for method in [
            ClientAuthMethod::Auto,
            ClientAuthMethod::ClientSecretBasic,
            ClientAuthMethod::ClientSecretPost,
        ] {
            let mut registration = config(&origin, &ca);
            registration.revocation_endpoint = None;
            if method != ClientAuthMethod::Auto {
                registration.client_secret_ref = Some("reference".into());
                registration.client_auth = method;
            }
            let client = AuthorizationCodeClient::new(registration, REDIRECT.into(), &secrets())
                .await
                .unwrap();
            let start = client.begin().unwrap();
            let fields = parameters(start.authorization_url());
            assert!(fields["state"] == start.state());
            assert_eq!(fields["response_type"], "code");
            assert_eq!(fields["scope"], "read project:write");
            assert_eq!(fields["redirect_uri"], REDIRECT);
            assert_eq!(fields["code_challenge_method"], "S256");
            assert!(
                !fields.contains_key("nonce")
                    && !fields.contains_key("client_secret")
                    && !fields.contains_key("code_verifier")
            );
            let callback = callback(&start, &origin);
            let code = callback.code.clone().unwrap();
            let mut grant = client
                .clone()
                .finish(start.into_transaction(), callback)
                .await
                .unwrap();
            assert!(grant.access_token() == Some(access.as_str()));
            assert!(grant.access_token_expires_at() > Instant::now());
            assert!(!grant.can_refresh());
            assert_eq!(grant.refresh().await, Err(RefreshUnavailable));
            let (headers, exchange) = requests.lock().unwrap().pop().unwrap();
            assert!(exchange["code"] == code);
            assert_eq!(exchange["grant_type"], "authorization_code");
            assert_eq!(exchange["redirect_uri"], REDIRECT);
            let verifier = PkceCodeVerifier::new(exchange["code_verifier"].clone());
            assert!(
                PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str()
                    == fields["code_challenge"]
            );
            if method == ClientAuthMethod::ClientSecretBasic {
                assert!(headers[header::AUTHORIZATION] == "Basic aWQ6Zml4dHVyZQ==");
                assert!(!exchange.contains_key("client_secret"));
            } else {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                assert_eq!(exchange["client_id"], "id");
                assert!(
                    exchange.get("client_secret").map(String::as_str)
                        == (method == ClientAuthMethod::ClientSecretPost).then_some("fixture")
                );
            }
            let report = grant.revoke(RevocationTarget::Both).await;
            assert_eq!(report.access, Some(Err(RevocationError::NotConfigured)));
            assert_eq!(report.refresh, Some(Err(RevocationError::MissingToken)));
        }
    })
    .await;
}

#[tokio::test]
async fn code_rejects_invalid_registration_and_mismatched_or_replayed_callbacks_before_exchange() {
    let requests = Arc::new(AtomicUsize::new(0));
    let calls = requests.clone();
    let router = Router::new().route(
        "/token",
        post(move || async move {
            calls.fetch_add(1, SeqCst);
            StatusCode::BAD_REQUEST
        }),
    );
    provider(router, async |origin, ca| {
        for redirect in [
            "http://localhost:1234/callback",
            "http://127.0.0.1/callback",
            "https://app.test/a/../callback",
            "https://app.test/%2e/callback",
            "https://app.test/callback?",
            "https://user@app.test/callback",
        ] {
            assert!(matches!(
                AuthorizationCodeClient::new(config(&origin, &ca), redirect.into(), &secrets())
                    .await,
                Err(InvalidConfiguration)
            ));
        }
        let mut invalid = config(&origin, &ca);
        invalid.revocation_endpoint = Some(format!("{origin}/revoke?query"));
        assert!(matches!(
            AuthorizationCodeClient::new(invalid, REDIRECT.into(), &secrets()).await,
            Err(InvalidConfiguration)
        ));
        let mut invalid = config(&origin, &ca);
        invalid.client_secret_ref = Some("reference".into());
        assert!(matches!(
            NativeCodeLoopbackClient::new(invalid, "/callback".into(), false),
            Err(InvalidConfiguration)
        ));
        let mut invalid = config(&origin, &ca);
        invalid.client_auth = ClientAuthMethod::ClientSecretBasic;
        assert!(matches!(
            AuthorizationCodeClient::new(invalid, REDIRECT.into(), &secrets()).await,
            Err(InvalidConfiguration)
        ));
        let mut invalid = config(&origin, &ca);
        invalid.scopes.push("bad value".into());
        assert!(matches!(
            AuthorizationCodeClient::new(invalid, REDIRECT.into(), &secrets()).await,
            Err(InvalidConfiguration)
        ));
        let client =
            AuthorizationCodeClient::new(config(&origin, &ca), REDIRECT.into(), &secrets())
                .await
                .unwrap();
        let other = AuthorizationCodeClient::new(config(&origin, &ca), REDIRECT.into(), &secrets())
            .await
            .unwrap();
        let first = client.begin().unwrap();
        let replay = callback(&first, &origin);
        let wrong_owner = callback(&first, &origin);
        assert!(matches!(
            other.finish(first.into_transaction(), wrong_owner).await,
            Err(InvalidResponse)
        ));
        let next = client.begin().unwrap();
        assert!(next.state() != replay.state);
        assert!(matches!(
            client.finish(next.into_transaction(), replay).await,
            Err(InvalidResponse)
        ));
        for case in 0..6 {
            let start = client.begin().unwrap();
            let mut reply = callback(&start, &origin);
            match case {
                0 => reply.iss = None,
                1 => reply.iss = Some("https://other.test".into()),
                2 => reply.code = None,
                3 => reply.code = Some(String::new()),
                4 => reply.error = Some("access_denied".into()),
                _ => reply.code = Some("a".repeat(4097)),
            }
            assert!(matches!(
                client.finish(start.into_transaction(), reply).await,
                Err(InvalidResponse)
            ));
        }
        assert_eq!(requests.load(SeqCst), 0);
    })
    .await;
}

#[tokio::test]
async fn code_refresh_rotates_reuses_and_retires_and_revokes_with_registered_public_client() {
    let initial = random();
    let replacement = random();
    let access = random();
    let renewed = random();
    let expected = renewed.clone();
    let refresh = replacement.clone();
    let requests = Arc::new(AtomicUsize::new(0));
    let calls = requests.clone();
    let router = Router::new()
        .route(
            "/token",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                let index = calls.fetch_add(1, SeqCst);
                let mut reply =
                    json!({"access_token":access,"token_type":"Bearer","expires_in":30});
                if body.starts_with("grant_type=authorization_code&") {
                    reply["refresh_token"] = json!(initial);
                } else {
                    let previous = if index == 2 { &replacement } else { &initial };
                    assert!(
                        body == format!(
                            "grant_type=refresh_token&refresh_token={previous}&client_id=id"
                        )
                    );
                    reply["access_token"] = json!(renewed);
                    match index {
                        1 => reply["refresh_token"] = json!(replacement),
                        2 => (),
                        4 => reply["refresh_token"] = Value::Null,
                        6 => sleep(Duration::from_millis(600)).await,
                        _ => panic!("unexpected renewal"),
                    }
                }
                Json(reply)
            }),
        )
        .route(
            "/revoke",
            post(move |headers: HeaderMap, body: String| async move {
                assert!(!headers.contains_key(header::AUTHORIZATION));
                if body == format!("token={refresh}&token_type_hint=refresh_token&client_id=id") {
                    StatusCode::OK
                } else {
                    assert!(
                        body == format!(
                            "token={expected}&token_type_hint=access_token&client_id=id"
                        )
                    );
                    StatusCode::BAD_REQUEST
                }
            }),
        );
    provider(router, async |origin, ca| {
        let client = AuthorizationCodeClient::new(
            config(&origin, &ca),
            "http://127.0.0.1:8123/callback".into(),
            &secrets(),
        )
        .await
        .unwrap();
        let acquire = async || {
            let start = client.begin().unwrap();
            let reply = callback(&start, &origin);
            client
                .finish(start.into_transaction(), reply)
                .await
                .unwrap()
        };
        let mut grant = acquire().await;
        grant.refresh().await.unwrap();
        grant.refresh().await.unwrap();
        assert!(grant.can_refresh());
        let report = grant.revoke(RevocationTarget::Both).await;
        assert_eq!(report.refresh, Some(Ok(())));
        assert_eq!(report.access, Some(Err(RevocationError::Rejected)));
        for cancel in [false, true] {
            let mut grant = acquire().await;
            if cancel {
                assert!(
                    timeout(Duration::from_millis(200), grant.refresh())
                        .await
                        .is_err()
                );
            } else {
                assert_eq!(grant.refresh().await, Err(InvalidResponse));
            }
            assert!(grant.access_token().is_none() && !grant.can_refresh());
            assert_eq!(grant.refresh().await, Err(RefreshUnavailable));
            let report = grant.revoke(RevocationTarget::Both).await;
            assert_eq!(report.access, Some(Err(RevocationError::MissingToken)));
            assert_eq!(report.refresh, Some(Err(RevocationError::MissingToken)));
        }
        assert_eq!(requests.load(SeqCst), 7);
    })
    .await;
}

async fn closed(url: &Url) {
    assert!(
        tokio::net::TcpStream::connect(url.authority())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn native_code_closes_on_cancel_expiry_denial_and_before_exchange() {
    let requests = Arc::new(AtomicUsize::new(0));
    let calls = requests.clone();
    let router = Router::new().route(
        "/token",
        post(move |body: String| async move {
            let fields: BTreeMap<_, _> = form_urlencoded::parse(body.as_bytes())
                .into_owned()
                .collect();
            closed(&Url::parse(&fields["redirect_uri"]).unwrap()).await;
            if calls.fetch_add(1, SeqCst) == 1 {
                sleep(Duration::from_millis(900)).await;
            }
            Json(json!({"access_token":random(),"token_type":"Bearer","expires_in":60}))
        }),
    );
    provider(router, async |origin, ca| {
        let client =
            NativeCodeLoopbackClient::new(config(&origin, &ca), "/callback".into(), false).unwrap();
        let browser = reqwest::Client::builder()
            .no_proxy()
            .timeout(WINDOW)
            .build()
            .unwrap();
        let redirect = |pending: &NativeCodeLoopbackPending| {
            Url::parse(&parameters(pending.authorization_url())["redirect_uri"]).unwrap()
        };
        let cancelled = client.begin(WINDOW).await.unwrap();
        let url = redirect(&cancelled);
        drop(cancelled);
        closed(&url).await;
        let idle = client.begin(Duration::from_millis(80)).await.unwrap();
        let url = redirect(&idle);
        sleep(Duration::from_millis(150)).await;
        closed(&url).await;
        assert!(matches!(idle.finish().await, Err(Expired)));
        for case in 0..3 {
            let window = if case == 2 {
                Duration::from_millis(500)
            } else {
                WINDOW
            };
            let pending = client.begin(window).await.unwrap();
            let fields = parameters(pending.authorization_url());
            let mut url = redirect(&pending);
            assert_eq!(url.host_str(), Some("127.0.0.1"));
            assert_eq!(url.path(), "/callback");
            let mut wrong = url.clone();
            wrong
                .query_pairs_mut()
                .append_pair("state", &random())
                .append_pair("code", &random())
                .append_pair("iss", &origin);
            url.query_pairs_mut()
                .append_pair("state", &fields["state"])
                .append_pair("iss", &origin);
            if case == 0 {
                url.query_pairs_mut().append_pair("error", "access_denied");
            } else {
                url.query_pairs_mut().append_pair("code", &random());
            }
            let visit = async {
                for invalid in [wrong, Url::parse(&format!("{url}&state=x")).unwrap()] {
                    assert!(
                        browser
                            .get(invalid)
                            .send()
                            .await
                            .is_ok_and(|response| response.status() == StatusCode::BAD_REQUEST)
                    );
                }
                assert!(
                    browser
                        .get(url.clone())
                        .send()
                        .await
                        .is_ok_and(|response| response.status() == StatusCode::OK)
                );
            };
            let (result, ()) = tokio::join!(pending.finish(), visit);
            match case {
                0 => assert!(matches!(result, Err(AccessDenied))),
                1 => assert!(result.unwrap().access_token().is_some()),
                _ => assert!(matches!(result, Err(Expired))),
            }
            closed(&url).await;
            assert!(browser.get(url).send().await.is_err());
        }
        assert_eq!(requests.load(SeqCst), 2);
    })
    .await;
}
