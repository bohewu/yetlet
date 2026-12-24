use super::*;
use crate::auth::ClaimMappingConfig;
use axum::{
    body::{Body, to_bytes},
    http::Method,
};
use openidconnect::core::{CoreHmacKey, CoreIdToken, CoreIdTokenClaims};
use std::sync::Mutex;
use tower::ServiceExt;

mod refresh;

const CALLBACK: &str = "/auth/callback";
const HOST: &str = "127.0.0.1:3012";
const ORIGIN: &str = "http://127.0.0.1:3012";

fn config_value() -> serde_json::Value {
    serde_json::json!({
        "issuer": "https://idp.example/",
        "client_id": "example-client",
        "client_secret_ref": "example-reference",
        "redirect_uri": "http://127.0.0.1:3012/auth/callback",
        "allow_insecure_local_http": true
    })
}

fn config() -> OidcConfig {
    let mut value = config_value();
    value["mode"] = serde_json::json!("mapped");
    value["accounts"] = serde_json::json!([{"subject": "subject-1", "account_id": "operator"}]);
    serde_json::from_value(value).unwrap()
}

fn fixture_with(mapper: Arc<dyn AccountMapper>) -> Oidc {
    fixture_in_mode(Some(mapper))
}

fn fixture_in_mode(mapper: Option<Arc<dyn AccountMapper>>) -> Oidc {
    fixture_config(config(), mapper)
}

fn fixture_config(config: OidcConfig, mapper: Option<Arc<dyn AccountMapper>>) -> Oidc {
    let validated = config.validate().unwrap();
    let metadata: CoreProviderMetadata = serde_json::from_value(serde_json::json!({
        "issuer": "https://idp.example/",
        "authorization_endpoint": "https://idp.example/authorize",
        "token_endpoint": "https://idp.example/token",
        "jwks_uri": "https://idp.example/jwks",
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256","HS256"]
    }))
    .unwrap();
    let provider = OidcProvider::from_metadata(
        Registration::confidential(
            validated.provider,
            ClientSecret::new(CsrfToken::new_random().secret().clone()),
            OidcOptions::default()
                .normalize(config.refresh_enabled)
                .unwrap(),
            OidcClaimOptions::default(),
        )
        .unwrap(),
        NativeHttp::new(None, ProviderTrust::Default).unwrap(),
        &serde_json::to_vec(&metadata).unwrap(),
    )
    .unwrap();
    Oidc(Arc::new(Inner {
        callback: provider.callback_path().into(),
        provider,
        origin: validated.origin,
        after_login: "/account".into(),
        after_logout: LOGIN.into(),
        login_csp: HeaderValue::from_str(&DEFAULT_CSP.replace(
            "form-action 'self'",
            "form-action 'self' https://idp.example",
        ))
        .unwrap(),

        logout_csp: HeaderValue::from_static(DEFAULT_CSP),
        callbacks: validated.callbacks,
        returns: validated.returns,
        sessions: SessionManager::new(validated.sessions),
        mapper,
        refresh_enabled: config.refresh_enabled,
        revoke_on_logout: None,
    }))
}
fn fixture() -> Oidc {
    fixture_with(Arc::new(StaticAccounts(BTreeMap::from([(
        "subject-1".into(),
        Account::new("operator", None).unwrap(),
    )]))))
}

fn session_claims(subject: &str) -> OidcClaims {
    let id_token = VerifiedClaims::from_verified_object(
        ClaimSource::OidcIdToken,
        serde_json::Map::from_iter([("sub".into(), subject.into())]),
    )
    .unwrap();
    let principal = Principal::from_verified("https://idp.example/", subject, NAME, None).unwrap();
    OidcClaims {
        principal: Arc::new(
            ClaimMappingConfig::default()
                .apply(principal, &id_token)
                .unwrap(),
        ),
        id_token,
        user_info: None,
    }
}

