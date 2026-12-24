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
    token_status: StatusCode,
    token_stall: Option<Arc<tokio::sync::Notify>>,
    par: Value,
    user_info: String,
    media: Vec<&'static str>,
    user_info_reads: usize,
    user_info_status: StatusCode,
    revoke_status: StatusCode,
    revoke_stall: Option<Arc<tokio::sync::Notify>>,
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
    let stall = match parts.uri.path() {
        "/revoke" => data.lock().unwrap().revoke_stall.clone(),
        "/token" => data.lock().unwrap().token_stall.clone(),
        _ => None,
    };
    if let Some(entered) = stall {
        entered.notify_one();
        std::future::pending::<()>().await;
    }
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
        "/userinfo" => {
            assert_eq!(parts.method, Method::GET);
            assert!(
                parts.headers[header::AUTHORIZATION]
                    == format!("Bearer {}", replies.token["access_token"].as_str().unwrap())
                        .as_str()
            );
            assert_eq!(parts.headers[header::ACCEPT], "application/json");
            replies.user_info_reads += 1;
            let mut response = Response::new(Body::from(replies.user_info.clone()));
            *response.status_mut() = replies.user_info_status;
            for media in &replies.media {
                response
                    .headers_mut()
                    .append(header::CONTENT_TYPE, HeaderValue::from_static(media));
            }
            return response;
        }
        "/revoke" => return replies.revoke_status.into_response(),
        "/par" => (StatusCode::CREATED, &replies.par),
        "/token" => (replies.token_status, &replies.token),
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
                "userinfo_endpoint":format!("{issuer}/userinfo"),
                "revocation_endpoint":format!("{issuer}/revoke"),
                "pushed_authorization_request_endpoint":format!("{issuer}/par"),
                "authorization_response_iss_parameter_supported":true,
                "response_types_supported":["code"],"subject_types_supported":["public"],
                "id_token_signing_alg_values_supported":["RS256"]
            }),
            par: json!({"request_uri":"urn:fixture:auth","expires_in":60}),
            user_info: json!({"sub":"subject-1", "name":"profile", "department":7}).to_string(),
            media: vec!["application/json; charset=utf-8"],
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
        self.with_options(config, OidcOptions::default()).await
    }

    async fn with_options(
        &self,
        config: OidcProviderConfig,
        options: OidcOptions,
    ) -> Result<OidcProvider, OidcSetupError> {
        let secrets = SettingsSecrets::new(BTreeMap::from([(
            "example-reference".into(),
            "fixture-secret".into(),
        )]));
        OidcProvider::discover_with_options(config, &secrets, options).await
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
        assert_eq!(login.principal().username(), "subject-1");
        assert!(login.principal().roles().is_empty());
        assert_eq!(
            login.expires_at(),
            UNIX_EPOCH + Duration::from_secs((now + 300) as u64)
        );
        assert!(login.can_refresh());
        let previous = login.claims().id_token().observed_at();
        let mut claims = claims;
        claims["exp"] = json!(now + 600);
        let rotated = token(&old, claims);
        {
            let mut data = server.data.lock().unwrap();
            data.trust(&old);
            assert!(rotated["refresh_token"] != data.token["refresh_token"]);
            data.token = rotated.clone();
        }
        let before = Instant::now();
        let renewed = login.refresh().await.unwrap();
        let due = renewed.refresh_due_at().unwrap();
        let delay = Duration::from_secs(270);
        assert!((before + delay..=Instant::now() + delay).contains(&due));
        let expiry = UNIX_EPOCH + Duration::from_secs((now + 600) as u64);
        assert_eq!(renewed.expires_at(), expiry);
        assert_eq!(renewed.claims().id_token().observed_at(), previous);
        {
            let mut data = server.data.lock().unwrap();
            data.token = json!({
                "access_token": CsrfToken::new_random_len(32).into_secret(),
                "token_type": "Bearer",
                "expires_in": 20
            });
        }
        let before = Instant::now();
        let renewed = renewed.refresh().await.unwrap();
        let due = renewed.refresh_due_at().unwrap();
        let delay = Duration::from_secs(10);
        assert!((before + delay..=Instant::now() + delay).contains(&due));
        assert_eq!(renewed.expires_at(), expiry);
        assert_eq!(renewed.claims().id_token().observed_at(), previous);
        let logout = provider
            .begin_logout(renewed.into_logout().unwrap())
            .unwrap();
        assert!(
            Url::parse(logout.redirect_url())
                .unwrap()
                .query_pairs()
                .any(|(key, value)| key == "id_token_hint"
                    && Some(value.as_ref()) == rotated["id_token"].as_str())
        );
        let state = logout.state().to_owned();
        assert!(
            other
                .finish_logout(logout.into_transaction(), &state)
                .is_err()
        );
        {
            let mut data = server.data.lock().unwrap();
            assert_eq!(data.forms.len(), 7);
            assert!(data.forms[6].1["refresh_token"] == rotated["refresh_token"]);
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
async fn par_delivery_and_browser_callback_have_independent_deadlines() {
    let signing = key();
    let server = Fixture::new(&signing).await;
    server.data.lock().unwrap().par["expires_in"] = json!(1);
    let provider = server.discover(server.config()).await.unwrap();

    let expired = provider.begin().await.unwrap();
    let callback = server.callback(&expired);
    let mut transaction = expired.into_transaction();
    transaction.deadline = Instant::now();
    assert!(provider.finish(transaction, callback).await.is_err());

    let start = provider.begin().await.unwrap();
    let mut callback = server.callback(&start);
    callback.state = CsrfToken::new_random_len(32).into_secret();
    assert!(
        provider
            .finish(start.into_transaction(), callback)
            .await
            .is_err()
    );
    assert_eq!(server.data.lock().unwrap().forms.len(), 2);

    let before = Instant::now();
    let start = provider.begin().await.unwrap();
    assert_eq!(start.expires_at(), start.delivery_deadline());
    assert!(start.delivery_deadline() < start.callback_deadline());
    assert!(start.callback_deadline() >= before + PENDING_TTL);
    assert!(start.callback_deadline() <= Instant::now() + PENDING_TTL);
    assert!(start.try_redirect_url().unwrap().contains("request_uri="));
    {
        let mut data = server.data.lock().unwrap();
        let fields = &data.forms.last().unwrap().1;
        for name in ["state", "nonce"] {
            let value = &fields[name];
            assert_eq!(value.len(), 43);
            assert_eq!(BASE64_URL_SAFE_NO_PAD.decode(value).unwrap().len(), 32);
            assert!(data.forms[..2].iter().all(|(_, prev)| prev[name] != *value));
        }
        assert!(fields["state"] != fields["nonce"]);
        let now = unix_seconds().unwrap();
        data.token = token(
            &signing,
            json!({"iss":server.issuer,"aud":"example-client","sub":"subject-1",
                "iat":now,"exp":now+300,"nonce":fields["nonce"]}),
        );
    }
    tokio::time::sleep_until(start.delivery_deadline().into()).await;
    assert!(start.try_redirect_url().is_err());
    let callback = server.callback(&start);
    let login = provider
        .finish(start.into_transaction(), callback)
        .await
        .unwrap();
    let logout = provider.begin_logout(login.into_logout().unwrap()).unwrap();
    let state = logout.state();
    assert_eq!(state.len(), 64);
    assert!(
        state
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    let wrong = format!(
        "{}{}",
        if state.starts_with('0') { '1' } else { '0' },
        &state[1..]
    );
    assert!(
        provider
            .finish_logout(logout.into_transaction(), &wrong)
            .is_err()
    );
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
        self.app_options(mode, mapper, OidcWebOptions::default())
            .await
    }

    async fn app_options(
        &self,
        mode: OidcResponseMode,
        mapper: Option<Arc<dyn AccountMapper>>,
        options: OidcWebOptions,
    ) -> Router {
        let mut config: OidcConfig = serde_json::from_value(config_value()).unwrap();
        config.refresh_enabled = options.revoke_on_logout == Some(RevocationTarget::Both);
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
            None => Oidc::discover_with_options(config, &secrets, options)
                .await
                .unwrap(),
            Some(mapper) => {
                config.mode = OidcMode::Mapped;
                Oidc::discover_with_mapper_and_options(config, &secrets, mapper, options)
                    .await
                    .unwrap()
            }
        };
        oidc.routes().merge(oidc.protect(Router::new().route(
            "/private",
            get(|auth: Authenticated, session: OidcSession| async move {
                assert_eq!(auth.principal().username(), "subject-1");
                assert!(auth.principal().roles().is_empty());
                assert_eq!(session.claims().id_token().get("sub").unwrap(), "subject-1");
                if let Some(profile) = session.claims().user_info() {
                    assert_eq!(profile.get("department").unwrap(), 7);
                }
                "protected"
            }),
        )))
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
            "iat":now,"exp":now+300,"nonce":fields["nonce"],"handle":"signed","groups":"reader"}),
        );
        (begun, form)
    }
}

