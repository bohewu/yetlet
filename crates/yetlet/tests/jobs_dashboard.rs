#![cfg(all(
    feature = "jobs-dashboard",
    any(feature = "jobs-sqlite", feature = "jobs-postgres"),
    not(target_arch = "wasm32")
))]

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, header},
};
use serde_json::{Value, json};
use tower::ServiceExt;
use yetlet::jobs::{
    Job, JobStore, Outcome,
    dashboard::{Grant, router},
};

fn seed<S: JobStore>(mut a: S, mut b: S)
where
    S::Error: std::fmt::Debug,
{
    let job = |id, kind, due| Job::new(id, kind, due, &"private-payload").unwrap();
    for (id, due) in [("z", 3), ("a", 2), ("A", 1), ("0", 0)] {
        assert!(a.submit(&job(id, "alpha", due)).unwrap());
    }
    for outcome in [Outcome::Succeeded, Outcome::Failed] {
        let claim = a.claim(3, 10).unwrap().unwrap();
        assert!(a.finish(&claim, 4, outcome).unwrap());
    }
    assert!(a.claim(3, 10).unwrap().is_some());
    for id in ["A", "other"] {
        assert!(b.submit(&job(id, "beta", 0)).unwrap());
    }
}

async fn request(grant: Option<&Grant>, method: &str, uri: &str, expected: u16) -> String {
    let app = Router::new().nest("/jobs", router());
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-tenant", "beta")
        .body(Body::empty())
        .unwrap();
    // Only host middleware can insert the trusted extension.
    if let Some(grant) = grant {
        req.extensions_mut().insert(grant.clone());
    }
    let response = app.oneshot(req).await.unwrap();
    assert_eq!(response.status(), expected, "{method} {uri}");
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    if expected == 200 && !uri.starts_with("/jobs/api") {
        assert_eq!(
            response.headers()[header::CONTENT_SECURITY_POLICY],
            yetlet::web::DEFAULT_CSP
        );
    }
    let bytes = to_bytes(response.into_body(), 65_536).await.unwrap();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    for secret in [
        "private-payload",
        "private-store",
        "result",
        "trace",
        "payload",
    ] {
        assert!(!body.contains(secret));
    }
    body
}

async fn get(grant: &Grant, uri: &str) -> Value {
    serde_json::from_str(&request(Some(grant), "GET", uri, 200).await).unwrap()
}

