//! Local query-mode demo. A restart replaces the immutable provider,
//! one-entry account directory and process-local Session store together.
use OidcRequestError::{Forbidden, InvalidRequest};
use axum::{
    Extension, Form, Router,
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{HeaderValue, Method, header},
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use yetlet::{
    Element, View,
    auth::{
        ProviderTrust,
        oidc::{
            OidcCallback, OidcClaimOptions, OidcEndpointPolicy, OidcLogin, OidcLogoutTransaction,
            OidcProvider, OidcProviderConfig, OidcRequestError, OidcResponseMode, OidcTransaction,
        },
    },
    config::Loader,
    secrets::{SecretString, SettingsSecrets},
    session::{Session, SessionConfig, SessionManager, session_middleware},
    web::{DocumentMetadata, LanguageTag, Page},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    listen: SocketAddr,
    subject: String,
    oidc: OidcProviderConfig,
    #[serde(default)]
    claim_mapping: OidcClaimOptions,
}

struct App {
    provider: OidcProvider,
    issuer: String,
    subject: String,
    origin: String,
    authority: String,
}

impl App {
    fn admit(&self, login: &OidcLogin) -> Result<(), OidcRequestError> {
        if login.identity().issuer() != self.issuer
            || login.identity().subject() != self.subject
            || login.expires_at() <= SystemTime::now()
        {
            return Err(Forbidden);
        }
        Ok(())
    }
}

enum Record {
    Pending(OidcTransaction),
    Active(Box<OidcLogin>, u64),
    Returning(OidcLogoutTransaction),
}

// Session values are Clone. Keep the sole Arc in the record and use only
// try_update so no read snapshot can retain a second handle to a grant.
type Slot = Option<Arc<Record>>;
type Browser = Session<Slot>;

fn take(
    session: &Browser,
    matches: impl FnOnce(&Record) -> bool,
) -> Result<Record, OidcRequestError> {
    let record = session
        .try_update(|slot| slot.take().filter(|entry| matches(entry)).ok_or(Forbidden))
        .map_err(|_| Forbidden)?;
    Arc::try_unwrap(record).map_err(|_| Forbidden)
}

async fn home(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Browser>,
) -> Result<Page, OidcRequestError> {
    let csrf = session.csrf_token()?;
    let button = |name: &'static str, label: &'static str| {
        Element::new("button")
            .attribute("type", "submit")
            .attribute("name", "action")
            .attribute("value", name)
            .child(View::text(label))
    };
    let mut form = Element::new("form")
        .attribute("method", "post")
        .attribute("action", "/")
        .child(
            Element::new("input")
                .attribute("type", "hidden")
                .attribute("name", "csrf")
                .attribute("value", csrf),
        );
    let mut body =
        Element::new("main").child(Element::new("h1").child(View::text("Provider session")));
    let info = session
        .try_update(|slot| {
            let Some(Record::Active(login, count)) = slot.as_deref() else {
                return Ok(None);
            };
            if app.admit(login).is_err() {
                *slot = None;
                return Ok(None);
            }
            let principal = login.principal();
            let observed = login
                .claims()
                .id_token()
                .observed_at()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Forbidden)?;
            Ok::<_, OidcRequestError>(Some([
                format!("Issuer: {}", principal.issuer()),
                format!("Subject: {}", principal.subject()),
                format!("Username: {}", principal.username()),
                format!("Claims observed at (Unix ms): {}", observed.as_millis()),
                format!("Refreshes: {count}"),
            ]))
        })
        .map_err(|_| Forbidden)?;
    if let Some(lines) = info {
        for line in lines {
            body = body.child(Element::new("p").child(View::text(line)));
        }
        form = form
            .child(button("refresh", "Refresh"))
            .child(button("logout", "Sign out"));
    } else {
        form = form.child(button("login", "Sign in"));
    }
    let metadata =
        DocumentMetadata::with_language("Provider session", LanguageTag::new("en").unwrap());
    Ok(Page::with_metadata(metadata, body.child(form)))
}

// A provider may delegate to another origin. Start a new GET after the
// same-origin form POST so the whole redirect chain isn't a form action.
fn provider_handoff(url: &str) -> Result<Response, OidcRequestError> {
    let mut refresh =
        HeaderValue::from_str(&format!("0; url={url}")).map_err(|_| InvalidRequest)?;
    refresh.set_sensitive(true);
    let metadata =
        DocumentMetadata::with_language("Provider session", LanguageTag::new("en").unwrap());
    let body = Element::new("main").child(View::text("Continuing to the identity provider…"));
    let mut response = Page::with_metadata(metadata, body).into_response();
    response.headers_mut().insert(header::REFRESH, refresh);
    Ok(response)
}

#[derive(Deserialize)]
struct Submission {
    csrf: String,
    action: String,
}

