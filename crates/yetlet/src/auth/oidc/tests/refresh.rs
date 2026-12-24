use super::*;
use crate::session::{SessionClock, SessionClockError};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use tokio::sync::Notify;

fn token_response(token: Option<&str>, lifetime: Option<u64>) -> CoreTokenResponse {
    let mut value = serde_json::json!({"access_token": "example", "token_type": "Bearer"});
    if let Some(token) = token {
        value["refresh_token"] = serde_json::json!(token);
    }
    if let Some(lifetime) = lifetime {
        value["expires_in"] = serde_json::json!(lifetime);
    }
    serde_json::from_value(value).unwrap()
}

fn verified(issued_at: i64) -> VerifiedToken {
    VerifiedToken {
        identity: identity(),
        audiences: vec!["example-client".into()],
        authorized_party: None,
        auth_time: Some((100, 0)),
        issued_at,
    }
}

fn grant_at(started: Instant) -> RefreshGrant {
    RefreshGrant::initial(
        &token_response(Some("first-fixture"), Some(60)),
        verified(100),
        Nonce::new("fixture-nonce".into()),
        started,
    )
    .unwrap()
}

#[tokio::test]
async fn refresh_setting_is_opt_in_and_requests_offline_consent() {
    let default: OidcConfig = serde_json::from_value(config_value()).unwrap();
    assert!(!default.refresh_enabled);
    let mut value = config_value();
    value["refresh_enabled"] = serde_json::json!(true);
    let explicit: OidcConfig = serde_json::from_value(value).unwrap();
    assert!(explicit.refresh_enabled);
    for enabled in [false, true] {
        let mut config = config();
        config.refresh_enabled = enabled;
        let oidc = fixture_config(config, None);
        let start = oidc.0.provider.begin().await.unwrap();
        let url = reqwest::Url::parse(start.redirect_url()).unwrap();
        let query: BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(query.get("code_challenge_method").unwrap(), "S256");
        let scope = query.get("scope").unwrap();
        assert!(scope.split_whitespace().any(|s| s == "openid"));
        assert_eq!(
            scope.split_whitespace().any(|s| s == "offline_access"),
            enabled
        );
        assert_eq!(query.get("prompt").is_some_and(|p| p == "consent"), enabled);
    }
}

#[test]
fn refresh_grant_requires_valid_lifetime_and_installs_only_the_current_credential() {
    let started = Instant::now();
    for (token, lifetime) in [
        (None, Some(60)),
        (Some(""), Some(60)),
        (Some("fixture"), None),
        (Some("fixture"), Some(0)),
    ] {
        assert!(
            RefreshGrant::initial(
                &token_response(token, lifetime),
                verified(100),
                Nonce::new("fixture-nonce".into()),
                started,
            )
            .is_err()
        );
    }
    let mut value = serde_json::json!({"access_token":"", "token_type":"Bearer", "refresh_token":"dummy", "expires_in":60});
    let empty_access: CoreTokenResponse = serde_json::from_value(value.clone()).unwrap();
    assert!(refresh_deadline(&empty_access, started).is_err());
    value["refresh_token"] = serde_json::json!("x".repeat(MAX_REFRESH_TOKEN_BYTES + 1));
    value["access_token"] = serde_json::json!("example");
    let oversized: CoreTokenResponse = serde_json::from_value(value).unwrap();
    assert!(
        RefreshGrant::initial(
            &oversized,
            verified(100),
            Nonce::new("fixture-nonce".into()),
            started
        )
        .is_err()
    );

    let response = token_response(Some("first-fixture"), Some(6));
    assert_eq!(
        refresh_deadline(&response, started).unwrap(),
        started + Duration::from_secs(3)
    );
    let original = grant_at(started);
    assert_eq!(original.due, started + Duration::from_secs(30));
    assert!(original.verify_nonce(None).is_ok());
    assert!(
        original
            .verify_nonce(Some(&Nonce::new("fixture-nonce".into())))
            .is_ok()
    );
    assert!(
        original
            .verify_nonce(Some(&Nonce::new("other-nonce".into())))
            .is_err()
    );
    let rotated = original
        .replace_from_response(&token_response(Some("second-fixture"), Some(100)), started)
        .unwrap();
    assert_eq!(rotated.token.secret(), "second-fixture");
    assert_eq!(rotated.due, started + Duration::from_secs(70));
    let kept = rotated
        .replace_from_response(&token_response(None, Some(100)), started)
        .unwrap();
    assert_eq!(kept.token.secret(), "second-fixture");
    assert!(
        kept.replace_from_response(&token_response(Some(""), Some(100)), started)
            .is_err()
    );
}