async fn sign_out(app: &Router, main: &str) -> Response {
    let page = rp(app, Method::GET, LOGOUT, main, "", "").await;
    let form = format!("csrf={}", csrf(&body(page).await));
    rp(app, Method::POST, LOGOUT, main, RP, &form).await
}

fn nested_options(source: OidcClaimSource, refresh: OidcClaimRefreshPolicy) -> OidcClaimOptions {
    OidcClaimOptions {
        mapping: ClaimMappingConfig {
            username_claim_pointer: Some("/account/handle".into()),
            roles_claim_pointer: Some("/account/roles".into()),
            ..Default::default()
        },
        source,
        refresh,
    }
}

impl Fixture {
    // Both clients use PAR. Reuse the original nonce and identity on refresh.
    fn attributes(
        &self,
        signing: &CoreRsaPrivateSigningKey,
        source: OidcClaimSource,
        account: Value,
    ) {
        let mut data = self.data.lock().unwrap();
        let fields = &data
            .forms
            .iter()
            .rev()
            .find(|(_, form)| form.contains_key("nonce"))
            .unwrap()
            .1;
        let other = json!({"handle":"unselected","roles":"ignored"});
        let (id, profile) = match source {
            OidcClaimSource::IdToken => (account, other),
            OidcClaimSource::UserInfo => (other, account),
        };
        let now = unix_seconds().unwrap();
        data.token = token(
            signing,
            json!({
                "iss":self.issuer, "aud":fields["client_id"], "sub":"subject-1",
                "iat":now, "exp":now+300, "nonce":fields["nonce"],
                "account":id, "account.handle":"literal", "/account/roles":"literal"
            }),
        );
        data.user_info = json!({
            "sub":"subject-1", "account":profile, "account.handle":"literal", "/account/roles":"literal"
        }).to_string();
        data.user_info_status = StatusCode::OK;
    }
}

