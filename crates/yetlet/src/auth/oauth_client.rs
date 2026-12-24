//! Shared, native-only transport and confidential client authentication.
use oauth2::{
    AsyncHttpClient, AuthType, HttpRequest, HttpResponse,
    http::{self, header},
    reqwest,
};
use serde::Deserialize;
use std::{fmt, future::Future, pin::Pin, time::Duration};

pub(crate) use super::claims::parse_claim_object;
use oauth2::{
    AccessToken, ClientId, ClientSecret, EndpointNotSet, EndpointSet, RefreshToken,
    RequestTokenError, RevocationUrl, StandardRevocableToken, basic::BasicClient, url::Url,
};

pub(crate) const MAX_RESPONSE: usize = 256 * 1024;

// Count every granted RFC 6749 scope-token and separator, including repeats.
pub(crate) fn valid_scopes<'a>(values: impl IntoIterator<Item = &'a str>) -> bool {
    let mut size = 0;
    values.into_iter().all(|value| {
        size += value.len() + 1;
        size <= 16 * 1024 + 1
            && !value.is_empty()
            && value
                .bytes()
                .all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
    })
}

pub(crate) fn normalize_scopes(scopes: &[String]) -> Result<Vec<String>, ClientError> {
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    let mut size = 0;
    for scope in scopes {
        if scope.is_empty()
            || scope.len() > 16 * 1024
            || !scope
                .bytes()
                .all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
        {
            return Err(ClientError::InvalidConfiguration);
        }
        if seen.insert(scope) {
            size += scope.len() + usize::from(!result.is_empty());
            if size > 16 * 1024 {
                return Err(ClientError::InvalidConfiguration);
            }
            result.push(scope.clone());
        }
    }
    Ok(result)
}

/// Credentials to submit for revocation. The entire holder is retired locally.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum RevocationTarget {
    AccessToken,
    RefreshToken,
    Both,
}

/// A redacted outcome for one requested credential.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevocationError {
    NotConfigured,
    MissingToken,
    Rejected,
    Unavailable,
}

/// None indicates an unrequested token kind. Success acknowledges the request
/// without implying session logout or cascading revocation.
#[derive(Debug, Eq, PartialEq)]
pub struct RevocationReport {
    pub access: Option<Result<(), RevocationError>>,
    pub refresh: Option<Result<(), RevocationError>>,
}

#[derive(Clone)]
pub(crate) struct RevocationClient {
    http: NativeHttp,
    client: BasicClient<EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>,
}

impl RevocationClient {
    pub(crate) fn new(
        http: NativeHttp,
        endpoint: Url,
        id: ClientId,
        secret: Option<ClientSecret>,
        auth: AuthType,
    ) -> Result<Self, ClientError> {
        if endpoint.scheme() != "https"
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(ClientError::InvalidConfiguration);
        }
        let mut client = BasicClient::new(id)
            .set_revocation_url(RevocationUrl::from_url(endpoint))
            .set_auth_type(auth);
        if let Some(secret) = secret {
            client = client.set_client_secret(secret);
        }
        Ok(Self { http, client })
    }
}

pub(crate) async fn revoke_credentials(
    client: Option<&RevocationClient>,
    target: RevocationTarget,
    access: Option<AccessToken>,
    refresh: Option<RefreshToken>,
) -> RevocationReport {
    async fn attempt(
        client: Option<&RevocationClient>,
        token: Option<StandardRevocableToken>,
    ) -> Result<(), RevocationError> {
        use RevocationError::*;
        let token = token.ok_or(MissingToken)?;
        let client = client.ok_or(NotConfigured)?;
        client
            .client
            .revoke_token(token)
            .map_err(|_| NotConfigured)?
            .request_async(&client.http)
            .await
            .map_err(|e| match e {
                RequestTokenError::Request(ClientError::Unavailable) => Unavailable,
                _ => Rejected,
            })
    }
    let refresh = if target != RevocationTarget::AccessToken {
        Some(attempt(client, refresh.map(Into::into)).await)
    } else {
        None
    };
    let access = if target != RevocationTarget::RefreshToken {
        Some(attempt(client, access.map(Into::into)).await)
    } else {
        None
    };
    RevocationReport { access, refresh }
}

