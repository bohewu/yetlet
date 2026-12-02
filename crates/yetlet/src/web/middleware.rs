//! Native Axum/Tower middleware composition, not a second service ecosystem.

use axum::{Router, extract::Request, response::IntoResponse};
#[cfg(feature = "web-tls")]
use axum::{
    extract::State,
    http::{HeaderValue, header::STRICT_TRANSPORT_SECURITY},
    response::Response,
};
use std::convert::Infallible;
use tower::{Layer, Service};

#[cfg(feature = "web-tls")]
use super::WebTlsConnectionInfo;

pub use axum::middleware::{Next, from_fn, from_fn_with_state};

/// Wrap the completed application Router before its route matching.
///
/// Unlike Router::layer, this observes unmatched paths and can rewrite a URI
/// before the application matches it. The fallback-only outer Router preserves
/// the existing Router/axum::serve API; do not add routes to that outer wrapper.
/// Compose multiple middleware with tower::ServiceBuilder (first declared is
/// outermost). For groups use Router::route_layer after registering routes;
/// for individual path/method routers use MethodRouter::layer.
///
/// Service errors must already be converted into responses, e.g. by Axum's
/// HandleErrorLayer. There is no panic swallowing or stream buffering here.
pub fn with_global<L>(router: Router, layer: L) -> Router
where
    L: Layer<Router>,
    L::Service: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
    <L::Service as Service<Request>>::Response: IntoResponse + 'static,
    <L::Service as Service<Request>>::Future: Send + 'static,
{
    Router::new().fallback_service(layer.layer(router))
}

/// An opt-in HTTP Strict Transport Security policy for a selected site.
#[cfg(feature = "web-tls")]
#[derive(Clone, Copy, Debug)]
pub struct Hsts {
    max_age_seconds: u64,
    include_subdomains: bool,
}

#[cfg(feature = "web-tls")]
impl Hsts {
    /// Set the lifetime in seconds. Zero clears the browser's stored policy.
    pub const fn new(max_age_seconds: u64) -> Self {
        Self {
            max_age_seconds,
            include_subdomains: false,
        }
    }

    /// Extend the policy to the site's subdomains.
    pub const fn with_subdomains(mut self) -> Self {
        self.include_subdomains = true;
        self
    }
}

/// Apply HSTS to all responses from a completed site Router, including rejections.
///
/// This wrapper owns the header. A managed HTTPS WebHost request receives one
/// configured value. Plaintext requests have the header removed. Forwarding
/// headers do not affect the transport check. Select the site before this
/// wrapper when one listener serves multiple sites.
#[cfg(feature = "web-tls")]
pub fn with_hsts(router: Router, policy: Hsts) -> Router {
    async fn apply(State(value): State<HeaderValue>, request: Request, next: Next) -> Response {
        let https = request.extensions().get::<WebTlsConnectionInfo>().is_some();
        let mut response = next.run(request).await;
        if https {
            response
                .headers_mut()
                .insert(STRICT_TRANSPORT_SECURITY, value);
        } else {
            response.headers_mut().remove(STRICT_TRANSPORT_SECURITY);
        }
        response
    }

    let subdomains = if policy.include_subdomains {
        "; includeSubDomains"
    } else {
        ""
    };
    let value = format!("max-age={}{subdomains}", policy.max_age_seconds);
    let value = HeaderValue::from_str(&value).expect("an integer HSTS lifetime fits a header");
    with_global(router, from_fn_with_state(value, apply))
}
