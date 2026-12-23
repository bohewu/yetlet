//! Standalone settings-driven relying party example; see guides/auth-oidc.md.
use axum::{
    Form, Router,
    extract::State,
    response::Redirect,
    routing::{get, post},
};
use serde::Deserialize;
use std::collections::BTreeMap;
use yetlet::{
    Element, View,
    auth::{
        Authenticated,
        oidc::{Oidc, OidcConfig, OidcRequestError, OidcSession},
    },
    config::Loader,
    secrets::{SecretString, SettingsSecrets},
    web::Page,
};

#[derive(Deserialize)]
struct Settings {
    listen: String,
    oidc: OidcConfig,
}

async fn home() -> Page {
    Page::new(
        "OIDC example",
        Element::new("main")
            .child(Element::new("h1").child(View::text("OIDC example")))
            .child(
                Element::new("a")
                    .attribute("href", "/account")
                    .child(View::text("Your signed-in identity")),
            ),
    )
}

async fn account(
    State(refresh_enabled): State<bool>,
    identity: Authenticated,
    session: OidcSession,
) -> Result<Page, OidcRequestError> {
    let principal = identity.principal();
    // An application can look up its own active account by (issuer, subject)
    // and enforce admission and resource permissions before accessing business data.
    let body = Element::new("main")
        .child(Element::new("h1").child(View::text("Your signed-in identity")))
        .child(Element::new("p").child(View::text(format!("Issuer: {}", principal.issuer()))))
        .child(Element::new("p").child(View::text(format!("Subject: {}", principal.subject()))))
        .child(Element::new("p").child(View::text(format!(
            "Authentication: {}",
            principal.authentication_name()
        ))))
        .child(Element::new("p").child(View::text(if refresh_enabled {
            "Provider grant refresh: enabled"
        } else {
            "Provider grant refresh: disabled"
        })))
        .child(
            Element::new("a")
                .attribute("href", "/auth/logout")
                .child(View::text("Sign out")),
        )
        .child(
            Element::new("form")
                .attribute("method", "post")
                .attribute("action", "/account/action")
                .child(
                    Element::new("input")
                        .attribute("type", "hidden")
                        .attribute("name", "csrf")
                        .attribute("value", session.csrf_token()?),
                )
                .child(
                    Element::new("button")
                        .attribute("type", "submit")
                        .child(View::text("Confirm identity")),
                ),
        );
    Ok(Page::new("Your signed-in identity", body))
}

#[derive(Deserialize)]
struct ActionForm {
    csrf: String,
}

async fn action(
    session: OidcSession,
    Form(form): Form<ActionForm>,
) -> Result<Redirect, OidcRequestError> {
    session.verify_csrf(&form.csrf)?;
    let _principal = session.recheck_identity().await?;
    // Rechecking also renews a due provider grant when refresh_enabled is set.
    // An operation on application data requires a current local account and permission check.
    Ok(Redirect::to("/account"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let settings: Settings = Loader::new(directory, "YT_OIDC_APP").load()?;
    let client_secret = std::env::var("YT_OIDC_CLIENT_SECRET")?;
    let secrets = SettingsSecrets::new(BTreeMap::from([(
        settings.oidc.client_secret_ref.clone(),
        SecretString::from(client_secret),
    )]));
    let refresh_enabled = settings.oidc.refresh_enabled;
    let oidc = Oidc::discover(settings.oidc, &secrets).await?;
    let protected = oidc.protect(
        Router::new()
            .route("/account", get(account))
            .route("/account/action", post(action))
            .with_state(refresh_enabled),
    );
    let app = Router::new()
        .route("/", get(home))
        .merge(oidc.routes())
        .merge(protected);
    let listener = tokio::net::TcpListener::bind(settings.listen).await?;
    println!("READY {}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
