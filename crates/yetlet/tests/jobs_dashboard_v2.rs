#![cfg(all(
    feature = "jobs-dashboard",
    feature = "jobs-retry",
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
    Job,
    dashboard::{Grant, router},
    retry::{Decision, Policy, RetryStore},
};

fn seed<S: RetryStore>(mut a: S, mut b: S)
where
    S::Error: std::fmt::Debug,
{
    let submit = |store: &mut S, id, kind, cap| {
        let job = Job::new(id, kind, 0, &"private-payload").unwrap();
        assert!(
            store
                .submit(&job, &Policy::new(kind, cap, 100).unwrap())
                .unwrap()
        );
    };
    // A retryable failure on the second and final claim.
    submit(&mut a, "A", "alpha", 2);
    for now in [0, 100] {
        let claim = a.claim(|| now, 10).unwrap().unwrap();
        assert!(a.settle(&claim, || now, Decision::Retryable).unwrap());
    }
    for (id, cap, decision) in [
        ("B", 3, Decision::Retryable),
        ("C", 1, Decision::Failed),
        ("D", 2, Decision::Failed),
        ("E", 1, Decision::Succeeded),
    ] {
        submit(&mut a, id, "alpha", cap);
        let claim = a.claim(|| 101, 10).unwrap().unwrap();
        assert!(a.settle(&claim, || 102, decision).unwrap());
    }
    submit(&mut a, "F", "alpha", 1);
    assert!(a.claim(|| 103, 10).unwrap().is_some());
    submit(&mut a, "G", "alpha", 2);
    submit(&mut b, "A", "beta", 4);
    submit(&mut b, "other", "beta", 4);
}

async fn request(grant: Option<&Grant>, method: &str, path: &str, status: u16) -> String {
    let app = Router::new().nest("/ops/jobs", router());
    let mut request = Request::builder()
        .uri(format!("/ops/jobs{path}"))
        .method(method)
        .header("x-tenant", "beta")
        .body(Body::empty())
        .unwrap();
    if let Some(grant) = grant {
        request.extensions_mut().insert(grant.clone());
    }
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), status, "{method} {path}");
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    if status == 200 && !path.starts_with("/api") {
        assert_eq!(
            response.headers()[header::CONTENT_SECURITY_POLICY],
            yetlet::web::DEFAULT_CSP
        );
        if path == "/dashboard.css" || path == "/dashboard.js" {
            let expected = if path == "/dashboard.css" {
                "text/css"
            } else {
                "text/javascript"
            };
            assert!(
                response.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with(expected)
            );
        }
    }
    let bytes = to_bytes(response.into_body(), 65_536).await.unwrap();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    for secret in [
        "private-payload",
        "0123456789abcdef0123456789abcdef",
        "identity",
        "expiry",
        "payload",
        "token",
    ] {
        assert!(!body.contains(secret));
    }
    body
}

async fn get(grant: &Grant, path: &str) -> Value {
    serde_json::from_str(&request(Some(grant), "GET", path, 200).await).unwrap()
}

