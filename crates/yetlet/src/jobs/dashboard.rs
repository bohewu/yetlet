//! Read-only native Jobs Dashboard. Enable `jobs-dashboard` and at least one
//! native storage adapter. Nest [router] behind host authentication and insert
//! a [Grant] into request extensions only after authorizing this request.
//!
//! Each grant covers an entire initialized store. The ordinary constructors
//! require v1. With `jobs-retry`, the separate retry constructors require v2.
//! Neither path creates or migrates storage. Use a separate SQLite
//! file or PostgreSQL schema per application or tenant. Never resolve a grant
//! from untrusted headers, query parameters or job IDs. Only put public
//! metadata in identifiers and kinds. The host owns access policy, credentials,
//! timeouts and request concurrency limits.

use super::JobId;
use crate::web::prelude::*;
use axum::{
    Router,
    extract::{OriginalUri, Request, rejection::PathRejection},
    http::{Uri, header},
    middleware::{Next, from_fn},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod storage;
mod view;
use storage::Reader;

type ReadResult<T> = Result<T, StatusCode>;

fn unavailable<T>(_: T) -> StatusCode {
    StatusCode::SERVICE_UNAVAILABLE
}

/// Server-only permission to read one store. Clone the appropriate grant into
/// the request extensions after checking the current principal and scope.
#[derive(Clone)]
pub struct Grant(Arc<dyn Fn() -> ReadResult<Reader> + Send + Sync>);

impl Grant {
    /// Reopen a trusted, existing SQLite file read-only on each request.
    #[cfg(feature = "jobs-sqlite")]
    pub fn sqlite(path: impl Into<std::path::PathBuf>) -> Self {
        let path = path.into();
        Self(Arc::new(move || {
            super::sqlite::SqliteStore::connection(&path, true)
                .map(|db| Reader::Sqlite { db, retry: false })
                .map_err(unavailable)
        }))
    }

    /// Open a read-only session for one existing jobs schema per request.
    /// Supply a read-only database role, TLS connector and connection timeouts.
    #[cfg(feature = "jobs-postgres")]
    pub fn postgres<T>(dsn: impl Into<String>, schema: impl Into<String>, tls: T) -> Self
    where
        T: ::postgres::tls::MakeTlsConnect<::postgres::Socket> + Clone + Send + Sync + 'static,
        T::TlsConnect: Send,
        T::Stream: Send,
        <T::TlsConnect as ::postgres::tls::TlsConnect<::postgres::Socket>>::Future: Send,
    {
        let (dsn, schema) = (dsn.into(), schema.into());
        Self(Arc::new(move || {
            super::postgres::PostgresStore::connection(&dsn, &schema, tls.clone(), true)
                .map(|(db, table)| Reader::Postgres {
                    db: Box::new(db),
                    table,
                    retry: false,
                })
                .map_err(unavailable)
        }))
    }

    /// Reopen a trusted, existing v2 retry SQLite file read-only on each request.
    #[cfg(all(feature = "jobs-sqlite", feature = "jobs-retry"))]
    pub fn sqlite_retry(path: impl Into<std::path::PathBuf>) -> Self {
        let path = path.into();
        Self(Arc::new(move || {
            super::retry::SqliteStore::connection(&path, true)
                .map(|db| Reader::Sqlite { db, retry: true })
                .map_err(unavailable)
        }))
    }

    /// Open a read-only session for one existing v2 retry schema per request.
    /// Supply a read-only database role, TLS connector and connection timeouts.
    #[cfg(all(feature = "jobs-postgres", feature = "jobs-retry"))]
    pub fn postgres_retry<T>(dsn: impl Into<String>, schema: impl Into<String>, tls: T) -> Self
    where
        T: ::postgres::tls::MakeTlsConnect<::postgres::Socket> + Clone + Send + Sync + 'static,
        T::TlsConnect: Send,
        T::Stream: Send,
        <T::TlsConnect as ::postgres::tls::TlsConnect<::postgres::Socket>>::Future: Send,
    {
        let (dsn, schema) = (dsn.into(), schema.into());
        Self(Arc::new(move || {
            super::retry::PostgresStore::connection(&dsn, &schema, tls.clone(), true)
                .map(|(db, table)| Reader::Postgres {
                    db: Box::new(db),
                    table,
                    retry: true,
                })
                .map_err(unavailable)
        }))
    }

    async fn read<T: Send + 'static>(
        self,
        work: impl FnOnce(&mut Reader) -> ReadResult<T> + Send + 'static,
    ) -> ReadResult<T> {
        // The synchronous PostgreSQL client must also open and drop here.
        tokio::task::spawn_blocking(move || work(&mut (self.0)()?))
            .await
            .map_err(unavailable)?
    }
}