#[test]
fn refreshed_claims_cannot_change_identity_or_original_authentication() {
    let original = verified(100);
    assert!(original.verify_refresh(&verified(200), 200, 200).is_ok());
    let mut refreshed = verified(200);
    refreshed.auth_time = None;
    assert!(original.verify_refresh(&refreshed, 200, 200).is_ok());
    for changed in [
        VerifiedToken {
            identity: VerifiedIdentity {
                issuer: "https://other.example/".into(),
                ..identity()
            },
            ..verified(200)
        },
        VerifiedToken {
            identity: VerifiedIdentity {
                subject: "different".into(),
                ..identity()
            },
            ..verified(200)
        },
        VerifiedToken {
            audiences: vec!["other-client".into()],
            ..verified(200)
        },
        VerifiedToken {
            authorized_party: Some("other-client".into()),
            ..verified(200)
        },
        VerifiedToken {
            auth_time: Some((200, 0)),
            ..verified(200)
        },
        verified(99),
        verified(130),
        verified(270),
    ] {
        assert_eq!(
            original.verify_refresh(&changed, 200, 200),
            Err(OidcRequestError::Forbidden)
        );
    }
}

#[tokio::test]
async fn optional_id_token_and_initial_binding_survive_rotated_refresh_token() {
    let oidc = fixture();
    let started = Instant::now();
    let current = grant_at(started);
    let (renewed, claims) = oidc
        .0
        .provider
        .validate_refresh_response(
            current,
            &token_response(Some("second-fixture"), Some(60)),
            started,
            200,
        )
        .await
        .unwrap();
    assert!(claims.is_none());
    assert_eq!(renewed.token.secret(), "second-fixture");
    assert_eq!(renewed.original.identity, identity());
    // A supplied ID token must go through the maintained verifier even on refresh.
    let now = unix_seconds().unwrap();
    let claims: CoreIdTokenClaims = serde_json::from_value(serde_json::json!({
        "iss":"https://idp.example/","aud":"example-client","sub":"subject-1",
        "iat":now,"exp":now+300,
    }))
    .unwrap();
    let token = CoreIdToken::new(
        claims,
        &CoreHmacKey::new("example"),
        CoreJwsSigningAlgorithm::HmacSha256,
        None,
        None,
    )
    .unwrap();
    let response: CoreTokenResponse = serde_json::from_value(serde_json::json!({
        "access_token":"example","token_type":"Bearer","expires_in":60,
        "id_token":token.to_string(),"refresh_token":"dummy"
    }))
    .unwrap();
    assert!(matches!(
        oidc.0
            .provider
            .validate_refresh_response(renewed, &response, started, now)
            .await,
        Err(OidcRequestError::Forbidden)
    ));
}

struct ManualClock(AtomicU64);
impl SessionClock for ManualClock {
    fn now_seconds(&self) -> Result<u64, SessionClockError> {
        Ok(self.0.load(Ordering::SeqCst))
    }
}

struct RefreshFixture {
    oidc: Oidc,
    app: Router,
    cookie: String,
    first: Session<SessionState>,
    second: Session<SessionState>,
    binding: Binding,
    refresh: RefreshSession,
    clock: Arc<ManualClock>,
}

fn credentials(grant: RefreshGrant) -> Credentials {
    Credentials {
        refresh: Some(grant),
        access: None,
    }
}

fn retained(grant: RefreshGrant) -> RefreshOutcome {
    RefreshOutcome {
        credentials: credentials(grant),
        claims: None,
    }
}

async fn refresh_fixture() -> RefreshFixture {
    refresh_fixture_with_logout(None).await
}

