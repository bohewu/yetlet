//! Optional native Web capabilities over Axum and Tower.
//!
//! API-only serving needs `web`. Page/document helpers additionally need `html`.
//! `App` configures HTTP services. `WebHost` connects them to a retained HostGroup
//! with caller-runtime or explicitly owned-thread execution. The advanced
//! `HttpWorker` retains its separate low-level contract. Enabling a feature or
//! building a Host description creates no thread, runtime or listener.

mod app;
mod context;
#[cfg(feature = "html")]
mod document;
mod host;
pub mod middleware;
#[cfg(feature = "openapi")]
pub mod openapi;
pub mod response;
mod serving;
#[cfg(feature = "web-tls")]
mod tls;
mod worker;
pub use app::App;
pub use axum::http;
pub use context::RequestContext;
#[cfg(feature = "html")]
pub use document::{DocumentMetadata, LanguageTag, LanguageTagError};
#[cfg(feature = "web-tls")]
pub use host::HttpsProbe;
pub use host::{HttpProbe, WebActivity, WebDriver, WebError, WebHandle, WebHost};
#[cfg(feature = "html")]
pub use response::Page;
#[cfg(feature = "web-tls")]
pub use tls::{
    WebTls, WebTlsBuilder, WebTlsConnectionInfo, WebTlsReloader, WebTlsSniIdentity,
    WebTlsSniPolicy, WebTlsSniPolicyReloader, WebTlsSniReloader,
};
pub use worker::HttpWorker;

const DEFAULT_LISTEN_ADDRESS: &str = "127.0.0.1:7878";

/// Native Axum extractors; no separate Yetlet model-binding implementation.
pub mod extract {
    pub use axum::{
        Extension, Json,
        extract::{DefaultBodyLimit, Form, Path, Query, State},
    };
}

/// Common native server imports for small Yetlet applications.
///
/// The prelude is an opt-in convenience; explicit Web module paths remain
/// available, and advanced Axum/Tower APIs should be imported explicitly.
///
/// ```
/// use yetlet::web::prelude::*;
///
/// async fn ping() -> &'static str { "ready" }
///
/// let _app: App = App::new().get("/ping", ping);
/// ```
pub mod prelude {
    pub use super::extract::{DefaultBodyLimit, Extension, Form, Path, Query, State};
    pub use super::http::{HeaderMap, HeaderValue, StatusCode};
    pub use super::response::{IntoResponse, Json, Redirect, Response};
    pub use super::{App, DEFAULT_CSP, RequestContext, WebHost};
    #[cfg(feature = "html")]
    pub use super::{
        DocumentMetadata, HtmlPageError, LanguageTag, LanguageTagError, Page, render_document,
        render_document_with_metadata, render_page, render_page_with_metadata,
    };
    #[cfg(feature = "html")]
    pub use crate::{Attribute, Element, View};
}
#[cfg(feature = "html")]
use crate::html::{RenderError, escape_text, render_to_string};
#[cfg(feature = "html")]
use crate::view::View;
#[cfg(feature = "html")]
use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
#[cfg(feature = "html")]
use std::{error::Error, fmt};

/// Strict by default; browser island assets may be loaded from our own origin.
pub const DEFAULT_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; object-src 'none'; form-action 'self'; frame-ancestors 'none'";

#[cfg(feature = "html")]
#[derive(Debug)]
pub struct HtmlPageError(pub RenderError);

#[cfg(feature = "html")]
impl fmt::Display for HtmlPageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[cfg(feature = "html")]
impl Error for HtmlPageError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(feature = "html")]
impl From<RenderError> for HtmlPageError {
    fn from(error: RenderError) -> Self {
        Self(error)
    }
}

#[cfg(feature = "html")]
impl IntoResponse for HtmlPageError {
    fn into_response(self) -> Response {
        // A rendered error should not leak application or template details.
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            [(header::CONTENT_SECURITY_POLICY, DEFAULT_CSP)],
            "Unable to render the page",
        )
            .into_response()
    }
}

/// Build a complete HTML document with the legacy default language.
///
/// Use [`render_document_with_metadata`] when the root language is explicit.
#[cfg(feature = "html")]
pub fn render_document(title: &str, view: &View) -> Result<String, RenderError> {
    render_document_with_metadata(&DocumentMetadata::new(title), view)
}

/// Build a complete HTML document from bounded title/language metadata.
#[cfg(feature = "html")]
pub fn render_document_with_metadata(
    metadata: &DocumentMetadata,
    view: &View,
) -> Result<String, RenderError> {
    render_document_with_assets(metadata, view, &[])
}

#[cfg(feature = "html")]
#[derive(Debug)]
enum PageAsset {
    Stylesheet(String),
    DeferredScript(String),
}

#[cfg(feature = "html")]
impl PageAsset {
    fn write_to(&self, html: &mut String) -> Result<(), RenderError> {
        let (path, attribute, prefix, suffix) = match self {
            Self::Stylesheet(path) => (path, "href", "<link rel=\"stylesheet\" href=\"", "\">"),
            Self::DeferredScript(path) => (path, "src", "<script src=\"", "\" defer></script>"),
        };
        if !valid_asset_path(path) {
            return Err(RenderError::UnsafeUrl(attribute.to_owned()));
        }
        html.push_str(prefix);
        html.push_str(path);
        html.push_str(suffix);
        Ok(())
    }
}

