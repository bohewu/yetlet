use super::*;
use crate::secrets::SettingsSecrets;
use ::oauth2::url::{Url, form_urlencoded};
use base64::prelude::*;
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use openidconnect::{PrivateSigningKey, core::CoreRsaPrivateSigningKey};
use serde_json::{Value, json};
use tokio::net::TcpListener;

mod loopback;

fn key() -> CoreRsaPrivateSigningKey {
    let pem = openssl::rsa::Rsa::generate(2048)
        .unwrap()
        .private_key_to_pem()
        .unwrap();
    CoreRsaPrivateSigningKey::from_pem(std::str::from_utf8(&pem).unwrap(), None).unwrap()
}

fn token(key: &CoreRsaPrivateSigningKey, claims: Value) -> Value {
    let input = format!(
        "{}.{}",
        BASE64_URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256"}"#),
        BASE64_URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let signature = key.sign(&SUPPORTED_ALG, input.as_bytes()).unwrap();
    let credential = || {
        let mut bytes = [0; 32];
        openssl::rand::rand_bytes(&mut bytes).unwrap();
        BASE64_URL_SAFE_NO_PAD.encode(bytes)
    };
    json!({"access_token":credential(),"token_type":"Bearer","expires_in":300,
        "refresh_token":credential(),
        "id_token":format!("{input}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature))})
}

#[derive(Default)]
struct Replies {
    metadata: Value,
    keys: Value,
    token: Value,
    par: Value,
    forms: Vec<(bool, BTreeMap<String, String>)>,
    reads: usize,
}

impl Replies {
    fn trust(&mut self, key: &CoreRsaPrivateSigningKey) {
        self.keys = json!({"keys":[key.as_verification_key()]});
    }
}

async fn serve(State(data): State<Arc<Mutex<Replies>>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let bytes = to_bytes(body, 8192).await.unwrap();
    let mut replies = data.lock().unwrap();
    if parts.method == Method::POST {
        let basic = parts
            .headers
            .get(header::AUTHORIZATION)
            .is_some_and(|value| {
                value
                    == format!(
                        "Basic {}",
                        BASE64_STANDARD.encode("example-client:fixture-secret")
                    )
                    .as_str()
            });
        assert_eq!(parts.headers.contains_key(header::AUTHORIZATION), basic);
        let pairs = form_urlencoded::parse(&bytes);
        let fields: BTreeMap<_, _> = pairs.into_owned().collect();
        assert_eq!(pairs.count(), fields.len());
        replies.forms.push((basic, fields));
    }
    let (status, body) = match parts.uri.path() {
        "/.well-known/openid-configuration" => (StatusCode::OK, &replies.metadata),
        "/keys" => {
            replies.reads += 1;
            (StatusCode::OK, &replies.keys)
        }
        "/par" => (StatusCode::CREATED, &replies.par),
        "/token" => (StatusCode::OK, &replies.token),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (status, axum::Json(body)).into_response()
}

struct Fixture {
    issuer: String,
    ca: String,
    data: Arc<Mutex<Replies>>,
    task: tokio::task::JoinHandle<()>,
}

impl Fixture {
    async fn new(initial: &CoreRsaPrivateSigningKey) -> Self {
        Self::new_at(initial, "127.0.0.1").await
    }

    async fn new_at(initial: &CoreRsaPrivateSigningKey, host: &str) -> Self {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("https://{host}:{}", tcp.local_addr().unwrap().port());
        let pair = rcgen::generate_simple_self_signed(vec![host.into()]).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![pair.cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der()).into(),
        )
        .unwrap();
        let tls = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let mut replies = Replies {
            metadata: json!({
                "issuer":issuer, "authorization_endpoint":format!("{issuer}/authorize"),
                "token_endpoint":format!("{issuer}/token"),"jwks_uri":format!("{issuer}/keys"),
                "end_session_endpoint":format!("{issuer}/logout"),
                "pushed_authorization_request_endpoint":format!("{issuer}/par"),
                "authorization_response_iss_parameter_supported":true,
                "response_types_supported":["code"],"subject_types_supported":["public"],
                "id_token_signing_alg_values_supported":["RS256"]
            }),
            par: json!({"request_uri":"urn:fixture:auth","expires_in":60}),
            ..Default::default()
        };
        replies.trust(initial);
        let data = Arc::new(Mutex::new(replies));
        let app = Router::new().fallback(serve).with_state(data.clone());
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = tcp.accept().await {
                let stream = tls.accept(stream).await.unwrap();
                hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(stream), TowerToHyperService::new(app.clone()))
                    .await
                    .unwrap();
            }
        });
        Self {
            issuer,
            ca: pair.cert.pem(),
            data,
            task,
        }
    }

    fn config(&self) -> OidcProviderConfig {
        let mut config: OidcProviderConfig = serde_json::from_value(config_value()).unwrap();
        config.issuer = self.issuer.clone();
        config.provider_ca_pem = Some(self.ca.clone());
        config.redirect_uri = "https://app.example/oidc/finish".into();
        config.post_logout_redirect_uri = Some("https://app.example/oidc/return".into());
        config.endpoint_policy = OidcEndpointPolicy::SameOrigin;
        config.refresh_enabled = true;
        config
    }

    async fn discover(&self, config: OidcProviderConfig) -> Result<OidcProvider, OidcSetupError> {
        let secrets = SettingsSecrets::new(BTreeMap::from([(
            "example-reference".into(),
            "fixture-secret".into(),
        )]));
        OidcProvider::discover(config, &secrets).await
    }

    fn callback(&self, start: &OidcStart) -> OidcCallback {
        OidcCallback {
            state: start.state().into(),
            code: Some("fixture-code".into()),
            iss: Some(self.issuer.clone()),
            error: None,
        }
    }

    async fn stop(self) {
        self.task.abort();
        assert!(self.task.await.unwrap_err().is_cancelled());
    }
}

#[tokio::test]
async fn par_auth_issuer_ownership_and_fresh_code_and_refresh_keys() {
    let old = key();
    let new = key();
    let server = Fixture::new(&old).await;
    for basic in [true, false] {
        let mut config = server.config();
        let registered = if basic {
            "https://app.example:443/auth/callback"
        } else {
            "https://App.Example/auth/callback"
        };
        config.redirect_uri = registered.into();
        config.require_par = !basic;
        if !basic {
            config.response_mode = OidcResponseMode::FormPost;
            server.data.lock().unwrap().metadata["token_endpoint_auth_methods_supported"] =
                json!(["client_secret_post"]);
        }
        let provider = server.discover(config).await.unwrap();
        let other = server.discover(server.config()).await.unwrap();
        for issuer in [None, Some("https://other.example".into())] {
            let start = provider.begin().await.unwrap();
            let mut callback = server.callback(&start);
            callback.iss = issuer;
            assert!(
                provider
                    .finish(start.into_transaction(), callback)
                    .await
                    .is_err()
            );
        }
        let start = provider.begin().await.unwrap();
        let callback = server.callback(&start);
        assert!(
            other
                .finish(start.into_transaction(), callback)
                .await
                .is_err()
        );
        let start = provider.begin().await.unwrap();
        assert!(start.expires_at() <= Instant::now() + Duration::from_secs(60));
        let url = Url::parse(start.redirect_url()).unwrap();
        let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query.len(), 2);
        assert_eq!(query["request_uri"], "urn:fixture:auth");
        assert_eq!(query["client_id"], "example-client");
        let now = unix_seconds().unwrap();
        let claims = {
            let mut data = server.data.lock().unwrap();
            assert_eq!(data.forms.len(), 4);
            let fields = &data.forms.last().unwrap().1;
            assert_eq!(fields["state"], start.state());
            assert_eq!(fields["redirect_uri"], registered);
            assert_eq!(
                fields["response_mode"],
                if basic { "query" } else { "form_post" }
            );
            assert_eq!(fields["code_challenge_method"], "S256");
            assert_eq!(fields["client_id"], "example-client");
            let claims = json!({"iss":server.issuer,"aud":"example-client","sub":"subject-1",
                "iat":now, "exp":now+300,"nonce":fields["nonce"]});
            data.trust(&new);
            data.token = token(&new, claims.clone());
            claims
        };
        let callback = server.callback(&start);
        let login = provider
            .clone()
            .finish(start.into_transaction(), callback)
            .await
            .unwrap();
        assert_eq!(login.identity().subject(), "subject-1");
        assert_eq!(
            login.expires_at(),
            UNIX_EPOCH + Duration::from_secs((now + 300) as u64)
        );
        let grant = login.refresh.as_ref().unwrap().lock().await.take().unwrap();
        let logout = provider.begin_logout(login.into_logout().unwrap()).unwrap();
        let state = logout.state().to_owned();
        assert!(
            other
                .finish_logout(logout.into_transaction(), &state)
                .is_err()
        );
        let rotated = {
            let mut data = server.data.lock().unwrap();
            data.trust(&old);
            data.token = token(&old, claims);
            data.token["refresh_token"].as_str().unwrap().to_owned()
        };
        assert!(grant.token.secret() != &rotated);
        let renewed = provider.exchange_refresh(grant).await.unwrap();
        assert!(renewed.token.secret() == &rotated);
        {
            let mut data = server.data.lock().unwrap();
            assert_eq!(data.forms.len(), 6);
            assert_eq!(data.forms[4].1["redirect_uri"], registered);
            for (header, fields) in data.forms.drain(..) {
                assert_eq!(header, basic);
                assert_eq!(
                    fields.get("client_secret").map(String::as_str),
                    (!basic).then_some("fixture-secret")
                );
            }
        }
    }
    server.stop().await;
}

