//! Strict redirect parsing and a single-use native loopback listener.
use super::{oauth_client::ClientError, valid};
use ClientError::Unavailable;
use axum::{
    http::{HeaderValue, Method, StatusCode, header, request::Parts},
    response::IntoResponse,
};
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use std::{
    collections::BTreeMap,
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, task::JoinSet, time::timeout_at};

#[derive(Clone)]
pub(crate) struct CallbackFields {
    pub state: String,
    pub code: Option<String>,
    pub iss: Option<String>,
    pub error: Option<String>,
}

// The URL form decoder is deliberately forgiving. Reject malformed escapes and invalid
// UTF-8 instead of accepting lossy state, issuer or code values.
pub(crate) fn callback_fields(raw: &[u8]) -> Result<CallbackFields, ClientError> {
    if raw.len() > 8192
        || raw.iter().enumerate().any(|(i, b)| {
            *b == b'%'
                && !raw
                    .get(i + 1..i + 3)
                    .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(ClientError::InvalidResponse);
    }
    let mut fields = BTreeMap::new();
    for (key, value) in ::oauth2::url::form_urlencoded::parse(raw).into_owned() {
        if key.is_empty()
            || key.contains(char::REPLACEMENT_CHARACTER)
            || value.contains(char::REPLACEMENT_CHARACTER)
            || fields.insert(key, value).is_some()
        {
            return Err(ClientError::InvalidResponse);
        }
    }
    Ok(CallbackFields {
        state: fields.remove("state").ok_or(ClientError::InvalidResponse)?,
        code: fields.remove("code"),
        iss: fields.remove("iss"),
        error: fields.remove("error"),
    })
}

pub(crate) fn valid_callback_path(path: &str) -> bool {
    path.len() <= 1024
        && path.starts_with('/')
        && path.split('/').skip(1).all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        })
}

pub(crate) struct LoopbackListener {
    socket: Arc<Mutex<Option<TcpListener>>>,
    redirect: String,
    host: String,
    path: String,
    deadline: Instant,
    expiry: JoinSet<()>,
}

impl LoopbackListener {
    pub(crate) async fn bind(
        ip: IpAddr,
        path: &str,
        deadline: Instant,
    ) -> Result<Self, ClientError> {
        if !matches!(
            ip,
            IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
        ) || !valid_callback_path(path)
        {
            return Err(ClientError::InvalidConfiguration);
        }
        let socket = TcpListener::bind((ip, 0)).await.map_err(|_| Unavailable)?;
        let host = socket.local_addr().map_err(|_| Unavailable)?.to_string();
        let mut listener = Self {
            socket: Arc::new(Mutex::new(Some(socket))),
            redirect: format!("http://{host}{path}"),
            host,
            path: path.to_owned(),
            deadline,
            expiry: JoinSet::new(),
        };
        listener.narrow_deadline(deadline)?;
        Ok(listener)
    }

    pub(crate) fn redirect_uri(&self) -> &str {
        &self.redirect
    }

    pub(crate) fn narrow_deadline(&mut self, deadline: Instant) -> Result<(), ClientError> {
        let deadline = self.deadline.min(deadline);
        if Instant::now() >= deadline {
            self.socket.lock().map_err(|_| Unavailable)?.take();
            return Err(Unavailable);
        }
        if self.expiry.is_empty() || self.deadline > deadline {
            self.deadline = deadline;
            self.expiry.abort_all();
            // Expire even if the application never calls receive.
            let weak = Arc::downgrade(&self.socket);
            self.expiry.spawn(async move {
                tokio::time::sleep_until(deadline.into()).await;
                if let Some(slot) = weak.upgrade()
                    && let Ok(mut guard) = slot.lock()
                {
                    guard.take();
                }
            });
        }
        Ok(())
    }

    pub(crate) async fn receive(
        mut self,
        matches: impl Fn(&CallbackFields) -> bool + Send,
    ) -> Result<CallbackFields, ClientError> {
        self.expiry.shutdown().await;
        let listener = self
            .socket
            .lock()
            .map_err(|_| Unavailable)?
            .take()
            .ok_or(Unavailable)?;
        timeout_at(
            self.deadline.into(),
            receive(listener, &self.host, &self.path, &matches),
        )
        .await
        .map_err(|_| Unavailable)?
    }
}

async fn receive(
    listener: TcpListener,
    host: &str,
    path: &str,
    matches: &impl Fn(&CallbackFields) -> bool,
) -> Result<CallbackFields, ClientError> {
    // One request per connection. No detached services, body collection or
    // keep-alive. A stalled preconnect cannot consume the entire browser window.
    loop {
        let (stream, _) = listener.accept().await.map_err(|_| Unavailable)?;
        let accepted = Mutex::new(None);
        let service = service_fn(|req: hyper::Request<Incoming>| {
            let (parts, _) = req.into_parts();
            let fields = parse_callback(&parts, host, path, matches);
            let mut response = if let Some(fields) = fields {
                *accepted.lock().expect("local callback slot") = Some(fields);
                (
                    StatusCode::OK,
                    "Response received. Return to the application.",
                )
                    .into_response()
            } else {
                (StatusCode::BAD_REQUEST, "Invalid callback.").into_response()
            };
            let headers = response.headers_mut();
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            headers.insert(
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            );
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"));
            std::future::ready(Ok::<_, Infallible>(response))
        });
        let connection = http1::Builder::new()
            .keep_alive(false)
            .max_headers(64)
            .max_buf_size(16 * 1024)
            .header_read_timeout(None)
            .serve_connection(TokioIo::new(stream), service);
        // The callback is consumed even if the browser disconnects on reply.
        let _ = tokio::time::timeout(Duration::from_secs(2), connection).await;
        if let Some(fields) = accepted.into_inner().map_err(|_| Unavailable)? {
            return Ok(fields);
        }
    }
}

fn parse_callback(
    parts: &Parts,
    host: &str,
    path: &str,
    matches: &impl Fn(&CallbackFields) -> bool,
) -> Option<CallbackFields> {
    let mut hosts = parts.headers.get_all(header::HOST).iter();
    if parts.method != Method::GET
        || parts.uri.authority().is_some()
        || parts.uri.scheme().is_some()
        || parts.uri.path() != path
        || hosts.next()?.as_bytes() != host.as_bytes()
        || hosts.next().is_some()
        || parts.headers.contains_key(header::TRANSFER_ENCODING)
        || parts
            .headers
            .get(header::CONTENT_LENGTH)
            .is_some_and(|v| v != "0")
    {
        return None;
    }
    let fields = callback_fields(parts.uri.query()?.as_bytes()).ok()?;
    let value = match (&fields.code, &fields.error) {
        (Some(code), None) => code,
        (None, Some(error)) => error,
        _ => return None,
    };
    (valid(value, 4096) && matches(&fields)).then_some(fields)
}