fn observations(
    claims: &OidcClaims,
    source: OidcClaimSource,
) -> (&VerifiedClaims, &VerifiedClaims) {
    let id = claims.id_token();
    let profile = claims.user_info().unwrap();
    match source {
        OidcClaimSource::IdToken => (id, profile),
        OidcClaimSource::UserInfo => (profile, id),
    }
}

fn assert_attributes(
    principal: &Principal,
    claims: &OidcClaims,
    source: OidcClaimSource,
    username: &str,
    roles: &[&str],
) {
    let (selected, other) = observations(claims, source);
    assert_eq!(principal.subject(), "subject-1");
    assert_eq!(principal.username(), username);
    assert_eq!(principal.roles(), roles);
    assert_eq!(principal.claims_updated_at(), Some(selected.observed_at()));
    assert_eq!(
        selected
            .get_as_pointer::<String>("/account/handle")
            .unwrap()
            .as_deref(),
        Some(username)
    );
    assert_eq!(selected.get("account.handle").unwrap(), "literal");
    assert_eq!(
        other.get_pointer("/account/handle").unwrap().unwrap(),
        "unselected"
    );
}

#[tokio::test]
async fn owned_refresh_updates_one_source_and_revokes_the_current_credentials() {
    let signing = key();
    let server = Fixture::new(&signing).await;
    let secrets = SettingsSecrets::new(BTreeMap::from([(
        "example-reference".into(),
        "fixture-secret".into(),
    )]));
    for source in [OidcClaimSource::IdToken, OidcClaimSource::UserInfo] {
        let provider = OidcProvider::discover_with_claim_options(
            server.config(),
            &secrets,
            OidcOptions {
                user_info: true,
                revocation_enabled: true,
                ..Default::default()
            },
            nested_options(source, OidcClaimRefreshPolicy::OnRefresh),
        )
        .await
        .unwrap();
        let start = provider.begin().await.unwrap();
        let callback = server.callback(&start);
        server.attributes(
            &signing,
            source,
            json!({"handle":"first","roles":["writer"]}),
        );
        let login = provider
            .finish(start.into_transaction(), callback)
            .await
            .unwrap();
        assert_attributes(
            login.principal(),
            login.claims(),
            source,
            "first",
            &["writer"],
        );
        let retained = observations(login.claims(), source).1.observed_at();
        let expiry = login.expires_at();
        let original = server.data.lock().unwrap().token["refresh_token"].clone();
        server.attributes(&signing, source, json!({"handle":"second"}));
        {
            let mut data = server.data.lock().unwrap();
            data.token.as_object_mut().unwrap().remove("refresh_token");
            if source == OidcClaimSource::UserInfo {
                data.token.as_object_mut().unwrap().remove("id_token");
            }
        }
        let renewed = login.refresh().await.unwrap();
        assert_eq!(renewed.identity().issuer(), server.issuer);
        assert_eq!(renewed.identity().subject(), "subject-1");
        assert_attributes(renewed.principal(), renewed.claims(), source, "second", &[]);
        assert_eq!(
            observations(renewed.claims(), source).1.observed_at(),
            retained
        );
        if source == OidcClaimSource::UserInfo {
            assert_eq!(renewed.expires_at(), expiry);
        }
        let report = renewed.revoke(RevocationTarget::Both).await;
        assert_eq!(report.refresh, Some(Ok(())));
        assert_eq!(report.access, Some(Ok(())));
        let data = server.data.lock().unwrap();
        let forms = &data.forms[data.forms.len() - 3..];
        assert!(forms[0].1["refresh_token"] == original);
        assert!(forms[1].1["token"] == original);
        assert!(forms[2].1["token"] == data.token["access_token"]);
    }
    server.stop().await;
}

