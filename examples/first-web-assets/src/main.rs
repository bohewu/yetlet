use std::collections::HashMap;
use yetlet::{
    view::tags,
    web::{http::header, prelude::*},
};

const STYLESHEET: &str = "/assets/app.css";
const SCRIPT: &str = "/assets/app.js";

fn page(message: Option<String>) -> Response {
    let form = tags::form()
        .attribute("method", "post")
        .attribute("action", "/")
        .child(tags::label().for_("message").text("Message (required)"))
        .child(
            tags::input()
                .id("message")
                .name("message")
                .attribute("required", ""),
        )
        .child(
            tags::p()
                .id("preview")
                .attribute("hidden", "")
                .text("Preview: ")
                .child(tags::span().id("preview-text")),
        )
        .child(tags::button().type_("submit").text("Submit message"));
    let mut body = tags::main()
        .child(tags::h1().text("Message form"))
        .child(form);
    if let Some(message) = message {
        body = body.child(
            tags::p()
                .id("result")
                .text(format!("You submitted: {message}")),
        );
    }
    let metadata = DocumentMetadata::with_language("Message form", LanguageTag::new("en").unwrap());
    uncached(
        Page::with_metadata(metadata, body)
            .stylesheet(STYLESHEET)
            .deferred_script(SCRIPT),
    )
}

async fn home() -> Response {
    page(None)
}

async fn submit(Form(mut fields): Form<HashMap<String, String>>) -> Response {
    match fields.remove("message") {
        Some(message) if !message.trim().is_empty() => page(Some(message)),
        _ => (StatusCode::BAD_REQUEST, "Enter a message.").into_response(),
    }
}

fn uncached(body: impl IntoResponse) -> Response {
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

fn asset(content_type: &'static str, body: &'static str) -> Response {
    uncached((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_SECURITY_POLICY, DEFAULT_CSP),
        ],
        body,
    ))
}

async fn stylesheet() -> Response {
    asset("text/css; charset=utf-8", include_str!("app.css"))
}

async fn script() -> Response {
    asset("text/javascript; charset=utf-8", include_str!("app.js"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    App::new()
        .get("/", home)
        .post("/", submit)
        .get(STYLESHEET, stylesheet)
        .get(SCRIPT, script)
        .serve()
        .await?;
    Ok(())
}
