#![cfg(all(feature = "management-client", not(target_arch = "wasm32")))]

use serde_json::{Value, json, to_vec};
use std::time::Duration;
use yetlet::management::v1::{
    self as provider, Coverage, ErrorCode, Health, Identity, Metric, Scope, UnavailableReason,
    UnsupportedReason,
    client::{self, DecodeError::*, Freshness::*, Observation, StableTuple},
};

const VERSIONS: &str = include_str!("management-v1/versions.json");
const DISCOVERY: &str = include_str!("management-v1/discovery.json");
const INVENTORY: &str = include_str!("management-v1/inventory.json");
const HEALTH: &str = include_str!("management-v1/health.json");
const RESOURCES: &str = include_str!("management-v1/resources.json");
const ERROR: &str = include_str!("management-v1/error.json");
const SERVED: &str = "2024-02-29T12:00:00.000Z";
const NOW: Option<Duration> = Some(Duration::ZERO);

fn enrollment() -> StableTuple {
    StableTuple::new("shop", "blue", "node").unwrap()
}

fn identity() -> Identity {
    Identity::new("shop", "blue", "node", "run-1").unwrap()
}

fn fixture(body: &str) -> Value {
    serde_json::from_str(body).unwrap()
}

#[test]
fn literal_poll_tracks_current_grants_and_typed_rows() {
    let poll = client::versions(200, VERSIONS.as_bytes(), &enrollment()).unwrap();
    assert_eq!(poll.major, 1);
    assert_eq!(poll.supported_versions, [1, 2]);
    let id = &poll.identity;
    assert_eq!(id.run_id(), "run-1");
    let grants = client::discovery(200, DISCOVERY.as_bytes(), id).unwrap();
    assert_eq!(grants.served_at, SERVED);
    assert_eq!(grants.capability("shop.extra").unwrap().versions, [2]);
    assert!(grants.capability("missing").is_none());
    assert!(grants.capability("inventory").unwrap().scope.allows("self"));
    assert_eq!(
        grants
            .capability("resources")
            .unwrap()
            .scope
            .resource_ids()
            .unwrap()
            .len(),
        0
    );

    let inventory = client::inventory(200, INVENTORY.as_bytes(), id).unwrap();
    assert!(inventory.scope.allows("absent"));
    assert!(!inventory.scope.allows("self"));
    assert_eq!(inventory.items.len(), 1);
    assert_eq!(inventory.items[0].resource_id, "worker");
    assert_eq!(inventory.items[0].kind.as_deref(), Some("job"));
    assert_eq!(inventory.items[0].label.as_deref(), Some("Café"));

    let health = client::health(200, HEALTH.as_bytes(), id).unwrap();
    assert_eq!(health.coverage, Coverage::SourcePartial);
    assert_eq!(health.items[0].health, Some(Health::Unknown));
    assert_eq!(health.items[1].health, None);
    assert!(matches!(
        health.items[1].observation,
        Observation::Unavailable {
            reason: UnavailableReason::SampleMissing,
            ..
        }
    ));

    let resources = client::resources(200, RESOURCES.as_bytes(), id).unwrap();
    assert_eq!(resources.items.len(), 4);
    assert!(matches!(
        resources.items[0].observation,
        Observation::Unsupported {
            reason: UnsupportedReason::NotApplicable,
            ..
        }
    ));
    assert_eq!(resources.items[0].value, None);
    let cpu = &resources.items[1];
    assert_eq!(cpu.metric, Metric::CpuUsageMillicores);
    assert_eq!((cpu.value, cpu.window_ms), (Some(0), Some(100)));
    assert_eq!(resources.items[3].value, Some(9_007_199_254_740_991));
}

