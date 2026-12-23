//! Standalone settings-driven relying party example; see guides/auth-oidc.md.
use axum::{
    Form, Router,
    response::Redirect,
    routing::{get, post},
};
use serde::Deserialize;
use std::collections::BTreeMap;
use yetlet::{
    Element, View,
    auth::{
        Authenticated,
        oidc::{Account, Oidc, OidcConfig, OidcRequestError, OidcSession},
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
                    .child(View::text("Private account")),
            ),
    )
}

async fn account(
    identity: Authenticated,
    account: Account,
    session: OidcSession,
) -> Result<Page, OidcRequestError> {
    let mut body = Element::new("main")
        .child(Element::new("h1").child(View::text("Private account")))
        .child(Element::new("p").child(View::text(format!("Account {}", account.id()))))
        .child(Element::new("p").child(View::text(format!(
            "Authentication: {}",
            identity.principal().authentication_name()
        ))))
        .child(
            Element::new("a")
                .attribute("href", "/auth/logout")
                .child(View::text("Sign out")),
        );
    // The application owns its permission checks and validates the CSRF token.
    if account.id() == "operator" {
        body = body.child(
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
                        .child(View::text("Confirm action")),
                ),
        );
    }
    Ok(Page::new("Private account", body))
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
    let account = session.recheck().await?;
    if account.id() != "operator" {
        return Err(OidcRequestError::Forbidden);
    }
    // A real application performs its authorized business operation here.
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
    let oidc = Oidc::discover(settings.oidc, &secrets).await?;
    let protected = oidc.protect(
        Router::new()
            .route("/account", get(account))
            .route("/account/action", post(action)),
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
