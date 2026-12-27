#![cfg(feature = "management-node")]

use serde_json::{Value, json, to_vec};
use std::time::Duration;
use yetlet::management::v1::{
    Coverage, ErrorCode, Identity,
    client::{self, Collection, DecodeError, Discovery, Freshness, Observation},
    managed_node::{self, Mode, Node, decode},
};

fn fixture(key: &str) -> Value {
    let data: Value =
        serde_json::from_str(include_str!("management-v1/managed-node.json")).unwrap();
    data[key].clone()
}

fn discover(v: &Value) -> Discovery {
    let identity = Identity::new("shop", "blue", "node", "run-1").unwrap();
    client::discovery(200, &to_vec(v).unwrap(), &identity).unwrap()
}

fn read(v: &Value) -> Result<Collection<Node>, DecodeError> {
    decode(200, &to_vec(v).unwrap(), &discover(&fixture("discovery")))
}

#[test]
fn current_owner_and_independent_publications_survive_handoff() {
    let report = read(&fixture("collection")).unwrap();
    assert_eq!(report.coverage, Coverage::Complete);
    let row = &report.items[0];
    assert_eq!(row.resource_id, "node-a");
    let s = row.state.as_ref().unwrap();
    assert_eq!(s.mode, Mode::Standalone);
    assert_eq!(s.owner_id, "local");
    assert_eq!(s.ownership_epoch, 3);
    assert_eq!(s.desired.publication, s.committed.publication);
    assert_eq!(s.committed.publication.as_ref().unwrap().revision, 2);
    let applied = s.applied.publication.as_ref().unwrap();
    assert_eq!(applied.revision, 1);
    assert_eq!(applied.content_identity, "blue");
    assert_eq!(applied.publication_epoch, 2);
    assert_eq!(applied.operation_id.as_deref(), Some("op-1"));
    assert!(s.verified.publication.is_none());
    assert!(matches!(
        s.verified.observation,
        Observation::Unsupported { .. }
    ));
}

#[test]
fn verification_requires_matching_keys_and_individual_freshness() {
    let mut v = fixture("collection");
    v["items"][0]["mode"] = json!("managed");
    v["items"][0]["verified"] = v["items"][0]["applied"].clone();
    v["items"][0]["verified"]["observation"]["source"] = json!("probe");
    v["items"][0]["verified"]["observation"]["age_ms"] = json!(1);
    let report = read(&v).unwrap();
    let state = report.items[0].state.as_ref().unwrap();
    assert_eq!(state.mode, Mode::Managed);
    assert_eq!(state.applied.publication, state.verified.publication);
    let elapsed = Some(Duration::from_nanos(1));
    assert_eq!(
        state.applied.observation.freshness(elapsed, 2),
        Freshness::Fresh
    );
    assert_eq!(
        state.verified.observation.freshness(elapsed, 2),
        Freshness::Stale
    );
    assert_eq!(
        state.verified.observation.freshness(None, 5000),
        Freshness::Unavailable
    );
    for (key, value) in [
        ("revision", json!(2)),
        ("operation_id", json!("other")),
        ("ownership_epoch", json!(1)),
        ("content_identity", json!("orange")),
    ] {
        let mut changed = v.clone();
        changed["items"][0]["verified"][key] = value;
        let report = read(&changed).unwrap();
        let state = report.items[0].state.as_ref().unwrap();
        assert_ne!(state.applied.publication, state.verified.publication);
    }
}

#[test]
fn missing_major_preserves_baseline_and_current_returned_scope_controls_rows() {
    let mut v = fixture("discovery");
    let bytes = to_vec(&fixture("collection")).unwrap();
    for versions in [Some(json!([2])), None] {
        if let Some(versions) = versions {
            v["capabilities"][1]["versions"] = versions;
        } else {
            v["capabilities"].as_array_mut().unwrap().pop();
        }
        let d = discover(&v);
        assert_eq!(
            decode(200, &bytes, &d).unwrap_err(),
            DecodeError::Incompatible
        );
        assert!(
            client::inventory(
                200,
                include_bytes!("management-v1/inventory.json"),
                &d.identity
            )
            .is_ok()
        );
    }
    let mut v = fixture("discovery");
    let d = discover(&v);
    assert!(
        d.capability(managed_node::ID)
            .unwrap()
            .scope
            .allows("other")
    );
    assert!(!decode(200, &bytes, &d).unwrap().scope.allows("other"));
    v["capabilities"][1]["scope"] = json!({"mode":"assigned","resource_ids":[]});
    let expanded = decode(200, &bytes, &discover(&v)).unwrap();
    assert!(expanded.scope.allows("node-a"));
    let mut outside = fixture("collection");
    outside["scope"]["resource_ids"] = json!([]);
    assert_eq!(read(&outside).unwrap_err(), DecodeError::OutOfScope);
}

