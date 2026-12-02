//! Native HTTP results, with an optional SSR Page when HTML is enabled.
//!
//! JSON, redirects, status/header tuples and Result<T, E> use Axum directly.
//! No ActionResult hierarchy or exception-to-status mapping is introduced.

#[cfg(feature = "html")]
use crate::view::View;
pub use axum::{
    Json,
    response::{IntoResponse, Redirect, Response},
};
#[cfg(feature = "html")]
use std::borrow::Cow;

#[cfg(feature = "html")]
use crate::web::{DocumentMetadata, PageAsset, http::HeaderValue, render_page_with_assets};

/// An owned SSR page rendered only when converted into an HTTP response.
///
/// Text, title and attributes retain the existing escaping rules. A render
/// failure returns the existing generic 500 response without internal details.
/// Pages use the strict default CSP unless a successful response is configured
/// with [`Page::with_csp`]. Render errors always use the strict default CSP.
///
/// ```
/// use yetlet::view::View;
/// use yetlet::web::{App, Page};
///
/// async fn home() -> Page {
///     Page::new("Home", View::text("Hello"))
/// }
/// let app: axum::Router = App::new().get("/", home).into_router();
/// ```
#[cfg(feature = "html")]
#[derive(Debug)]
pub struct Page {
    metadata: DocumentMetadata,
    view: View,
    assets: Vec<PageAsset>,
    csp: Option<HeaderValue>,
}

#[cfg(feature = "html")]
impl Page {
    /// Create a page with the legacy `zh-Hant` root language.
    pub fn new(title: impl Into<Cow<'static, str>>, view: impl Into<View>) -> Self {
        let title: Cow<'static, str> = title.into();
        Self::with_metadata(DocumentMetadata::new(title.into_owned()), view)
    }

    /// Create a page with explicitly owned, bounded document metadata.
    pub fn with_metadata(metadata: DocumentMetadata, view: impl Into<View>) -> Self {
        Self {
            metadata,
            view: view.into(),
            assets: Vec::new(),
            csp: None,
        }
    }

    /// Use an application-owned Content Security Policy on the successful response.
    ///
    /// This replaces the default policy. When called more than once, the last
    /// policy wins. Render errors still use [`DEFAULT_CSP`](crate::web::DEFAULT_CSP).
    pub fn with_csp(mut self, policy: HeaderValue) -> Self {
        self.csp = Some(policy);
        self
    }

    /// Append a same-origin stylesheet link to the head, in declaration order.
    ///
    /// Asset paths start with `/` and contain up to 1024 bytes total. Each
    /// segment uses ASCII letters, digits, `-`, `.`, `_` or `~`. Empty
    /// segments and the segments `.` and `..` are invalid. An invalid path
    /// produces the generic render-error response. The app serves the asset.
    pub fn stylesheet(mut self, path: impl Into<String>) -> Self {
        self.assets.push(PageAsset::Stylesheet(path.into()));
        self
    }

    /// Append an external classic script with `defer` to the head.
    /// Paths and errors follow [`Page::stylesheet`].
    pub fn deferred_script(mut self, path: impl Into<String>) -> Self {
        self.assets.push(PageAsset::DeferredScript(path.into()));
        self
    }
}

#[cfg(feature = "html")]
impl IntoResponse for Page {
    fn into_response(self) -> Response {
        render_page_with_assets(&self.metadata, &self.view, &self.assets, self.csp)
            .unwrap_or_else(IntoResponse::into_response)
    }
}