#[tokio::test]
async fn required_and_malformed_par_do_not_fall_back() {
    let server = Fixture::new(&key()).await;
    {
        let mut data = server.data.lock().unwrap();
        data.metadata["require_pushed_authorization_requests"] = json!(true);
        data.par["expires_in"] = json!(0);
    }
    let provider = server.discover(server.config()).await.unwrap();
    assert!(provider.begin().await.is_err());
    server
        .data
        .lock()
        .unwrap()
        .metadata
        .as_object_mut()
        .unwrap()
        .remove("pushed_authorization_request_endpoint");
    assert!(matches!(
        server.discover(server.config()).await,
        Err(OidcSetupError::InvalidProvider)
    ));
    server.data.lock().unwrap().metadata["require_pushed_authorization_requests"] = json!(false);
    let mut config = server.config();
    config.require_par = true;
    assert!(server.discover(config).await.is_err());
    for endpoint in [
        Value::Null,
        json!("http://provider.example/par"),
        json!("https://provider.example/par"),
        json!(format!("{}/par?state=x", server.issuer)),
    ] {
        server.data.lock().unwrap().metadata["pushed_authorization_request_endpoint"] = endpoint;
        assert!(server.discover(server.config()).await.is_err());
    }
    assert_eq!(server.data.lock().unwrap().reads, 1);
    server.stop().await;
}

