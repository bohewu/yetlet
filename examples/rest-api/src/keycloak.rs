//! Local, explicit Keycloak mode. Browser login grants access to the
//! documentation only. The API independently authenticates every Bearer token.
use std::{collections::BTreeMap, env, error::Error, fs, net::SocketAddr};

use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{Next, from_fn_with_state},
    response::Response,
};
use url::Url;
use utoipa::openapi::{
    Content, OpenApi, Ref, ResponseBuilder, SecurityRequirement,
    security::{AuthorizationCode, Flow, OAuth2, Scopes, SecurityScheme},
};
use yetlet::{
    auth::{
        oauth2::{
            AccessTokenValidation, ResourceServer, ResourceServerConfig, VerifiedAccessToken,
        },
        oidc::{AccountMapping, Oidc, OidcConfig, OidcEndpointPolicy, OidcMode},
    },
    secrets::{SecretString, SettingsSecrets},
    web::{
        DEFAULT_CSP,
        openapi::{SwaggerUi, json_router},
    },
};

const PUBLIC_CLIENT: &str = "books-swagger";
const READ: &str = "books.read";
const WRITE: &str = "books.write";

async fn authorize(
    State(subject): State<String>,
    token: VerifiedAccessToken,
    request: Request,
    next: Next,
) -> Response {
    let required = match *request.method() {
        Method::GET | Method::HEAD => READ,
        _ => WRITE,
    };
    if token.client_id() != PUBLIC_CLIENT
        || token.principal().subject() != subject
        || !token.scopes().iter().any(|scope| scope == required)
    {
        return super::api_error(StatusCode::FORBIDDEN, "forbidden", "Book access denied");
    }
    next.run(request).await
}

fn describe_authorization(document: &mut OpenApi, endpoints: &str, token_url: &str) {
    let flow = Flow::AuthorizationCode(AuthorizationCode::new(
        format!("{endpoints}/auth"),
        token_url,
        Scopes::from_iter([(READ, "Read books"), (WRITE, "Create and modify books")]),
    ));
    document
        .components
        .get_or_insert_default()
        .add_security_scheme("books", SecurityScheme::OAuth2(OAuth2::new([flow])));
    for path in document.paths.paths.values_mut() {
        for (operation, scope) in [(&mut path.get, READ), (&mut path.post, WRITE)] {
            let Some(operation) = operation else { continue };
            operation.security = Some(vec![SecurityRequirement::new("books", [scope])]);
            let responses = &mut operation.responses.responses;
            for (status, message) in [
                ("401", "Missing or invalid Bearer token"),
                ("503", "Token verification unavailable"),
            ] {
                responses.insert(
                    status.into(),
                    utoipa::openapi::Response::new(message).into(),
                );
            }
            let denied = ResponseBuilder::new()
                .description("Forbidden origin or insufficient permission")
                .content(
                    "application/json",
                    Content::new(Some(Ref::from_schema_name("ErrorEnvelope"))),
                )
                .build();
            responses.insert("403".into(), denied.into());
        }
    }
}

// Only the interactive page may exchange a code at the configured token URL.
// Keep the callback and every other route under their original policies.
async fn index_policy(State(csp): State<HeaderValue>, request: Request, next: Next) -> Response {
    let index = matches!(request.uri().path(), "/" | "/index.html");
    let mut response = next.run(request).await;
    if index {
        response
            .headers_mut()
            .insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    response
}

pub async fn app(address: SocketAddr) -> Result<Router, Box<dyn Error>> {
    if address.ip() != std::net::Ipv4Addr::LOCALHOST || address.port() == 0 {
        return Err("Keycloak mode needs a fixed 127.0.0.1 port".into());
    }
    let issuer = env::var("YT_REST_ISSUER")
        .unwrap_or_else(|_| "https://localhost:8443/realms/yetlet".into());
    // This local example accepts a dedicated HTTPS realm on localhost only.
    let url = Url::parse(&issuer)?;
    if url.scheme() != "https"
        || url.host_str() != Some("localhost")
        || issuer != format!("{}/realms/yetlet", url.origin().ascii_serialization())
    {
        return Err("Expected https://localhost[:PORT]/realms/yetlet".into());
    }
    let subject = env::var("YT_REST_SUBJECT")?;
    let provider_ca_pem = Some(fs::read_to_string(env::var("YT_OIDC_PROVIDER_CA")?)?);
    let client_secret = env::var("YT_OIDC_CLIENT_SECRET")
        .map_err(|_| "set YT_OIDC_CLIENT_SECRET for this confidential client")?;
    let introspection_secret = env::var("YT_OAUTH_INTROSPECTION_SECRET")
        .map_err(|_| "set YT_OAUTH_INTROSPECTION_SECRET for this confidential client")?;
    let secrets = SettingsSecrets::new(BTreeMap::from([
        ("web".into(), SecretString::from(client_secret)),
        ("api".into(), SecretString::from(introspection_secret)),
    ]));
    let oidc = Oidc::discover(
        OidcConfig {
            issuer: issuer.clone(),
            client_id: "yetlet-web".into(),
            client_secret_ref: "web".into(),
            redirect_uri: format!("http://{address}/auth/callback"),
            mode: OidcMode::Mapped,
            accounts: vec![AccountMapping {
                subject: subject.clone(),
                account_id: "reader".into(),
            }],
            client_auth: Default::default(),
            endpoint_policy: OidcEndpointPolicy::SameOrigin,
            response_mode: Default::default(),
            require_par: false,
            refresh_enabled: false,
            post_logout_redirect_uri: None,
            after_login: "/docs/index.html".into(),
            after_logout: "/auth/login".into(),
            session_cookie: "books-session".into(),
            session_ttl_seconds: 1800,
            session_capacity: 100,
            allow_insecure_local_http: true,
            provider_ca_pem: provider_ca_pem.clone(),
        },
        &secrets,
    )
    .await?;

    let endpoints = format!("{issuer}/protocol/openid-connect");
    let token_url = format!("{endpoints}/token");
    let resource = ResourceServer::new(
        ResourceServerConfig {
            issuer,
            audience: "books-api".into(),
            provider_ca_pem,
            validation: AccessTokenValidation::Introspection {
                endpoint: format!("{token_url}/introspect"),
                client_id: "books-api".into(),
                client_secret_ref: "api".into(),
                client_auth: Default::default(),
            },
        },
        &secrets,
    )
    .await?;

    let (collection, mut document) = super::documented_books();
    let books = super::book_routes(collection).route_layer(from_fn_with_state(subject, authorize));
    describe_authorization(&mut document, &endpoints, &token_url);
    let csp = HeaderValue::from_str(&DEFAULT_CSP.replace(
        "connect-src 'self'",
        &format!("connect-src 'self' {token_url}"),
    ))?;
    let ui = SwaggerUi::new()
        .try_it_out(true)
        .oauth2_pkce(PUBLIC_CLIENT)
        .router()
        .route_layer(from_fn_with_state(csp, index_policy));
    let docs = oidc.protect(ui.merge(json_router(document)));
    let extra = oidc.routes().nest("/docs", docs);
    Ok(super::finish(resource.protect(books), extra))
}