/// Authentication at a confidential client's provider endpoints.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ClientAuthMethod {
    /// Prefer Basic, selecting POST only when metadata requires it.
    #[default]
    Auto,
    /// Send form-encoded client credentials via HTTP Basic.
    ClientSecretBasic,
    /// Send client credentials in the form body.
    ClientSecretPost,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClientError {
    InvalidConfiguration,
    Unavailable,
    InvalidResponse,
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidConfiguration => "invalid provider client configuration",
            Self::Unavailable => "provider unavailable",
            Self::InvalidResponse => "invalid provider response",
        })
    }
}
impl std::error::Error for ClientError {}

/// Select TLS trust for every provider request made by a registration.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderTrust {
    /// Built-in roots plus the optional single certificate in `provider_ca_pem` (16 KiB).
    #[default]
    Default,
    /// Direct HTTPS using only the CA certificates in `provider_ca_pem`.
    /// Requires a nonempty PEM bundle of at most 256 KiB. Each certificate must
    /// assert CA basic constraints and allow certificate signing if key usage is set.
    ExclusivePem,
}

fn exclusive_roots(pem: &str) -> Result<rustls::RootCertStore, ClientError> {
    use ClientError::InvalidConfiguration;
    if pem.len() > 256 * 1024 {
        return Err(InvalidConfiguration);
    }
    let mut input = pem.trim_ascii();
    let mut roots = rustls::RootCertStore::empty();
    while !input.is_empty() {
        // The PEM parser tolerates unrelated text and mismatched end labels.
        // Require a complete certificate at each position in the bundle.
        let (rest, block) =
            x509_parser::pem::parse_x509_pem(input.as_bytes()).map_err(|_| InvalidConfiguration)?;
        let (consumed, remaining) = input.split_at(input.len() - rest.len());
        let mut lines = consumed.lines();
        if lines.next() != Some("-----BEGIN CERTIFICATE-----")
            || lines.next_back() != Some("-----END CERTIFICATE-----")
        {
            return Err(InvalidConfiguration);
        }
        let (trailing, cert) = x509_parser::parse_x509_certificate(&block.contents)
            .map_err(|_| InvalidConfiguration)?;
        if !trailing.is_empty()
            || !cert.is_ca()
            || cert
                .key_usage()
                .map_err(|_| InvalidConfiguration)?
                .is_some_and(|usage| !usage.value.key_cert_sign())
        {
            return Err(InvalidConfiguration);
        }
        roots
            .add(block.contents.into())
            .map_err(|_| InvalidConfiguration)?;
        input = remaining.trim_ascii_start();
    }
    if roots.is_empty() {
        return Err(InvalidConfiguration);
    }
    Ok(roots)
}

#[derive(Clone)]
pub(crate) struct NativeHttp(reqwest::Client);