#[test]
fn membership_and_missing_samples_have_distinct_shapes() {
    let mut v = fixture("collection");
    let missing = json!({"status":"unavailable","source":"store","reason":"sample_missing"});
    v["observation"] = missing.clone();
    assert!(read(&v).is_err());
    v["coverage"] = json!("partial");
    v["reason"] = json!("source_partial");
    v["items"][0]["applied"] = json!({"observation":missing});
    let report = read(&v).unwrap();
    assert_eq!(report.coverage, Coverage::SourcePartial);
    assert!(
        report.items[0]
            .state
            .as_ref()
            .unwrap()
            .applied
            .publication
            .is_none()
    );
    v["items"][0]["applied"]["revision"] = json!(0);
    assert!(read(&v).is_err());
    for observation in [
        missing.clone(),
        fixture("collection")["items"][0]["verified"]["observation"].clone(),
    ] {
        v["items"][0] = json!({"resource_id":"node-a","observation":observation});
        assert!(read(&v).unwrap().items[0].state.is_none());
        v["items"][0]["owner_id"] = json!(null);
        assert!(read(&v).is_err());
        v["items"][0]["owner_id"] = json!("owner");
        assert!(read(&v).is_err());
    }
    v["items"][0] = json!({"resource_id":"node-a","observation":missing});
    v["coverage"] = json!("unavailable");
    v["reason"] = json!("source_unavailable");
    assert!(read(&v).is_err());
    v["items"] = json!([]);
    assert_eq!(read(&v).unwrap().coverage, Coverage::Unavailable);
    v["observation"]["status"] = json!("unsupported");
    v["observation"]["reason"] = json!("not_applicable");
    assert!(read(&v).is_err());
}

#[test]
fn only_baseline_omits_operation_id_and_numbers_are_bounded() {
    let mut v = fixture("collection");
    let stage = &mut v["items"][0]["desired"];
    stage.as_object_mut().unwrap().remove("operation_id");
    assert!(read(&v).is_err());
    v["items"][0]["desired"]["revision"] = json!(0);
    assert!(
        read(&v).unwrap().items[0]
            .state
            .as_ref()
            .unwrap()
            .desired
            .publication
            .as_ref()
            .unwrap()
            .operation_id
            .is_none()
    );
    for bad in [json!(null), json!("op-0")] {
        v["items"][0]["desired"]["operation_id"] = bad;
        assert!(read(&v).is_err());
    }
    const MAX: u64 = 9_007_199_254_740_991;
    let mut v = fixture("collection");
    v["items"][0]["ownership_epoch"] = json!(MAX);
    v["items"][0]["committed"]["ownership_epoch"] = json!(MAX);
    v["items"][0]["committed"]["revision"] = json!(MAX);
    assert!(read(&v).is_ok());
    for path in [
        "/items/0/ownership_epoch",
        "/items/0/committed/ownership_epoch",
        "/items/0/committed/revision",
    ] {
        for bad in [
            json!(0),
            json!(-1),
            json!(MAX + 1),
            json!(2.0),
            json!("2"),
            json!(null),
        ] {
            let mut changed = v.clone();
            *changed.pointer_mut(path).unwrap() = bad;
            assert!(read(&changed).is_err(), "{path}");
        }
    }
    let d = discover(&fixture("discovery"));
    for raw in ["1e0", "0.5", "18446744073709551617"] {
        let data = fixture("collection").to_string().replace(
            "\"ownership_epoch\":3",
            &format!("\"ownership_epoch\":{raw}"),
        );
        assert!(decode(200, data.as_bytes(), &d).is_err());
    }
}