async fn contract(a: Grant, b: Grant, missing: Grant, v1_on_v2: Grant, v2_on_v1: Grant) {
    for path in [
        "",
        "/api/jobs",
        "/api/counts",
        "/api/jobs/A",
        "/dashboard.css",
        "?status=exhausted&id=A",
        "/api/jobs?status=waiting&id=B",
    ] {
        request(None, "GET", path, 403).await;
        request(Some(&a), "POST", path, 405).await;
    }
    request(None, "GET", "/dashboard.js", 403).await;
    request(Some(&a), "GET", "/dashboard.js", 200).await;
    for invalid in [&missing, &v1_on_v2, &v2_on_v1] {
        request(Some(invalid), "GET", "/api/counts", 503).await;
    }
    request(Some(&a), "GET", "/api/jobs?limit=101", 400).await;
    request(Some(&a), "GET", "/api/jobs?tenant=beta", 400).await;
    request(Some(&a), "GET", "/api/jobs/other", 404).await;
    assert_eq!(
        get(&a, "/api/counts?tenant=beta").await,
        json!({"pending":1,"claimed":1,"succeeded":1,"failed":3,"waiting":1,"exhausted":2})
    );
    assert_eq!(
        get(&b, "/api/counts").await,
        json!({"pending":2,"claimed":0,"succeeded":0,"failed":0,"waiting":0,"exhausted":0})
    );
    assert_eq!(
        get(&b, "/api/jobs/A").await,
        json!({"id":"A","kind":"beta","state":"pending","retry":{"attempts":0,"max_attempts":4,"next_retry_at_ms":null,"exhausted":false}})
    );

    let expected = [
        ("A", "failed", 2, 2, None, true),
        ("B", "waiting", 1, 3, Some(202), false),
        // A permanent failure can also spend the budget.
        ("C", "failed", 1, 1, None, true),
        ("D", "failed", 1, 2, None, false),
        ("E", "succeeded", 1, 1, None, false),
        ("F", "claimed", 1, 1, None, false),
        ("G", "pending", 0, 2, None, false),
    ].map(|(id,state,attempts,cap,next,spent)| json!({
        "id":id, "kind":"alpha", "state":state,
        "retry":{"attempts":attempts,"max_attempts":cap,"next_retry_at_ms":next,"exhausted":spent}
    }));
    for job in &expected {
        let path = format!("/api/jobs/{}?tenant=beta", job["id"].as_str().unwrap());
        assert_eq!(&get(&a, &path).await, job);
    }
    assert_eq!(
        get(&a, "/api/jobs?limit=4").await,
        json!({"jobs":expected[..4],"next_after":"D"})
    );
    assert_eq!(
        get(&a, "/api/jobs?limit=4&after=D").await,
        json!({"jobs":expected[4..],"next_after":null})
    );
    assert_eq!(
        get(&a, "/api/jobs?status=failed&limit=2").await,
        json!({"jobs":[expected[0],expected[2]],"next_after":"C"})
    );
    assert_eq!(
        get(&a, "/api/jobs?status=failed&after=C&limit=2").await,
        json!({"jobs":[expected[3]],"next_after":null})
    );
    assert_eq!(
        get(&a, "/api/jobs?status=exhausted&limit=1").await,
        json!({"jobs":[expected[0]],"next_after":"A"})
    );
    assert_eq!(
        get(&a, "/api/jobs?status=exhausted&after=A&limit=1").await,
        json!({"jobs":[expected[2]],"next_after":null})
    );
    assert_eq!(
        get(&a, "/api/jobs?status=waiting&limit=1").await,
        json!({"jobs":[expected[1]],"next_after":null})
    );
    assert_eq!(
        get(&a, "/api/jobs?status=exhausted&id=C&after=B").await,
        json!({"jobs":[expected[2]],"next_after":null})
    );
    for (grant, query) in [
        (&a, "id=D&status=exhausted"),
        (&a, "id=B&status=failed"),
        (&a, "id=other"),
        (&b, "id=A&status=exhausted"),
    ] {
        assert_eq!(
            get(grant, &format!("/api/jobs?{query}")).await,
            json!({"jobs":[],"next_after":null})
        );
    }
    let filtered = request(Some(&a), "GET", "?status=exhausted&limit=1&lang=zh-TW", 200).await;
    assert!(filtered.contains(r#"lang="zh-TW""#) && filtered.contains("重試已耗盡"));
    assert!(filtered.contains(r#"placeholder="例如 batch-42""#));
    assert!(filtered.contains("自動刷新"));
    assert!(filtered.contains(r#"<option value="60">60 秒</option>"#));
    assert!(filtered.contains(r#"<script src="/ops/jobs/dashboard.js" defer></script>"#));
    assert!(
        filtered.contains(r#"href="?after=A&amp;limit=1&amp;status=exhausted&amp;lang=zh-TW""#)
    );
    let next = request(
        Some(&a),
        "GET",
        "?after=A&limit=1&status=exhausted&lang=zh-TW",
        200,
    )
    .await;
    assert!(next.contains(">工作 ID</span>C</td>"));
    assert!(next.contains(r#"href="?limit=1&amp;status=exhausted&amp;lang=zh-TW""#));
    let html = request(Some(&a), "GET", "?limit=7", 200).await;
    for phrase in [
        r#"href="/ops/jobs/dashboard.css""#,
        "Attempts",
        "Next retry",
        "Exhausted",
        "2 / 2",
        "alpha",
    ] {
        assert!(html.contains(phrase), "{phrase}");
    }
    assert!(!html.contains("beta"));
    assert!(
        !request(Some(&a), "GET", "/dashboard.css", 200)
            .await
            .is_empty()
    );
}

#[cfg(feature = "jobs-sqlite")]
#[tokio::test]
async fn sqlite_retry_dashboard() {
    use yetlet::jobs::{retry::SqliteStore, sqlite};
    let dir = tempfile::tempdir().unwrap();
    let [a, b, missing, v1] = ["alpha", "beta", "missing", "v1"].map(|s| dir.path().join(s));
    seed(
        SqliteStore::open(&a).unwrap(),
        SqliteStore::open(&b).unwrap(),
    );
    sqlite::SqliteStore::open(&v1).unwrap();
    let db = rusqlite::Connection::open(&a).unwrap();
    db.execute(
        "UPDATE jobs SET payload=X'FF',identity='0123456789abcdef0123456789abcdef' WHERE id='A'",
        [],
    )
    .unwrap();
    let original = std::fs::read(&a).unwrap();
    contract(
        Grant::sqlite_retry(&a),
        Grant::sqlite_retry(&b),
        Grant::sqlite_retry(&missing),
        Grant::sqlite(&a),
        Grant::sqlite_retry(&v1),
    )
    .await;
    assert!(!missing.exists());
    assert_eq!(original, std::fs::read(&a).unwrap());

    // Retain the v2 marker but violate the exact layout.
    db.execute("DROP INDEX jobs_ready", []).unwrap();
    let invalid = std::fs::read(&a).unwrap();
    request(Some(&Grant::sqlite_retry(&a)), "GET", "/api/jobs/A", 503).await;
    assert_eq!(invalid, std::fs::read(&a).unwrap());
}

#[cfg(feature = "jobs-postgres")]
#[test]
#[ignore = "requires a fresh disposable loopback PostgreSQL database named yetlet_jobs_test"]
fn postgres_retry_dashboard() {
    use postgres::{Client, Config, NoTls, config::Host};
    use secrecy::{ExposeSecret, SecretString};
    use yetlet::jobs::{postgres as v1, retry::PostgresStore};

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
    seed(open("retry_alpha"), open("retry_beta"));
    v1::PostgresStore::open(dsn, "retry_v1", NoTls).unwrap();
    let mut app =
        Client::connect(dsn, NoTls).unwrap_or_else(|_| panic!("test database connection failed"));
    app.batch_execute("UPDATE retry_alpha.jobs SET payload=decode('ff','hex'),identity='0123456789abcdef0123456789abcdef' WHERE id='A'").unwrap();
    let grant = |schema| Grant::postgres_retry(dsn, schema, NoTls);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(contract(
        grant("retry_alpha"),
        grant("retry_beta"),
        grant("retry_missing"),
        Grant::postgres(dsn, "retry_alpha", NoTls),
        grant("retry_v1"),
    ));
    assert!(
        app.query_opt(
            "SELECT FROM pg_namespace WHERE nspname='retry_missing'",
            &[]
        )
        .unwrap()
        .is_none()
    );
    app.batch_execute("COMMENT ON TABLE retry_alpha.jobs IS NULL")
        .unwrap();
    runtime.block_on(request(
        Some(&grant("retry_alpha")),
        "GET",
        "/api/jobs/A",
        503,
    ));
}
