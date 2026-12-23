//! Run a service grant against an in-process API. See guides/auth-oauth2.md.
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderValue, Request, StatusCode, header},
    routing::get,
};
use serde::Deserialize;
use std::{collections::BTreeMap, time::Instant};
use tower::ServiceExt;
use yetlet::{
    auth::oauth2::{
        AccessTokenValidation, ClientCredentials, ClientCredentialsConfig, ResourceServer,
        ResourceServerConfig, VerifiedAccessToken,
    },
    config::Loader,
    secrets::{SecretString, SettingsSecrets},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    client: ClientCredentialsConfig,
    resource: ResourceServerConfig,
    policy: ReportPolicy,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportPolicy {
    client_id: String,
    subject: String,
    enabled: bool,
}

async fn read_report(State(policy): State<ReportPolicy>, token: VerifiedAccessToken) -> StatusCode {
    // The resource server already checked the configured issuer and audience.
    // This application's report policy also requires an enabled assignment.
    if policy.enabled
        && token.client_id() == policy.client_id
        && token.principal().subject() == policy.subject
        && token.scopes().iter().any(|scope| scope == "reports.read")
    {
        StatusCode::OK
    } else {
        StatusCode::FORBIDDEN
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let settings: Settings = Loader::new(directory, "YT_OAUTH_APP").load()?;
    let client_secrets = SettingsSecrets::new(BTreeMap::from([(
        settings.client.client_secret_ref.clone(),
        SecretString::from(std::env::var("YT_OAUTH_CLIENT_SECRET")?),
    )]));
    let client = ClientCredentials::new(settings.client, &client_secrets).await?;

    let mut api_secrets = BTreeMap::new();
    if let AccessTokenValidation::Introspection {
        client_secret_ref, ..
    } = &settings.resource.validation
    {
        api_secrets.insert(
            client_secret_ref.clone(),
            SecretString::from(std::env::var("YT_OAUTH_INTROSPECTION_SECRET")?),
        );
    }
    let api = ResourceServer::new(settings.resource, &SettingsSecrets::new(api_secrets)).await?;
    let routes = api.protect(
        Router::new()
            .route("/report", get(read_report))
            .with_state(settings.policy),
    );

    let token = client.acquire().await?;
    if Instant::now() >= token.expires_at() {
        return Err("service credential expired".into());
    }
    let mut bearer = HeaderValue::from_str(&format!("Bearer {}", token.secret()))?;
    bearer.set_sensitive(true);
    let request = Request::get("/report")
        .header(header::AUTHORIZATION, bearer)
        .body(Body::empty())?;
    let response = routes.oneshot(request).await?;
    println!("Report access returned {}", response.status());
    Ok(())
}