async fn refresh_fixture_with_logout(target: Option<RevocationTarget>) -> RefreshFixture {
    let mut oidc = fixture();
    let clock = Arc::new(ManualClock(AtomicU64::new(1000)));
    let inner = Arc::get_mut(&mut oidc.0).unwrap();
    inner.refresh_enabled = true;
    inner.revoke_on_logout = target;
    inner.sessions =
        SessionManager::with_clock(config().validate().unwrap().sessions, clock.clone());
    let binding = Binding {
        identity: identity(),
        account: Some(Account::new("operator", None).unwrap()),
    };
    let mut grant = grant_at(Instant::now());
    grant.due = Instant::now();
    let refresh = Arc::new(AsyncMutex::new(credentials(grant)));
    let captured = Arc::new(Mutex::new(None));
    let sink = captured.clone();
    let captures = Router::new()
        .route(
            "/capture-session",
            get(
                move |Extension(session): Extension<Session<SessionState>>| {
                    let sink = sink.clone();
                    async move {
                        *sink.lock().unwrap() = Some(session);
                        StatusCode::NO_CONTENT
                    }
                },
            ),
        )
        .route_layer(from_fn_with_state(
            oidc.0.sessions.clone(),
            session_middleware::<SessionState>,
        ));
    let app = seeded(
        &oidc,
        SessionState {
            pending: None,
            binding: Some(binding.clone()),
            claims: Some(session_claims(binding.identity.subject())),
            refresh: Some(refresh.clone()),
            logout: None,
        },
    )
    .merge(captures)
    .merge(oidc.routes())
    .merge(oidc.protect(Router::new().route("/required", get(|| async { "required" }))));
    let cookie = cookie(&request(&app, Method::GET, "/seed", None, None, "").await);
    let mut sessions = Vec::new();
    for _ in 0..2 {
        assert_eq!(
            request(
                &app,
                Method::GET,
                "/capture-session",
                Some(&cookie),
                None,
                ""
            )
            .await
            .status(),
            StatusCode::NO_CONTENT
        );
        sessions.push(captured.lock().unwrap().take().unwrap());
    }
    let second = sessions.pop().unwrap();
    let first = sessions.pop().unwrap();
    RefreshFixture {
        oidc,
        app,
        cookie,
        first,
        second,
        binding,
        refresh,
        clock,
    }
}

#[tokio::test]
async fn concurrent_requests_share_rotation_and_preserve_session_csrf_and_expiry() {
    let f = refresh_fixture().await;
    let csrf = f.first.csrf_token().unwrap();
    let entered = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let first = {
        let (oidc, session, binding, entered, resume, calls) = (
            f.oidc.clone(),
            f.first.clone(),
            f.binding.clone(),
            entered.clone(),
            resume.clone(),
            calls.clone(),
        );
        tokio::spawn(async move {
            oidc.refresh_if_due(&session, &binding, move |grant, _| async move {
                calls.fetch_add(1, Ordering::SeqCst);
                entered.notify_one();
                resume.notified().await;
                grant
                    .replace_from_response(
                        &token_response(Some("rotated-fixture"), Some(60)),
                        Instant::now(),
                    )
                    .map(retained)
            })
            .await
        })
    };
    tokio::time::timeout(Duration::from_secs(1), entered.notified())
        .await
        .unwrap();
    let second = {
        let (oidc, session, binding, calls) = (
            f.oidc.clone(),
            f.second.clone(),
            f.binding.clone(),
            calls.clone(),
        );
        tokio::spawn(async move {
            oidc.refresh_if_due(&session, &binding, move |grant, _| async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(retained(grant))
            })
            .await
        })
    };
    tokio::task::yield_now().await;
    assert!(!second.is_finished());
    resume.notify_one();
    assert!(first.await.unwrap().is_ok());
    assert!(second.await.unwrap().is_ok());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        f.refresh
            .lock()
            .await
            .refresh
            .as_ref()
            .unwrap()
            .token
            .secret(),
        "rotated-fixture"
    );
    assert_eq!(f.second.csrf_token().unwrap(), csrf);
    let response = request(&f.app, Method::GET, "/required", Some(&f.cookie), None, "").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    // A second renewal uses the replacement rather than the first token.
    f.refresh.lock().await.refresh.as_mut().unwrap().due = Instant::now();
    assert!(
        f.oidc
            .refresh_if_due(&f.second, &f.binding, |grant, _| async move {
                assert_eq!(grant.token.secret(), "rotated-fixture");
                grant
                    .replace_from_response(&token_response(None, Some(60)), Instant::now())
                    .map(retained)
            })
            .await
            .is_ok()
    );
    f.clock
        .0
        .store(1000 + config().session_ttl_seconds, Ordering::SeqCst);
    assert!(matches!(
        f.oidc.check_binding(&f.first, &f.binding).await,
        Err(OidcRequestError::Forbidden)
    ));
}