#[tokio::test]
async fn owned_refresh_consumes_login_on_denial_cancellation_or_disabled_grant() {
    let signing = key();
    let server = Fixture::new(&signing).await;
    let login = async |enabled| {
        let mut config = server.config();
        config.refresh_enabled = enabled;
        let provider = server.discover(config).await.unwrap();
        let start = provider.begin().await.unwrap();
        let callback = server.callback(&start);
        server.attributes(&signing, OidcClaimSource::IdToken, json!({}));
        provider
            .finish(start.into_transaction(), callback)
            .await
            .unwrap()
    };
    let disabled = login(false).await;
    assert!(!disabled.can_refresh());
    assert_eq!(disabled.refresh_due_at(), None);
    assert!(matches!(
        disabled.refresh().await,
        Err(OidcRequestError::Forbidden)
    ));
    assert_eq!(server.data.lock().unwrap().forms.len(), 2);

    let mut slot = Some(login(true).await);
    let now = unix_seconds().unwrap();
    server.data.lock().unwrap().token = token(
        &signing,
        json!({
            "iss":server.issuer, "aud":"example-client", "sub":"changed", "iat":now, "exp":now+300
        }),
    );
    assert!(matches!(
        slot.take().unwrap().refresh().await,
        Err(OidcRequestError::Forbidden)
    ));
    assert!(slot.is_none());

    slot = Some(login(true).await);
    {
        let mut data = server.data.lock().unwrap();
        data.token_status = StatusCode::BAD_REQUEST;
        data.token = json!({"error":"invalid_grant"});
    }
    assert!(matches!(
        slot.take().unwrap().refresh().await,
        Err(OidcRequestError::Forbidden)
    ));
    assert!(slot.is_none());

    server.data.lock().unwrap().token_status = StatusCode::OK;
    slot = Some(login(true).await);
    let entered = Arc::new(tokio::sync::Notify::new());
    server.data.lock().unwrap().token_stall = Some(entered.clone());
    tokio::select! {
        _ = slot.take().unwrap().refresh() => panic!("unexpected renewal completion"),
        result = tokio::time::timeout(Duration::from_secs(3), entered.notified()) => result.unwrap(),
    }
    assert!(slot.is_none());
    server.stop().await;
}

async fn web_observation(app: &Router, cookie: &str) -> (Authenticated, Arc<OidcSession>) {
    let mut response = rp(app, Method::GET, "/private", cookie, "", "").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    response.extensions_mut().remove().unwrap()
}

