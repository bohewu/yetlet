use super::*;
use serde_json::{Value, json};
use std::{
    fmt,
    sync::{Arc, Mutex},
    time::SystemTime,
};
use tracing::{info, info_span, subscriber::with_default};
use tracing_subscriber::prelude::*;

const POLICY: FieldPolicy = FieldPolicy {
    targets: &["service"],
    events: &["processed"],
    fields: &[
        "value",
        "count",
        "ok",
        "duration",
        "request_id",
        "trace_id",
        "span_id",
    ],
};

fn identity() -> LogIdentity {
    LogIdentity::new("app", "instance", "run-1").unwrap()
}

fn collect(limits: RecordLimits, emit: impl FnOnce()) -> (Vec<Value>, CaptureSnapshot) {
    let records = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&records);
    let (layer, status) = LoggingLayer::new(identity(), limits, POLICY, move |line| {
        assert_eq!(line.last(), Some(&b'\n'));
        assert!(!line[..line.len() - 1].contains(&b'\n'));
        let text = std::str::from_utf8(&line).unwrap();
        assert!(!text.contains("PRIVATE"));
        captured
            .lock()
            .unwrap()
            .push(serde_json::from_str(text).unwrap());
    })
    .unwrap();
    with_default(tracing_subscriber::registry().with(layer), emit);
    let snapshot = status.snapshot();
    assert!(!format!("{snapshot:?}").contains("PRIVATE"));
    (
        Arc::into_inner(records).unwrap().into_inner().unwrap(),
        snapshot,
    )
}

#[test]
fn envelope_and_explicit_correlation_only() {
    let now = || {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    };
    let before = now();
    let (records, status) = collect(RecordLimits::default(), || {
        let _span = info_span!(target: "service", "local").entered();
        info!(name: "processed", target: "service", value = "héllo\nworld", count = -3_i64, ok = true, duration = 2.5);
        info!(target: "service", event = "processed", request_id = 42_u64, trace_id = "0123456789abcdef0123456789abcdef", span_id = "1234567890abcdef");
    });
    assert_eq!(status, CaptureSnapshot::default());
    assert_eq!(records.len(), 2);
    let timestamp = records[0]["timestamp_unix_ms"].as_u64().unwrap();
    assert!((before..=now()).contains(&u128::from(timestamp)));
    assert_eq!(
        records[0],
        json!({
            "version": 1, "timestamp_unix_ms": timestamp, "application": "app", "instance": "instance", "run": "run-1",
            "severity": "INFO", "component": "service", "event": "processed",
            "attributes": {"value":"héllo\nworld", "count":-3, "ok":true, "duration":2.5}
        })
    );
    assert_eq!(records[1]["request_id"], 42);
    assert_eq!(records[1]["trace_id"], "0123456789abcdef0123456789abcdef");
    assert_eq!(records[1]["span_id"], "1234567890abcdef");
    assert_eq!(records[1]["attributes"], json!({}));
}

#[test]
fn event_nearest_ancestor_and_depth_take_precedence() {
    let limits = RecordLimits {
        max_depth: 2,
        ..Default::default()
    };
    let (records, status) = collect(limits, || {
        let _outer = info_span!(target:"service", "outer", ok = false).entered();
        let _middle = info_span!(target:"service", "middle", value = "middle", count = 1).entered();
        let child = info_span!(target:"service", "child", value = "near", request_id = tracing::field::Empty);
        child.record("request_id", "req-1");
        info!(target:"service", parent:&child, event = "processed");
        child.in_scope(|| info!(target:"service", event = "processed", value = "event"));
        info!(target:"service", parent:None, event = "processed");
    });
    assert_eq!(records.len(), 3);
    assert_eq!(records[0]["attributes"], json!({"value":"near","count":1}));
    assert_eq!(records[0]["request_id"], "req-1");
    assert_eq!(records[1]["attributes"], json!({"value":"event","count":1}));
    assert_eq!(records[2]["attributes"], json!({}));
    assert_eq!(status.omitted_context, 2);
}

#[test]
fn span_capacity_is_released_on_close_and_unapproved_context_is_absent() {
    let limits = RecordLimits {
        max_spans: 1,
        ..Default::default()
    };
    let (records, status) = collect(limits, || {
        {
            let _first = info_span!(target:"service", "first", value = "first").entered();
            info!(target:"service", event = "processed");
            let _second = info_span!(target:"service", "second", value = "second").entered();
            info!(target:"service", event = "processed");
        }
        let _unapproved =
            info_span!(target:"other", "other", count = 5, value = "PRIVATE").entered();
        let _reused = info_span!(target:"service", "third", value = "third").entered();
        info!(target:"service", event = "processed");
    });
    assert_eq!(status.omitted_context, 1);
    assert_eq!(records[0]["attributes"]["value"], "first");
    assert_eq!(records[1]["attributes"], json!({}));
    assert_eq!(records[2]["attributes"], json!({"value":"third"}));
}

