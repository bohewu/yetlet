#![cfg(feature = "checkout-configuration")]

use std::{
    path::Path,
    process::{Command, Stdio},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use serde_json::{Value, json};
use tower::ServiceExt;
use yetlet_modular_shop::{Database, DemoIdentities, ShopModules, app};

fn operator(path: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_yetlet-modular-shop"));
    command
        .env_clear()
        .env("YETLET_SHOP_DB", path)
        .arg("checkout-policy")
        .args(arguments);
    command
}

fn policy(path: &Path, arguments: &[&str]) -> Value {
    let output = operator(path, arguments).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

async fn request(
    router: &Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    form: Option<String>,
) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let body = if let Some(form) = form {
        request = request.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        Body::from(form)
    } else {
        Body::empty()
    };
    let response = router
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let body = String::from_utf8(to_bytes(body, 128 * 1024).await.unwrap().to_vec()).unwrap();
    (parts.status, parts.headers, body)
}

fn cookie(headers: &HeaderMap) -> &str {
    headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
}

fn hidden(body: &str, field: &str) -> String {
    body.split_once(&format!("name=\"{field}\" value=\""))
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0
        .to_owned()
}

#[tokio::test]
async fn shop_operator_configuration_changes_real_customer_checkout_and_preserves_cart_on_rejection()
 {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shop.sqlite3");
    let database = Database::open(&path).unwrap();
    let alice_code = "a".repeat(64);
    let bob_code = "b".repeat(64);
    let router = app(
        "127.0.0.1:0".parse().unwrap(),
        database,
        DemoIdentities::from_codes(&alice_code, &bob_code).unwrap(),
        ShopModules::default(),
    )
    .unwrap();
    let (status, headers, body) =
        request(&router, Method::GET, "/identity/login", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, _) = request(
        &router,
        Method::POST,
        "/identity/login",
        Some(cookie(&headers)),
        Some(format!(
            "csrf={}&username=alice&code={alice_code}",
            hidden(&body, "csrf")
        )),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let alice = cookie(&headers).to_owned();
    let (_, _, cart) = request(&router, Method::GET, "/shop/cart", Some(&alice), None).await;
    let (status, _, _) = request(
        &router,
        Method::POST,
        "/shop/cart/add",
        Some(&alice),
        Some(format!(
            "csrf={}&product_id=rust-book&expected_revision={}",
            hidden(&cart, "csrf"),
            hidden(&cart, "expected_revision")
        )),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    let original = policy(&path, &["show"]);
    assert_eq!(
        original["limits"],
        json!({"units": null, "total_cents": null})
    );
    let base = original["revision"].as_str().unwrap();
    let (scope, generation) = base.split_once('/').unwrap();
    assert_eq!(scope.len(), 32);
    assert!(
        scope
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    assert_eq!(generation, "1");
    // The selected book costs 3999 cents. The first proposal changes only the
    // value limit, so the real checkout must reject it while retaining its cart.
    let preview = policy(&path, &["preview", "unlimited", "3000"]);
    assert_eq!(preview, policy(&path, &["preview", "unlimited", "3000"]));
    assert_eq!(preview["expected_revision"], base);
    assert_eq!(
        preview["changes"],
        json!([{"field":"total_cents","from":null,"to":3000}])
    );
    assert_eq!(policy(&path, &["show"]), original);
    assert_eq!(policy(&path, &["audit"]), json!([]));
    // The adopter preserves the shop-specific delimiter and canonical numeral.
    let malformed = format!("{scope}/01");
    let invalid = operator(&path, &["apply", &malformed, "unlimited", "3000"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid checkout policy revision"));
    let rejected = operator(&path, &["preview", "0", "PRIVATE_INPUT_MARKER"])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(!String::from_utf8_lossy(&rejected.stderr).contains("PRIVATE_INPUT_MARKER"));
    let missing = directory.path().join("missing.sqlite3");
    assert!(
        !operator(&missing, &["preview", "1", "1000"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!missing.exists());

    let saved = policy(&path, &["apply", base, "unlimited", "3000"]);
    assert_eq!(saved["result"], "committed");
    let restrictive = saved["current"]["revision"].as_str().unwrap();
    assert_eq!(restrictive, format!("{scope}/2"));
    let (_, _, cart) = request(&router, Method::GET, "/shop/cart", Some(&alice), None).await;
    let (status, _, response) = request(
        &router,
        Method::POST,
        "/shop/orders/checkout",
        Some(&alice),
        Some(format!(
            "csrf={}&expected_revision={}",
            hidden(&cart, "csrf"),
            hidden(&cart, "expected_revision")
        )),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(response.contains("checkout limits"));
    let db = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM orders", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT stock FROM products WHERE id='rust-book'", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        8
    );
    let stale = operator(&path, &["apply", base, "unlimited", "unlimited"])
        .output()
        .unwrap();
    assert!(!stale.status.success());
    assert_eq!(
        policy(&path, &["apply", restrictive, "unlimited", "3000"])["result"],
        "unchanged"
    );
    let history = policy(&path, &["audit"]);
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["actor"], "local_operator");
    assert_eq!(history[0]["action"], "set_checkout_limits");
    assert_eq!(history[0]["target"], "checkout_limits");
    assert_eq!(history[0]["outcome"], "committed");
    assert_eq!(history[0]["correlation"], restrictive);
    assert_eq!(history[0]["changes"], preview["changes"]);
    let stored: (String, String, String, String, String, i64) = db.query_row(
        "SELECT actor, action, target, outcome, correlation, recorded_at FROM checkout_limit_history WHERE generation=2", [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
    ).unwrap();
    assert_eq!(history[0]["actor"], stored.0);
    assert_eq!(history[0]["action"], stored.1);
    assert_eq!(history[0]["target"], stored.2);
    assert_eq!(history[0]["outcome"], stored.3);
    assert_eq!(history[0]["correlation"], stored.4);
    assert_eq!(history[0]["recorded_at"], stored.5);

    let resumed = policy(&path, &["apply", restrictive, "1", "unlimited"]);
    let current = resumed["current"]["revision"].as_str().unwrap();
    let (_, _, cart) = request(&router, Method::GET, "/shop/cart", Some(&alice), None).await;
    assert!(cart.contains("data-cart-product=\"rust-book\""));
    let (status, _, _) = request(
        &router,
        Method::POST,
        "/shop/orders/checkout",
        Some(&alice),
        Some(format!(
            "csrf={}&expected_revision={}",
            hidden(&cart, "csrf"),
            hidden(&cart, "expected_revision")
        )),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        db.query_row("SELECT count(*) FROM orders", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT stock FROM products WHERE id='rust-book'", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        7
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            "/shop/checkout-policy",
            Some(&alice),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    drop(db);
    Database::open(&path).unwrap();
    assert_eq!(policy(&path, &["show"])["revision"], current);
    assert_eq!(policy(&path, &["audit"]).as_array().unwrap().len(), 2);
}

#[test]
fn shop_can_read_legacy_structured_history_and_append_the_next_event() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("legacy-shop.sqlite3");
    Database::open(&path).unwrap();
    let mut db = rusqlite::Connection::open(&path).unwrap();
    let tx = db.transaction().unwrap();
    let scope: String = tx
        .query_row(
            "SELECT store_identity FROM checkout_limits WHERE id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let old_revision = format!("{scope}/2");
    tx.execute(
        "UPDATE checkout_limits SET generation=2, unit_limit=2, value_limit_cents=3000 WHERE id=1",
        [],
    )
    .unwrap();
    tx.execute("INSERT INTO checkout_limit_history(generation,actor,action,target,outcome,correlation,old_units,new_units,old_value,new_value,recorded_at) VALUES (2,'local_operator','set_checkout_limits','checkout_limits','committed',?1,NULL,2,NULL,3000,1234567890)", [&old_revision]).unwrap();
    tx.commit().unwrap();
    drop(db);

    let legacy = json!({"actor":"local_operator","action":"set_checkout_limits","target":"checkout_limits","outcome":"committed","correlation":old_revision,"changes":[{"field":"units","from":null,"to":2},{"field":"total_cents","from":null,"to":3000}],"recorded_at":1234567890});
    assert_eq!(policy(&path, &["audit"]), json!([legacy.clone()]));
    let applied = policy(&path, &["apply", &old_revision, "unlimited", "unlimited"]);
    assert_eq!(applied["current"]["revision"], format!("{scope}/3"));
    let history = policy(&path, &["audit"]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["correlation"], format!("{scope}/3"));
    assert_eq!(history[1], legacy);
}

#[test]
fn shop_operator_rejects_cross_store_and_stale_edits_and_requires_atomic_audit_append() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("first.sqlite3");
    let other = directory.path().join("other.sqlite3");
    Database::open(&path).unwrap();
    Database::open(&other).unwrap();
    let before = policy(&path, &["show"]);
    let revision = before["revision"].as_str().unwrap();
    assert_ne!(policy(&other, &["show"])["revision"], revision);
    assert!(
        !operator(&other, &["apply", revision, "2", "1000"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TRIGGER reject_history BEFORE INSERT ON checkout_limit_history BEGIN SELECT RAISE(ABORT, 'forced failure'); END;").unwrap();
    assert!(
        !operator(&path, &["apply", revision, "2", "1000"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(policy(&path, &["show"]), before);
    assert_eq!(policy(&path, &["audit"]), json!([]));
    db.execute_batch("DROP TRIGGER reject_history").unwrap();
    drop(db);

    let a = operator(&path, &["apply", revision, "2", "1000"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let b = operator(&path, &["apply", revision, "3", "2000"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let results = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];
    assert_eq!(
        results
            .iter()
            .filter(|result| result.status.success())
            .count(),
        1
    );
    assert!(
        String::from_utf8_lossy(
            &results
                .iter()
                .find(|result| !result.status.success())
                .unwrap()
                .stderr
        )
        .contains("changed")
    );
    let history = policy(&path, &["audit"]);
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(
        history[0]["correlation"],
        policy(&path, &["show"])["revision"]
    );
    let current = policy(&path, &["show"]);
    let restored = policy(
        &path,
        &[
            "apply",
            current["revision"].as_str().unwrap(),
            "unlimited",
            "unlimited",
        ],
    );
    assert_eq!(restored["current"]["limits"], before["limits"]);
    assert_ne!(restored["current"]["revision"], revision);
    assert!(
        !operator(&path, &["apply", revision, "2", "1000"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("UPDATE checkout_limits SET generation=?1", [i64::MAX])
        .unwrap();
    let exhausted = policy(&path, &["show"]);
    let failed = operator(
        &path,
        &[
            "apply",
            exhausted["revision"].as_str().unwrap(),
            "2",
            "1000",
        ],
    )
    .output()
    .unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("exhausted"));
    assert_eq!(policy(&path, &["show"]), exhausted);
    assert_eq!(policy(&path, &["audit"]).as_array().unwrap().len(), 2);
    db.execute(
        "UPDATE checkout_limit_history SET correlation='PRIVATE_AUDIT_MARKER' WHERE generation=(SELECT max(generation) FROM checkout_limit_history)",
        [],
    )
    .unwrap();
    let malformed = operator(&path, &["audit"]).output().unwrap();
    assert!(!malformed.status.success());
    assert!(!String::from_utf8_lossy(&malformed.stdout).contains("PRIVATE_AUDIT_MARKER"));
    assert!(!String::from_utf8_lossy(&malformed.stderr).contains("PRIVATE_AUDIT_MARKER"));
}