fn identity() -> VerifiedIdentity {
    VerifiedIdentity {
        issuer: "https://idp.example/".into(),
        subject: "subject-1".into(),
    }
}

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    origin: Option<&str>,
    form: &str,
) -> Response {
    let mut builder = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, HOST)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    app.clone()
        .oneshot(builder.body(Body::from(form.to_owned())).unwrap())
        .await
        .unwrap()
}

fn cookie(response: &Response) -> String {
    response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}
async fn body(response: Response) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), 131072)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}
fn csrf(html: &str) -> String {
    html.split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn config_rejects_untrusted_urls_and_unsafe_redirects() {
    assert!(config().validate().is_ok());
    for issuer in [
        "http://idp.example/",
        "https://name@idp.example/",
        "https://idp.example/?private",
    ] {
        let mut c = config();
        c.issuer = issuer.into();
        assert!(c.validate().is_err());
    }
    for callback in [
        "http://localhost:3012/auth/callback",
        "https://idp.example/auth/callback",
        "http://127.0.0.1:3012/auth/login",
        "https://app.example/auth//return",
        "https://app.example/auth/../return",
        "https://app.example/auth/{return}",
        "https://app.example/auth/*return",
        "https://app.example/auth/callback?next=x",
    ] {
        let mut c = config();
        c.redirect_uri = callback.into();
        assert!(c.validate().is_err());
    }
    let mut c = config();
    c.allow_insecure_local_http = false;
    assert!(c.validate().is_err());
    for path in [
        "//elsewhere.example/",
        "/\\elsewhere.example",
        "/%2Felsewhere.example",
        "https://elsewhere.example/",
        "/hello?next=x",
        "/hello#fragment",
    ] {
        let mut c = config();
        c.after_login = path.into();
        assert!(c.validate().is_err());
    }
    let mut c = config();
    c.redirect_uri = "https://app.example/auth/callback".into();
    c.allow_insecure_local_http = false;
    assert!(c.validate().unwrap().sessions.is_secure());
    assert!(Account::new("", None).is_err());
    assert!(Account::new("local", Some("tenant\n")).is_err());
}

#[test]
fn provider_ca_accepts_exactly_one_certificate() {
    let certificate = rcgen::generate_simple_self_signed(vec!["fixture.example".into()])
        .unwrap()
        .cert
        .pem();
    assert!(NativeHttp::new(Some(&certificate), ProviderTrust::Default).is_ok());
    for invalid in [
        String::new(),
        "not a certificate".into(),
        format!("{certificate}{certificate}"),
    ] {
        assert!(matches!(
            NativeHttp::new(Some(&invalid), ProviderTrust::Default),
            Err(ClientError::InvalidConfiguration)
        ));
    }
}

#[tokio::test]
async fn exclusive_trust_is_required_by_web_and_native_registrations() {
    let secrets = crate::secrets::SettingsSecrets::new(
        [("example-reference".into(), "fixture".into())].into(),
    );
    assert!(matches!(
        Oidc::discover_with_trust(
            config(),
            &secrets,
            OidcWebOptions::default(),
            OidcClaimOptions::default(),
            ProviderTrust::ExclusivePem
        )
        .await,
        Err(OidcSetupError::InvalidConfiguration)
    ));
    assert!(matches!(
        NativeLoopbackClient::new_with_trust(
            NativeLoopbackConfig::new("https://idp.example/", "public"),
            OidcOptions::default(),
            OidcClaimOptions::default(),
            ProviderTrust::ExclusivePem
        ),
        Err(OidcSetupError::InvalidConfiguration)
    ));
}

#[tokio::test]
async fn claim_source_and_selectors_are_checked_before_secret_resolution() {
    let defaults: OidcClaimMapping = serde_json::from_str("{}").unwrap();
    assert_eq!(defaults.source, OidcClaimSource::IdToken);
    assert!(serde_json::from_str::<OidcClaimMapping>(r#"{"unknown":true}"#).is_err());
    let secrets = crate::secrets::SettingsSecrets::new(BTreeMap::new());
    let on_refresh: OidcClaimOptions = serde_json::from_str(r#"{"refresh":"on_refresh"}"#).unwrap();
    assert!(matches!(
        Oidc::discover_with_claim_options(
            config(),
            &secrets,
            OidcWebOptions::default(),
            on_refresh.clone()
        )
        .await,
        Err(OidcSetupError::InvalidConfiguration)
    ));
    assert!(matches!(
        NativeLoopbackClient::new_with_claim_options(
            NativeLoopbackConfig::new("https://idp.example/", "native"),
            OidcOptions::default(),
            on_refresh
        ),
        Err(OidcSetupError::InvalidConfiguration)
    ));
    for raw in [
        r#"{"source":"user_info"}"#,
        r#"{"mapping":{"username_claim":" "}}"#,
        r#"{"mapping":{"roles_claim":""}}"#,
    ] {
        let mapping: OidcClaimMapping = serde_json::from_str(raw).unwrap();
        assert!(matches!(
            Oidc::discover_with_claim_mapping(
                config(),
                &secrets,
                OidcWebOptions::default(),
                mapping.clone()
            )
            .await,
            Err(OidcSetupError::InvalidConfiguration)
        ));
        assert!(matches!(
            NativeLoopbackClient::new_with_claim_mapping(
                NativeLoopbackConfig::new("https://idp.example/", "native"),
                OidcOptions::default(),
                mapping
            ),
            Err(OidcSetupError::InvalidConfiguration)
        ));
    }
}

#[tokio::test]
async fn discovery_failure_categorization_keeps_invalid_metadata_distinct() {
    use openidconnect::DiscoveryError;
    type Error = DiscoveryError<std::io::Error>;
    assert_eq!(
        discovery_error(Error::Validation("fixture".into())),
        OidcSetupError::InvalidProvider
    );
    assert_eq!(
        discovery_error(Error::Request(std::io::Error::other("fixture"))),
        OidcSetupError::ProviderUnavailable
    );
    assert_eq!(
        discovery_error(Error::Response(
            StatusCode::SERVICE_UNAVAILABLE,
            vec![],
            String::new()
        )),
        OidcSetupError::ProviderUnavailable
    );
    assert_eq!(
        discovery_error(Error::Response(
            StatusCode::NOT_FOUND,
            vec![],
            String::new()
        )),
        OidcSetupError::InvalidProvider
    );
    let malformed = |_request: openidconnect::HttpRequest| async {
        Ok::<_, std::io::Error>(
            axum::http::Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .body(b"malformed".to_vec())
                .unwrap(),
        )
    };
    let error = CoreProviderMetadata::discover_async(
        IssuerUrl::new("https://idp.example/".into()).unwrap(),
        &malformed,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, DiscoveryError::Parse(_)));
    assert_eq!(discovery_error(error), OidcSetupError::InvalidProvider);
}

#[test]
fn authority_distinguishes_absent_and_invalid_default_port() {
    let origin =
        Origin::new(&reqwest::Url::parse("https://app.example/auth/callback").unwrap()).unwrap();
    for host in ["app.example", "APP.example:443"] {
        assert!(origin.matches(&host.parse().unwrap()));
    }
    for host in [
        "app.example:invalid",
        "app.example:65536",
        "app.example:",
        "foreign.example",
        "app.example:444",
    ] {
        if let Ok(authority) = host.parse() {
            assert!(!origin.matches(&authority));
        }
    }
}

#[tokio::test]
async fn startup_rejects_ambiguous_custom_mapping_and_unavailable_secret() {
    let no_secrets = crate::secrets::SettingsSecrets::new(BTreeMap::new());
    let mapper = Arc::new(StaticAccounts(BTreeMap::new()));
    assert!(matches!(
        Oidc::discover_with_mapper(config(), &no_secrets, mapper).await,
        Err(OidcSetupError::InvalidConfiguration)
    ));
    assert!(matches!(
        Oidc::discover(config(), &no_secrets).await,
        Err(OidcSetupError::SecretUnavailable)
    ));
    let mut duplicate = config();
    duplicate.accounts.push(AccountMapping {
        subject: "subject-1".into(),
        account_id: "other".into(),
    });
    assert!(matches!(
        Oidc::discover(duplicate, &no_secrets).await,
        Err(OidcSetupError::InvalidConfiguration)
    ));
}

#[tokio::test]
async fn mode_defaults_and_mapping_configuration_fail_closed() {
    let no_secrets = crate::secrets::SettingsSecrets::new(BTreeMap::new());
    let default: OidcConfig = serde_json::from_value(config_value()).unwrap();
    assert_eq!(default.mode, OidcMode::VerifiedIdentity);
    assert!(default.accounts.is_empty());
    assert!(matches!(
        Oidc::discover(default, &no_secrets).await,
        Err(OidcSetupError::SecretUnavailable)
    ));
    let mut value = config_value();
    value["mode"] = serde_json::json!("verified_identity");
    let explicit: OidcConfig = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(explicit.mode, OidcMode::VerifiedIdentity);
    let mapper = Arc::new(StaticAccounts(BTreeMap::new()));
    assert!(matches!(
        Oidc::discover_with_mapper(explicit, &no_secrets, mapper.clone()).await,
        Err(OidcSetupError::InvalidConfiguration)
    ));

    value["accounts"] = serde_json::json!([{"subject": "subject-1", "account_id": "operator"}]);
    let conflicting: OidcConfig = serde_json::from_value(value.clone()).unwrap();
    assert!(matches!(
        Oidc::discover(conflicting, &no_secrets).await,
        Err(OidcSetupError::InvalidConfiguration)
    ));
    value.as_object_mut().unwrap().remove("mode");
    let previous: OidcConfig = serde_json::from_value(value.clone()).unwrap();
    assert!(matches!(
        Oidc::discover(previous, &no_secrets).await,
        Err(OidcSetupError::InvalidConfiguration)
    ));
    value["mode"] = serde_json::json!("unknown");
    assert!(serde_json::from_value::<OidcConfig>(value).is_err());

    let mut mapped = config();
    assert_eq!(mapped.mode, OidcMode::Mapped);
    mapped.accounts.clear();
    assert!(matches!(
        Oidc::discover_with_mapper(mapped, &no_secrets, mapper.clone()).await,
        Err(OidcSetupError::SecretUnavailable)
    ));
    let empty = fixture_with(mapper);
    assert_eq!(
        empty.map(&identity()).await,
        Err(OidcRequestError::Forbidden)
    );
    assert!(
        fixture_in_mode(None)
            .map(&identity())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn login_preserves_native_form_authority_and_consumes_pending_on_rejection() {
    let oidc = fixture();
    let app = oidc.routes::<()>();
    let initial = request(&app, Method::GET, LOGIN, None, None, "").await;
    assert_eq!(initial.status(), StatusCode::OK);
    assert_eq!(initial.headers()[header::REFERRER_POLICY], "same-origin");
    assert_eq!(initial.headers()[header::CACHE_CONTROL], "no-store");
    assert!(
        initial.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("form-action 'self' https://idp.example")
    );
    let old = cookie(&initial);
    let html = body(initial).await;
    assert!(!html.contains("<script"));
    let form = format!("csrf={}", csrf(&html));
    for origin in ["null", "https://foreign.example"] {
        let rejected = request(&app, Method::POST, LOGIN, Some(&old), Some(origin), &form).await;
        assert_eq!(rejected.status(), StatusCode::FORBIDDEN);
    }
    let bad_csrf = request(
        &app,
        Method::POST,
        LOGIN,
        Some(&old),
        Some(ORIGIN),
        "csrf=invalid",
    )
    .await;
    assert_eq!(bad_csrf.status(), StatusCode::FORBIDDEN);

    let begun = request(&app, Method::POST, LOGIN, Some(&old), Some(ORIGIN), &form).await;
    assert_eq!(begun.status(), StatusCode::SEE_OTHER);
    let rotated = cookie(&begun);
    assert!(rotated != old);
    let url = reqwest::Url::parse(begun.headers()[header::LOCATION].to_str().unwrap()).unwrap();
    let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["response_type"], "code");
    for key in ["state", "nonce", "code_challenge"] {
        assert!(!query[key].is_empty());
    }

    let wrong = request(
        &app,
        Method::GET,
        "/auth/callback?state=invalid&code=example",
        Some(&rotated),
        None,
        "",
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
    assert_eq!(wrong.headers()[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(wrong.headers()[header::CACHE_CONTROL], "no-store");
    let retry = format!("{CALLBACK}?state={}&code=example", query["state"]);
    let consumed = request(&app, Method::GET, &retry, Some(&rotated), None, "").await;
    assert_eq!(consumed.status(), StatusCode::FORBIDDEN);

    let foreign = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri(LOGIN)
                .header(header::HOST, "other.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
    let duplicate = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri(LOGIN)
                .header(header::HOST, HOST)
                .header(header::ORIGIN, ORIGIN)
                .header(header::ORIGIN, ORIGIN)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(duplicate.status(), StatusCode::FORBIDDEN);
}

fn seeded(oidc: &Oidc, state: SessionState) -> Router {
    // The synthetic fixture seeds only the private Session for focused tests.
    Router::new()
        .route(
            "/seed",
            get(
                move |Extension(session): Extension<Session<SessionState>>| {
                    let state = state.clone();
                    async move {
                        session.replace_and_rotate(state).unwrap();
                        StatusCode::NO_CONTENT
                    }
                },
            ),
        )
        .route_layer(from_fn_with_state(
            oidc.0.sessions.clone(),
            session_middleware::<SessionState>,
        ))
}

#[tokio::test]
async fn expired_and_mismatched_issuer_callbacks_never_exchange() {
    for expired in [true, false] {
        let oidc = fixture();
        let mut pending = oidc.0.provider.begin().await.unwrap().into_transaction();
        let state = pending.state.clone();
        if expired {
            pending.deadline = Instant::now();
        }
        let app = seeded(
            &oidc,
            SessionState {
                pending: Some(Arc::new(Mutex::new(Some(pending)))),
                binding: None,
                claims: None,
                refresh: None,
                logout: None,
            },
        )
        .merge(oidc.routes());
        let seed = request(&app, Method::GET, "/seed", None, None, "").await;
        let cookie = cookie(&seed);
        let path =
            format!("{CALLBACK}?state={state}&code=example&iss=https%3A%2F%2Fwrong.example%2F");
        let denied = request(&app, Method::GET, &path, Some(&cookie), None, "").await;
        assert_eq!(denied.status(), StatusCode::BAD_REQUEST);
        let replay = request(&app, Method::GET, &path, Some(&cookie), None, "").await;
        assert_eq!(replay.status(), StatusCode::FORBIDDEN);
    }
}

struct MutableMapper(Mutex<Result<Option<Account>, AccountError>>);
impl AccountMapper for MutableMapper {
    fn map<'a>(&'a self, identity: &'a VerifiedIdentity) -> AccountFuture<'a> {
        Box::pin(async move {
            assert!(identity == &super::tests::identity());
            self.0.lock().unwrap().clone()
        })
    }
}

#[tokio::test]
async fn protected_identity_and_account_recheck_deny_after_revocation_or_remap() {
    let account = Account::new("operator", Some("tenant-1")).unwrap();
    let mapper = Arc::new(MutableMapper(Mutex::new(Ok(Some(account.clone())))));
    let oidc = fixture_with(mapper.clone());
    let captured = Arc::new(Mutex::new(None::<OidcSession>));
    let capture = captured.clone();
    let protected = oidc.protect(
        Router::new()
            .route("/required", get(|| async { "required" }))
            .route(
                "/capture",
                get(
                    move |identity: Authenticated, mapped: Account, session: OidcSession| {
                        let capture = capture.clone();
                        async move {
                            assert_eq!(identity.principal().issuer(), "https://idp.example/");
                            assert_eq!(identity.principal().subject(), "subject-1");
                            assert_eq!(identity.principal().tenant(), Some("tenant-1"));
                            assert_eq!(mapped.id(), "operator");
                            assert_eq!(
                                session.claims().id_token().get("sub").unwrap(),
                                "subject-1"
                            );
                            *capture.lock().unwrap() = Some(session);
                            "captured"
                        }
                    },
                ),
            ),
    );
    let app = seeded(
        &oidc,
        SessionState {
            pending: None,
            claims: Some(session_claims("subject-1")),
            binding: Some(Binding {
                identity: identity(),
                account: Some(account.clone()),
            }),
            refresh: None,
            logout: None,
        },
    )
    .merge(oidc.routes())
    .merge(protected)
    .route("/public", get(|| async { "public" }));
    let anonymous = request(&app, Method::GET, "/required", None, None, "").await;
    assert_eq!(anonymous.status(), StatusCode::SEE_OTHER);
    assert_eq!(anonymous.headers()[header::LOCATION], LOGIN);
    let public = request(&app, Method::GET, "/public", None, None, "").await;
    assert!(!public.headers().contains_key(header::SET_COOKIE));
    let seed = request(&app, Method::GET, "/seed", None, None, "").await;
    let cookie = cookie(&seed);
    let read = request(&app, Method::GET, "/capture", Some(&cookie), None, "").await;
    assert_eq!(read.status(), StatusCode::OK);
    let access = captured.lock().unwrap().take().unwrap();
    let token = access.csrf_token().unwrap();
    assert!(access.verify_csrf(&token).is_ok());
    assert_eq!(
        access.verify_csrf("invalid"),
        Err(OidcRequestError::Forbidden)
    );
    assert!(access.recheck().await.unwrap() == account);
    let principal = access.recheck_identity().await.unwrap();
    assert_eq!(principal.subject(), "subject-1");
    assert_eq!(principal.tenant(), Some("tenant-1"));

    *mapper.0.lock().unwrap() = Ok(Some(Account::new("operator", Some("tenant-2")).unwrap()));
    assert!(matches!(
        access.recheck_identity().await,
        Err(OidcRequestError::Forbidden)
    ));
    *mapper.0.lock().unwrap() = Ok(Some(Account::new("other", Some("tenant-1")).unwrap()));
    let remapped = request(&app, Method::GET, "/required", Some(&cookie), None, "").await;
    assert_eq!(remapped.status(), StatusCode::FORBIDDEN);
    assert_eq!(access.recheck().await, Err(OidcRequestError::Forbidden));
    assert!(matches!(
        access.recheck_identity().await,
        Err(OidcRequestError::Forbidden)
    ));
    *mapper.0.lock().unwrap() = Err(AccountError::Unavailable);
    let unavailable = request(&app, Method::GET, "/required", Some(&cookie), None, "").await;
    assert_eq!(unavailable.status(), StatusCode::SERVICE_UNAVAILABLE);
    *mapper.0.lock().unwrap() = Ok(None);
    assert_eq!(access.recheck().await, Err(OidcRequestError::Forbidden));
    *mapper.0.lock().unwrap() = Ok(Some(account));
    let signout = request(&app, Method::GET, LOGOUT, Some(&cookie), None, "").await;
    assert_eq!(signout.headers()[header::REFERRER_POLICY], "same-origin");
    let logout = request(
        &app,
        Method::POST,
        LOGOUT,
        Some(&cookie),
        Some(ORIGIN),
        &format!("csrf={token}"),
    )
    .await;
    assert_eq!(logout.status(), StatusCode::SEE_OTHER);
    // A handler that captured the identity before a concurrent logout must deny its write.
    assert_eq!(access.recheck().await, Err(OidcRequestError::Forbidden));
    let retired = request(&app, Method::GET, "/required", Some(&cookie), None, "").await;
    assert_eq!(retired.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn retirement_during_async_account_recheck_denies() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::sync::Notify;

    struct PausingMapper {
        account: Account,
        pause: AtomicBool,
        entered: Notify,
        resume: Notify,
    }
    impl AccountMapper for PausingMapper {
        fn map<'a>(&'a self, _identity: &'a VerifiedIdentity) -> AccountFuture<'a> {
            Box::pin(async move {
                if self.pause.load(Ordering::SeqCst) {
                    self.entered.notify_one();
                    self.resume.notified().await;
                }
                Ok(Some(self.account.clone()))
            })
        }
    }

    let account = Account::new("operator", None).unwrap();
    let mapper = Arc::new(PausingMapper {
        account: account.clone(),
        pause: AtomicBool::new(false),
        entered: Notify::new(),
        resume: Notify::new(),
    });
    let oidc = fixture_with(mapper.clone());
    let captured = Arc::new(Mutex::new(None::<OidcSession>));
    let capture = captured.clone();
    let app = seeded(
        &oidc,
        SessionState {
            pending: None,
            claims: Some(session_claims("subject-1")),
            binding: Some(Binding {
                identity: identity(),
                account: Some(account),
            }),
            refresh: None,
            logout: None,
        },
    )
    .merge(oidc.routes())
    .merge(oidc.protect(Router::new().route(
        "/capture",
        get(move |session: OidcSession| {
            let capture = capture.clone();
            async move {
                *capture.lock().unwrap() = Some(session);
                "captured"
            }
        }),
    )));
    let seed = request(&app, Method::GET, "/seed", None, None, "").await;
    let cookie = cookie(&seed);
    assert_eq!(
        request(&app, Method::GET, "/capture", Some(&cookie), None, "")
            .await
            .status(),
        StatusCode::OK
    );
    let access = captured.lock().unwrap().take().unwrap();
    let token = access.csrf_token().unwrap();
    mapper.pause.store(true, Ordering::SeqCst);
    let recheck = tokio::spawn(async move { access.recheck().await });
    tokio::time::timeout(Duration::from_secs(1), mapper.entered.notified())
        .await
        .unwrap();
    let logout = request(
        &app,
        Method::POST,
        LOGOUT,
        Some(&cookie),
        Some(ORIGIN),
        &format!("csrf={token}"),
    )
    .await;
    assert_eq!(logout.status(), StatusCode::SEE_OTHER);
    mapper.resume.notify_one();
    assert_eq!(recheck.await.unwrap(), Err(OidcRequestError::Forbidden));
}

#[tokio::test]
async fn identity_only_exposes_verified_principal_without_local_authority() {
    let oidc = fixture_in_mode(None);
    let captured = Arc::new(Mutex::new(None::<OidcSession>));
    let capture = captured.clone();
    let app = seeded(
        &oidc,
        SessionState {
            pending: None,
            claims: Some(session_claims("operator")),
            binding: Some(Binding {
                identity: VerifiedIdentity {
                    issuer: "https://idp.example/".into(),
                    subject: "operator".into(),
                },
                account: None,
            }),
            refresh: None,
            logout: None,
        },
    )
    .merge(oidc.routes())
    .merge(
        oidc.protect(
            Router::new()
                .route("/required", get(|| async { "required" }))
                .route("/mapped", get(|_: Account| async { "mapped" }))
                .route(
                    "/capture",
                    get(move |identity: Authenticated, session: OidcSession| {
                        let capture = capture.clone();
                        async move {
                            assert_eq!(identity.principal().issuer(), "https://idp.example/");
                            assert_eq!(identity.principal().subject(), "operator");
                            assert_eq!(identity.principal().authentication_name(), "oidc");
                            assert_eq!(identity.principal().tenant(), None);
                            *capture.lock().unwrap() = Some(session);
                            "captured"
                        }
                    }),
                ),
        ),
    )
    .route("/public", get(|| async { "public" }));
    let anonymous = request(&app, Method::GET, "/required", None, None, "").await;
    assert_eq!(anonymous.status(), StatusCode::SEE_OTHER);
    let public = request(&app, Method::GET, "/public", None, None, "").await;
    assert_eq!(public.status(), StatusCode::OK);
    assert!(!public.headers().contains_key(header::SET_COOKIE));
    let seed = request(&app, Method::GET, "/seed", None, None, "").await;
    let cookie = cookie(&seed);
    let read = request(&app, Method::GET, "/capture", Some(&cookie), None, "").await;
    assert_eq!(read.status(), StatusCode::OK);
    assert_eq!(
        request(&app, Method::GET, "/required", Some(&cookie), None, "")
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        request(&app, Method::GET, "/mapped", Some(&cookie), None, "")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let access = captured.lock().unwrap().take().unwrap();
    assert_eq!(access.recheck().await, Err(OidcRequestError::Forbidden));
    let principal = access.recheck_identity().await.unwrap();
    assert_eq!(principal.issuer(), "https://idp.example/");
    assert_eq!(principal.subject(), "operator");
    assert_eq!(principal.tenant(), None);
    let token = access.csrf_token().unwrap();
    assert!(access.verify_csrf(&token).is_ok());
    assert_eq!(
        access.verify_csrf("invalid"),
        Err(OidcRequestError::Forbidden)
    );
    let logout = request(
        &app,
        Method::POST,
        LOGOUT,
        Some(&cookie),
        Some(ORIGIN),
        &format!("csrf={token}"),
    )
    .await;
    assert_eq!(logout.status(), StatusCode::SEE_OTHER);
    assert!(matches!(
        access.recheck_identity().await,
        Err(OidcRequestError::Forbidden)
    ));
    assert_eq!(
        request(&app, Method::GET, "/required", Some(&cookie), None, "")
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn verifier_rejects_symmetric_id_token_even_when_discovery_advertises_it() {
    let oidc = fixture();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let claims: CoreIdTokenClaims = serde_json::from_value(serde_json::json!({
        "iss":"https://idp.example/","aud":"example-client","sub":"subject-1",
        "iat":now, "exp":now+300, "nonce":"fixture-nonce"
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
        "access_token":"example", "token_type":"Bearer", "id_token":token.to_string()
    }))
    .unwrap();
    assert!(matches!(
        oidc.0
            .provider
            .verify_response(&response, &Nonce::new("fixture-nonce".into()), None)
            .await,
        Err(OidcRequestError::InvalidRequest)
    ));
}

#[cfg(feature = "config")]
#[test]
fn config_loader_preserves_opaque_subject_values() {
    struct Fixture(std::path::PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let path = std::env::temp_dir().join(format!("yetlet-oidc-config-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let dir = Fixture(path);
    std::fs::write(dir.0.join("development.toml"), "").unwrap();
    std::fs::write(
        dir.0.join("base.toml"),
        r#"
issuer = "https://idp.example/"
client_id = "example-client"
client_secret_ref = "example-reference"
redirect_uri = "http://127.0.0.1:3012/auth/callback"
allow_insecure_local_http = true
mode = "mapped"
[[accounts]]
subject = "user-ABC:456"
account_id = "operator"
"#,
    )
    .unwrap();
    let config: OidcConfig = crate::config::Loader::new(&dir.0, "YT_OIDC_TEST")
        .load_with_env([("YT_OIDC_TEST_ENVIRONMENT".into(), "Development".into())])
        .unwrap();
    assert_eq!(config.accounts.len(), 1);
    assert_eq!(config.mode, OidcMode::Mapped);
    assert_eq!(config.accounts[0].subject, "user-ABC:456");
    assert_eq!(config.accounts[0].account_id, "operator");
    assert!(config.validate().is_ok());
}

// These optional native features supply an in-process TLS server and ephemeral RSA signing keys.
#[cfg(all(feature = "web-tls", feature = "signing"))]
mod provider_https;