async fn contract(a: Grant, b: Grant, missing: Grant, incompatible: Grant) {
    for path in [
        "/jobs",
        "/jobs/api/jobs",
        "/jobs/api/counts",
        "/jobs/api/jobs/A",
        "/jobs?id=A&status=failed",
        "/jobs/api/jobs?id=A&status=failed",
    ] {
        request(None, "GET", path, 403).await;
        request(Some(&a), "POST", path, 405).await;
        request(Some(&missing), "GET", path, 503).await;
    }
    request(None, "GET", "/jobs/dashboard.js", 403).await;
    request(Some(&a), "POST", "/jobs/dashboard.js", 405).await;
    let script = request(Some(&a), "GET", "/jobs/dashboard.js", 200).await;
    assert!(script.contains("fetch(location.href"));
    request(Some(&incompatible), "GET", "/jobs/api/counts", 503).await;
    for suffix in [
        "limit=0",
        "limit=101",
        "after=",
        "after=a%2Fb",
        "schema=beta",
        "limit=1&limit=2",
        "id=a%2Fb",
        "id=A&id=a",
        "status=",
        "status=Failed",
        "status=failed&status=pending",
        "lang=en",
    ] {
        request(Some(&a), "GET", &format!("/jobs/api/jobs?{suffix}"), 400).await;
    }
    request(Some(&a), "GET", "/jobs?lang=unknown", 400).await;
    request(Some(&a), "GET", "/jobs?id=%20", 400).await;
    request(Some(&a), "GET", "/jobs?status=unknown", 400).await;
    request(Some(&a), "GET", "/jobs/api/jobs/other", 404).await;
    request(Some(&a), "GET", "/jobs/api/jobs/a%2Fother", 400).await;
    assert_eq!(
        get(&a, "/jobs/api/counts?tenant=beta").await,
        json!({"pending":1, "claimed":1, "succeeded":1, "failed":1})
    );
    assert_eq!(
        get(&b, "/jobs/api/counts").await,
        json!({"pending":2, "claimed":0, "succeeded":0, "failed":0})
    );
    assert_eq!(
        get(&b, "/jobs/api/jobs/A").await,
        json!({"id":"A","kind":"beta","state":"pending"})
    );
    assert_eq!(
        get(&a, "/jobs/api/jobs/A?tenant=beta").await,
        json!({"id":"A","kind":"alpha","state":"failed"})
    );
    let first = get(&a, "/jobs/api/jobs?limit=2").await;
    assert_eq!(
        first,
        json!({"jobs":[
        {"id":"0","kind":"alpha","state":"succeeded"},
        {"id":"A","kind":"alpha","state":"failed"}
    ], "next_after":"A"})
    );
    assert_eq!(
        get(&a, "/jobs/api/jobs?after=A&limit=2").await,
        json!({"jobs":[
            {"id":"a","kind":"alpha","state":"claimed"},
            {"id":"z","kind":"alpha","state":"pending"}
        ],"next_after":null})
    );
    assert_eq!(
        get(&a, "/jobs/api/jobs?after=z&limit=100").await,
        json!({"jobs":[], "next_after":null})
    );
    assert_eq!(get(&b, "/jobs/api/jobs?limit=1").await["next_after"], "A");
    assert_eq!(
        get(&b, "/jobs/api/jobs").await["jobs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    for (id, status) in [
        ("0", "succeeded"),
        ("A", "failed"),
        ("a", "claimed"),
        ("z", "pending"),
    ] {
        let job = json!({"id":id,"kind":"alpha","state":status});
        for query in [
            format!("status={status}&limit=1"),
            format!("id={id}"),
            format!("status={status}&id={id}"),
        ] {
            assert_eq!(
                get(&a, &format!("/jobs/api/jobs?{query}")).await,
                json!({"jobs":[job],"next_after":null})
            );
        }
    }
    for (grant, query) in [
        (&a, "id=A&status=pending"),
        (&a, "id=A&after=A"),
        (&a, "id=A&after=a"),
        (&a, "id=other"),
        (&b, "id=othe"),
        (&b, "id=OTHER"),
        (&a, "status=waiting"),
        (&a, "status=exhausted"),
    ] {
        assert_eq!(
            get(grant, &format!("/jobs/api/jobs?{query}")).await,
            json!({"jobs":[],"next_after":null})
        );
    }
    assert_eq!(
        get(&b, "/jobs/api/jobs?id=&status=pending&limit=1").await,
        json!({"jobs":[{"id":"A","kind":"beta","state":"pending"}],"next_after":"A"})
    );
    assert_eq!(
        get(&b, "/jobs/api/jobs?after=A&status=pending&limit=1").await,
        json!({"jobs":[{"id":"other","kind":"beta","state":"pending"}],"next_after":null})
    );

    let html = request(Some(&a), "GET", "/jobs?limit=2", 200).await;
    assert!(
        html.contains(r#"<table role="table">"#)
            && html.contains(">Pending</a></dt><dd>1</dd>")
            && html.contains("alpha")
    );
    assert!(!html.contains("beta"));
    assert!(html.contains(r#"<script src="/jobs/dashboard.js" defer></script>"#));
    assert!(html.contains(r#"<option value="0">Off</option>"#));
    assert!(html.contains(r#"href="?after=A&amp;limit=2""#));
    let last = request(Some(&a), "GET", "/jobs?after=A&limit=2", 200).await;
    assert!(last.contains(">Job ID</span>z</td>") && !last.contains("Next page"));
    let empty = request(Some(&a), "GET", "/jobs?after=z", 200).await;
    assert!(empty.contains("No jobs on this page."));
    let filtered = request(Some(&a), "GET", "/jobs?status=failed&id=A", 200).await;
    assert!(filtered.contains(">Job ID</span>A</td>"));
    assert!(filtered.contains(">Pending</a></dt><dd>1</dd>"));
    assert!(filtered.contains(r#"placeholder="e.g. batch-42""#));
    let hidden = request(Some(&a), "GET", "/jobs?id=other", 200).await;
    assert!(!hidden.contains("<table") && !hidden.contains("beta"));
}

#[cfg(feature = "jobs-sqlite")]
#[tokio::test]
async fn sqlite_scoped_dashboard() {
    use yetlet::jobs::sqlite::SqliteStore;
    let dir = tempfile::tempdir().unwrap();
    let [a, b, missing, invalid] =
        ["alpha", "beta", "private-store", "invalid"].map(|s| dir.path().join(s));
    seed(
        SqliteStore::open(&a).unwrap(),
        SqliteStore::open(&b).unwrap(),
    );
    // The dashboard projection must work without decoding a corrupt payload.
    rusqlite::Connection::open(&a)
        .unwrap()
        .execute("UPDATE jobs SET payload=X'FF' WHERE id='A'", [])
        .unwrap();
    std::fs::write(&invalid, []).unwrap();
    contract(
        Grant::sqlite(a),
        Grant::sqlite(b),
        Grant::sqlite(&missing),
        Grant::sqlite(&invalid),
    )
    .await;
    assert!(!missing.exists());
    assert_eq!(std::fs::metadata(invalid).unwrap().len(), 0);
}

#[cfg(feature = "jobs-postgres")]
#[test]
#[ignore = "requires a fresh disposable loopback PostgreSQL database named yetlet_jobs_test"]
fn postgres_scoped_dashboard() {
    use postgres::{Client, Config, NoTls, config::Host};
    use secrecy::{ExposeSecret, SecretString};
    use yetlet::jobs::postgres::PostgresStore;
    let file = std::env::var_os("YETLET_TEST_POSTGRES_DSN_FILE").unwrap();
    let secret = SecretString::from(std::fs::read_to_string(file).unwrap());
    let dsn = secret.expose_secret().trim();
    let config = dsn
        .parse::<Config>()
        .unwrap_or_else(|_| panic!("invalid test connection"));
    assert!(matches!(config.get_hosts(), [Host::Tcp(host)] if host == "127.0.0.1"));
    assert!(config.get_hostaddrs().is_empty());
    assert!(config.get_dbname() == Some("yetlet_jobs_test"));

    let open = |schema| PostgresStore::open(dsn, schema, NoTls).unwrap();
    seed(open("alpha"), open("beta"));
    let mut app =
        Client::connect(dsn, NoTls).unwrap_or_else(|_| panic!("test database connection failed"));
    app.batch_execute(
        "CREATE SCHEMA invalid;
        UPDATE alpha.jobs SET payload=decode('ff','hex') WHERE id='A'",
    )
    .unwrap();
    let grant = |schema| Grant::postgres(dsn, schema, NoTls);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(contract(
        grant("alpha"),
        grant("beta"),
        grant("private_store"),
        grant("invalid"),
    ));
    assert!(
        app.query_opt(
            "SELECT FROM pg_namespace WHERE nspname='private_store'",
            &[]
        )
        .unwrap()
        .is_none()
    );
}