/// GET `/` for HTML, `/dashboard.css` and `/dashboard.js` for page assets,
/// `/api/jobs` for a page, `/api/counts` for totals, and
/// `/api/jobs/{id}` for one job. Lists accept an exclusive `after` Job ID
/// and a `limit` from 1 through 100 (default 25), in bytewise ID order.
/// Filter lists by exact case-sensitive `id` (empty clears it) and/or
/// `status`: pending, claimed, succeeded, failed, waiting or exhausted.
/// The last two match no v1 jobs. Only HTML accepts a `lang` (en or zh-TW).
/// Counts cover the whole grant. Counts and pages are live observations,
/// without a shared snapshot.
/// Retry grants add attempts, the saved limit, next retry time when waiting,
/// and a spent-budget flag for failures at the limit. Exhausted jobs remain
/// included in failed totals. No particular failure cause is implied.
pub fn router() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/dashboard.css", get(stylesheet))
        .route("/dashboard.js", get(script))
        .route("/api/jobs", get(list))
        .route("/api/counts", get(counts))
        .route("/api/jobs/{id}", get(by_id))
        .layer(from_fn(authorize))
}

async fn stylesheet() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, DEFAULT_CSP),
        ],
        view::CSS,
    )
}

async fn script() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, DEFAULT_CSP),
        ],
        view::SCRIPT,
    )
}

async fn authorize(request: Request, next: Next) -> Response {
    let mut response = if request.extensions().get::<Grant>().is_some() {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

#[derive(Serialize)]
struct Item {
    id: String,
    kind: String,
    state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry: Option<RetryInfo>,
}

#[derive(Serialize)]
struct RetryInfo {
    attempts: i64,
    max_attempts: i64,
    next_retry_at_ms: Option<i64>,
    exhausted: bool,
}

#[derive(Serialize)]
struct Counts {
    pending: i64,
    claimed: i64,
    succeeded: i64,
    failed: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    waiting: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exhausted: Option<i64>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum StatusFilter {
    Pending,
    Claimed,
    Waiting,
    Succeeded,
    Failed,
    Exhausted,
}

impl StatusFilter {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Claimed => "claimed",
            Self::Waiting => "waiting",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Exhausted => "exhausted",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pagination {
    after: Option<String>,
    limit: Option<usize>,
    id: Option<String>,
    status: Option<StatusFilter>,
    lang: Option<view::Locale>,
}

#[derive(Serialize)]
struct Listing {
    jobs: Vec<Item>,
    next_after: Option<String>,
}

impl Pagination {
    fn parse(uri: &Uri) -> ReadResult<Self> {
        let Query(mut params) =
            Query::<Self>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
        params.id = params.id.filter(|id| !id.is_empty());
        if params
            .after
            .iter()
            .chain(&params.id)
            .any(|s| JobId::new(s).is_err())
            || params.limit.is_some_and(|n| !(1..=100).contains(&n))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(params)
    }

    fn limit(&self) -> usize {
        self.limit.unwrap_or(25)
    }

    fn read(&self, db: &mut Reader) -> ReadResult<Listing> {
        let limit = self.limit();
        let mut jobs = db.select(
            self.after.as_deref().unwrap_or(""),
            self.id.as_deref(),
            self.status,
            limit as i64 + 1,
        )?;
        let next_after = if jobs.len() > limit {
            jobs.pop();
            Some(jobs[limit - 1].id.clone())
        } else {
            None
        };
        Ok(Listing { jobs, next_after })
    }
}

async fn list(Extension(grant): Extension<Grant>, uri: Uri) -> ReadResult<Json<Listing>> {
    let page = Pagination::parse(&uri)?;
    if page.lang.is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    grant.read(move |db| page.read(db)).await.map(Json)
}

async fn counts(Extension(grant): Extension<Grant>) -> ReadResult<Json<Counts>> {
    grant.read(Reader::counts).await.map(Json)
}

async fn by_id(
    Extension(grant): Extension<Grant>,
    path: Result<Path<String>, PathRejection>,
) -> ReadResult<Json<Item>> {
    let Path(id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let id = JobId::new(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    grant
        .read(move |db| {
            db.select("", Some(id.as_str()), None, 1)?
                .pop()
                .ok_or(StatusCode::NOT_FOUND)
        })
        .await
        .map(Json)
}

async fn index(
    Extension(grant): Extension<Grant>,
    OriginalUri(uri): OriginalUri,
) -> ReadResult<Page> {
    let page = Pagination::parse(&uri)?;
    let (counts, listing, page) = grant
        .read(move |db| Ok((db.counts()?, page.read(db)?, page)))
        .await?;
    let retry_enabled = counts.waiting.is_some();
    Ok(view::render(
        counts,
        listing,
        retry_enabled,
        uri.path(),
        &page,
    ))
}
