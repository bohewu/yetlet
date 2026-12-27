//! Read-only native Jobs Dashboard. Enable `jobs-dashboard` and at least one
//! native storage adapter. Nest [router] behind host authentication and insert
//! a [Grant] into request extensions only after authorizing this request.
//!
//! Each grant covers an entire initialized v1 store. Use a separate SQLite
//! file or PostgreSQL schema per application or tenant. Never resolve a grant
//! from untrusted headers, query parameters or job IDs. Only put public
//! metadata in identifiers and kinds. The host owns access policy, credentials,
//! timeouts and request concurrency limits.

use super::JobId;
use crate::web::prelude::*;
use axum::{
    Router,
    extract::{Request, rejection::PathRejection},
    http::{Uri, header},
    middleware::{Next, from_fn},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod storage;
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
                .map(Reader::Sqlite)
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
                .map(|(db, table)| Reader::Postgres(Box::new(db), table))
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

/// GET `/` for HTML, `/api/jobs` for a page, `/api/counts` for totals, and
/// `/api/jobs/{id}` for one job. Lists accept an exclusive `after` Job ID
/// and a `limit` from 1 through 100 (default 25), in bytewise ID order.
/// Counts and pages are live observations, without a shared snapshot.
pub fn router() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/api/jobs", get(list))
        .route("/api/counts", get(counts))
        .route("/api/jobs/{id}", get(by_id))
        .layer(from_fn(authorize))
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
}

#[derive(Serialize)]
struct Counts {
    pending: i64,
    claimed: i64,
    succeeded: i64,
    failed: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pagination {
    after: Option<String>,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct Listing {
    jobs: Vec<Item>,
    next_after: Option<String>,
}

impl Pagination {
    fn parse(uri: &Uri) -> ReadResult<Self> {
        let Query(params) =
            Query::<Self>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
        if params
            .after
            .as_deref()
            .is_some_and(|s| JobId::new(s).is_err())
            || params.limit.is_some_and(|n| !(1..=100).contains(&n))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(params)
    }

    fn read(&self, db: &mut Reader) -> ReadResult<Listing> {
        let limit = self.limit.unwrap_or(25);
        let mut jobs = db.select(self.after.as_deref().unwrap_or(""), Some(limit as i64 + 1))?;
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
            db.select(id.as_str(), None)?
                .pop()
                .ok_or(StatusCode::NOT_FOUND)
        })
        .await
        .map(Json)
}

async fn index(Extension(grant): Extension<Grant>, uri: Uri) -> ReadResult<Page> {
    let page = Pagination::parse(&uri)?;
    let limit = page.limit.unwrap_or(25);
    let (counts, listing) = grant
        .read(move |db| Ok((db.counts()?, page.read(db)?)))
        .await?;
    let mut main = Element::new("main")
        .child(Element::new("h1").child(View::text("Jobs")))
        .child(Element::new("p").child(View::text(format!(
            "{} pending · {} claimed · {} succeeded · {} failed",
            counts.pending, counts.claimed, counts.succeeded, counts.failed
        ))));
    if listing.jobs.is_empty() {
        main = main.child(Element::new("p").child(View::text("No jobs on this page.")));
    } else {
        let headings = ["Job ID", "Kind", "Status"].map(|label| {
            Element::new("th")
                .attribute("scope", "col")
                .child(View::text(label))
                .into()
        });
        let rows = listing.jobs.into_iter().map(|item| {
            Element::new("tr")
                .child(identifier_cell(&item.id))
                .child(identifier_cell(&item.kind))
                .child(Element::new("td").child(View::text(item.state)))
                .into()
        });
        main = main.child(
            Element::new("table")
                .child(Element::new("caption").child(View::text("Jobs by ID")))
                .child(Element::new("thead").child(Element::new("tr").children(headings)))
                .child(Element::new("tbody").children(rows)),
        );
    }
    if let Some(id) = listing.next_after {
        main = main.child(
            Element::new("p").child(
                Element::new("a")
                    .attribute("href", format!("?after={id}&limit={limit}"))
                    .child(View::text("Next page")),
            ),
        );
    }
    Ok(Page::with_metadata(
        DocumentMetadata::with_language("Jobs", LanguageTag::new("en").expect("valid language")),
        main,
    ))
}

// Preserve copyable ASCII identifiers while allowing narrow tables to wrap.
fn identifier_cell(mut text: &str) -> Element {
    let mut cell = Element::new("td");
    while text.len() > 7 {
        cell = cell
            .child(View::text(&text[..7]))
            .child(Element::new("wbr"));
        text = &text[7..];
    }
    cell.child(View::text(text))
}