#[test]
fn reject_misplaced_state_invalid_ids_and_future_samples() {
    let v = fixture("collection");
    for (path, bad) in [
        ("/items/0/mode", json!("other")),
        ("/items/0/owner_id", json!("")),
        ("/items/0/resource_id", json!("/")),
        ("/items/0/verified", json!(null)),
        ("/items/0/desired/ownership_epoch", json!(4)),
        ("/items/0/committed/operation_id", json!("not an id")),
        ("/items/0/applied/content_identity", json!(42)),
        ("/items/0/verified/observation/reason", json!("unknown")),
        ("/items/0/applied/observation/ttl_ms", json!(0)),
        ("/items/0/committed/observation/age_ms", json!(-1)),
    ] {
        let mut bad_row = v.clone();
        *bad_row.pointer_mut(path).unwrap() = bad;
        assert!(read(&bad_row).is_err(), "{path}");
    }
    for path in [
        "/observation",
        "/items/0/observation",
        "/items/0/applied/observation",
    ] {
        let mut future = v.clone();
        future.pointer_mut(path).unwrap()["sampled_at"] = json!("2024-02-29T12:00:01.001Z");
        assert!(read(&future).is_err(), "{path}");
    }
    for path in [
        "",
        "/identity",
        "/scope",
        "/items/0",
        "/items/0/desired/observation",
        "/items/0/verified",
    ] {
        let mut misplaced = v.clone();
        misplaced.pointer_mut(path).unwrap()["revision"] = json!(1);
        assert!(read(&misplaced).is_err(), "{path}");
    }
}

#[test]
fn identity_run_http_errors_and_existing_read_precedence() {
    let d = discover(&fixture("discovery"));
    let mut v = fixture("collection");
    for key in ["application_id", "group_id", "instance_id", "run_id"] {
        let mut wrong = v.clone();
        wrong["identity"][key] = json!("other");
        let expected = if key == "run_id" {
            DecodeError::RunChanged
        } else {
            DecodeError::IdentityMismatch
        };
        assert_eq!(read(&wrong).unwrap_err(), expected);
    }
    v["version"] = json!(2);
    assert!(read(&v).is_err());
    assert_eq!(
        decode(406, include_bytes!("management-v1/error.json"), &d).unwrap_err(),
        DecodeError::Remote {
            code: ErrorCode::UnsupportedVersion,
            request_id: "read.17".into()
        }
    );
    assert_eq!(
        decode(404, include_bytes!("management-v1/error.json"), &d).unwrap_err(),
        DecodeError::Invalid
    );
    let mut inventory: Value =
        serde_json::from_str(include_str!("management-v1/inventory.json")).unwrap();
    inventory["served_at"] = json!(false);
    inventory["scope"]["resource_ids"] = json!([]);
    assert_eq!(
        client::inventory(200, &to_vec(&inventory).unwrap(), &d.identity).unwrap_err(),
        DecodeError::OutOfScope
    );
}

#[test]
fn additive_fields_stay_bounded_and_keys_unique() {
    let d = discover(&fixture("discovery"));
    let mut v = fixture("collection");
    v["items"][0]["desired"]["extra"] = json!({"vendor": [1.5,null,"ok"]});
    assert!(read(&v).is_ok());
    let duplicate = v
        .to_string()
        .replace("\"vendor\":", r#""vendor":false,"v\u0065ndor":"#);
    assert_eq!(
        decode(200, duplicate.as_bytes(), &d).unwrap_err(),
        DecodeError::Invalid
    );
    let mut padded = to_vec(&v).unwrap();
    padded.resize(client::BODY_LIMIT, b' ');
    assert!(decode(200, &padded, &d).is_ok());
    padded.push(b' ');
    assert!(decode(200, &padded, &d).is_err());
    for _ in 0..16 {
        v["future"] = json!([v["future"]]);
    }
    assert!(read(&v).is_err());
    let mut v = fixture("collection");
    v["items"] = json!([v["items"][0], v["items"][0]]);
    assert!(read(&v).is_err());
    v["scope"] = json!({"mode":"all"});
    v["items"] = Value::Array(
        (0..=256)
            .map(|i| {
                json!({"resource_id":format!("id-{i}"),
        "observation":{"status":"unavailable","source":"node","reason":"sample_missing"}})
            })
            .collect(),
    );
    assert!(read(&v).is_err());
    v["items"].as_array_mut().unwrap().pop();
    assert_eq!(read(&v).unwrap().items.len(), 256);
}
