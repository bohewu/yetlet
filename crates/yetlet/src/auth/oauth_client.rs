//! Shared, native-only transport and confidential client authentication.
use oauth2::{
    AsyncHttpClient, AuthType, HttpRequest, HttpResponse,
    http::{self, header},
    reqwest,
};
use serde::Deserialize;
use std::{fmt, future::Future, pin::Pin, time::Duration};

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

#[derive(Clone)]
pub(crate) struct NativeHttp(reqwest::Client);

impl NativeHttp {
    pub(crate) fn new(ca_pem: Option<&str>) -> Result<Self, ClientError> {
        let mut builder = reqwest::Client::builder()
            .use_rustls_tls()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15));
        if let Some(pem) = ca_pem {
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
        const MAX_RESPONSE: usize = 256 * 1024;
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

// PAR carries one public client_id in the authorization parameters for both methods.
#[cfg(feature = "auth-oidc")]
pub(crate) fn authenticated_form(
    endpoint: &oauth2::url::Url,
    auth: &AuthType,
    client_id: &str,
    secret: &str,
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
    match auth {
        AuthType::BasicAuth => {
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
        AuthType::RequestBody => {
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
        assert!(NativeHttp::new(Some("invalid")).is_err());
        let http = NativeHttp::new(None).unwrap();
        let request = http::Request::get("http://provider.invalid")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            http.call(request).await.unwrap_err(),
            ClientError::InvalidConfiguration
        );
    }

    #[cfg(feature = "auth-oidc")]
    #[test]
    fn par_auth_is_exclusive_and_form_encodes_credentials() {
        let endpoint = oauth2::url::Url::parse("https://provider.invalid/par").unwrap();
        let fields = [("scope".to_owned(), "openid".to_owned())];
        let form = |auth| authenticated_form(&endpoint, &auth, "id:a s", "p+&:", &fields).unwrap();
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
            assert!(
                authenticated_form(&endpoint, &AuthType::BasicAuth, "id", "secret", &reserved)
                    .is_err()
            );
        }
    }
}
