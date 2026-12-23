use super::*;
use serde_json::{json, to_value};

const SERVED: &str = "2030-01-01T00:00:01.000Z";
const SAMPLED: &str = "2030-01-01T00:00:00.000Z";

fn identity() -> Identity {
    Identity::new("app", "group", "node", "run-1").unwrap()
}

fn observed() -> Observation {
    Observation::observed("worker", SAMPLED, 1000, 1000).unwrap()
}

fn missing() -> Observation {
    Observation::unavailable("worker", UnavailableReason::ClockUnknown).unwrap()
}

fn unsupported() -> Observation {
    Observation::unsupported("worker", UnsupportedReason::NotApplicable).unwrap()
}

fn inventory(id: &str) -> Item {
    Item::inventory(id, observed(), Some("job"), None).unwrap()
}

fn collection(
    coverage: Coverage,
    membership: Observation,
    items: Vec<Item>,
) -> Result<Collection, Invalid> {
    Collection::new(
        identity(),
        SERVED,
        Scope::all(),
        coverage,
        membership,
        items,
    )
}

#[test]
fn versions_and_discovery_preserve_grants_and_identity() {
    let tuple =
        json!({"application_id":"app","group_id":"group","instance_id":"node","run_id":"run-1"});
    assert_eq!(
        to_value(Versions::new(identity(), [1, 65535]).unwrap()).unwrap(),
        json!({
            "identity":tuple, "supported_versions":[1,65535]
        })
    );
    let capabilities = vec![
        Capability::new(
            "inventory",
            [1],
            Scope::assigned(["self", "absent"]).unwrap(),
        )
        .unwrap(),
        Capability::new("example.extra", [2, 4], Scope::all()).unwrap(),
    ];
    assert_eq!(
        to_value(Discovery::new(identity(), SERVED, capabilities).unwrap()).unwrap(),
        json!({
            "identity":tuple, "version":1, "served_at":SERVED,
            "capabilities":[
                {"id":"inventory","versions":[1],"scope":{"mode":"assigned","resource_ids":["self","absent"]}},
                {"id":"example.extra","versions":[2,4],"scope":{"mode":"all"}}
            ]
        })
    );
}

#[test]
fn checked_discovery_limits() {
    for bad in ["", "-first", "bad/id", "é", &"a".repeat(65)] {
        assert!(Identity::new("app", "g", "i", bad).is_err());
        assert!(Scope::assigned([bad]).is_err());
        assert!(Observation::observed(bad, SAMPLED, 0, 1).is_err());
        assert!(ReadError::new(ErrorCode::Forbidden, bad).is_err());
    }
    assert!(Identity::new("A._-0", "g", "i", "x".repeat(64)).is_ok());
    for bad in [
        vec![],
        vec![0],
        vec![1, 1],
        vec![1, 3, 2],
        (1..=9).collect(),
    ] {
        assert!(Versions::new(identity(), &bad[..]).is_err());
        assert!(Capability::new("example.extra", bad, Scope::all()).is_err());
    }
    assert!(Versions::new(identity(), [2]).is_err());
    assert!(Versions::new(identity(), [1, 2, 3, 4, 5, 6, 7, 8]).is_ok());
    for baseline in ["inventory", "health", "resources"] {
        assert!(Capability::new(baseline, [1], Scope::all()).is_ok());
        assert!(Capability::new(baseline, [1, 2], Scope::all()).is_err());
    }
    assert!(Capability::new("extra", [2, 4], Scope::all()).is_err());
    let caps = (0..16)
        .map(|i| Capability::new(format!("example.{i}"), [1], Scope::all()).unwrap())
        .collect::<Vec<_>>();
    assert!(Discovery::new(identity(), SERVED, caps.clone()).is_ok());
    assert!(Discovery::new(identity(), SERVED, vec![caps[0].clone(); 2]).is_err());
    let mut excess = caps;
    excess.push(Capability::new("example.extra", [1], Scope::all()).unwrap());
    assert!(Discovery::new(identity(), SERVED, excess).is_err());
    assert!(Scope::assigned(["a", "a"]).is_err());
    assert!(Scope::assigned((0..128).map(|i| i.to_string())).is_ok());
    assert!(Scope::assigned((0..129).map(|i| i.to_string())).is_err());
}