#[tokio::test]
async fn authenticated_dates_and_code_hash_gate_login_and_logout_hint() {
    let trusted = key();
    let untrusted = key();
    let server = Fixture::new(&trusted).await;
    let provider = server.discover(server.config()).await.unwrap();
    let now = unix_seconds().unwrap();
    let code_hash = openidconnect::AuthorizationCodeHash::from_code(
        &AuthorizationCode::new("fixture-code".into()),
        &SUPPORTED_ALG,
        &trusted.as_verification_key(),
    )
    .unwrap();
    for (extra, accept) in [
        (json!({"nbf":now,"c_hash":code_hash}), true),
        (json!({"iat":now-10,"nbf":now-5}), true),
        (json!({"iat":now+60}), false),
        (json!({"iat":now+300}), false),
        (json!({"nbf":now+60}), false),
        (json!({"nbf":"bad"}), false),
        (json!({"nbf":null}), false),
        (json!({"nbf":1.2}), false),
        (json!({"c_hash":null}), false),
        (json!({"c_hash":"wrong"}), false),
        (json!({"azp":"other"}), false),
        (json!({"nonce":"wrong"}), false),
        (json!({}), false),
    ] {
        let start = provider.begin().await.unwrap();
        let callback = server.callback(&start);
        {
            let mut data = server.data.lock().unwrap();
            let nonce = &data.forms.last().unwrap().1["nonce"];
            let mut claims = json!({"iss":server.issuer,"aud":"example-client","sub":"subject-1","iat":now,"exp":now+300,"nonce":nonce});
            let signing_key = if extra == json!({}) {
                &untrusted
            } else {
                &trusted
            };
            claims
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            data.token = token(signing_key, claims);
        }
        let result = provider.finish(start.into_transaction(), callback).await;
        assert_eq!(result.is_ok(), accept, "{extra}");
        if let Ok(login) = result {
            assert!(login.into_logout().is_some());
        }
    }
    server.stop().await;
}