#[tokio::test]
async fn web_refresh_observes_one_snapshot_and_requires_login_after_failure() {
    let signing = key();
    let server = Fixture::new(&signing).await;
    let secrets = SettingsSecrets::new(BTreeMap::from([(
        "example-reference".into(),
        "fixture-secret".into(),
    )]));
    let accounts = Arc::new(StaticAccounts(BTreeMap::from([(
        "subject-1".into(),
        Account::new("local", Some("tenant-1")).unwrap(),
    )])));
    for source in [OidcClaimSource::IdToken, OidcClaimSource::UserInfo] {
        for policy in [
            OidcClaimRefreshPolicy::default(),
            OidcClaimRefreshPolicy::OnRefresh,
        ] {
            let mut config: OidcConfig = serde_json::from_value(config_value()).unwrap();
            config.mode = OidcMode::Mapped;
            config.refresh_enabled = true;
            config.issuer = server.issuer.clone();
            config.provider_ca_pem = Some(server.ca.clone());
            config.redirect_uri = format!("{RP}{FINISH}");
            let oidc = Oidc::discover_with_mapper_and_claim_options(
                config,
                &secrets,
                accounts.clone(),
                OidcWebOptions {
                    provider: OidcOptions {
                        user_info: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                nested_options(source, policy),
            )
            .await
            .unwrap();
            let app = oidc.routes().merge(oidc.protect(Router::new().route(
                "/private",
                get(|auth: Authenticated, session: OidcSession| async move {
                    assert_eq!(auth.principal().tenant(), Some("tenant-1"));
                    assert_eq!(session.recheck().await.unwrap().id(), "local");
                    (Extension((auth, Arc::new(session))), StatusCode::OK)
                }),
            )));
            let login = async |account: Value| {
                let (begun, form) = server.begin_rp(&app, &signing).await;
                server.attributes(&signing, source, account);
                let completed = rp(
                    &app,
                    Method::GET,
                    &format!("{FINISH}?{form}"),
                    &cookie(&begun),
                    "",
                    "",
                )
                .await;
                assert_eq!(completed.status(), StatusCode::SEE_OTHER);
                cookie(&completed)
            };
            let main = login(json!({"handle":"first","roles":["writer"]})).await;
            let (initial, session) = web_observation(&app, &main).await;
            assert_attributes(
                initial.principal(),
                session.claims(),
                source,
                "first",
                &["writer"],
            );
            let csrf = session.csrf_token().unwrap();
            let slot = session.0.session.read().unwrap().refresh.unwrap();
            slot.lock().await.refresh.as_mut().unwrap().due = Instant::now();
            server.attributes(&signing, source, json!({"handle":"second"}));
            let before = SystemTime::now();
            let (auth, current) = web_observation(&app, &main).await;
            current.verify_csrf(&csrf).unwrap();
            let (old, retained) = observations(session.claims(), source);
            let (new, other) = observations(current.claims(), source);
            assert_eq!(retained.observed_at(), other.observed_at());
            if policy == OidcClaimRefreshPolicy::LoginSnapshot {
                assert_attributes(
                    auth.principal(),
                    current.claims(),
                    source,
                    "first",
                    &["writer"],
                );
                assert_eq!(new.observed_at(), old.observed_at());
                continue;
            }
            assert!((before..=SystemTime::now()).contains(&new.observed_at()));
            assert!(new.get_pointer("/account/roles").unwrap().is_none());
            let checked = session.recheck_identity().await.unwrap();
            for principal in [auth.principal(), &checked] {
                assert_eq!(principal.tenant(), Some("tenant-1"));
                assert_attributes(principal, current.claims(), source, "second", &[]);
            }
            assert_attributes(
                initial.principal(),
                session.claims(),
                source,
                "first",
                &["writer"],
            );

            // Rechecking a prior request can itself renew, without mutating its snapshot.
            slot.lock().await.refresh.as_mut().unwrap().due = Instant::now();
            server.attributes(&signing, source, json!({"handle":"third","roles":"editor"}));
            let rechecked = current.recheck_identity().await.unwrap();
            assert_eq!(rechecked.username(), "third");
            assert_eq!(rechecked.roles(), ["editor"]);
            assert_attributes(auth.principal(), current.claims(), source, "second", &[]);

            slot.lock().await.refresh.as_mut().unwrap().due = Instant::now();
            {
                let mut data = server.data.lock().unwrap();
                match source {
                    OidcClaimSource::IdToken => {
                        data.token.as_object_mut().unwrap().remove("id_token");
                    }
                    OidcClaimSource::UserInfo => {
                        data.user_info =
                            json!({"sub":"other","account":{"handle":"different"}}).to_string()
                    }
                }
            }
            let failed = rp(&app, Method::GET, "/private", &main, "", "").await;
            assert_eq!(failed.status(), StatusCode::FORBIDDEN);
            assert!(set_cookie(&failed, "yetlet-oidc=").contains("Max-Age=0"));
            assert!(slot.lock().await.refresh.is_none());
            assert!(matches!(
                current.recheck_identity().await,
                Err(OidcRequestError::Forbidden)
            ));
            let denied = rp(&app, Method::GET, "/private", &main, "", "").await;
            assert_eq!(denied.status(), StatusCode::SEE_OTHER);
            assert_eq!(denied.headers()[header::LOCATION], LOGIN);
            let next = login(json!({"handle":"again", "roles":"reader"})).await;
            assert!(next != main);
            let (auth, session) = web_observation(&app, &next).await;
            assert_attributes(
                auth.principal(),
                session.claims(),
                source,
                "again",
                &["reader"],
            );
        }
    }
    server.stop().await;
}

#[tokio::test]
async fn web_mapping_uses_one_source_and_preserves_account_and_tenant_rechecks() {
    let signing = key();
    let server = Fixture::new(&signing).await;
    server.data.lock().unwrap().metadata["token_endpoint_auth_methods_supported"] =
        json!(["client_secret_post"]);
    let secrets = SettingsSecrets::new(BTreeMap::from([(
        "example-reference".into(),
        CsrfToken::new_random().secret().clone().into(),
    )]));
    let accounts = Arc::new(StaticAccounts(BTreeMap::from([(
        "subject-1".into(),
        Account::new("local", Some("tenant-1")).unwrap(),
    )])));
    for source in [OidcClaimSource::IdToken, OidcClaimSource::UserInfo] {
        let mut config: OidcConfig = serde_json::from_value(config_value()).unwrap();
        config.mode = OidcMode::Mapped;
        config.issuer = server.issuer.clone();
        config.provider_ca_pem = Some(server.ca.clone());
        config.redirect_uri = format!("{RP}{FINISH}");
        let oidc = Oidc::discover_with_mapper_and_claim_mapping(
            config,
            &secrets,
            accounts.clone(),
            OidcWebOptions {
                provider: OidcOptions {
                    user_info: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            OidcClaimMapping {
                mapping: ClaimMapping {
                    username_claim: "handle".into(),
                    roles_claim: Some("groups".into()),
                },
                source,
            },
        )
        .await
        .unwrap();
        let app = oidc.routes().merge(oidc.protect(Router::new().route(
            "/private",
            get(
                move |auth: Authenticated, account: Account, session: OidcSession| async move {
                    assert_eq!(account.id(), "local");
                    assert_eq!(session.recheck().await.unwrap(), account);
                    let checked = session.recheck_identity().await.unwrap();
                    assert!(checked.same_identity(auth.principal()));
                    for principal in [auth.principal(), &checked] {
                        assert_eq!(principal.subject(), "subject-1");
                        assert_eq!(principal.authentication_name(), NAME);
                        assert_eq!(principal.tenant(), Some("tenant-1"));
                        if source == OidcClaimSource::IdToken {
                            assert_eq!(principal.username(), "signed");
                            assert_eq!(principal.roles(), ["reader"]);
                        } else {
                            assert_eq!(principal.username(), "profile");
                            assert!(!principal.has_role("reader"));
                        }
                    }
                    if checked.has_all_roles(&["admin", "editor"]) {
                        StatusCode::OK
                    } else {
                        StatusCode::FORBIDDEN
                    }
                },
            ),
        )));
        for (profile, expected) in [
            (
                json!({"sub":"subject-1","handle":"profile","groups":["admin","editor"],"tenant":"other"}),
                Some(StatusCode::OK),
            ),
            (
                json!({"sub":"subject-1","handle":"profile"}),
                Some(StatusCode::FORBIDDEN),
            ),
            (json!({"sub":"subject-1","groups":"reader"}), None),
            (
                json!({"sub":"subject-1","handle":"profile","groups":["admin",2]}),
                None,
            ),
            (
                json!({"sub":"subject-1","handle":"profile","groups":null}),
                None,
            ),
        ] {
            server.data.lock().unwrap().user_info = profile.to_string();
            let (begun, form) = server.begin_rp(&app, &signing).await;
            let pending = pair(set_cookie(&begun, "yetlet-oidc="));
            let completed = rp(
                &app,
                Method::GET,
                &format!("{FINISH}?{form}"),
                pending,
                "",
                "",
            )
            .await;
            let expected = if source == OidcClaimSource::IdToken {
                Some(StatusCode::FORBIDDEN)
            } else {
                expected
            };
            if let Some(status) = expected {
                assert_eq!(completed.status(), StatusCode::SEE_OTHER);
                let main = pair(set_cookie(&completed, "yetlet-oidc="));
                assert!(main != pending);
                assert_eq!(
                    rp(&app, Method::GET, "/private", main, "", "")
                        .await
                        .status(),
                    status
                );
            } else {
                assert_eq!(completed.status(), StatusCode::BAD_REQUEST);
                assert_eq!(
                    rp(&app, Method::GET, "/private", pending, "", "")
                        .await
                        .status(),
                    StatusCode::SEE_OTHER
                );
            }
        }
    }
    server.stop().await;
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
            // The browser binding outlives the fixture's 60-second PAR reference.
            let cookie = cookie::Cookie::parse(set).unwrap();
            assert!(cookie.max_age().unwrap().whole_seconds() > 60);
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

#[tokio::test]
async fn only_selected_endpoints_require_query_free_trusted_metadata_and_fixed_auth() {
    let server = Fixture::new(&key()).await;
    for name in ["userinfo_endpoint", "revocation_endpoint"] {
        let options = OidcOptions {
            user_info: name == "userinfo_endpoint",
            revocation_enabled: name == "revocation_endpoint",
            ..Default::default()
        };
        let original = server.data.lock().unwrap().metadata[name].clone();
        for url in [
            Value::Null,
            json!("http://localhost/test"),
            json!("https://idp.invalid/test"),
            json!(format!("{}/test#fragment", server.issuer)),
            json!(format!("{}/test?x=y", server.issuer)),
        ] {
            server.data.lock().unwrap().metadata[name] = url;
            assert!(matches!(
                server.with_options(server.config(), options.clone()).await,
                Err(OidcSetupError::InvalidProvider)
            ));
        }
        let mut config = server.config();
        config.endpoint_policy = OidcEndpointPolicy::TrustedDiscovery;
        assert!(matches!(
            server.with_options(config, options).await,
            Err(OidcSetupError::InvalidProvider)
        ));
        assert!(server.discover(server.config()).await.is_ok());
        server.data.lock().unwrap().metadata[name] = original;
    }
    server.data.lock().unwrap().metadata["revocation_endpoint_auth_methods_supported"] =
        json!(["client_secret_post"]);
    assert!(matches!(
        server
            .with_options(
                server.config(),
                OidcOptions {
                    revocation_enabled: true,
                    ..Default::default()
                }
            )
            .await,
        Err(OidcSetupError::InvalidProvider)
    ));
    for scope in ["", "bad scope", "offline_access"] {
        let mut config = server.config();
        config.refresh_enabled = false;
        assert!(matches!(
            server
                .with_options(
                    config,
                    OidcOptions {
                        scopes: vec![scope.into()],
                        ..Default::default()
                    }
                )
                .await,
            Err(OidcSetupError::InvalidConfiguration)
        ));
    }
    server.stop().await;
}

#[tokio::test]
async fn verified_id_and_user_info_are_separate_subject_bound_snapshots() {
    let signing = key();
    let server = Fixture::new(&signing).await;
    let provider = server
        .with_options(
            server.config(),
            OidcOptions {
                scopes: vec!["profile".into(), "openid".into(), "profile".into()],
                user_info: true,
                revocation_enabled: true,
            },
        )
        .await
        .unwrap();
    let valid = server.data.lock().unwrap().user_info.clone();
    for (media, body) in [
        (vec![], valid.clone()),
        (vec!["application/json", "application/json"], valid.clone()),
        (vec!["application/jwt"], valid.clone()),
        (vec!["application/json; bad"], valid.clone()),
        (
            vec!["application/json"],
            json!({"sub":"Subject-1"}).to_string(),
        ),
        (vec!["application/json"], "{}".to_owned()),
        (
            vec!["application/json"],
            r#"{"sub":"subject-1","a":1,"a":2}"#.to_owned(),
        ),
        (
            vec!["application/json"],
            json!({"sub":"subject-1","name":"a".repeat(256*1024)}).to_string(),
        ),
        (vec!["application/json ; charset=\"utf-8\""], valid.clone()),
    ] {
        let start = provider.begin().await.unwrap();
        let success = media == ["application/json ; charset=\"utf-8\""];
        {
            let mut data = server.data.lock().unwrap();
            let fields = &data.forms.last().unwrap().1;
            assert_eq!(fields["scope"], "openid profile offline_access");
            let now = unix_seconds().unwrap();
            data.token = token(
                &signing,
                json!({"iss":server.issuer,"aud":"example-client",
                "sub":"subject-1", "iat":now, "exp":now+300, "nonce":fields["nonce"],
                "name":"signed","tags":["a", "b"],"custom":{"n":5}}),
            );
            data.media = media;
            data.user_info = body;
        }
        let callback = server.callback(&start);
        let result = provider.finish(start.into_transaction(), callback).await;
        if !success {
            assert!(matches!(result, Err(OidcRequestError::InvalidRequest)));
            continue;
        }
        let login = result.unwrap();
        let id = login.claims().id_token();
        assert_eq!(id.source(), ClaimSource::OidcIdToken);
        assert_eq!(id.get("name").unwrap(), "signed");
        assert_eq!(id.get("custom").unwrap()["n"], 5);
        assert_eq!(
            id.get_as::<Vec<String>>("tags").unwrap().unwrap(),
            ["a", "b"]
        );
        assert!(id.get("nonce").is_none());
        let profile = login.claims().user_info().unwrap();
        assert_eq!(profile.source(), ClaimSource::OidcUserInfo);
        assert_eq!(profile.get("name").unwrap(), "profile");
        assert_eq!(profile.get_as::<u32>("department").unwrap(), Some(7));
        let report = login.revoke(RevocationTarget::RefreshToken).await;
        assert_eq!(report.refresh, Some(Ok(())));
        assert_eq!(report.access, None);
        let data = server.data.lock().unwrap();
        let (basic, fields) = data.forms.last().unwrap();
        assert!(*basic && fields["token"] == data.token["refresh_token"]);
        assert_eq!(fields["token_type_hint"], "refresh_token");
    }
    server.stop().await;
}

#[tokio::test]
async fn web_logout_retires_locally_before_remote_acknowledgement_failure_or_timeout() {
    let signing = key();
    let server = Fixture::new(&signing).await;
    for target in [
        None,
        Some(RevocationTarget::Both),
        Some(RevocationTarget::RefreshToken),
        Some(RevocationTarget::AccessToken),
    ] {
        let app = server
            .app_options(
                OidcResponseMode::Query,
                None,
                OidcWebOptions {
                    provider: OidcOptions {
                        user_info: true,
                        revocation_enabled: target.is_none(),
                        ..Default::default()
                    },
                    revoke_on_logout: target,
                },
            )
            .await;
        let (begun, form) = server.begin_rp(&app, &signing).await;
        let pending = pair(set_cookie(&begun, "yetlet-oidc="));
        let completed = rp(
            &app,
            Method::GET,
            &format!("{FINISH}?{form}"),
            pending,
            "",
            "",
        )
        .await;
        let main = pair(set_cookie(&completed, "yetlet-oidc="));
        assert_eq!(
            body(rp(&app, Method::GET, "/private", main, "", "").await).await,
            "protected"
        );
        let entered = Arc::new(tokio::sync::Notify::new());
        {
            let mut data = server.data.lock().unwrap();
            data.forms.clear();
            if target == Some(RevocationTarget::Both) {
                data.revoke_status = StatusCode::BAD_REQUEST;
            } else {
                data.revoke_status = StatusCode::OK;
            }
            if target == Some(RevocationTarget::AccessToken) {
                data.revoke_stall = Some(entered.clone());
            }
        }
        let logout = if target == Some(RevocationTarget::AccessToken) {
            let observe = async {
                tokio::time::timeout(Duration::from_secs(3), entered.notified())
                    .await
                    .unwrap();
                assert_eq!(
                    rp(&app, Method::GET, "/private", main, "", "")
                        .await
                        .status(),
                    StatusCode::SEE_OTHER
                );
            };
            let (result, ()) = tokio::join!(sign_out(&app, main), observe);
            result
        } else {
            sign_out(&app, main).await
        };
        assert!(set_cookie(&logout, "yetlet-oidc=").contains("Max-Age=0"));
        assert_eq!(
            rp(&app, Method::GET, "/private", main, "", "")
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
        if target.is_some() {
            assert_eq!(logout.status(), StatusCode::BAD_GATEWAY);
            assert!(!logout.headers().contains_key(header::LOCATION));
            assert_eq!(
                body(logout).await,
                "Signed out locally. Token revocation incomplete."
            );
        } else {
            assert_eq!(logout.status(), StatusCode::SEE_OTHER);
        }
        let data = server.data.lock().unwrap();
        if target == Some(RevocationTarget::Both) {
            assert_eq!(data.forms.len(), 2);
            for ((basic, form), hint) in data.forms.iter().zip(["refresh_token", "access_token"]) {
                assert!(*basic && form["token"] == data.token[hint]);
                assert_eq!(form["token_type_hint"], hint);
            }
        } else {
            assert!(data.forms.is_empty());
        }
    }
    server.stop().await;
}
