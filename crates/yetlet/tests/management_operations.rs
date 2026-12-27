#![cfg(feature = "management-operations")]

use serde_json::{Value, json, to_value};
use yetlet::management::v1::{Identity, client, operations::*};

fn fixture(name: &str) -> Value {
    let all: Value = serde_json::from_str(include_str!("management-v1/operations.json")).unwrap();
    all[name].clone()
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn now() -> Timing {
    Timing::new("2024-03-01T00:00:05.000Z", 10_000).unwrap()
}

fn identity(run: &str) -> Identity {
    Identity::new("shop", "blue", "node", run).unwrap()
}
fn target() -> Target {
    Target::new("example.settings", "apply", 1, "node-a").unwrap()
}
fn initial() -> Discovery {
    discovery(
        200,
        &bytes(&fixture("discovery")),
        &identity("run-1"),
        now(),
    )
    .unwrap()
}
fn request() -> Request {
    Request::parse(&bytes(&fixture("preview_request"))).unwrap()
}
fn preview() -> Preview {
    initial()
        .preview(
            200,
            &bytes(&fixture("preview")),
            &target(),
            &request(),
            now(),
        )
        .unwrap()
}

#[test]
fn admission_duplicate_and_recovery_are_separate() -> Result<(), Error> {
    let d = initial();
    let p = preview();
    assert_eq!(p.fields()["color"], request().parameters()["color"]);
    assert_eq!(to_value(request()).unwrap(), fixture("preview_request"));
    let c = p.confirm(&d, &request(), "op-8", now())?;
    assert_eq!(to_value(&c).unwrap(), fixture("submit_request"));
    let reply = bytes(&fixture("receipt"));
    let Admission::New(old) = d.submit(202, &reply, &c, now())? else {
        panic!()
    };
    assert_eq!(old.state(), State::Succeeded);
    assert_eq!(old.effect()?, Some(Effect::Committed));
    assert!(matches!(
        d.submit(200, &reply, &c, now())?,
        Admission::Duplicate(_)
    ));
    assert!(d.submit(201, &reply, &c, now()).is_err());
    assert!(
        d.submit(202, &bytes(&fixture("preview")), &c, now())
            .is_err()
    );
    let next = discovery(200, &bytes(&fixture("recovery")), &identity("run-2"), now())?;
    assert!(next.allows_status(&target()));
    assert!(!next.allows_submit(&target()));
    assert_eq!(
        p.confirm(&next, &request(), "op-8", now()).unwrap_err(),
        Error::RunChanged
    );
    let status = bytes(&fixture("status"));
    let op = Operation::new(&identity("run-1"), &target(), "op-8")?;
    for prior in [None, Some(&old)] {
        let recovered = next.status(200, &status, &op, prior, now())?;
        assert_eq!(recovered.operation().initiator().run_id(), "run-1");
        assert_eq!(recovered.serving().run_id(), "run-2");
        assert_eq!(recovered.result(), old.result());
    }
    assert!(next.status(200, &reply, &op, None, now()).is_err());
    assert!(next.status(202, &status, &op, None, now()).is_err());
    assert!(d.status(200, &status, &op, None, now()).is_err());
    Ok(())
}

#[test]
fn only_exact_scoped_action_grants_count() {
    let decode = |v: &Value| discovery(200, &bytes(v), &identity("run-1"), now());
    let mut v = fixture("discovery");
    let grant = v["operations"][0].clone();
    let d = decode(&v).unwrap();
    assert!(d.allows_submit(&target()));
    assert!(d.operations()[0].status_scope().allows("node-b"));
    assert!(!d.allows_submit(&Target::new("example.settings", "apply", 1, "node-b").unwrap()));
    for bad in [
        json!(null),
        json!([grant, grant]),
        json!(vec![grant.clone(); 17]),
        json!([[]]),
    ] {
        v["operations"] = bad;
        assert!(decode(&v).is_err());
        assert!(client::discovery(200, &bytes(&v), &identity("run-1")).is_ok());
    }
    v["operations"] = json!([grant]);
    for (field, bad) in [
        ("extension_id", json!("bare")),
        ("action_id", json!("/")),
        ("action_version", json!(0)),
        ("action_version", json!(65536)),
        ("action_version", json!(1.0)),
        ("status_scope", json!(null)),
        ("submit_scope", json!(null)),
        ("status_scope", json!({"mode":"assigned","resource_ids":[]})),
        (
            "submit_scope",
            json!({"mode":"all","resource_ids":["node-a"]}),
        ),
        (
            "submit_scope",
            json!({"mode":"assigned","resource_ids":["node-a","node-a"]}),
        ),
    ] {
        let mut bad_v = v.clone();
        bad_v["operations"][0][field] = bad;
        assert!(decode(&bad_v).is_err(), "{field}");
    }
    v["operations"][0]
        .as_object_mut()
        .unwrap()
        .remove("status_scope");
    assert!(decode(&v).is_err());
    v["operations"] = json!([grant]);
    v["operations"][0]["action_version"] = json!(2);
    assert!(!decode(&v).unwrap().allows_submit(&target()));
    v.as_object_mut().unwrap().remove("operations");
    v["capabilities"] = json!([{"id":"example.settings","versions":[1],"scope":{"mode":"all"}}]);
    assert!(decode(&v).unwrap().operations().is_empty());
    assert!(
        decode(&v)
            .unwrap()
            .preview(
                200,
                &bytes(&fixture("preview")),
                &target(),
                &request(),
                now()
            )
            .is_err()
    );
}

#[test]
fn confirmation_requires_reviewed_input_and_unexpired_current_binding() {
    let d = initial();
    let p = preview();
    for key in ["parameters", "preconditions"] {
        let mut changed = fixture("preview_request");
        changed[key] = json!({});
        assert!(
            p.confirm(
                &d,
                &Request::parse(&bytes(&changed)).unwrap(),
                "op-8",
                now()
            )
            .is_err()
        );
    }
    assert!(p.confirm(&d, &request(), "different", now()).is_err());
    for t in [
        Timing::new("2024-03-01T00:04:59.500Z", 400_000),
        Timing::new("2024-03-01T00:00:05.000Z", 5500),
    ] {
        assert_eq!(
            p.confirm(&d, &request(), "op-8", t.unwrap()).unwrap_err(),
            Error::Stale
        );
    }
    let mut narrow = fixture("discovery");
    narrow["operations"][0]
        .as_object_mut()
        .unwrap()
        .remove("submit_scope");
    let status_only = discovery(200, &bytes(&narrow), &identity("run-1"), now()).unwrap();
    assert_eq!(
        p.confirm(&status_only, &request(), "op-8", now())
            .unwrap_err(),
        Error::OutOfScope
    );
    assert!(Request::parse(&bytes(&fixture("submit_request"))).is_err());
    assert!(Request::parse(br#"{"parameters":[],"preconditions":{}}"#).is_err());
    assert!(Request::parse(br#"{"parameters":{"x":1,"x":2},"preconditions":{}}"#).is_err());
}

#[test]
fn preview_checks_complete_target_phase_times_and_parser_limits() {
    let d = initial();
    let decode = |data: &[u8]| d.preview(200, data, &target(), &request(), now());
    let mut v = fixture("preview");
    v["future"] = json!({"x":[1,true,null]});
    assert!(decode(&bytes(&v)).is_ok());
    assert!(
        d.preview(202, &bytes(&v), &target(), &request(), now())
            .is_err()
    );
    for (key, value) in [
        ("version", json!(2)),
        ("extension_id", json!("other.ns")),
        ("action_id", json!("stop")),
        ("resource_id", json!("node-b")),
        ("action_version", json!(2)),
        ("operation_id", json!("!")),
        ("preview", json!(null)),
        ("status", json!("accepted")),
        ("result", json!({})),
        ("confirm", json!(true)),
        ("expires_at", json!("2024-03-01T00:04:59.501Z")),
        ("expires_at", json!("2024-02-29T23:59:59.500Z")),
        ("served_at", json!("2024-03-01T00:00:05.001Z")),
        ("served_at", json!("2023-02-29T23:59:59.500Z")),
    ] {
        let mut changed = v.clone();
        changed[key] = value;
        assert!(decode(&bytes(&changed)).is_err(), "{key}");
    }
    for key in [
        "application_id",
        "group_id",
        "instance_id",
        "run_id",
        "status",
    ] {
        let mut changed = v.clone();
        changed["identity"][key] = json!("other");
        assert!(decode(&bytes(&changed)).is_err());
    }
    let duplicate = v.to_string().replace("\"x\":", "\"x\":1,\"x\":");
    assert!(decode(duplicate.as_bytes()).is_err());
    for _ in 0..16 {
        v["future"] = json!([v["future"]]);
    }
    assert!(decode(&bytes(&v)).is_err());
    let mut large = bytes(&fixture("preview"));
    large.resize(client::BODY_LIMIT, b' ');
    assert!(decode(&large).is_ok());
    large.push(b' ');
    assert!(decode(&large).is_err());
}

#[test]
fn receipts_require_ordered_phase_fields_and_opt_in_effect_validation() {
    let d = initial();
    let p = preview();
    let read = |v: &Value| d.status(200, &bytes(v), p.operation(), None, now());
    for (key, value) in [
        ("status", json!("complete")),
        ("status", json!("accepted")),
        ("status", json!("indeterminate")),
        ("preview", json!({})),
        ("expires_at", json!(null)),
        ("result", json!(null)),
        ("result", json!([])),
        ("receipt_expires_at", json!("2024-03-01T00:00:05.000Z")),
        ("receipt_expires_at", json!(null)),
        ("submitted_at", json!("2024-03-01T00:00:02.001Z")),
        ("updated_at", json!("2024-03-01T00:00:02.001Z")),
        ("operation_id", json!("op-9")),
        ("resource_id", json!("node-b")),
    ] {
        let mut v = fixture("receipt");
        v[key] = value;
        assert!(read(&v).is_err(), "{key}");
    }
    let mut v = fixture("receipt");
    for effect in ["none", "partial", "unknown", "other"] {
        v["result"]["effect"] = json!(effect);
        assert!(read(&v).unwrap().effect().is_err());
    }
    for state in ["failed", "cancelled"] {
        v["status"] = json!(state);
        for (name, effect) in [("none", Effect::None), ("partial", Effect::Partial)] {
            v["result"]["effect"] = json!(name);
            assert_eq!(read(&v).unwrap().effect(), Ok(Some(effect)));
        }
    }
    v.as_object_mut().unwrap().remove("receipt_expires_at");
    assert!(read(&v).is_err());
    v["status"] = json!("indeterminate");
    v["result"] = json!({"reason":"unknown"});
    assert!(read(&v).unwrap().effect().is_err());
    v["result"] = json!({"effect":"unknown"});
    assert_eq!(read(&v).unwrap().effect(), Ok(Some(Effect::Unknown)));
    v.as_object_mut().unwrap().remove("result");
    assert!(read(&v).is_err());
    v["status"] = json!("running");
    assert_eq!(read(&v).unwrap().effect(), Ok(None));
}

#[test]
fn prior_receipt_correlates_the_whole_operation_and_prevents_regression() {
    let d = initial();
    let p = preview();
    let op = p.operation();
    let read = |v: &Value, prior: Option<&Receipt>| d.status(200, &bytes(v), op, prior, now());
    let terminal = fixture("receipt");
    let done = read(&terminal, None).unwrap();
    for (key, value) in [
        ("status", json!("failed")),
        ("submitted_at", json!("2024-03-01T00:00:00.000Z")),
        ("result", json!({"effect":"none"})),
    ] {
        let mut changed = terminal.clone();
        changed[key] = value;
        assert!(read(&changed, Some(&done)).is_err());
    }
    let mut other = terminal.clone();
    other["resource_id"] = json!("node-b");
    let key = Operation::new(
        &identity("run-1"),
        &Target::new("example.settings", "apply", 1, "node-b").unwrap(),
        "op-8",
    )
    .unwrap();
    assert!(d.status(200, &bytes(&other), &key, None, now()).is_ok());
    assert!(
        d.status(200, &bytes(&other), &key, Some(&done), now())
            .is_err()
    );
    let mut v = terminal.clone();
    v.as_object_mut().unwrap().remove("receipt_expires_at");
    v["status"] = json!("indeterminate");
    let unknown = read(&v, None).unwrap();
    assert!(read(&terminal, Some(&unknown)).is_ok());
    v.as_object_mut().unwrap().remove("result");
    v["status"] = json!("running");
    assert!(read(&v, Some(&unknown)).is_err());
    assert!(read(&v, Some(&done)).is_err());
    let running = read(&v, None).unwrap();
    v["updated_at"] = json!("2024-03-01T00:00:01.500Z");
    assert!(read(&v, Some(&running)).is_err());
    v["updated_at"] = terminal["updated_at"].clone();
    v["status"] = json!("accepted");
    assert!(read(&v, Some(&running)).is_err());
    let accepted = read(&v, None).unwrap();
    assert!(read(&terminal, Some(&accepted)).is_ok());
}

#[test]
fn action_errors_check_code_request_id_retryability_and_status() {
    let d = initial();
    let p = preview();
    let error = |status, v: &Value| {
        d.status(status, &bytes(v), p.operation(), None, now())
            .unwrap_err()
    };
    for (code, status, retryable) in [
        (ErrorCode::OperationNotFound, 404, false),
        (ErrorCode::Forbidden, 403, false),
        (ErrorCode::OperationConflict, 409, false),
        (ErrorCode::PreviewExpired, 409, false),
        (ErrorCode::PreconditionFailed, 409, false),
        (ErrorCode::Unavailable, 503, true),
        (ErrorCode::RateLimited, 429, true),
    ] {
        let mut v = fixture("error");
        v["error"]["code"] = json!(code);
        v["error"]["retryable"] = json!(retryable);
        assert_eq!(
            error(status, &v),
            Error::Remote {
                code,
                request_id: "req-1".into(),
                retryable
            }
        );
        assert_eq!(error(400, &v), Error::Invalid);
        v["error"]["retryable"] = json!(!retryable);
        assert_eq!(error(status, &v), Error::Invalid);
    }
    for (key, bad) in [
        ("code", "unfamiliar"),
        ("request_id", "!"),
        ("detail", "unexpected"),
    ] {
        let mut v = fixture("error");
        v["error"][key] = json!(bad);
        assert_eq!(error(404, &v), Error::Invalid);
    }
}

#[test]
fn confirmation_never_compares_rounded_numeric_inputs() -> Result<(), Error> {
    let parse = |parameter: &str, condition: &str| {
        let body =
            r#"{"parameters":{"nested":[{"value":PARAM}]},"preconditions":{"nested":[COND]}}"#
                .replace("PARAM", parameter)
                .replace("COND", condition);
        Request::parse(body.as_bytes())
    };
    for token in [
        "1.0",
        "1.00000000000000001",
        "0.0",
        "1e-400",
        "1E+1",
        "-0",
        "9007199254740992",
        "-9007199254740992",
        "18446744073709551616",
        "18446744073709551617",
    ] {
        assert_eq!(parse(token, "0"), Err(Error::Invalid), "{token}");
        assert_eq!(parse("0", token), Err(Error::Invalid), "{token}");
    }

    let max = "9007199254740991";
    let min = "-9007199254740991";
    let original = parse(max, min)?;
    let d = initial();
    let p = d.preview(
        200,
        &bytes(&fixture("preview")),
        &target(),
        &original,
        now(),
    )?;
    p.confirm(&d, &original, "op-8", now())?;
    for changed in [
        parse("9007199254740990", min)?,
        parse(max, "-9007199254740990")?,
    ] {
        assert_eq!(
            p.confirm(&d, &changed, "op-8", now()).unwrap_err(),
            Error::Mismatch
        );
    }
    let quoted = r#""1.0 \"1e-400\" 18446744073709551617\\""#;
    let request = parse(quoted, r#""-0""#)?;
    assert_eq!(
        request.parameters()["nested"][0]["value"],
        "1.0 \"1e-400\" 18446744073709551617\\"
    );
    assert_eq!(request.preconditions()["nested"][0], "-0");
    assert!(parse(quoted, "1.0").is_err());
    Ok(())
}