#[test]
fn bytes_depth_utf8_and_duplicates_apply_to_the_entire_response() {
    let read = |bytes: &[u8]| client::versions(200, bytes, &enrollment());
    let mut padded = VERSIONS.as_bytes().to_vec();
    padded.resize(client::BODY_LIMIT, b' ');
    read(&padded).unwrap();
    padded.push(b' ');
    assert_eq!(read(&padded).unwrap_err(), Invalid);
    for depth in [15, 16] {
        let extra = format!("{}null{}", "[".repeat(depth), "]".repeat(depth));
        let bytes = VERSIONS.replace(r#"[{"nested":true}, null]"#, &extra);
        assert_eq!(read(bytes.as_bytes()).is_ok(), depth == 15);
    }
    for bytes in [
        include_bytes!("management-v1/invalid-duplicate.json").as_slice(),
        b"[]",
        b"null",
        b"",
        b"{\"x\":\"\xff\"}",
        format!("{VERSIONS} {{}}").as_bytes(),
        VERSIONS
            .replace("\"shop\"", r#""shop","applic\u0061tion_id":"shop""#)
            .as_bytes(),
        VERSIONS.replace("\"future\"", "\"version\"").as_bytes(),
        VERSIONS.replace("\"future\"", "\"error\"").as_bytes(),
    ] {
        assert_eq!(read(bytes).unwrap_err(), Invalid);
    }
}

#[test]
fn negotiation_distinguishes_invalid_incompatible_and_changed_run() {
    let read = |majors: &str| {
        client::versions(
            200,
            VERSIONS.replace("[1,2]", majors).as_bytes(),
            &enrollment(),
        )
    };
    read("[1,2,3,4,5,6,7,65535]").unwrap();
    assert_eq!(read("[2]").unwrap_err(), Incompatible);
    for list in [
        "[]",
        "[0]",
        "[1,1]",
        "[2,1]",
        "[1,65536]",
        "[1,2,3,4,5,6,7,8,9]",
        "[1.0]",
        "[1e0]",
        r#"["1"]"#,
        "[true]",
    ] {
        assert_eq!(read(list).unwrap_err(), Invalid);
    }
    assert!(StableTuple::new("shop", "bad/id", "node").is_err());
    for key in ["shop", "blue", "node"] {
        assert_eq!(
            client::versions(
                200,
                VERSIONS.replace(key, "other").as_bytes(),
                &enrollment()
            )
            .unwrap_err(),
            IdentityMismatch
        );
        assert_eq!(
            client::health(200, HEALTH.replace(key, "other").as_bytes(), &identity()).unwrap_err(),
            IdentityMismatch
        );
    }
    let new = client::versions(
        200,
        VERSIONS.replace("run-1", "run-2").as_bytes(),
        &enrollment(),
    )
    .unwrap();
    assert_eq!(new.identity.run_id(), "run-2");
    assert_eq!(
        client::discovery(200, DISCOVERY.as_bytes(), &new.identity).unwrap_err(),
        RunChanged
    );
    assert_eq!(
        client::inventory(200, INVENTORY.as_bytes(), &new.identity).unwrap_err(),
        RunChanged
    );
    assert_eq!(
        client::resources(200, RESOURCES.as_bytes(), &new.identity).unwrap_err(),
        RunChanged
    );
}

#[test]
fn discovery_checks_names_versions_dates_scopes_and_limits() {
    let read = |value: &Value| client::discovery(200, &to_vec(value).unwrap(), &identity());
    for (path, replacement) in [
        ("/version", json!(2)),
        ("/version", json!("1")),
        ("/served_at", json!("2023-02-29T12:00:00.000Z")),
        ("/capabilities/0/versions", json!([1, 2])),
        ("/capabilities/3/versions", json!([2, 2])),
        ("/capabilities/3/id", json!("bare")),
        ("/capabilities/1/id", json!("inventory")),
        ("/capabilities/0/scope/resource_ids", json!(["a", "a"])),
        ("/capabilities/0/scope/resource_ids", json!(null)),
        ("/capabilities/0/scope/mode", json!("all")),
        ("/capabilities/1/scope/mode", json!("assigned")),
    ] {
        let mut value = fixture(DISCOVERY);
        *value.pointer_mut(path).unwrap() = replacement;
        assert_eq!(read(&value).unwrap_err(), Invalid);
    }
    let mut value = fixture(DISCOVERY);
    value["capabilities"][0]["scope"]["resource_ids"] =
        json!((0..128).map(|i| i.to_string()).collect::<Vec<_>>());
    read(&value).unwrap();
    value["capabilities"][0]["scope"]["resource_ids"][0] = json!("a".repeat(64));
    read(&value).unwrap();
    value["capabilities"][0]["scope"]["resource_ids"]
        .as_array_mut()
        .unwrap()
        .push(json!("extra"));
    assert_eq!(read(&value).unwrap_err(), Invalid);
    let mut grants = Vec::new();
    for i in 0..17 {
        grants.push(json!({"id":format!("x.{i}"),"versions":[2],"scope":{"mode":"all"}}));
    }
    value["capabilities"] = json!(grants);
    assert_eq!(read(&value).unwrap_err(), Invalid);
    value["capabilities"].as_array_mut().unwrap().pop();
    read(&value).unwrap();
}

#[test]
fn collection_count_unique_keys_and_scope_are_enforced_before_use() {
    let read = |value: &Value| client::health(200, &to_vec(value).unwrap(), &identity());
    let mut value = fixture(HEALTH);
    let mut rows = Vec::new();
    for i in 0..256 {
        let mut row = value["items"][0].clone();
        row["resource_id"] = json!(format!("r{i}"));
        rows.push(row);
    }
    value["items"] = json!(rows);
    assert_eq!(read(&value).unwrap().items.len(), 256);
    value["items"]
        .as_array_mut()
        .unwrap()
        .push(fixture(HEALTH)["items"][0].clone());
    assert_eq!(read(&value).unwrap_err(), Invalid);
    value = fixture(HEALTH);
    value["items"][1]["resource_id"] = json!("self");
    assert_eq!(read(&value).unwrap_err(), Invalid);
    assert_eq!(
        client::inventory(
            200,
            include_bytes!("management-v1/invalid-scope.json"),
            &identity()
        )
        .unwrap_err(),
        OutOfScope
    );
}

#[test]
fn route_values_variants_and_nulls_cannot_mix() {
    let id = identity();
    assert_eq!(
        client::health(200, INVENTORY.as_bytes(), &id).unwrap_err(),
        Invalid
    );
    assert_eq!(
        client::inventory(200, RESOURCES.as_bytes(), &id).unwrap_err(),
        Invalid
    );
    assert_eq!(
        client::resources(200, HEALTH.as_bytes(), &id).unwrap_err(),
        Invalid
    );
    for (key, value) in [
        ("kind", json!(null)),
        ("label", json!(null)),
        ("label", json!("é".repeat(65))),
        ("label", json!("line\nbreak")),
        ("kind", json!("!")),
        ("health", json!("healthy")),
        ("window_ms", json!(null)),
    ] {
        let mut body = fixture(INVENTORY);
        body["items"][0][key] = value;
        assert_eq!(
            client::inventory(200, &to_vec(&body).unwrap(), &id).unwrap_err(),
            Invalid
        );
    }
    let mut body = fixture(INVENTORY);
    body["items"][0]["label"] = json!("é".repeat(64));
    client::inventory(200, &to_vec(&body).unwrap(), &id).unwrap();
    for (path, value) in [
        ("/items/0/health", json!("Healthy")),
        ("/items/0/health", json!(null)),
        ("/items/1/observation/reason", json!("not_applicable")),
        ("/items/1/observation/status", json!("unknown")),
        (
            "/items/0/observation/sampled_at",
            json!("2024-01-01T00:00:00Z"),
        ),
    ] {
        let mut body = fixture(HEALTH);
        *body.pointer_mut(path).unwrap() = value;
        assert_eq!(
            client::health(200, &to_vec(&body).unwrap(), &id).unwrap_err(),
            Invalid
        );
    }
    for (index, key, value) in [
        (0, "reason", json!("sample_missing")),
        (1, "age_ms", json!(0)),
        (1, "ttl_ms", json!(null)),
    ] {
        let mut body = fixture(HEALTH);
        body["items"][index]["observation"][key] = value;
        assert_eq!(
            client::health(200, &to_vec(&body).unwrap(), &id).unwrap_err(),
            Invalid
        );
    }
    let mut body = fixture(HEALTH);
    body["items"][1]["health"] = json!("healthy");
    assert_eq!(
        client::health(200, &to_vec(&body).unwrap(), &id).unwrap_err(),
        Invalid
    );
}

#[test]
fn complete_metrics_require_distinct_keys_and_exact_unsigned_values() {
    let read = |value: &Value| client::resources(200, &to_vec(value).unwrap(), &identity());
    let mut value = fixture(RESOURCES);
    value["items"].as_array_mut().unwrap().pop();
    assert_eq!(read(&value).unwrap_err(), Invalid);
    value["coverage"] = json!("partial");
    value["reason"] = json!("limit_reached");
    assert_eq!(read(&value).unwrap().coverage, Coverage::LimitReached);
    value["items"][2]["metric"] = json!("cpu_limit_millicores");
    assert_eq!(read(&value).unwrap_err(), Invalid);
    for (index, key, bad) in [
        (1, "window_ms", json!(0)),
        (1, "window_ms", json!(null)),
        (1, "value", json!(9_007_199_254_740_992u64)),
        (0, "value", json!(0)),
        (0, "metric", json!("other")),
        (3, "window_ms", json!(1)),
    ] {
        let mut body = fixture(RESOURCES);
        body["items"][index][key] = bad;
        assert_eq!(read(&body).unwrap_err(), Invalid);
    }
    for bad in ["-0", "-1", "1e2", "1.0", "true", r#""1""#] {
        let bytes = RESOURCES.replace("\"value\":0", &format!("\"value\":{bad}"));
        assert_eq!(
            client::resources(200, bytes.as_bytes(), &identity()).unwrap_err(),
            Invalid
        );
    }
    for key in ["value", "window_ms"] {
        let mut body = fixture(RESOURCES);
        body["items"][1].as_object_mut().unwrap().remove(key);
        assert_eq!(read(&body).unwrap_err(), Invalid);
    }
}

#[test]
fn freshness_is_independent_of_coverage_and_per_row() {
    let body = client::inventory(200, INVENTORY.as_bytes(), &identity()).unwrap();
    let membership = &body.observation;
    assert_eq!(body.coverage, Coverage::Complete);
    assert_eq!(membership.freshness(NOW, 10), Fresh);
    assert_eq!(body.items[0].observation.freshness(NOW, 10), Stale);
    assert_eq!(membership.effective_age_ms(None), None);
    assert_eq!(membership.freshness(None, 10), Unavailable);
    assert_eq!(
        membership.effective_age_ms(Some(Duration::from_nanos(1))),
        Some(2)
    );
    assert_eq!(
        membership.freshness(Some(Duration::from_millis(3)), 10),
        Fresh
    );
    assert_eq!(
        membership.freshness(Some(Duration::from_millis(4)), 10),
        Stale
    );
    assert_eq!(
        membership.freshness(Some(Duration::from_nanos(1)), 2),
        Stale
    );
    for elapsed in [Duration::MAX, Duration::from_millis(u64::MAX)] {
        assert_eq!(membership.effective_age_ms(Some(elapsed)), Some(u64::MAX));
    }

    let body = client::health(200, HEALTH.as_bytes(), &identity()).unwrap();
    assert_eq!(body.coverage, Coverage::SourcePartial);
    assert_eq!(body.observation.freshness(NOW, 10), Unavailable);
    assert_eq!(body.items[0].observation.freshness(NOW, 10), Fresh);
    assert_eq!(body.items[1].observation.freshness(NOW, 10), Unavailable);
    let body = client::resources(200, RESOURCES.as_bytes(), &identity()).unwrap();
    assert_eq!(body.items[0].observation.effective_age_ms(NOW), None);
    assert_eq!(body.items[0].observation.freshness(NOW, 10), Unavailable);
}

#[test]
fn coverage_requires_consistent_membership_and_reasons() {
    let read = |value: &Value| client::health(200, &to_vec(value).unwrap(), &identity());
    let mut body = fixture(HEALTH);
    body["coverage"] = json!("unavailable");
    body["reason"] = json!("source_unavailable");
    assert_eq!(read(&body).unwrap_err(), Invalid);
    body["items"] = json!([]);
    assert_eq!(read(&body).unwrap().coverage, Coverage::Unavailable);
    body["observation"] = fixture(INVENTORY)["observation"].clone();
    assert_eq!(read(&body).unwrap_err(), Invalid);
    body["coverage"] = json!("complete");
    assert_eq!(read(&body).unwrap_err(), Invalid);
    body["reason"] = json!(null);
    assert_eq!(read(&body).unwrap_err(), Invalid);
    body.as_object_mut().unwrap().remove("reason");
    read(&body).unwrap();
    body["observation"] = fixture(HEALTH)["observation"].clone();
    assert_eq!(read(&body).unwrap_err(), Invalid);
    body["coverage"] = json!("partial");
    assert_eq!(read(&body).unwrap_err(), Invalid);
    body["reason"] = json!("source_partial");
    body["observation"] = fixture(RESOURCES)["items"][0]["observation"].clone();
    assert_eq!(read(&body).unwrap_err(), Invalid);
    body["observation"] = fixture(INVENTORY)["observation"].clone();
    let partial = read(&body).unwrap();
    assert_eq!(partial.observation.freshness(NOW, 10), Fresh);
    assert_eq!(partial.observation.freshness(NOW, 1), Stale);
    for (key, value) in [
        ("ttl_ms", 0),
        ("ttl_ms", 86_400_001),
        ("age_ms", 9_007_199_254_740_992u64),
    ] {
        let mut invalid = body.clone();
        invalid["observation"][key] = json!(value);
        assert_eq!(read(&invalid).unwrap_err(), Invalid);
    }
    body["observation"]["ttl_ms"] = json!(86_400_000);
    body["observation"]["age_ms"] = json!(9_007_199_254_740_991u64);
    read(&body).unwrap();
}

#[test]
fn only_consistent_exact_error_envelopes_are_remote() {
    let read =
        |status, body: &str| client::versions(status, body.as_bytes(), &enrollment()).unwrap_err();
    assert_eq!(
        read(406, ERROR),
        Remote {
            code: ErrorCode::UnsupportedVersion,
            request_id: "read.17".into()
        }
    );
    for status in [200, 201, 404, 418, 503] {
        assert_eq!(read(status, ERROR), Invalid);
    }
    for bad in [
        ERROR.replace("false", "true"),
        ERROR.replace("false", "0"),
        ERROR.replace("read.17", "bad/id"),
        ERROR.replace("unsupported_version", "unknown"),
        ERROR.replace("\"code\"", "\"extra\":false,\"code\""),
        ERROR.replace("\"error\"", "\"identity\":{},\"error\""),
        ERROR.replace("\"error\"", "\"error\":{},\"error\""),
        VERSIONS.to_owned(),
    ] {
        assert_eq!(read(406, &bad), Invalid);
    }
}

#[test]
fn checked_provider_successes_round_trip_through_all_routes() {
    let versions = provider::Versions::new(identity(), [1, 3]).unwrap();
    let poll = client::versions(200, &to_vec(&versions).unwrap(), &enrollment()).unwrap();
    assert_eq!(poll.supported_versions, [1, 3]);
    let id = &poll.identity;
    let discovery = provider::Discovery::new(
        identity(),
        SERVED,
        vec![
            provider::Capability::new("example.feature", [2, 3], Scope::assigned(["job"]).unwrap())
                .unwrap(),
        ],
    )
    .unwrap();
    let grants = client::discovery(200, &to_vec(&discovery).unwrap(), id).unwrap();
    let grant = grants.capability("example.feature").unwrap();
    assert_eq!(grant.versions, [2, 3]);
    assert!(!grant.scope.allows("self"));
    let sample = provider::Observation::observed("os", SERVED, 5, 1000).unwrap();
    let encode = |items| {
        to_vec(
            &provider::Collection::new(
                identity(),
                SERVED,
                Scope::all(),
                Coverage::Complete,
                sample.clone(),
                items,
            )
            .unwrap(),
        )
        .unwrap()
    };
    let inventory = encode(vec![
        provider::Item::inventory("job", sample.clone(), Some("worker"), None).unwrap(),
    ]);
    assert_eq!(
        client::inventory(200, &inventory, id).unwrap().items[0]
            .kind
            .as_deref(),
        Some("worker")
    );
    for verdict in [
        Health::Healthy,
        Health::Degraded,
        Health::Unhealthy,
        Health::Unknown,
    ] {
        let health = encode(vec![
            provider::Item::health("job", sample.clone(), Some(verdict)).unwrap(),
        ]);
        assert_eq!(
            client::health(200, &health, id).unwrap().items[0].health,
            Some(verdict)
        );
    }
    let resources = encode(
        provider::METRICS
            .into_iter()
            .map(|metric| {
                provider::Item::resource(
                    "job",
                    metric,
                    sample.clone(),
                    Some(42),
                    (metric == Metric::CpuUsageMillicores).then_some(100),
                )
                .unwrap()
            })
            .collect(),
    );
    let records = client::resources(200, &resources, id).unwrap();
    for (row, metric) in records.items.iter().zip(provider::METRICS) {
        assert_eq!(row.metric, metric);
        assert_eq!(row.value, Some(42));
    }
}

#[test]
fn every_provider_error_round_trips_with_its_status_and_retry_flag() {
    use ErrorCode::*;
    for code in [
        InvalidRequest,
        Unauthenticated,
        Forbidden,
        RouteNotFound,
        UnsupportedCapability,
        MethodNotAllowed,
        UnsupportedVersion,
        RateLimited,
        InternalError,
        ErrorCode::Unavailable,
    ] {
        let reply = provider::ReadError::new(code, "request").unwrap();
        let bytes = to_vec(&reply).unwrap();
        assert_eq!(
            client::health(code.status(), &bytes, &identity()).unwrap_err(),
            Remote {
                code,
                request_id: "request".into()
            }
        );
        let mut invalid = serde_json::to_value(reply).unwrap();
        invalid["error"]["retryable"] = json!(!code.retryable());
        assert_eq!(
            client::health(code.status(), &to_vec(&invalid).unwrap(), &identity()).unwrap_err(),
            Invalid
        );
    }
}
