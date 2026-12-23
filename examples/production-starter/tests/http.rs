use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use secrecy::SecretString;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracing::instrument::WithSubscriber;
use yetlet_production_starter::{
    observability::Metrics,
    store::{IssueStatus, Store},
    web::app,
};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[cfg(unix)]
#[test]
fn starter_selects_one_stdout_format_and_shuts_down_on_term() {
    use std::{
        fs,
        net::TcpListener,
        process::Command,
        time::{Duration, Instant},
    };

    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("stdout");
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut app = Command::new(env!("CARGO_BIN_EXE_yetlet-production-starter"))
        .env_clear()
        .env("APP_SERVER__PORT", port.to_string())
        .env("APP_SERVICE__API_TOKEN", TOKEN)
        .env(
            "APP_DATABASE__PATH",
            directory.path().join("issues.sqlite3"),
        )
        .stdout(fs::File::create(&output).unwrap())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut signalled = false;
    loop {
        if let Ok(Some(status)) = app.try_wait() {
            assert!(status.success() && signalled);
            break;
        }
        if Instant::now() >= deadline {
            let _ = app.kill();
            app.wait().unwrap();
            panic!("starter did not start and shut down within the deadline");
        }
        if !signalled && fs::read_to_string(&output).is_ok_and(|s| s.contains("\"started\"")) {
            signalled = Command::new("kill")
                .args(["-TERM", &app.id().to_string()])
                .status()
                .is_ok_and(|status| status.success());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let stdout = fs::read_to_string(output).unwrap();
    assert!(stdout.ends_with('\n'));
    assert!(!stdout.contains(TOKEN));
    let events: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    if cfg!(feature = "sdk-logging") {
        assert!(!stdout.contains("127.0.0.1"));
        let run = events[0]["run"].as_str().unwrap();
        assert!(
            run.strip_prefix(&format!("{}-", app.id()))
                .is_some_and(|stamp| stamp.parse::<u128>().is_ok())
        );
        assert!(
            events
                .iter()
                .all(|e| e["application"] == env!("CARGO_PKG_NAME")
                    && e["instance"] == "local"
                    && e["run"] == run
                    && e["severity"] == "INFO"
                    && e["version"] == 1)
        );
        // Admission is best effort, including adjacent events during shutdown.
        assert!(
            events
                .iter()
                .any(|e| e["event"] == "shutdown_requested" || e["event"] == "stopped")
        );
    } else {
        assert!(events.iter().all(|e| e.get("application").is_none()));
        assert_eq!(events[0]["fields"]["event"], "started");
        assert_eq!(events.last().unwrap()["fields"]["event"], "stopped");
    }
}

fn fixture() -> (tempfile::TempDir, Store, Arc<AtomicBool>, Router) {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path().join("issues.sqlite3")).unwrap();
    let readiness = Arc::new(AtomicBool::new(true));
    let router = app(store.clone(), SecretString::from(TOKEN), readiness.clone()).unwrap();
    (directory, store, readiness, router)
}

#[cfg(feature = "intake-configuration")]
fn intake_command(path: &std::path::Path, args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_yetlet-production-starter"));
    command
        .env_clear()
        .env("APP_ENVIRONMENT", "Production")
        .env("APP_DATABASE__PATH", path)
        .env("APP_SERVICE__API_TOKEN", TOKEN)
        .arg("intake")
        .args(args);
    command
}

#[cfg(feature = "intake-configuration")]
fn intake_json(path: &std::path::Path, args: &[&str]) -> Value {
    let output = intake_command(path, args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains(TOKEN));
    serde_json::from_str(&stdout).unwrap()
}

#[tokio::test]
#[cfg(feature = "intake-configuration")]
async fn operator_intake_configuration_controls_the_existing_issue_api_and_audits_commits() {
    let (directory, store, _, router) = fixture();
    let path = directory.path().join("issues.sqlite3");
    let original = intake_json(&path, &["show"]);
    let base = original["revision"].as_str().unwrap();
    let (scope, generation) = base.split_once(':').unwrap();
    assert_eq!(scope.len(), 32);
    assert!(
        scope
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    assert_eq!(generation, "1");
    assert_eq!(
        original["policy"],
        serde_json::json!({"accepting": true, "max_active": null})
    );
    let preview = intake_json(&path, &["preview", "paused", "2"]);
    assert_eq!(preview, intake_json(&path, &["preview", "paused", "2"]));
    assert_eq!(preview["base_revision"], base);
    assert_eq!(preview["changes"].as_array().unwrap().len(), 2);
    assert_eq!(intake_json(&path, &["show"]), original);
    assert_eq!(intake_json(&path, &["audit"]), serde_json::json!([]));
    // Legacy command grammar uses a colon and canonical decimal generation.
    let malformed = format!("{scope}:01");
    let invalid = intake_command(&path, &["apply", &malformed, "paused", "2"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid intake revision"));
    let bad = intake_command(&path, &["preview", "open", "PRIVATE_INPUT_MARKER"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(!String::from_utf8_lossy(&bad.stderr).contains("PRIVATE_INPUT_MARKER"));
    let missing = directory.path().join("missing.sqlite3");
    assert!(
        !intake_command(&missing, &["preview", "paused", "2"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!missing.exists());

    let applied = intake_json(&path, &["apply", base, "paused", "2"]);
    assert_eq!(applied["status"], "committed");
    let paused = applied["snapshot"]["revision"].as_str().unwrap();
    assert_eq!(paused, format!("{scope}:2"));
    let proposal = serde_json::json!({"title":"New issue", "body":"Details"});
    assert_eq!(
        api(&router, "POST", "/api/issues", proposal.clone())
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (status, headers, page) = call(&router, "GET", "/", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    let cookie = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let csrf = hidden(&page, "csrf");
    let (status, _, page) = call(
        &router,
        "POST",
        "/issues",
        &[
            ("cookie", cookie),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        format!("csrf={csrf}&title=Paused+form&body=Details"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(page.contains("New issue intake is paused"));
    assert!(store.list().await.unwrap().is_empty());
    assert!(
        !intake_command(&path, &["apply", base, "open", "unlimited"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(
        intake_json(&path, &["apply", paused, "paused", "2"])["status"],
        "unchanged"
    );
    let history = intake_json(&path, &["audit"]);
    let event = &history[0];
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(event["actor"], "local_operator");
    assert_eq!(event["action"], "change_intake_policy");
    assert_eq!(event["target"], "issue_intake");
    assert_eq!(event["outcome"], "committed");
    assert_eq!(event["correlation"], paused);
    assert_eq!(event["before"], original["policy"]);
    assert_eq!(event["after"], preview["proposed"]);
    let connection = rusqlite::Connection::open(&path).unwrap();
    let stored: (String, String, String, String, String, i64) = connection.query_row(
        "SELECT actor, action, target, outcome, correlation, occurred_at FROM intake_audit WHERE revision=2", [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
    ).unwrap();
    assert_eq!(event["actor"], stored.0);
    assert_eq!(event["action"], stored.1);
    assert_eq!(event["target"], stored.2);
    assert_eq!(event["outcome"], stored.3);
    assert_eq!(event["correlation"], stored.4);
    assert_eq!(event["occurred_at"], stored.5);
    drop(connection);

    let resumed = intake_json(&path, &["apply", paused, "open", "1"]);
    let current = resumed["snapshot"]["revision"].as_str().unwrap();
    assert_eq!(
        api(&router, "POST", "/api/issues", proposal.clone())
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        api(&router, "POST", "/api/issues", proposal.clone())
            .await
            .0,
        StatusCode::CONFLICT
    );
    let issue = store.list().await.unwrap().remove(0);
    store
        .set_status(
            issue.id,
            yetlet_production_starter::store::IssueStatus::Closed,
            issue.version,
        )
        .await
        .unwrap();
    assert_eq!(
        api(&router, "POST", "/api/issues", proposal).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        api(&router, "POST", "/api/intake", serde_json::json!({}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(intake_json(&path, &["show"])["revision"], current);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened
            .create("Blocked by retained policy".into(), "".into())
            .await,
        Err(yetlet_production_starter::store::StoreError::IntakeLimit)
    );
    assert_eq!(intake_json(&path, &["audit"]).as_array().unwrap().len(), 2);
}

#[cfg(feature = "intake-configuration")]
#[test]
fn intake_can_read_legacy_structured_history_and_append_the_next_event() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("legacy-intake.sqlite3");
    Store::open(&path).unwrap();
    let mut connection = rusqlite::Connection::open(&path).unwrap();
    let tx = connection.transaction().unwrap();
    let scope: String = tx
        .query_row(
            "SELECT scope FROM intake_policy WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let legacy_revision = format!("{scope}:2");
    tx.execute(
        "UPDATE intake_policy SET revision=2, accepting=0, max_active=5 WHERE singleton=1",
        [],
    )
    .unwrap();
    tx.execute("INSERT INTO intake_audit(revision,actor,action,target,outcome,correlation,before_accepting,before_max_active,after_accepting,after_max_active,occurred_at) VALUES (2,'local_operator','change_intake_policy','issue_intake','committed',?1,1,NULL,0,5,1234567890)", [&legacy_revision]).unwrap();
    tx.commit().unwrap();
    drop(connection);

    let legacy = serde_json::json!({"actor":"local_operator","action":"change_intake_policy","target":"issue_intake","outcome":"committed","correlation":legacy_revision,"before":{"accepting":true,"max_active":null},"after":{"accepting":false,"max_active":5},"occurred_at":1234567890});
    assert_eq!(
        intake_json(&path, &["audit"]),
        serde_json::json!([legacy.clone()])
    );
    let applied = intake_json(&path, &["apply", &legacy_revision, "open", "unlimited"]);
    assert_eq!(applied["snapshot"]["revision"], format!("{scope}:3"));
    let history = intake_json(&path, &["audit"]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["correlation"], format!("{scope}:3"));
    assert_eq!(history[1], legacy);
}

#[tokio::test]
#[cfg(feature = "intake-configuration")]
async fn operator_intake_apply_is_scoped_serialized_and_rolls_back_when_audit_cannot_append() {
    let (directory, _store, _, _) = fixture();
    let path = directory.path().join("issues.sqlite3");
    let other = directory.path().join("other.sqlite3");
    Store::open(&other).unwrap();
    let original = intake_json(&path, &["show"]);
    let base = original["revision"].as_str().unwrap();
    assert_ne!(intake_json(&other, &["show"])["revision"], base);
    assert!(
        !intake_command(&other, &["apply", base, "paused", "2"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch("CREATE TRIGGER reject_intake_audit BEFORE INSERT ON intake_audit BEGIN SELECT RAISE(ABORT, 'test rejection'); END;").unwrap();
    assert!(
        !intake_command(&path, &["apply", base, "paused", "2"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(intake_json(&path, &["show"]), original);
    assert_eq!(intake_json(&path, &["audit"]), serde_json::json!([]));
    connection
        .execute_batch("DROP TRIGGER reject_intake_audit")
        .unwrap();
    drop(connection);

    use std::process::Stdio;
    let one = intake_command(&path, &["apply", base, "paused", "2"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let two = intake_command(&path, &["apply", base, "open", "3"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let results = [
        one.wait_with_output().unwrap(),
        two.wait_with_output().unwrap(),
    ];
    assert_eq!(
        results
            .iter()
            .filter(|output| output.status.success())
            .count(),
        1
    );
    let failure = results
        .iter()
        .find(|output| !output.status.success())
        .unwrap();
    assert!(String::from_utf8_lossy(&failure.stderr).contains("stale"));
    let history = intake_json(&path, &["audit"]);
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["after"], intake_json(&path, &["show"])["policy"]);
    let current = intake_json(&path, &["show"]);
    let restored = intake_json(
        &path,
        &[
            "apply",
            current["revision"].as_str().unwrap(),
            "open",
            "unlimited",
        ],
    );
    assert_eq!(restored["snapshot"]["policy"], original["policy"]);
    assert_ne!(restored["snapshot"]["revision"], base);
    assert!(
        !intake_command(&path, &["apply", base, "paused", "2"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute("UPDATE intake_policy SET revision=?1", [i64::MAX])
        .unwrap();
    let exhausted = intake_json(&path, &["show"]);
    let failed = intake_command(
        &path,
        &[
            "apply",
            exhausted["revision"].as_str().unwrap(),
            "paused",
            "2",
        ],
    )
    .output()
    .unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("exhausted"));
    assert_eq!(intake_json(&path, &["show"]), exhausted);
    assert_eq!(intake_json(&path, &["audit"]).as_array().unwrap().len(), 2);
    connection
        .execute(
            "UPDATE intake_audit SET correlation='PRIVATE_AUDIT_MARKER' WHERE revision=(SELECT max(revision) FROM intake_audit)",
            [],
        )
        .unwrap();
    let damaged = intake_command(&path, &["audit"]).output().unwrap();
    assert!(!damaged.status.success());
    assert!(!String::from_utf8_lossy(&damaged.stdout).contains("PRIVATE_AUDIT_MARKER"));
    assert!(!String::from_utf8_lossy(&damaged.stderr).contains("PRIVATE_AUDIT_MARKER"));
}

async fn call(
    router: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: impl Into<Body>,
) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = router
        .clone()
        .oneshot(request.body(body.into()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = String::from_utf8(
        to_bytes(response.into_body(), 256 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    (status, headers, body)
}

fn hidden(body: &str, name: &str) -> String {
    body.split(&format!("name=\"{name}\" value=\""))
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned()
}
fn encode(value: &str) -> String {
    value.bytes().map(|byte| format!("%{byte:02X}")).collect()
}
fn bearer() -> String {
    format!("Bearer {TOKEN}")
}
async fn api(
    router: &Router,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, HeaderMap, String) {
    call(
        router,
        method,
        path,
        &[
            ("authorization", &bearer()),
            ("content-type", "application/json"),
        ],
        body.to_string(),
    )
    .await
}

#[tokio::test]
async fn native_forms_require_csrf_and_complete_create_status_prg() {
    let (_directory, store, _ready, router) = fixture();
    let (status, headers, page) = call(&router, "GET", "/", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("<html lang=\"en\">"));
    assert!(page.contains("No issues yet."));
    let cookie = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert!(headers["set-cookie"].to_str().unwrap().contains("HttpOnly"));
    assert!(!headers["set-cookie"].to_str().unwrap().contains("Secure"));
    let csrf = hidden(&page, "csrf");
    let form_headers = [
        ("cookie", cookie),
        ("content-type", "application/x-www-form-urlencoded"),
    ];
    let (status, _, _) = call(
        &router,
        "POST",
        "/issues",
        &form_headers,
        "csrf=bad&title=Unwritten&body=No",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(store.list().await.unwrap().is_empty());
    let (status, _, page) = call(
        &router,
        "POST",
        "/issues",
        &form_headers,
        format!("csrf={csrf}&title=&body=Keep+this+description"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("<html lang=\"en\">"));
    assert!(page.contains("Keep this description"));
    assert!(page.contains("role=\"alert\""));
    let (status, headers, _) = call(
        &router,
        "POST",
        "/issues",
        &form_headers,
        format!("csrf={csrf}&title=First+issue&body=Details"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = headers["location"].to_str().unwrap();
    let (status, _, page) = call(&router, "GET", location, &[("cookie", cookie)], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("<html lang=\"en\">"));
    assert!(page.contains("First issue"));
    let version = hidden(&page, "expected_version");
    let csrf = hidden(&page, "csrf");
    let status_url = format!("{location}/status");
    let (status, _, _) = call(
        &router,
        "POST",
        &status_url,
        &form_headers,
        format!("csrf=wrong&status=closed&expected_version={version}"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(store.list().await.unwrap()[0].status, IssueStatus::Open);
    let (status, _, _) = call(
        &router,
        "POST",
        &status_url,
        &form_headers,
        format!("csrf={csrf}&status=in_progress&expected_version={version}"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let issue = &store.list().await.unwrap()[0];
    assert_eq!(issue.status, IssueStatus::InProgress);
    assert_eq!(issue.version, 2);
    let (status, _, page) = call(
        &router,
        "POST",
        &status_url,
        &form_headers,
        format!("csrf={csrf}&status=closed&expected_version={version}"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(page.contains("Issue changed; reload before trying again"));
    assert!(page.contains("value=\"closed\" selected=\"selected\""));
    assert_eq!(
        store.list().await.unwrap()[0].status,
        IssueStatus::InProgress
    );
}

#[tokio::test]
async fn hostile_content_is_escaped_and_every_response_has_security_headers() {
    let (_directory, store, _ready, router) = fixture();
    let title = "<script>alert('hostile')</script> & \"title\"";
    let body = "</textarea><img src=x onerror=alert(1)>\nDescription";
    let issue = store.create(title.into(), body.into()).await.unwrap();
    for path in [
        "/".to_owned(),
        format!("/issues/{}", issue.id),
        "/missing".to_owned(),
    ] {
        let (_, headers, page) = call(&router, "GET", &path, &[], "").await;
        assert_eq!(headers["cache-control"], "no-store");
        assert_eq!(headers["x-content-type-options"], "nosniff");
        assert!(
            headers["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("default-src 'none'")
        );
        assert!(
            headers["x-yetlet-request-id"]
                .to_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 0
        );
        assert!(!page.contains("<script>"));
        assert!(!page.contains("<img src=x"));
        assert!(!page.contains(TOKEN));
        if path != "/missing" {
            assert!(page.contains("&lt;script&gt;"));
        }
    }
    let (_, headers, page) = call(&router, "GET", "/", &[], "").await;
    let cookie = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let csrf = hidden(&page, "csrf");
    let (status, _, page) = call(
        &router,
        "POST",
        "/issues",
        &[
            ("cookie", cookie),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        format!(
            "csrf={csrf}&title={}&body={}",
            encode(&"x".repeat(121)),
            encode(body)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("&lt;/textarea&gt;&lt;img"));
    assert!(page.contains(&"x".repeat(121)));
}

#[tokio::test]
async fn api_is_bearer_scoped_rejects_browser_origins_and_never_uses_ssr_sessions() {
    let (_directory, store, _ready, router) = fixture();
    for path in ["/api/issues", "/api/issues/1", "/api/missing"] {
        let (status, headers, body) = call(&router, "GET", path, &[], "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(headers.get("set-cookie").is_none());
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"],
            "Valid bearer token required"
        );
    }
    let (status, _, _) = call(
        &router,
        "GET",
        "/api/issues",
        &[("authorization", &bearer()), ("origin", "http://localhost")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = call(
        &router,
        "POST",
        "/api/issues",
        &[
            ("authorization", &bearer()),
            ("origin", "null"),
            ("content-type", "application/json"),
        ],
        "{\"title\":\"No write\"}",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(store.list().await.unwrap().is_empty());
    let (status, _, _) = call(&router, "GET", "/", &[("authorization", "invalid")], "").await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, body) = api(&router, "GET", "/api/issues", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "[]");
    assert!(headers.get("set-cookie").is_none());
}

#[tokio::test]
async fn api_create_read_update_and_stale_conflict_preserve_data() {
    let (_directory, store, _ready, router) = fixture();
    let (status, headers, body) = api(
        &router,
        "POST",
        "/api/issues",
        json!({"title":"API issue", "body":"Typed boundary"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let issue: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(issue["status"], "open");
    assert_eq!(issue["version"], 1);
    let path = headers["location"].to_str().unwrap();
    assert_eq!(
        api(&router, "GET", path, Value::Null).await.0,
        StatusCode::OK
    );
    let (status, _, body) = api(
        &router,
        "PATCH",
        path,
        json!({"status":"closed", "expected_version":1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["version"], 2);
    assert_eq!(
        api(
            &router,
            "PATCH",
            path,
            json!({"status":"open", "expected_version":1})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(store.list().await.unwrap()[0].status, IssueStatus::Closed);
    assert_eq!(
        api(
            &router,
            "PATCH",
            path,
            json!({"status":"open", "expected_version":0})
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn v2_status_view_preserves_v1_wire_and_auth_boundaries() {
    let (_directory, store, _ready, router) = fixture();
    let (_, _, body) = api(
        &router,
        "POST",
        "/api/issues",
        json!({"title":"v1 create", "body":"unchanged"}),
    )
    .await;
    let original: Value = serde_json::from_str(&body).unwrap();
    store.create("second".into(), String::new()).await.unwrap();
    let (status, headers, body) = api(
        &router,
        "PATCH",
        "/api/issues/1",
        json!({"status":"closed", "expected_version":1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    let closed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(closed["title"], original["title"]);
    assert_eq!(closed["body"], original["body"]);
    let (status, headers, body) =
        api(&router, "GET", "/api/v2/issues?status=closed", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!([closed])
    );
    assert!(headers.contains_key("content-security-policy"));
    assert!(headers.get("set-cookie").is_none());
    assert_eq!(
        serde_json::from_str::<Vec<Value>>(
            &api(&router, "GET", "/api/issues", Value::Null).await.2
        )
        .unwrap()
        .len(),
        2
    );
    for query in [
        "",
        "?status=secret-marker",
        "?status=open&extra=secret-marker",
    ] {
        let (status, _, body) = api(
            &router,
            "GET",
            &format!("/api/v2/issues{query}"),
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(!body.contains("secret-marker"));
    }
    assert_eq!(
        call(&router, "GET", "/api/v2/issues?status=open", &[], "")
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &router,
            "GET",
            "/api/v2/issues?status=open",
            &[("authorization", &bearer()), ("origin", "http://localhost")],
            ""
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        api(
            &router,
            "PATCH",
            "/api/issues/1",
            json!({"status":"open", "expected_version":1})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(store.get(1).await.unwrap().status, IssueStatus::Closed);
}

#[tokio::test]
async fn bounded_validation_extractor_and_database_errors_do_not_leak_inputs() {
    let (directory, store, _ready, router) = fixture();
    let marker = "secret-input-marker";
    for (path, input, expected) in [
        (
            "/api/issues",
            json!({"title":"\u{0000}"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/api/issues",
            json!({"title":"x".repeat(121)}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/api/issues",
            json!({"title":"ok","body":"x".repeat(4001)}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/api/issues",
            json!({"title":"ok","unexpected":marker}),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, _, body) = api(&router, "POST", path, input).await;
        assert_eq!(status, expected);
        assert!(!body.contains(marker));
        assert!(body.len() < 200);
    }
    for path in ["/api/issues/secret-input-marker", "/api/issues/-1"] {
        let (status, _, body) = api(&router, "GET", path, Value::Null).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(!body.contains(marker));
    }
    let (status, _, body) = call(
        &router,
        "POST",
        "/api/issues",
        &[
            ("authorization", &bearer()),
            ("content-type", "application/json"),
        ],
        format!("{{broken-{marker}"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!body.contains(marker));
    let (status, _, body) = api(
        &router,
        "POST",
        "/api/issues",
        json!({"title":"big", "body":"x".repeat(17*1024)}),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(body.len() < 200);
    assert!(store.list().await.unwrap().is_empty());
    std::fs::remove_file(directory.path().join("issues.sqlite3")).unwrap();
    let (status, _, body) = api(&router, "GET", "/api/issues", Value::Null).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!body.contains(directory.path().to_str().unwrap()));
    assert!(!body.contains("sqlite"));
    assert!(!body.contains(TOKEN));
}

#[tokio::test]
async fn liveness_is_independent_of_storage_and_readiness_tracks_drain_and_database() {
    let (directory, _store, readiness, router) = fixture();
    let path = directory.path().join("issues.sqlite3");
    let backup = directory.path().join("backup");
    let probe = || call(&router, "GET", "/health/ready", &[], "");
    readiness.store(false, Ordering::Release);
    let (status, _, body) = probe().await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, "not ready");
    readiness.store(true, Ordering::Release);
    let (status, _, body) = probe().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "ready");
    std::fs::rename(&path, &backup).unwrap();
    let (status, _, body) = probe().await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, "not ready");
    let (status, _, body) = call(&router, "GET", "/health/live", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "live");
    assert!(!path.exists());
    std::fs::rename(backup, path).unwrap();
    assert_eq!(probe().await.0, StatusCode::OK);
}

#[tokio::test]
async fn readiness_rechecks_app_and_store_admission_after_successful_pending_sql() {
    let (directory, store, readiness, _) = fixture();
    let metrics = Arc::new(Metrics::new().unwrap());
    let store = store.with_metrics(metrics.clone());
    let router = app(store.clone(), SecretString::from(TOKEN), readiness.clone()).unwrap();
    let db = rusqlite::Connection::open(directory.path().join("issues.sqlite3")).unwrap();
    db.execute_batch("PRAGMA journal_mode=DELETE").unwrap();
    for close_store in [false, true] {
        db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let probe = call(&router, "GET", "/health/ready", &[], "");
        tokio::pin!(probe);
        tokio::select! {
            biased;
            _ = &mut probe => panic!("readiness returned while the database was locked"),
            _ = tokio::task::yield_now() => {}
        }
        let collected = String::from_utf8(metrics.encode().unwrap()).unwrap();
        assert!(collected.contains("starter_sql_operations_active 1\n"));
        if close_store {
            store.close();
        } else {
            readiness.store(false, Ordering::Release);
        }
        // A second probe sees drain before the admitted SQL check finishes.
        assert_eq!(
            call(&router, "GET", "/health/ready", &[], "").await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            call(&router, "GET", "/health/live", &[], "").await.0,
            StatusCode::OK
        );
        db.execute_batch("COMMIT").unwrap();
        assert_eq!(probe.await.0, StatusCode::SERVICE_UNAVAILABLE);
        readiness.store(true, Ordering::Release);
    }
    let collected = String::from_utf8(metrics.encode().unwrap()).unwrap();
    assert!(collected.contains("starter_sql_operations_total{outcome=\"ok\"} 2\n"));
    store.drain().await;
}

#[tokio::test]
async fn readiness_timeout_keeps_sql_owned_and_late_success_cannot_restore_readiness() {
    use std::time::Duration;

    let (directory, store, readiness, _) = fixture();
    let metrics = Arc::new(Metrics::new().unwrap());
    let store = store.with_metrics(metrics.clone());
    let router = app(store, SecretString::from(TOKEN), readiness).unwrap();
    let probe = || call(&router, "GET", "/health/ready", &[], "");
    let collected = || String::from_utf8(metrics.encode().unwrap()).unwrap();
    assert_eq!(probe().await.0, StatusCode::OK);
    let db = rusqlite::Connection::open(directory.path().join("issues.sqlite3")).unwrap();
    db.execute_batch("PRAGMA journal_mode=DELETE; BEGIN EXCLUSIVE")
        .unwrap();
    let pending = async { tokio::join!(probe(), probe(), probe(), probe()) };
    tokio::pin!(pending);
    tokio::select! {
        biased;
        _ = &mut pending => panic!("unexpected completion while locked"),
        _ = tokio::task::yield_now() => {}
    }
    assert!(collected().contains("starter_sql_operations_active 4\n"));
    let refused = tokio::time::timeout(Duration::from_millis(500), probe())
        .await
        .unwrap();
    assert_eq!(refused.0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.2, "not ready");
    assert!(collected().contains("starter_sql_admission_total{outcome=\"saturated\"} 1\n"));
    assert_eq!(
        call(&router, "GET", "/health/live", &[], "").await.0,
        StatusCode::OK
    );
    let (a, b, c, d) = pending.await;
    for (status, _, body) in [a, b, c, d] {
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body, "not ready");
    }
    // The one-second callers have ended. The two-second SQLite waits still own all permits.
    assert!(collected().contains("starter_sql_operations_active 4\n"));
    assert_eq!(probe().await.0, StatusCode::SERVICE_UNAVAILABLE);
    db.execute_batch("COMMIT").unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !collected().contains("starter_sql_operations_active 0\n") {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let late = collected();
    assert!(late.contains("starter_sql_operations_total{outcome=\"ok\"} 5\n"));
    assert!(late.contains("starter_readiness_last_probe 0\n"));
    assert!(late.contains("starter_readiness_checks_total{outcome=\"not_ready\"} 6\n"));
    assert_eq!(probe().await.0, StatusCode::OK);
    assert!(collected().contains("starter_readiness_last_probe 1\n"));
}

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
#[tokio::test(flavor = "current_thread")]
async fn tracing_observes_generated_request_id_without_urls_headers_or_bodies() {
    let (_directory, _store, _ready, router) = fixture();
    let capture = Capture(Arc::new(Mutex::new(Vec::new())));
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(move || writer.clone())
        .finish();
    // Keep two registered dispatchers so concurrent uninstrumented callsites
    // cannot cache single-dispatcher Interest::never for this scoped capture.
    let _other_dispatcher = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let dispatcher = tracing::Dispatch::new(subscriber);
    let (status, headers, _) = call(
        &router,
        "GET",
        "/secret-path-marker?secret-query-marker",
        &[
            ("authorization", &bearer()),
            ("x-yetlet-request-id", "999999"),
            ("x-private", "secret-header-marker"),
            ("cookie", "yetlet-starter=secret-session-marker"),
            ("traceparent", "secret-trace-marker"),
        ],
        "secret-body-marker",
    )
    .with_subscriber(dispatcher.clone())
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_ne!(headers["x-yetlet-request-id"], "999999");
    let (ssr, api_result) = async {
        tokio::join!(
            call(&router, "GET", "/", &[], ""),
            api(&router, "GET", "/api/issues", json!(null))
        )
    }
    .with_subscriber(dispatcher)
    .await;
    assert_eq!(ssr.0, StatusCode::OK);
    assert_eq!(api_result.0, StatusCode::OK);
    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    let events: Vec<Value> = logs
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for response in [&ssr, &api_result] {
        let id: u64 = response.1["x-yetlet-request-id"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| event["fields"]["event"] == "sql_finished"
                    && event["span"]["request_id"] == id)
                .count(),
            1,
            "captured events: {logs}"
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| event["fields"]["event"] == "http_request"
                    && event["span"]["request_id"] == id)
                .count(),
            1
        );
    }
    assert!(logs.contains("http_request"));
    assert!(logs.contains("\"request_id\":1"));
    assert!(logs.contains("\"status\":404"));
    assert!(logs.contains("\"method\":\"GET\""));
    for marker in [
        TOKEN,
        "secret-path-marker",
        "secret-query-marker",
        "secret-header-marker",
        "secret-body-marker",
        "secret-session-marker",
        "secret-trace-marker",
        "999999",
    ] {
        assert!(!logs.contains(marker));
    }
}

// A request body that signals when the handler actually awaits its next frame.
// This makes saturation/cancellation tests independent of scheduler delays.
struct PendingBody(Option<tokio::sync::oneshot::Sender<()>>);
impl axum::body::HttpBody for PendingBody {
    type Data = axum::body::Bytes;
    type Error = std::convert::Infallible;
    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        if let Some(started) = self.0.take() {
            let _ = started.send(());
        }
        std::task::Poll::Pending
    }
}

#[tokio::test]
async fn http_admission_deadline_health_exceptions_and_recovery() {
    use std::time::Duration;
    use yetlet_production_starter::web::{Admission, app_with_admission};
    let (_directory, store, ready, _) = fixture();
    let metrics = Arc::new(Metrics::new().unwrap());
    let store = store.with_metrics(metrics);
    let router = app_with_admission(
        store.clone(),
        SecretString::from(TOKEN),
        ready,
        Admission {
            max_requests: 1,
            request_timeout: Duration::from_secs(1),
        },
    )
    .unwrap();
    let (started, received) = tokio::sync::oneshot::channel();
    let pending = Request::builder()
        .method("POST")
        .uri("/api/issues")
        .header("authorization", bearer())
        .header("content-type", "application/json")
        .body(Body::new(PendingBody(Some(started))))
        .unwrap();
    let request = tokio::spawn(router.clone().oneshot(pending));
    received.await.unwrap();
    let (status, headers, body) = api(&router, "GET", "/api/issues", json!(null)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["error"],
        "Issue storage is unavailable"
    );
    assert_eq!(headers["cache-control"], "no-store");
    assert!(headers.contains_key("content-security-policy"));
    assert!(headers.contains_key("x-yetlet-request-id"));
    assert_eq!(
        call(&router, "GET", "/", &[], "").await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        call(&router, "GET", "/health/live", &[], "").await.0,
        StatusCode::OK
    );
    assert_eq!(
        call(&router, "GET", "/health/ready", &[], "").await.0,
        StatusCode::OK
    );
    let (status, _, collected) = call(&router, "GET", "/metrics", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(collected.contains("starter_http_requests_active 1\n"));
    assert!(collected.contains("starter_http_admission_rejections_total{reason=\"capacity\"} 2"));
    assert!(collected.contains("starter_sql_admission_wait_seconds_count 1\n"));
    assert!(collected.contains("starter_http_request_duration_seconds_count{method=\"GET\"} 4\n"));
    assert_eq!(collected.matches("# HELP starter_").count(), 10);
    assert_eq!(collected.matches("# TYPE starter_").count(), 10);
    for family in [
        "http_requests_total counter",
        "http_request_duration_seconds histogram",
        "http_requests_active gauge",
        "http_admission_rejections_total counter",
        "sql_admission_total counter",
        "sql_admission_wait_seconds histogram",
        "sql_operations_active gauge",
        "sql_operations_total counter",
        "readiness_last_probe gauge",
        "readiness_checks_total counter",
    ] {
        assert!(collected.contains(&format!("# TYPE starter_{family}\n")));
    }
    let buckets: Vec<_> = collected
        .lines()
        .filter_map(|line| {
            line.strip_prefix("starter_http_request_duration_seconds_bucket{method=\"GET\",le=\"")
        })
        .map(|line| line.split_once('"').unwrap().0)
        .collect();
    assert_eq!(
        buckets,
        [
            "0.005", "0.01", "0.025", "0.05", "0.1", "0.25", "0.5", "1", "2.5", "5", "10", "60",
            "+Inf"
        ]
    );
    let response = request.await.unwrap().unwrap();
    assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(response.headers().contains_key("content-security-policy"));
    let body = to_bytes(response.into_body(), 1024).await.unwrap();
    assert!(
        std::str::from_utf8(&body)
            .unwrap()
            .contains("may still complete")
    );
    let (_, _, collected) = call(&router, "GET", "/metrics", &[], "").await;
    assert!(collected.contains("starter_http_requests_active 0\n"));
    assert!(collected.contains("starter_http_admission_rejections_total{reason=\"deadline\"} 1"));
    assert!(store.list().await.unwrap().is_empty()); // upload never dispatched SQL
    assert_eq!(
        api(&router, "GET", "/api/issues", json!(null)).await.0,
        StatusCode::OK
    );
    store.drain().await;
    assert_eq!(
        api(&router, "GET", "/api/issues", json!(null)).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        call(&router, "GET", "/health/ready", &[], "").await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        call(&router, "GET", "/health/live", &[], "").await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn declared_normal_load_four_simultaneous_operations_has_no_rejections() {
    let (_directory, store, _ready, router) = fixture();
    for _ in 0..20 {
        let calls = (0..4)
            .map(|_| {
                let router = router.clone();
                tokio::spawn(async move {
                    api(&router, "POST", "/api/issues", json!({"title":"normal"}))
                        .await
                        .0
                })
            })
            .collect::<Vec<_>>();
        for call in calls {
            assert_eq!(call.await.unwrap(), StatusCode::CREATED);
        }
    }
    assert_eq!(store.list().await.unwrap().len(), 80);
}

#[tokio::test]
async fn http_write_timeout_is_indeterminate_and_can_commit_after_response() {
    use std::time::Duration;
    use yetlet_production_starter::web::{Admission, app_with_admission};
    let (directory, store, ready, _) = fixture();
    let metrics = Arc::new(Metrics::new().unwrap());
    let store = store.with_metrics(metrics.clone());
    let connection = rusqlite::Connection::open(directory.path().join("issues.sqlite3")).unwrap();
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    let router = app_with_admission(
        store.clone(),
        SecretString::from(TOKEN),
        ready,
        Admission {
            max_requests: 32,
            request_timeout: Duration::from_millis(100),
        },
    )
    .unwrap();
    let (status, _, body) = api(
        &router,
        "POST",
        "/api/issues",
        json!({"title":"late HTTP write"}),
    )
    .await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert!(body.contains("may still complete"));
    let collected = String::from_utf8(metrics.encode().unwrap()).unwrap();
    assert!(collected.contains("starter_http_requests_active 0\n"));
    assert!(collected.contains("starter_sql_operations_active 1\n"));
    assert!(!collected.contains("starter_sql_operations_total{outcome=\"ok\"}"));
    connection.execute_batch("ROLLBACK").unwrap();
    store.drain().await;
    let collected = String::from_utf8(metrics.encode().unwrap()).unwrap();
    assert!(collected.contains("starter_sql_operations_active 0\n"));
    assert!(collected.contains("starter_sql_operations_total{outcome=\"ok\"} 1"));
    let reopened = Store::open(directory.path().join("issues.sqlite3")).unwrap();
    let issues = reopened.list().await.unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].title, "late HTTP write");
}

#[tokio::test]
async fn optional_metrics_are_isolated_bounded_and_report_storage_failure() {
    let (directory, store, ready, disabled) = fixture();
    assert_eq!(
        call(&disabled, "GET", "/metrics", &[], "").await.0,
        StatusCode::NOT_FOUND
    );
    let metrics = Arc::new(Metrics::new().unwrap());
    let separate = Metrics::new().unwrap();
    let store = store.with_metrics(metrics);
    let router = app(store, SecretString::from(TOKEN), ready).unwrap();
    assert_eq!(
        call(&router, "GET", "/health/ready", &[], "").await.0,
        StatusCode::OK
    );
    for id in 1..=20 {
        let path = format!("/private-path-{id}?user_id=private-user-marker");
        call(
            &router,
            "PRIVATE_METHOD",
            &path,
            &[
                ("authorization", &bearer()),
                ("cookie", "private-session-marker"),
                ("x-yetlet-request-id", "private-id-marker"),
            ],
            "private-body-marker",
        )
        .await;
    }
    let connection = rusqlite::Connection::open(directory.path().join("issues.sqlite3")).unwrap();
    connection.execute_batch("DROP TABLE issues").unwrap();
    assert_eq!(
        call(&router, "GET", "/health/ready", &[], "").await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (status, headers, collected) = call(&router, "GET", "/metrics", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers["content-type"],
        "text/plain; version=0.0.4; charset=utf-8"
    );
    assert_eq!(headers["cache-control"], "no-store");
    assert!(collected.contains("starter_http_requests_total{method=\"OTHER\",status=\"404\"} 20"));
    assert!(collected.contains("starter_http_request_duration_seconds_count{method=\"OTHER\"} 20"));
    assert!(collected.contains("starter_readiness_last_probe 0\n"));
    assert!(collected.contains("starter_readiness_checks_total{outcome=\"ready\"} 1"));
    assert!(collected.contains("starter_readiness_checks_total{outcome=\"not_ready\"} 1"));
    assert!(collected.contains("starter_sql_operations_total{outcome=\"invalid_schema\"} 1"));
    assert!(collected.contains("starter_sql_admission_wait_seconds_sum 0\n"));
    for marker in [
        TOKEN,
        "private-",
        "PRIVATE_METHOD",
        "user_id",
        "request_id",
        "url",
        "path=",
    ] {
        assert!(
            !collected.contains(marker),
            "unexpected telemetry: {marker}"
        );
    }
    // Scrapes exclude themselves and never call SQL or change readiness.
    assert_eq!(collected, call(&router, "GET", "/metrics", &[], "").await.2);

    // Repair the damaged schema on the same file, keeping the router and registry.
    connection
        .execute_batch(include_str!("../migrations/0001_init.sql"))
        .unwrap();
    connection
        .execute_batch(include_str!("../migrations/0002_status_index.sql"))
        .unwrap();
    assert_eq!(
        call(&router, "GET", "/health/ready", &[], "").await.0,
        StatusCode::OK
    );
    let (status, _, recovered) = call(&router, "GET", "/metrics", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(recovered.contains("starter_readiness_last_probe 1\n"));
    assert!(recovered.contains("starter_readiness_checks_total{outcome=\"ready\"} 2\n"));
    assert!(recovered.contains("starter_readiness_checks_total{outcome=\"not_ready\"} 1\n"));
    assert!(recovered.contains("starter_sql_operations_total{outcome=\"ok\"} 2\n"));
    assert!(recovered.contains("starter_sql_admission_wait_seconds_count 3\n"));

    let independent = String::from_utf8(separate.encode().unwrap()).unwrap();
    assert_eq!(independent.matches("# TYPE starter_").count(), 4);
    assert!(independent.contains("starter_http_requests_active 0\n"));
    assert!(independent.contains("starter_sql_operations_active 0\n"));
    assert!(independent.contains("starter_sql_admission_wait_seconds_count 0\n"));
    assert!(!independent.contains("starter_http_request_duration_seconds_bucket{"));
    assert!(!independent.contains("starter_http_requests_total{"));
    assert!(independent.contains("starter_readiness_last_probe -1\n"));
}