impl NativeHttp {
    pub(crate) fn new(ca_pem: Option<&str>, trust: ProviderTrust) -> Result<Self, ClientError> {
        let mut builder = reqwest::Client::builder()
            .use_rustls_tls()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15));
        if trust == ProviderTrust::ExclusivePem {
            let roots = exclusive_roots(ca_pem.ok_or(ClientError::InvalidConfiguration)?)?;
            let provider = rustls::crypto::CryptoProvider::get_default()
                .cloned()
                .unwrap_or_else(|| std::sync::Arc::new(rustls::crypto::ring::default_provider()));
            let tls = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|_| ClientError::InvalidConfiguration)?
                .with_root_certificates(roots)
                .with_no_client_auth();
            builder = builder.no_proxy().use_preconfigured_tls(tls);
        } else if let Some(pem) = ca_pem {
            if pem.len() > 16 * 1024 {
                return Err(ClientError::InvalidConfiguration);
            }
            let [certificate]: [_; 1] = reqwest::Certificate::from_pem_bundle(pem.as_bytes())
                .map_err(|_| ClientError::InvalidConfiguration)?
                .try_into()
                .map_err(|_| ClientError::InvalidConfiguration)?;
            builder = builder.add_root_certificate(certificate);
        }
        builder
            .build()
            .map(Self)
            .map_err(|_| ClientError::InvalidConfiguration)
    }

    pub(crate) async fn send(&self, mut request: HttpRequest) -> Result<HttpResponse, ClientError> {
        if request.uri().scheme_str() != Some("https") {
            return Err(ClientError::InvalidConfiguration);
        }
        if let Some(value) = request.headers_mut().get_mut(header::AUTHORIZATION) {
            value.set_sensitive(true);
        }
        let request = request
            .try_into()
            .map_err(|_| ClientError::InvalidConfiguration)?;
        let mut response = self
            .0
            .execute(request)
            .await
            .map_err(|_| ClientError::Unavailable)?;
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ClientError::Unavailable)?
        {
            if chunk.len() > MAX_RESPONSE - body.len() {
                return Err(ClientError::InvalidResponse);
            }
            body.extend_from_slice(&chunk);
        }
        let mut result = http::Response::new(body);
        *result.status_mut() = response.status();
        *result.version_mut() = response.version();
        *result.headers_mut() = std::mem::take(response.headers_mut());
        Ok(result)
    }
}

impl<'a> AsyncHttpClient<'a> for NativeHttp {
    type Error = ClientError;
    type Future = Pin<Box<dyn Future<Output = Result<HttpResponse, ClientError>> + Send + 'a>>;

    fn call(&'a self, request: HttpRequest) -> Self::Future {
        Box::pin(self.send(request))
    }
}

pub(crate) fn select_client_auth(
    requested: ClientAuthMethod,
    advertised: Option<&[String]>,
) -> Result<AuthType, ClientError> {
    let supports = |name: &str| advertised.is_none_or(|methods| methods.iter().any(|m| m == name));
    match requested {
        ClientAuthMethod::Auto | ClientAuthMethod::ClientSecretBasic
            if supports("client_secret_basic") =>
        {
            Ok(AuthType::BasicAuth)
        }
        ClientAuthMethod::Auto | ClientAuthMethod::ClientSecretPost
            if supports("client_secret_post") =>
        {
            Ok(AuthType::RequestBody)
        }
        _ => Err(ClientError::InvalidConfiguration),
    }
}