#[test]
fn exact_field_count_utf8_and_combined_span_limits() {
    let limits = RecordLimits {
        max_fields: 1,
        max_field_bytes: 4,
        ..Default::default()
    };
    let (records, status) = collect(limits, || {
        info!(target:"service", event = "processed", value = "éé");
        info!(target:"service", event = "processed", value = "ééx");
        info!(target:"service", event = "processed", value = "ok", count = 1);
        let span =
            info_span!(target:"service", "one", value = "span", count = tracing::field::Empty);
        span.in_scope(|| {
            info!(target:"service", event = "processed", value = "over");
            info!(target:"service", event = "processed", count = 1);
            span.record("count", 2);
            info!(target:"service", event = "processed");
        });
    });
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["attributes"]["value"], "éé");
    assert_eq!(records[1]["attributes"]["value"], "over");
    assert_eq!(status.oversized, 4);
}

#[test]
fn encoded_limit_counts_escapes_and_final_newline() {
    let config = record::Config {
        identity: identity(),
        limits: RecordLimits::default(),
        policy: POLICY,
    };
    let encode = |config: &record::Config| {
        let mut fields = serde_json::Map::new();
        fields.insert("value".into(), "\n\"".into());
        config.encode("service", "processed", "WARN", 1_800_000_000_000, fields)
    };
    let line = encode(&config).ok().unwrap();
    let mut config = config;
    config.limits.max_record_bytes = line.len();
    assert_eq!(encode(&config).ok().unwrap(), line);
    config.limits.max_record_bytes -= 1;
    assert!(matches!(encode(&config), Err(record::Rejection::Oversized)));
}

#[test]
fn prepare_validates_names_metadata_and_impossible_budgets() {
    assert!(LogIdentity::new("", "valid", "valid").is_err());
    assert!(LogIdentity::new("app", "not an id", "valid").is_err());
    let limits = RecordLimits {
        max_metadata_bytes: 10,
        ..Default::default()
    };
    let prepare = |limits, policy| LoggingLayer::new(identity(), limits, policy, |_| {});
    assert!(prepare(limits, POLICY).is_ok());
    for fields in [
        &["message"][..],
        &["application"][..],
        &["event"][..],
        &["abcdefghijk"][..],
    ] {
        assert!(matches!(
            prepare(limits, FieldPolicy { fields, ..POLICY }),
            Err(CaptureError::InvalidPolicy)
        ));
    }
    for limits in [
        RecordLimits {
            max_fields: 0,
            ..limits
        },
        RecordLimits {
            max_record_bytes: 1,
            ..limits
        },
        RecordLimits {
            max_field_bytes: usize::MAX,
            ..limits
        },
        RecordLimits {
            max_spans: usize::MAX,
            ..limits
        },
        RecordLimits {
            max_depth: 0,
            ..limits
        },
    ] {
        assert!(matches!(
            prepare(limits, POLICY),
            Err(CaptureError::InvalidLimits)
        ));
    }
    let (records, status) = collect(limits, || {
        info!(target:"service", event = "0123456789");
        info!(target:"service", event = "01234567890");
    });
    assert!(records.is_empty());
    assert_eq!(status.invalid, 1);
    assert_eq!(status.oversized, 1);
}

#[test]
fn invalid_fields_and_reserved_metadata_rejected_before_admission() {
    let (records, status) = collect(RecordLimits::default(), || {
        info!(target:"service", value = "no-name");
        info!(target:"service", event = "PRIVATE");
        info!(target:"service", event = "processed", component = "another");
        info!(target:"service", event = "processed", version = 4);
        info!(target:"service", event = "processed", request_id = "x y");
        info!(target:"service", event = "processed", trace_id = "00000000000000000000000000000000");
        info!(target:"service", event = "processed", span_id = "67890");
        info!(target:"service", event = "processed", span_id = "1234567890abcdez");
        info!(target:"service", event = "processed", value = u128::MAX);
        info!(target:"service", event = "processed", duration = f64::NAN);
        info!(target:"service", event = "processed", duration = f64::INFINITY);
        let _bad = info_span!(target:"service", "bad", application = "PRIVATE").entered();
        info!(target:"service", event = "processed");
    });
    assert!(records.is_empty());
    assert_eq!(status.invalid, 12);
}

#[test]
fn no_private_payloads_or_arbitrary_formatting_and_scoped_suppression() {
    struct Private;
    impl fmt::Debug for Private {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("debug invoked")
        }
    }
    impl fmt::Display for Private {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("display invoked")
        }
    }
    let (records, status) = collect(RecordLimits::default(), || {
        info!(target:"other", event = "processed", value = "PRIVATE");
        info!(target:"service", event = "processed", value = ?Private);
        info!(target:"service", event = "processed", value = %Private);
        info!(target:"service", event = "processed", value = &std::io::Error::other("PRIVATE") as &dyn std::error::Error);
        capture::suppress_capture(|| {
            capture::suppress_capture(
                || info!(target:"service", event = "processed", value = "PRIVATE"),
            );
            info!(target:"service", event = "processed", value = "PRIVATE");
        });
        info!(target:"service", event = "processed", value = "safe", password = 0_u64, headers = ?Private, cookie = "PRIVATE", query = "PRIVATE", body = "PRIVATE", "PRIVATE {}", Private);
    });
    assert_eq!(status.invalid, 3);
    assert_eq!(records.len(), 1);
    assert!(records[0].get("password").is_none());
    assert!(records[0]["attributes"].get("password").is_none());
    assert_eq!(records[0]["attributes"], json!({"value":"safe"}));
}
