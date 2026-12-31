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
    auth::{
        ClaimMappingConfig, RevocationTarget,
        oauth2::{
            AccessTokenValidation, ClientCredentials, ClientCredentialsConfig, ResourceServer,
            ResourceServerConfig, VerifiedAccessToken,
        },
    },
    config::Loader,
    secrets::{SecretString, SettingsSecrets},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    client: ClientCredentialsConfig,
    revocation_endpoint: Option<String>,
    resource: ResourceServerConfig,
    #[serde(default)]
    claim_mapping: ClaimMappingConfig,
    policy: ReportPolicy,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportPolicy {
    client_id: String,
    subject: String,
    enabled: bool,
    department: Option<String>,
    required_role: Option<String>,
}

async fn read_report(State(policy): State<ReportPolicy>, token: VerifiedAccessToken) -> StatusCode {
    // The resource server already checked the configured issuer and audience.
    // This application's report policy also requires an enabled assignment.
    let principal = token.principal();
    let claims = token.claims();
    if let Ok(elapsed) = claims.observed_at().duration_since(std::time::UNIX_EPOCH) {
        println!("Claims observed at (Unix ms): {}", elapsed.as_millis());
    }
    let department_matches = policy.department.as_ref().is_none_or(|required| {
        matches!(claims.get_as::<String>("department"), Ok(Some(value)) if value == *required)
    });
    if policy.enabled
        && department_matches
        && token.client_id() == policy.client_id
        && principal.subject() == policy.subject
        && policy
            .required_role
            .as_deref()
            .is_none_or(|role| principal.has_role(role))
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
    let client_secret = std::env::var("YT_OAUTH_CLIENT_SECRET")
        .map_err(|_| "set YT_OAUTH_CLIENT_SECRET for this confidential client")?;
    let client_secrets = SettingsSecrets::new(BTreeMap::from([(
        settings.client.client_secret_ref.clone(),
        SecretString::from(client_secret),
    )]));
    let revoke = settings.revocation_endpoint.is_some();
    let client = ClientCredentials::new_with_revocation(
        settings.client,
        &client_secrets,
        settings.revocation_endpoint,
    )
    .await?;

    let mut api_secrets = BTreeMap::new();
    if let AccessTokenValidation::Introspection {
        client_secret_ref, ..
    } = &settings.resource.validation
    {
        let introspection_secret = std::env::var("YT_OAUTH_INTROSPECTION_SECRET")
            .map_err(|_| "set YT_OAUTH_INTROSPECTION_SECRET for this confidential client")?;
        api_secrets.insert(
            client_secret_ref.clone(),
            SecretString::from(introspection_secret),
        );
    }
    let api = ResourceServer::new_with_claim_mapping_config(
        settings.resource,
        &SettingsSecrets::new(api_secrets),
        settings.claim_mapping,
    )
    .await?;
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
    if revoke {
        let report = token.revoke(RevocationTarget::AccessToken).await;
        if report.access != Some(Ok(())) {
            return Err(format!("Local token retired. Revocation incomplete: {report:?}").into());
        }
        println!("Local token retired. Provider acknowledged revocation.");
    }
    Ok(())
}