// PAR carries one public client_id in the authorization parameters with or without client authentication.
#[cfg(feature = "auth-oidc")]
pub(crate) fn par_form(
    endpoint: &oauth2::url::Url,
    client_id: &str,
    credentials: Option<(&AuthType, &str)>,
    fields: &[(String, String)],
) -> Result<HttpRequest, ClientError> {
    use base64::prelude::*;
    use oauth2::url::form_urlencoded;

    let reserved = |key: &str| {
        matches!(
            key,
            "client_id" | "client_secret" | "client_assertion" | "client_assertion_type"
        )
    };
    if endpoint.scheme() != "https"
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.fragment().is_some()
        || endpoint.query_pairs().any(|(key, _)| reserved(&key))
        || fields.iter().any(|(key, _)| reserved(key))
    {
        return Err(ClientError::InvalidConfiguration);
    }

    let mut request = http::Request::post(endpoint.as_str())
        .header(header::ACCEPT, "application/json")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    let mut body = form_urlencoded::Serializer::new(String::new());
    body.extend_pairs(fields)
        .append_pair("client_id", client_id);
    match credentials {
        None => {}
        Some((AuthType::BasicAuth, secret)) => {
            // RFC 6749 §2.3.1 encodes both components before joining them.
            let encode =
                |value: &str| form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>();
            let credentials =
                BASE64_STANDARD.encode(format!("{}:{}", encode(client_id), encode(secret)));
            let mut value = http::HeaderValue::from_str(&format!("Basic {credentials}"))
                .map_err(|_| ClientError::InvalidConfiguration)?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        Some((AuthType::RequestBody, secret)) => {
            body.append_pair("client_secret", secret);
        }
        _ => return Err(ClientError::InvalidConfiguration),
    }
    request
        .body(body.finish().into_bytes())
        .map_err(|_| ClientError::InvalidConfiguration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_selection_respects_registration_and_metadata() {
        use ClientAuthMethod::*;
        let post = ["client_secret_post".to_owned()];
        let both = [post[0].clone(), "client_secret_basic".to_owned()];
        assert!(matches!(
            select_client_auth(Auto, None),
            Ok(AuthType::BasicAuth)
        ));
        assert!(matches!(
            select_client_auth(Auto, Some(&both)),
            Ok(AuthType::BasicAuth)
        ));
        assert!(matches!(
            select_client_auth(Auto, Some(&post)),
            Ok(AuthType::RequestBody)
        ));
        assert!(matches!(
            select_client_auth(ClientSecretPost, None),
            Ok(AuthType::RequestBody)
        ));
        assert!(select_client_auth(Auto, Some(&[])).is_err());
        assert!(select_client_auth(ClientSecretBasic, Some(&post)).is_err());
        assert!(select_client_auth(ClientSecretPost, Some(&both[1..])).is_err());
    }

    #[tokio::test]
    async fn transport_rejects_invalid_trust_and_plaintext() {
        assert!(NativeHttp::new(Some("invalid"), ProviderTrust::Default).is_err());
        let http = NativeHttp::new(None, ProviderTrust::Default).unwrap();
        let request = http::Request::get("http://provider.invalid")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            http.call(request).await.unwrap_err(),
            ClientError::InvalidConfiguration
        );
    }

    fn test_ca() -> rcgen::CertifiedIssuer<'static, rcgen::KeyPair> {
        let mut params = rcgen::CertificateParams::default();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        rcgen::CertifiedIssuer::self_signed(params, rcgen::KeyPair::generate().unwrap()).unwrap()
    }

    #[test]
    fn exclusive_trust_requires_a_complete_ca_bundle() {
        let ca = test_ca().pem();
        let leaf = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        for invalid in [
            None,
            Some(String::new()),
            Some(" ".repeat(256 * 1024 + 1) + &ca),
            Some(leaf.cert.pem()),
            Some(format!("{ca}{}", leaf.signing_key.serialize_pem())),
            Some(format!("{ca}not a certificate")),
            Some(ca.replace("END CERTIFICATE", "END PUBLIC KEY")),
            Some(format!(
                "{ca}-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----"
            )),
            Some(format!("{ca}-----BEGIN CERTIFICATE-----\n!")),
        ] {
            assert!(matches!(
                NativeHttp::new(invalid.as_deref(), ProviderTrust::ExclusivePem),
                Err(ClientError::InvalidConfiguration)
            ));
        }
    }

    #[cfg(feature = "web-tls")]
    #[tokio::test]
    async fn exclusive_trust_limits_rollover_roots_and_checks_hostnames() {
        use crate::{
            HostGroup,
            composition::StartStatus,
            web::{WebDriver, WebHost, WebTls},
        };
        use axum::{Router, routing::get};
        use std::future::poll_fn;

        let (first, second, other) = (test_ca(), test_ca(), test_ca());
        let pem = format!("{}{}", first.pem(), second.pem());
        // The entire rustls root store supplied to the client contains just these two anchors.
        assert_eq!(exclusive_roots(&pem).unwrap().len(), 2);
        let client = NativeHttp::new(Some(&pem), ProviderTrust::ExclusivePem).unwrap();
        let request = |url| http::Request::get(url).body(Vec::new()).unwrap();
        assert_eq!(
            client
                .send(request("http://127.0.0.1/".to_owned()))
                .await
                .unwrap_err(),
            ClientError::InvalidConfiguration
        );
        for (ca, hostname, trusted) in [
            (&first, "127.0.0.1", true),
            (&second, "127.0.0.1", true),
            (&other, "127.0.0.1", false),
            (&first, "other.example", false),
        ] {
            let key = rcgen::KeyPair::generate().unwrap();
            let cert = rcgen::CertificateParams::new(vec![hostname.into()])
                .unwrap()
                .signed_by(&key, ca)
                .unwrap();
            let tls = WebTls::fixed(cert.pem().as_bytes(), key.serialize_pem().as_bytes()).unwrap();
            let web = WebHost::new(Router::new().route("/", get(|| async { "ok" })))
                .with_tls(tls)
                .with_driver(WebDriver::CallerRuntime)
                .with_address("127.0.0.1:0");
            let handle = web.handle();
            let mut group = HostGroup::new().with_host(web).build().unwrap();
            let stop = group.shutdown_handle();
            assert_eq!(
                poll_fn(|cx| group.poll_start(cx)).await,
                StartStatus::Running
            );
            let address = handle.local_addr().unwrap();
            let exchange = async {
                let url = format!("https://{address}/");
                if std::ptr::eq(ca, &other) {
                    let default =
                        NativeHttp::new(Some(&other.pem()), ProviderTrust::Default).unwrap();
                    assert_eq!(
                        default.send(request(url.clone())).await.unwrap().body(),
                        b"ok"
                    );
                }
                let result = client.send(request(url)).await;
                if trusted {
                    assert_eq!(result.unwrap().body(), b"ok");
                } else {
                    assert_eq!(result.unwrap_err(), ClientError::Unavailable);
                }
                stop.request_shutdown();
            };
            let (result, ()) = tokio::join!(group.run_async(), exchange);
            result.unwrap();
            assert!(!handle.is_admitting() && !handle.is_ready());
            std::net::TcpListener::bind(address).unwrap();
        }
    }

    #[cfg(feature = "auth-oidc")]
    #[test]
    fn par_auth_is_exclusive_and_form_encodes_credentials() {
        let endpoint = oauth2::url::Url::parse("https://provider.invalid/par").unwrap();
        let fields = [("scope".to_owned(), "openid".to_owned())];
        let form = |auth| par_form(&endpoint, "id:a s", Some((&auth, "p+&:")), &fields).unwrap();
        let basic = form(AuthType::BasicAuth);
        let authorization = &basic.headers()[header::AUTHORIZATION];
        assert!(authorization.is_sensitive());
        assert_eq!(authorization, "Basic aWQlM0FhK3M6cCUyQiUyNiUzQQ==");
        assert_eq!(basic.body(), b"scope=openid&client_id=id%3Aa+s");
        let post = form(AuthType::RequestBody);
        assert!(!post.headers().contains_key(header::AUTHORIZATION));
        assert_eq!(
            post.body(),
            b"scope=openid&client_id=id%3Aa+s&client_secret=p%2B%26%3A"
        );
        assert_eq!(post.uri(), endpoint.as_str());
        for key in [
            "client_id",
            "client_secret",
            "client_assertion",
            "client_assertion_type",
        ] {
            let reserved = [(key.to_owned(), "unexpected".to_owned())];
            assert!(par_form(&endpoint, "id", None, &reserved).is_err());
        }
    }

    #[test]
    fn strict_claims_keep_typed_attributes_and_exclude_protocol_credentials() {
        use crate::auth::{ClaimSource, ClaimValueError, VerifiedClaims};
        let mut object = parse_claim_object(
            br#"{"sub":"user","roles":["writer"],"x":{"n":3},"flag":true,"none":null}"#,
        )
        .unwrap();
        let excluded = [
            "nonce",
            "access_token",
            "refresh_token",
            "id_token",
            "client_secret",
            "code",
            "code_verifier",
            "state",
        ];
        for name in excluded {
            object.insert(name.into(), serde_json::Value::Bool(true));
        }
        let claims =
            VerifiedClaims::from_verified_object(ClaimSource::OidcIdToken, object).unwrap();
        assert_eq!(claims.source(), ClaimSource::OidcIdToken);
        assert_eq!(
            claims.get_as::<String>("sub").unwrap().as_deref(),
            Some("user")
        );
        assert_eq!(
            claims.get_as::<Vec<String>>("roles").unwrap().unwrap(),
            ["writer"]
        );
        assert_eq!(claims.get("x").unwrap()["n"], 3);
        assert_eq!(claims.get_as::<bool>("flag"), Ok(Some(true)));
        assert_eq!(claims.get_as::<Option<bool>>("none"), Ok(Some(None)));
        assert_eq!(claims.get_as::<String>("none"), Err(ClaimValueError));
        assert_eq!(claims.get_as::<bool>("missing"), Ok(None));
        let error = claims.get_as::<usize>("roles").unwrap_err();
        assert_eq!(format!("{error:?}"), "ClaimValueError");
        assert!(excluded.iter().all(|name| claims.get(name).is_none()));
        for raw in [r#"{"a":true,"\u0061":false}"#, "[]", "null", "{}{}", "{"] {
            assert!(parse_claim_object(raw.as_bytes()).is_err());
        }
        assert!(parse_claim_object(&vec![b' '; MAX_RESPONSE + 1]).is_err());
        let too_large = [(
            "x".to_owned(),
            serde_json::Value::String("x".repeat(MAX_RESPONSE)),
        )]
        .into_iter()
        .collect();
        assert!(
            VerifiedClaims::from_verified_object(ClaimSource::OAuth2Introspection, too_large)
                .is_err()
        );
    }

    #[test]
    fn scopes_are_bounded_case_sensitive_and_form_encoded_once() {
        use oauth2::{AuthUrl, CsrfToken, Scope};
        let scopes =
            normalize_scopes(&["Read".into(), "a+b&c".into(), "Read".into(), "read".into()])
                .unwrap();
        assert_eq!(scopes, ["Read", "a+b&c", "read"]);
        let client = BasicClient::new(ClientId::new("id".into()))
            .set_auth_uri(AuthUrl::new("https://provider.invalid/auth".into()).unwrap());
        let (url, _) = client
            .authorize_url(CsrfToken::new_random)
            .add_scopes(scopes.into_iter().map(Scope::new))
            .url();
        assert!(url.query().unwrap().contains("scope=Read+a%2Bb%26c+read"));
        assert!(normalize_scopes(&["x".repeat(16384)]).is_ok());
        assert!(normalize_scopes(&["x".repeat(16383), "y".into()]).is_err());
        for scope in ["", "read write", "é", "a\tb", "a\"b", "a\\b", "\u{7f}"] {
            assert!(normalize_scopes(&[scope.to_string()]).is_err());
        }
    }

    #[tokio::test]
    async fn revocation_needs_a_trusted_registration_and_retained_credential() {
        for endpoint in [
            "http://provider.invalid",
            "https://user@provider.invalid",
            "https://provider.invalid/?x",
            "https://provider.invalid/#x",
        ] {
            assert!(
                RevocationClient::new(
                    NativeHttp::new(None, ProviderTrust::Default).unwrap(),
                    Url::parse(endpoint).unwrap(),
                    ClientId::new("id".into()),
                    None,
                    AuthType::RequestBody
                )
                .is_err()
            );
        }
        let access = AccessToken::new(oauth2::CsrfToken::new_random().into_secret());
        let report = revoke_credentials(None, RevocationTarget::Both, Some(access), None).await;
        assert_eq!(report.access, Some(Err(RevocationError::NotConfigured)));
        assert_eq!(report.refresh, Some(Err(RevocationError::MissingToken)));
    }

    #[cfg(feature = "web-tls")]
    #[tokio::test]
    async fn revocation_https_hints_auth_order_and_bounded_failures() {
        use crate::{
            HostGroup,
            composition::StartStatus,
            web::{WebDriver, WebHost, WebTls},
        };
        use axum::{
            Router,
            http::{HeaderMap, StatusCode},
            response::{IntoResponse, Redirect},
            routing::post,
        };
        use std::{
            future::poll_fn,
            sync::{Arc, Mutex},
        };

        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let router = Router::new().route(
            "/revoke",
            post(move |headers: HeaderMap, body: String| async move {
                let index = {
                    let mut requests = captured.lock().unwrap();
                    requests.push((headers.get(header::AUTHORIZATION).cloned(), body));
                    requests.len()
                };
                match index {
                    1 => (StatusCode::BAD_REQUEST, "private provider response").into_response(),
                    5 => Redirect::temporary("/revoke").into_response(),
                    6 => "x".repeat(MAX_RESPONSE + 1).into_response(),
                    7 => {
                        tokio::time::sleep(Duration::from_secs(16)).await;
                        StatusCode::OK.into_response()
                    }
                    _ => StatusCode::OK.into_response(),
                }
            }),
        );
        let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let pem = cert.cert.pem();
        let tls =
            WebTls::fixed(pem.as_bytes(), cert.signing_key.serialize_pem().as_bytes()).unwrap();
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
                let register = |http, secret: Option<&str>, auth| {
                    RevocationClient::new(
                        http,
                        Url::parse(&format!("https://{address}/revoke")).unwrap(),
                        ClientId::new("id".into()),
                        secret.map(|s| ClientSecret::new(s.into())),
                        auth,
                    )
                    .unwrap()
                };
                let http = NativeHttp::new(Some(&pem), ProviderTrust::Default).unwrap();
                let public = register(http.clone(), None, AuthType::BasicAuth);
                let basic = register(http.clone(), Some("fixture"), AuthType::BasicAuth);
                let post = register(http, Some("fixture"), AuthType::RequestBody);
                let untrusted = register(
                    NativeHttp::new(None, ProviderTrust::Default).unwrap(),
                    None,
                    AuthType::RequestBody,
                );
                let access = AccessToken::new(oauth2::CsrfToken::new_random().into_secret());
                let refresh = RefreshToken::new(oauth2::CsrfToken::new_random().into_secret());
                let submit = async |client: &RevocationClient, target| {
                    revoke_credentials(
                        Some(client),
                        target,
                        Some(access.clone()),
                        Some(refresh.clone()),
                    )
                    .await
                };
                use RevocationTarget::{
                    AccessToken as AccessOnly, Both, RefreshToken as RefreshOnly,
                };
                let report = submit(&public, Both).await;
                assert_eq!(report.refresh, Some(Err(RevocationError::Rejected)));
                assert_eq!(report.access, Some(Ok(())));
                assert!(!format!("{report:?}").contains("private"));
                let report = submit(&basic, AccessOnly).await;
                assert_eq!(report.access, Some(Ok(())));
                assert_eq!(report.refresh, None);
                let report = submit(&post, RefreshOnly).await;
                assert_eq!(report.access, None);
                assert_eq!(report.refresh, Some(Ok(())));
                for _ in 0..2 {
                    assert_eq!(
                        submit(&public, AccessOnly).await.access,
                        Some(Err(RevocationError::Rejected))
                    );
                }
                for registration in [&untrusted, &public] {
                    assert_eq!(
                        submit(registration, AccessOnly).await.access,
                        Some(Err(RevocationError::Unavailable))
                    );
                }
                let requests = requests.lock().unwrap();
                assert_eq!(requests.len(), 7);
                let access_form = format!("token={}&token_type_hint=access_token", access.secret());
                let refresh_form =
                    format!("token={}&token_type_hint=refresh_token", refresh.secret());
                assert!(
                    requests[0].0.is_none()
                        && requests[0].1 == format!("{refresh_form}&client_id=id")
                );
                assert!(
                    requests[1].0.is_none()
                        && requests[1].1 == format!("{access_form}&client_id=id")
                );
                assert!(
                    requests[2]
                        .0
                        .as_ref()
                        .is_some_and(|v| v == "Basic aWQ6Zml4dHVyZQ==")
                        && requests[2].1 == access_form
                );
                assert!(
                    requests[3].0.is_none()
                        && requests[3].1
                            == format!("{refresh_form}&client_id=id&client_secret=fixture")
                );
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
}