async fn submit(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Browser>,
    Form(form): Form<Submission>,
) -> Result<Response, OidcRequestError> {
    if !session.verify_csrf(&form.csrf)? {
        return Err(Forbidden);
    }
    match form.action.as_str() {
        "login" => {
            let start = app.provider.begin().await?;
            let redirect = provider_handoff(start.try_redirect_url()?)?;
            // The transaction enforces its own callback deadline after handoff.
            session
                .replace_and_rotate(Some(Arc::new(Record::Pending(start.into_transaction()))))?;
            return Ok(redirect);
        }
        "refresh" => {
            let Record::Active(login, count) = take(&session, |r| matches!(r, Record::Active(..)))?
            else {
                return Err(Forbidden);
            };
            app.admit(&login)?;
            // Explicit manual renewal. Failure or cancellation leaves no grant.
            let renewed = login.refresh().await?;
            // This commit checks the original Session ID and absolute lifetime.
            // Concurrent logout or another sign-in retires that ID.
            session
                .try_update(|slot| {
                    if slot.is_some() {
                        return Err(Forbidden);
                    }
                    app.admit(&renewed)?;
                    *slot = Some(Arc::new(Record::Active(Box::new(renewed), count + 1)));
                    Ok(())
                })
                .map_err(|_| Forbidden)?;
        }
        "logout" => {
            let active = take(&session, |r| matches!(r, Record::Active(..)));
            session.replace_and_rotate(None)?;
            if let Ok(Record::Active(login, _)) = active
                && let Some(hint) = login.into_logout()
            {
                let start = app.provider.begin_logout(hint)?;
                let redirect = provider_handoff(start.redirect_url())?;
                session.replace_and_rotate(Some(Arc::new(Record::Returning(
                    start.into_transaction(),
                ))))?;
                return Ok(redirect);
            }
        }
        _ => return Err(InvalidRequest),
    }
    Ok(Redirect::to("/").into_response())
}

async fn callback(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Browser>,
    Query(fields): Query<OidcCallback>,
) -> Result<Redirect, OidcRequestError> {
    let Record::Pending(transaction) = take(&session, |r| matches!(r, Record::Pending(_)))? else {
        return Err(Forbidden);
    };
    let login = app.provider.finish(transaction, fields).await?;
    app.admit(&login)?;
    session.replace_and_rotate(Some(Arc::new(Record::Active(Box::new(login), 0))))?;
    Ok(Redirect::to("/"))
}

#[derive(Deserialize)]
struct Returned {
    state: String,
}

async fn returned(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Browser>,
    Query(fields): Query<Returned>,
) -> Result<Redirect, OidcRequestError> {
    let Record::Returning(transaction) = take(&session, |r| matches!(r, Record::Returning(_)))?
    else {
        return Err(Forbidden);
    };
    app.provider.finish_logout(transaction, &fields.state)?;
    session.destroy()?;
    Ok(Redirect::to("/"))
}

async fn boundary(
    State(app): State<Arc<App>>,
    req: Request,
    next: Next,
) -> Result<Response, OidcRequestError> {
    let headers = req.headers();
    if req.uri().authority().is_some()
        || req.method() == Method::HEAD
        || req.uri().query().is_some_and(|q| q.len() > 8192)
        || !headers
            .get_all(header::HOST)
            .iter()
            .eq([app.authority.as_str()])
        || (req.method() == Method::POST
            && !headers
                .get_all(header::ORIGIN)
                .iter()
                .eq([app.origin.as_str()]))
    {
        return Err(InvalidRequest);
    }
    let policy = if req.uri().path() == "/" && req.method() == Method::GET {
        "same-origin"
    } else {
        "no-referrer"
    };
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::REFERRER_POLICY, HeaderValue::from_static(policy));
    Ok(response)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args()
        .nth(1)
        .ok_or("expected settings directory")?;
    let settings: Settings = Loader::new(directory, "YT_OIDC_APP").load()?;
    let config = settings.oidc;
    let origin = config
        .redirect_uri
        .strip_suffix("/auth/callback")
        .ok_or("expected /auth/callback")?
        .to_owned();
    let secure = origin.starts_with("https://");
    let authority = origin
        .split_once("://")
        .ok_or("expected callback origin")?
        .1
        .parse::<SocketAddr>()?;
    if !settings.listen.ip().is_loopback()
        || !authority.ip().is_loopback()
        || (!secure && authority != settings.listen)
        || config
            .post_logout_redirect_uri
            .as_ref()
            .is_some_and(|uri| uri != &format!("{origin}/auth/logout/callback"))
        || config.response_mode != OidcResponseMode::Query
        || config.endpoint_policy != OidcEndpointPolicy::SameOrigin
        || !config.refresh_enabled
    {
        return Err(
            "expected a loopback query registration with same_origin and refresh enabled".into(),
        );
    }
    let issuer = config.issuer.clone();
    let client_secret = std::env::var("YT_OIDC_CLIENT_SECRET")
        .map_err(|_| "set YT_OIDC_CLIENT_SECRET for this confidential client")?;
    let secrets = SettingsSecrets::new(BTreeMap::from([(
        config.client_secret_ref.clone(),
        SecretString::from(client_secret),
    )]));
    let provider = OidcProvider::discover_with_trust(
        config,
        &secrets,
        Default::default(),
        settings.claim_mapping,
        ProviderTrust::ExclusivePem,
    )
    .await?;
    let app = Arc::new(App {
        provider,
        issuer,
        subject: settings.subject,
        origin,
        authority: authority.to_string(),
    });
    let mut cookies = SessionConfig::new("yetlet-provider", Duration::from_secs(900), 100)?;
    if !secure {
        cookies = cookies.insecure_for_local_http();
    }
    let router = Router::new()
        .route("/", get(home).post(submit))
        .route("/auth/callback", get(callback))
        .route("/auth/logout/callback", get(returned))
        .with_state(app.clone())
        .layer(DefaultBodyLimit::max(8192))
        .layer(from_fn_with_state(
            SessionManager::new(cookies),
            session_middleware::<Slot>,
        ))
        .layer(from_fn_with_state(app, boundary));
    let listener = tokio::net::TcpListener::bind(settings.listen).await?;
    println!("READY {}", listener.local_addr()?);
    axum::serve(listener, router).await?;
    Ok(())
}