#[tokio::test]
async fn cancelled_or_failed_refresh_never_reuses_the_consumed_credential() {
    let f = refresh_fixture().await;
    let entered = Arc::new(Notify::new());
    let task = {
        let (oidc, session, binding, entered) = (
            f.oidc.clone(),
            f.first.clone(),
            f.binding.clone(),
            entered.clone(),
        );
        tokio::spawn(async move {
            oidc.refresh_if_due(&session, &binding, move |_, _| async move {
                entered.notify_one();
                std::future::pending::<Result<RefreshOutcome, OidcRequestError>>().await
            })
            .await
        })
    };
    tokio::time::timeout(Duration::from_secs(1), entered.notified())
        .await
        .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(f.refresh.lock().await.refresh.is_none());
    assert_eq!(
        f.oidc
            .refresh_if_due(&f.second, &f.binding, |_, _| async {
                panic!("cancelled grant must not be retried")
            })
            .await,
        Err(OidcRequestError::Forbidden)
    );
    assert!(matches!(f.first.read(), Err(SessionError::Destroyed)));

    let f = refresh_fixture().await;
    assert_eq!(
        f.oidc
            .refresh_if_due(&f.first, &f.binding, |_, _| async {
                Err(OidcRequestError::Unavailable)
            })
            .await,
        Err(OidcRequestError::Unavailable)
    );
    assert!(f.refresh.lock().await.refresh.is_none());
    assert!(matches!(f.second.read(), Err(SessionError::Destroyed)));
    let response = request(&f.app, Method::GET, "/required", Some(&f.cookie), None, "").await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn malformed_access_token_without_id_token_retires_authenticated_continuity() {
    for malformed in ["   ", "fixture\nvalue"] {
        let f = refresh_fixture().await;
        let response: CoreTokenResponse = serde_json::from_value(serde_json::json!({
            "access_token": malformed,
            "token_type": "Bearer",
            "expires_in": 60,
            "refresh_token": "dummy"
        }))
        .unwrap();
        assert!(
            RefreshGrant::initial(
                &response,
                verified(100),
                Nonce::new("fixture-nonce".into()),
                Instant::now(),
            )
            .is_err()
        );
        assert_eq!(
            f.oidc
                .refresh_if_due(&f.first, &f.binding, |grant, _| async {
                    f.oidc
                        .0
                        .provider
                        .validate_refresh_response(grant, &response, Instant::now(), 200)
                        .await
                        .map(|(grant, _)| retained(grant))
                })
                .await,
            Err(OidcRequestError::Forbidden)
        );
        assert!(f.refresh.lock().await.refresh.is_none());
        assert!(matches!(f.second.read(), Err(SessionError::Destroyed)));
        assert_eq!(
            request(&f.app, Method::GET, "/required", Some(&f.cookie), None, "")
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
    }
}

#[tokio::test]
async fn refresh_completion_cannot_resurrect_logged_out_or_expired_session() {
    for (expire, revoke) in [(false, false), (true, false), (false, true)] {
        let f = refresh_fixture_with_logout(revoke.then_some(RevocationTarget::Both)).await;
        let entered = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let task = {
            let (oidc, session, binding, entered, resume) = (
                f.oidc.clone(),
                f.first.clone(),
                f.binding.clone(),
                entered.clone(),
                resume.clone(),
            );
            tokio::spawn(async move {
                oidc.refresh_if_due(&session, &binding, move |grant, _| async move {
                    entered.notify_one();
                    resume.notified().await;
                    grant
                        .replace_from_response(
                            &token_response(Some("late-fixture"), Some(60)),
                            Instant::now(),
                        )
                        .map(retained)
                })
                .await
            })
        };
        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .unwrap();
        if expire {
            f.clock
                .0
                .store(1000 + config().session_ttl_seconds, Ordering::SeqCst);
        } else {
            let form = format!("csrf={}", f.second.csrf_token().unwrap());
            let logout = request(
                &f.app,
                Method::POST,
                LOGOUT,
                Some(&f.cookie),
                Some(ORIGIN),
                &form,
            );
            if revoke {
                tokio::pin!(logout);
                assert!(futures::FutureExt::now_or_never(logout.as_mut()).is_none());
                assert!(matches!(f.second.read(), Err(SessionError::Destroyed)));
                resume.notify_one();
                let result = logout.await;
                assert_eq!(result.status(), StatusCode::BAD_GATEWAY);
                assert!(body(result).await.contains("revocation incomplete"));
            } else {
                assert_eq!(logout.await.status(), StatusCode::SEE_OTHER);
            }
        }
        resume.notify_one();
        assert_eq!(task.await.unwrap(), Err(OidcRequestError::Forbidden));
        assert!(f.refresh.lock().await.refresh.is_none());
        assert!(matches!(
            f.oidc.check_binding(&f.second, &f.binding).await,
            Err(OidcRequestError::Forbidden)
        ));
        assert_eq!(
            request(&f.app, Method::GET, "/required", Some(&f.cookie), None, "")
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
    }
}