#[test]
fn samples_validate_calendar_precision_and_bounds() {
    for bad in [
        "2030-01-01T00:00:00Z",
        "2030-01-01T00:00:00.00é",
        "2030-01-01T00:00:00.000z",
        "2030-13-01T00:00:00.000Z",
        "1900-02-29T00:00:00.000Z",
        "2030-04-31T00:00:00.000Z",
        "2030-01-00T00:00:00.000Z",
        "2030-01-01T24:00:00.000Z",
        "2030-01-01T23:60:00.000Z",
        "2030-01-01T23:59:60.000Z",
    ] {
        assert!(Observation::observed("clock", bad, 0, 1).is_err());
        assert!(Discovery::new(identity(), bad, vec![]).is_err());
    }
    for valid in [
        "0000-02-29T00:00:00.000Z",
        "2000-02-29T23:59:59.999Z",
        "2024-02-29T23:59:59.999Z",
    ] {
        assert!(Observation::observed("clock", valid, MAX_INTEGER, 86_400_000).is_ok());
    }
    for (age, ttl) in [(0, 0), (0, 86_400_001), (MAX_INTEGER + 1, 1)] {
        assert!(Observation::observed("clock", SAMPLED, age, ttl).is_err());
    }
}

#[test]
fn preserves_membership_and_row_samples_without_nulls() {
    let reply = collection(
        Coverage::Complete,
        observed(),
        vec![
            Item::inventory("c", unsupported(), None, None).unwrap(),
            Item::inventory("b", missing(), None, None).unwrap(),
            Item::inventory(
                "a",
                Observation::observed("jobs", SAMPLED, 2000, 10).unwrap(),
                Some("job"),
                Some("Demo"),
            )
            .unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(
        to_value(reply).unwrap(),
        json!({
            "version":1,"served_at":SERVED,"identity":identity(),"scope":{"mode":"all"},"coverage":"complete",
            "observation":{"source":"worker","status":"observed","sampled_at":SAMPLED,"age_ms":1000,"ttl_ms":1000},
            "items":[
                {"resource_id":"a","kind":"job","label":"Demo","observation":{"source":"jobs","status":"observed","sampled_at":SAMPLED,"age_ms":2000,"ttl_ms":10}},
                {"resource_id":"b","observation":{"source":"worker","status":"unavailable","reason":"clock_unknown"}},
                {"resource_id":"c","observation":{"source":"worker","status":"unsupported","reason":"not_applicable"}}
            ]
        })
    );
    assert_eq!(
        to_value(Item::health("a", observed(), Some(Health::Unknown)).unwrap()).unwrap(),
        json!({"resource_id":"a","observation":observed(),"health":"unknown"})
    );
    assert_eq!(
        to_value(Item::health("a", missing(), None).unwrap()).unwrap(),
        json!({"resource_id":"a","observation":missing()})
    );
}

#[test]
fn inventory_and_health_require_matching_values() {
    assert!(Item::inventory("a", observed(), None, None).is_err());
    assert!(Item::inventory("a", observed(), Some("!"), None).is_err());
    assert!(Item::inventory("a", missing(), Some("kind"), None).is_err());
    assert!(Item::inventory("a", unsupported(), None, Some("extra")).is_err());
    assert!(Item::inventory("a", observed(), Some("k"), Some(&"é".repeat(64))).is_ok());
    for bad in ["line\nbreak", "\u{0080}", &"é".repeat(65)] {
        assert!(Item::inventory("a", observed(), Some("k"), Some(bad)).is_err());
    }
    assert!(Item::health("a", observed(), None).is_err());
    assert!(Item::health("a", missing(), Some(Health::Unknown)).is_err());
}

#[test]
fn membership_coverage_and_keys_must_agree() {
    use Coverage::*;
    for coverage in [Complete, SourcePartial, LimitReached, Unavailable] {
        assert!(collection(coverage, unsupported(), vec![]).is_err());
    }
    assert!(collection(Complete, missing(), vec![]).is_err());
    assert!(collection(Unavailable, observed(), vec![]).is_err());
    assert!(collection(Unavailable, missing(), vec![inventory("a")]).is_err());
    assert!(collection(Complete, observed(), vec![]).is_ok());
    for (coverage, expected, reason) in [
        (SourcePartial, "partial", "source_partial"),
        (LimitReached, "partial", "limit_reached"),
        (Unavailable, "unavailable", "source_unavailable"),
    ] {
        let reply = collection(coverage, missing(), vec![])
            .unwrap()
            .with_limit(0);
        assert_eq!(
            to_value(reply).unwrap(),
            json!({
                "version":1,"identity":identity(),"served_at":SERVED,"scope":{"mode":"all"},
                "coverage":expected,"reason":reason,"observation":missing(),"items":[]
            })
        );
    }
    let health = Item::health("b", observed(), Some(Health::Healthy)).unwrap();
    assert!(collection(Complete, observed(), vec![inventory("a"), health.clone()]).is_err());
    assert!(collection(Complete, observed(), vec![health.clone(), health]).is_err());
    let scope = Scope::assigned(["a", "absent"]).unwrap();
    assert!(
        Collection::new(
            identity(),
            SERVED,
            scope.clone(),
            Complete,
            observed(),
            vec![inventory("a")]
        )
        .is_ok()
    );
    assert!(
        Collection::new(
            identity(),
            SERVED,
            scope,
            Complete,
            observed(),
            vec![inventory("self")]
        )
        .is_err()
    );
}

#[test]
fn checks_all_keys_then_truncates_in_order() {
    let mut rows = (0..257)
        .rev()
        .map(|i| inventory(&format!("r{i:03}")))
        .collect::<Vec<_>>();
    let reply = collection(Coverage::Complete, observed(), rows.clone()).unwrap();
    let output = to_value(reply).unwrap();
    assert_eq!(output["coverage"], "partial");
    assert_eq!(output["reason"], "limit_reached");
    assert_eq!(output["items"].as_array().unwrap().len(), 256);
    assert_eq!(output["items"][0]["resource_id"], "r000");
    assert_eq!(output["items"][255]["resource_id"], "r255");
    rows.push(inventory("r256"));
    assert!(collection(Coverage::Complete, observed(), rows).is_err());
    let reply = collection(
        Coverage::Complete,
        observed(),
        vec![inventory("b"), inventory("a")],
    )
    .unwrap();
    assert_eq!(
        to_value(reply.clone().with_limit(2)).unwrap()["coverage"],
        "complete"
    );
    let limited = to_value(reply.with_limit(1)).unwrap();
    assert_eq!(limited["reason"], "limit_reached");
    assert_eq!(limited["items"], json!([inventory("a")]));
}

#[test]
fn metrics_check_values_and_per_resource_completeness() {
    use Metric::*;
    let usage = |value, window| Item::resource("a", CpuUsageMillicores, observed(), value, window);
    for (value, window) in [
        (None, Some(1)),
        (Some(0), None),
        (Some(0), Some(0)),
        (Some(0), Some(MAX_INTEGER + 1)),
        (Some(MAX_INTEGER + 1), Some(1)),
    ] {
        assert!(usage(value, window).is_err());
    }
    assert!(Item::resource("a", MemoryUsedBytes, observed(), Some(0), Some(1)).is_err());
    assert!(Item::resource("a", CpuUsageMillicores, missing(), None, Some(1)).is_err());
    assert!(Item::resource("a", MemoryUsedBytes, unsupported(), Some(0), None).is_err());
    let mut rows = vec![usage(Some(0), Some(MAX_INTEGER)).unwrap()];
    assert!(collection(Coverage::Complete, observed(), rows.clone()).is_err());
    assert!(collection(Coverage::SourcePartial, missing(), rows.clone()).is_ok());
    for metric in [MemoryUsedBytes, MemoryLimitBytes, CpuLimitMillicores] {
        rows.push(Item::resource("a", metric, unsupported(), None, None).unwrap());
    }
    let reply = collection(Coverage::Complete, observed(), rows.clone()).unwrap();
    assert_eq!(
        to_value(reply).unwrap()["items"],
        json!([
            {"resource_id":"a","metric":"cpu_limit_millicores","observation":unsupported()},
            {"resource_id":"a","metric":"cpu_usage_millicores","observation":observed(),"window_ms":MAX_INTEGER,"value":0},
            {"resource_id":"a","metric":"memory_limit_bytes","observation":unsupported()},
            {"resource_id":"a","metric":"memory_used_bytes","observation":unsupported()}
        ])
    );
    rows.push(rows[0].clone());
    assert!(collection(Coverage::SourcePartial, observed(), rows.clone()).is_err());
    rows[4] = Item::resource("b", CpuLimitMillicores, missing(), None, None).unwrap();
    assert!(collection(Coverage::Complete, observed(), rows).is_err());
}

#[test]
fn errors_are_opaque_and_have_fixed_http_semantics() {
    use ErrorCode::*;
    for (code, wire, status, retryable) in [
        (InvalidRequest, "invalid_request", 400, false),
        (Unauthenticated, "unauthenticated", 401, false),
        (Forbidden, "forbidden", 403, false),
        (RouteNotFound, "route_not_found", 404, false),
        (UnsupportedCapability, "unsupported_capability", 404, false),
        (MethodNotAllowed, "method_not_allowed", 405, false),
        (UnsupportedVersion, "unsupported_version", 406, false),
        (RateLimited, "rate_limited", 429, true),
        (InternalError, "internal_error", 500, true),
        (Unavailable, "unavailable", 503, true),
    ] {
        assert_eq!(code.status(), status);
        assert_eq!(code.retryable(), retryable);
        assert_eq!(
            to_value(ReadError::new(code, "req-1").unwrap()).unwrap(),
            json!({
                "error":{"code":wire,"request_id":"req-1","retryable":retryable}
            })
        );
    }
}