#[cfg(feature = "html")]
pub(crate) fn valid_asset_path(path: &str) -> bool {
    let Some(relative) = path.strip_prefix('/') else {
        return false;
    };
    path.len() <= 1024
        && relative.split('/').all(|segment| {
            !matches!(segment, "" | "." | "..")
                && segment.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'~')
                })
        })
}

#[cfg(feature = "html")]
fn render_document_with_assets(
    metadata: &DocumentMetadata,
    view: &View,
    assets: &[PageAsset],
) -> Result<String, RenderError> {
    let mut html = String::from("<!doctype html><html lang=\"");
    html.push_str(metadata.language().as_str());
    html.push_str("\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>");
    html.push_str(&escape_text(metadata.title()));
    html.push_str("</title>");
    for asset in assets {
        asset.write_to(&mut html)?;
    }
    html.push_str("</head><body>");
    let body = render_to_string(view)?;
    let suffix = "</body></html>";
    html.reserve_exact(body.len() + suffix.len());
    html.push_str(&body);
    drop(body);
    html.push_str(suffix);
    Ok(html)
}

/// Turn a view into a normal HTTP response using the legacy metadata default.
#[cfg(feature = "html")]
pub fn render_page(title: &str, view: &View) -> Result<Response, HtmlPageError> {
    render_page_with_metadata(&DocumentMetadata::new(title), view)
}

/// Turn a view and bounded document metadata into a normal HTTP response.
#[cfg(feature = "html")]
pub fn render_page_with_metadata(
    metadata: &DocumentMetadata,
    view: &View,
) -> Result<Response, HtmlPageError> {
    render_page_with_assets(metadata, view, &[], None)
}

#[cfg(feature = "html")]
fn render_page_with_assets(
    metadata: &DocumentMetadata,
    view: &View,
    assets: &[PageAsset],
    csp: Option<HeaderValue>,
) -> Result<Response, HtmlPageError> {
    let body = render_document_with_assets(metadata, view, assets)?;
    let mut response = Html(body).into_response();
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        csp.unwrap_or_else(|| HeaderValue::from_static(DEFAULT_CSP)),
    );
    Ok(response)
}

#[cfg(all(test, feature = "html"))]
mod tests {
    use super::{
        DEFAULT_CSP, DocumentMetadata, LanguageTag, Page, render_document,
        render_document_with_metadata, render_page, render_page_with_metadata,
    };
    use crate::view::{Element, View};
    use axum::{
        http::{HeaderValue, StatusCode, header},
        response::IntoResponse,
    };

    #[test]
    fn document_has_no_forced_browser_runtime() {
        let view: View = Element::new("main").child(View::text("<safe>")).into();
        let document = render_document("Page <title>", &view).unwrap();

        assert!(document.starts_with("<!doctype html><html lang=\"zh-Hant\">"));
        assert!(document.contains("<title>Page &lt;title&gt;</title>"));
        assert!(document.contains("<main>&lt;safe&gt;</main>"));
        assert!(!document.contains("<script"));
    }

    #[test]
    fn explicit_metadata_owns_the_root_language_only() {
        let metadata =
            DocumentMetadata::with_language("Page <title>", LanguageTag::new("en").unwrap());
        let document = render_document_with_metadata(&metadata, &View::text("<safe>")).unwrap();
        assert!(document.starts_with("<!doctype html><html lang=\"en\">"));
        assert!(document.contains("<title>Page &lt;title&gt;</title>"));
        assert!(!document.contains("<script"));
        assert!(!document.contains("unsafe-inline"));
    }

    #[test]
    fn response_paths_emit_the_same_strict_csp() {
        let legacy = render_page("Todo", &View::text("ok")).unwrap();
        let metadata = DocumentMetadata::with_language("Todo", LanguageTag::new("en").unwrap());
        let explicit = render_page_with_metadata(&metadata, &View::text("ok")).unwrap();
        let page = Page::new("Todo", View::text("ok")).into_response();
        let page_with_metadata = Page::with_metadata(metadata, View::text("ok")).into_response();
        for response in [legacy, explicit, page, page_with_metadata] {
            let policies = response.headers().get_all(header::CONTENT_SECURITY_POLICY);
            assert!(policies.iter().eq([DEFAULT_CSP]));
        }
        assert!(!DEFAULT_CSP.contains("unsafe-inline"));
    }

    #[tokio::test]
    async fn page_csp_replaces_the_default_and_preserves_asset_tags() {
        let policy = HeaderValue::from_static("default-src 'none'; style-src 'self'");
        let response = Page::new("Todo", View::text("ok"))
            .with_csp(HeaderValue::from_static("default-src 'none'"))
            .stylesheet("/assets/app.css")
            .deferred_script("/assets/app.js")
            .with_csp(policy.clone())
            .into_response();

        assert_eq!(response.status(), StatusCode::OK);
        let policies = response.headers().get_all(header::CONTENT_SECURITY_POLICY);
        assert!(policies.iter().eq([&policy]));
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        assert!(html.contains("<link rel=\"stylesheet\" href=\"/assets/app.css\">"));
        assert!(html.contains("<script src=\"/assets/app.js\" defer></script>"));
    }

    #[test]
    fn page_render_error_keeps_the_strict_default_csp() {
        let response = Page::new("Todo", View::text("ok"))
            .with_csp(HeaderValue::from_static("default-src 'none'"))
            .stylesheet("//invalid")
            .into_response();

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let policies = response.headers().get_all(header::CONTENT_SECURITY_POLICY);
        assert!(policies.iter().eq([DEFAULT_CSP]));
    }
}