const RP: &str = "https://app.example";
const FINISH: &str = "/oidc/finish";

async fn rp(
    app: &Router,
    method: Method,
    path: &str,
    cookie: &str,
    origin: &str,
    form: &str,
) -> Response {
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "app.example")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if !cookie.is_empty() {
        request = request.header(header::COOKIE, cookie);
    }
    if !origin.is_empty() {
        request = request.header(header::ORIGIN, origin);
    }
    app.clone()
        .oneshot(request.body(Body::from(form.to_owned())).unwrap())
        .await
        .unwrap()
}

fn set_cookie<'a>(response: &'a Response, name: &str) -> &'a str {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .find(|v| v.starts_with(name))
        .unwrap()
}
fn pair(value: &str) -> &str {
    value.split(';').next().unwrap()
}

impl Fixture {
    async fn app(&self, mode: OidcResponseMode, mapper: Option<Arc<dyn AccountMapper>>) -> Router {
        let mut config: OidcConfig = serde_json::from_value(config_value()).unwrap();
        config.issuer = self.issuer.clone();
        config.provider_ca_pem = Some(self.ca.clone());
        config.redirect_uri = format!("{RP}{FINISH}");
        config.post_logout_redirect_uri = Some(format!("{RP}/oidc/return"));
        config.after_logout = "/signed-out".into();
        config.response_mode = mode;
        let secrets = SettingsSecrets::new(BTreeMap::from([(
            "example-reference".into(),
            "fixture-secret".into(),
        )]));
        let oidc = match mapper {
            None => Oidc::discover(config, &secrets).await.unwrap(),
            Some(mapper) => {
                config.mode = OidcMode::Mapped;
                Oidc::discover_with_mapper(config, &secrets, mapper)
                    .await
                    .unwrap()
            }
        };
        oidc.routes().merge(oidc.protect(
            Router::new().route("/private", get(|_: Authenticated| async { "protected" })),
        ))
    }

    async fn begin_rp(
        &self,
        app: &Router,
        signing: &CoreRsaPrivateSigningKey,
    ) -> (Response, String) {
        let page = rp(app, Method::GET, LOGIN, "", "", "").await;
        let old = cookie(&page);
        let begun = rp(
            app,
            Method::POST,
            LOGIN,
            &old,
            RP,
            &format!("csrf={}", csrf(&body(page).await)),
        )
        .await;
        assert_eq!(begun.status(), StatusCode::SEE_OTHER);
        assert_eq!(begun.headers()[header::REFERRER_POLICY], "no-referrer");
        assert_ne!(pair(set_cookie(&begun, "yetlet-oidc=")), old);
        let mut data = self.data.lock().unwrap();
        let fields = &data.forms.last().unwrap().1;
        let form = form_urlencoded::Serializer::new(String::new())
            .append_pair("state", &fields["state"])
            .append_pair("code", "fixture-code")
            .append_pair("iss", &self.issuer)
            .finish();
        let now = unix_seconds().unwrap();
        data.token = token(
            signing,
            json!({"iss":self.issuer,"aud":"example-client","sub":"subject-1",
            "iat":now,"exp":now+300,"nonce":fields["nonce"]}),
        );
        (begun, form)
    }
}

async fn sign_out(app: &Router, main: &str) -> Response {
    let page = rp(app, Method::GET, LOGOUT, main, "", "").await;
    let form = format!("csrf={}", csrf(&body(page).await));
    rp(app, Method::POST, LOGOUT, main, RP, &form).await
}

#[tokio::test]
async fn both_browser_modes_rotate_before_protected_access_and_logout_is_local_first() {
    let signing = key();
    let fixture = Fixture::new(&signing).await;
    for mode in [OidcResponseMode::FormPost, OidcResponseMode::Query] {
        let app = fixture.app(mode, None).await;
        let (response, form) = fixture.begin_rp(&app, &signing).await;
        let pending = pair(set_cookie(&response, "yetlet-oidc="));
        let completed = if mode == OidcResponseMode::FormPost {
            let set = set_cookie(&response, "yetlet-oidc-callback=");
            for attribute in [
                "Secure",
                "HttpOnly",
                "SameSite=None",
                "Path=/oidc/finish",
                "Max-Age=",
            ] {
                assert!(set.contains(attribute));
            }
            assert!(!set.contains("Domain="));
            let binding = pair(set);
            for (cookies, origin) in [
                ("", fixture.issuer.as_str()),
                (pending, fixture.issuer.as_str()),
                (binding, ""),
                (binding, "null"),
                (binding, RP),
            ] {
                let denied = rp(&app, Method::POST, FINISH, cookies, origin, &form).await;
                assert_eq!(denied.status(), StatusCode::FORBIDDEN);
                assert!(!denied.headers().contains_key(header::SET_COOKIE));
            }
            let duplicate = format!("{binding}; {binding}");
            assert_eq!(
                rp(
                    &app,
                    Method::POST,
                    FINISH,
                    &duplicate,
                    &fixture.issuer,
                    &form
                )
                .await
                .status(),
                StatusCode::FORBIDDEN
            );
            for bad in [
                format!("{form}&code=other"),
                format!("{form}&q=%GG"),
                "x".repeat(8193),
            ] {
                assert_eq!(
                    rp(&app, Method::POST, FINISH, binding, &fixture.issuer, &bad)
                        .await
                        .status(),
                    StatusCode::BAD_REQUEST
                );
            }
            assert_eq!(
                rp(
                    &app,
                    Method::POST,
                    "/oidc/finish?value=2",
                    binding,
                    &fixture.issuer,
                    &form
                )
                .await
                .status(),
                StatusCode::BAD_REQUEST
            );
            assert_eq!(fixture.data.lock().unwrap().forms.len(), 1);
            let completed = rp(&app, Method::POST, FINISH, binding, &fixture.issuer, &form).await;
            assert!(set_cookie(&completed, "yetlet-oidc-callback=").contains("Max-Age=0"));
            assert_eq!(
                rp(&app, Method::POST, FINISH, binding, &fixture.issuer, &form)
                    .await
                    .status(),
                StatusCode::FORBIDDEN
            );
            completed
        } else {
            let path = format!("{FINISH}?{form}");
            assert_eq!(
                rp(&app, Method::GET, &path, "", "", "").await.status(),
                StatusCode::FORBIDDEN
            );
            rp(&app, Method::GET, &path, pending, "", "").await
        };
        assert_eq!(completed.status(), StatusCode::SEE_OTHER);
        assert_eq!(completed.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            completed.headers()[header::CONTENT_SECURITY_POLICY],
            DEFAULT_CSP
        );
        let set = set_cookie(&completed, "yetlet-oidc=");
        assert!(set.contains("SameSite=Lax") && set.contains("Secure") && set.contains("HttpOnly"));
        let main = pair(set);
        assert_ne!(main, pending);
        assert_eq!(
            rp(&app, Method::GET, "/private", pending, "", "")
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
        assert_eq!(
            body(rp(&app, Method::GET, "/private", main, "", "").await).await,
            "protected"
        );
        let logout = sign_out(&app, main).await;
        assert_eq!(
            rp(&app, Method::GET, "/private", main, "", "")
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
        assert_eq!(logout.headers()[header::REFERRER_POLICY], "no-referrer");
        assert!(
            logout.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains(&fixture.issuer)
        );
        let location = Url::parse(logout.headers()[header::LOCATION].to_str().unwrap()).unwrap();
        assert_eq!(location.path(), "/logout");
        let query: BTreeMap<_, _> = location.query_pairs().into_owned().collect();
        assert_eq!(
            query["post_logout_redirect_uri"],
            format!("{RP}/oidc/return")
        );
        assert!(query.contains_key("id_token_hint"));
        let logout_set = set_cookie(&logout, "yetlet-oidc-logout=");
        assert!(logout_set.contains("SameSite=Lax") && logout_set.contains("Path=/oidc/return"));
        let binding = pair(logout_set);
        let path = format!("/oidc/return?state={}", query["state"]);
        assert_eq!(
            rp(&app, Method::GET, &path, main, "", "").await.status(),
            StatusCode::FORBIDDEN
        );
        let returned = rp(&app, Method::GET, &path, binding, "", "").await;
        assert_eq!(returned.headers()[header::LOCATION], "/signed-out");
        assert!(set_cookie(&returned, "yetlet-oidc-logout=").contains("Max-Age=0"));
        assert_eq!(
            returned
                .headers()
                .get_all(header::SET_COOKIE)
                .iter()
                .count(),
            1
        );
        assert_eq!(
            rp(&app, Method::GET, &path, binding, "", "").await.status(),
            StatusCode::FORBIDDEN
        );
    }
    fixture.stop().await;
}

#[tokio::test]
async fn logout_during_callback_mapping_prevents_authentication() {
    use tokio::sync::Notify;
    #[derive(Default)]
    struct Mapper {
        entered: Notify,
        resume: Notify,
    }
    impl AccountMapper for Mapper {
        fn map<'a>(&'a self, _: &'a VerifiedIdentity) -> AccountFuture<'a> {
            Box::pin(async move {
                self.entered.notify_one();
                self.resume.notified().await;
                Ok(Some(Account::new("local", None).unwrap()))
            })
        }
    }
    let signing = key();
    let fixture = Fixture::new(&signing).await;
    let mapper = Arc::new(Mapper::default());
    let app = fixture
        .app(OidcResponseMode::FormPost, Some(mapper.clone()))
        .await;
    let (response, form) = fixture.begin_rp(&app, &signing).await;
    let main = pair(set_cookie(&response, "yetlet-oidc="));
    let binding = pair(set_cookie(&response, "yetlet-oidc-callback="));
    let callback = rp(&app, Method::POST, FINISH, binding, &fixture.issuer, &form);
    let retire = async {
        tokio::time::timeout(Duration::from_secs(3), mapper.entered.notified())
            .await
            .unwrap();
        let logout = sign_out(&app, main).await;
        assert_eq!(logout.headers()[header::LOCATION], "/signed-out");
        mapper.resume.notify_one();
    };
    let (denied, ()) = tokio::join!(callback, retire);
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        denied.headers().get_all(header::SET_COOKIE).iter().count(),
        1
    );
    assert!(set_cookie(&denied, "yetlet-oidc-callback=").contains("Max-Age=0"));
    fixture.stop().await;
}
