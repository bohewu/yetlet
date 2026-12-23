#![cfg(not(target_arch = "wasm32"))]

use yetlet::audit::{AuditError, AuditEvent, AuditFields, AuditOutcome};

fn fields() -> AuditFields<'static> {
    AuditFields {
        actor: "local_operator",
        action: "change_limit",
        target: "policy",
        outcome: AuditOutcome::Committed,
        correlation: Some("0123456789abcdef0123456789abcdef:2"),
        recorded_at_unix_seconds: 1_700_000_000,
    }
}

#[test]
fn event_owns_validated_metadata_and_the_explicit_typed_payload() {
    struct Change {
        before: u32,
        after: u32,
    }
    let event = {
        let actor = String::from("local_operator");
        let correlation = String::from("0123456789abcdef0123456789abcdef:2");
        AuditEvent::new(
            AuditFields {
                actor: &actor,
                correlation: Some(&correlation),
                ..fields()
            },
            Change {
                before: 3,
                after: 8,
            },
        )
        .unwrap()
    };
    assert_eq!(event.fields(), fields());
    assert_eq!(event.payload().before, 3);
    assert_eq!(event.payload().after, 8);
    let absent = AuditFields {
        correlation: None,
        recorded_at_unix_seconds: -1,
        ..fields()
    };
    assert_eq!(AuditEvent::new(absent, ()).unwrap().fields(), absent);
}

#[test]
fn codes_and_correlation_accept_exact_boundaries_without_normalization() {
    let code = "A".repeat(64);
    let correlation = "b".repeat(128);
    let boundary = AuditFields {
        actor: &code,
        action: &code,
        target: &code,
        correlation: Some(&correlation),
        ..fields()
    };
    assert_eq!(AuditEvent::new(boundary, ()).unwrap().fields(), boundary);
    let minimum = AuditFields {
        actor: "A",
        action: "b",
        target: "9",
        correlation: Some("c"),
        ..fields()
    };
    assert_eq!(AuditEvent::new(minimum, ()).unwrap().fields(), minimum);
    let shop = AuditFields {
        actor: "Local.Operator-1",
        action: "set_checkout_limits",
        target: "checkout.limits",
        correlation: Some("0123456789abcdef0123456789abcdef/2"),
        ..fields()
    };
    assert_eq!(AuditEvent::new(shop, ()).unwrap().fields(), shop);
}

#[test]
fn invalid_and_unbounded_metadata_returns_field_specific_safe_errors() {
    let oversized_code = "a".repeat(65);
    for invalid in [
        "",
        "actor name",
        "a\n",
        "a\r",
        "a\t",
        "a\0",
        "é",
        "operator/one",
        "a:b",
        &oversized_code,
    ] {
        assert_eq!(
            AuditEvent::new(
                AuditFields {
                    actor: invalid,
                    ..fields()
                },
                ()
            )
            .unwrap_err(),
            AuditError::InvalidActor
        );
        assert_eq!(
            AuditEvent::new(
                AuditFields {
                    action: invalid,
                    ..fields()
                },
                ()
            )
            .unwrap_err(),
            AuditError::InvalidAction
        );
        assert_eq!(
            AuditEvent::new(
                AuditFields {
                    target: invalid,
                    ..fields()
                },
                ()
            )
            .unwrap_err(),
            AuditError::InvalidTarget
        );
    }
    let oversized_correlation = "x".repeat(129);
    for invalid in [
        "",
        "a b",
        "\r\n",
        "abc\0def",
        "測試",
        "x?token=secret",
        &oversized_correlation,
    ] {
        assert_eq!(
            AuditEvent::new(
                AuditFields {
                    correlation: Some(invalid),
                    ..fields()
                },
                ()
            )
            .unwrap_err(),
            AuditError::InvalidCorrelation
        );
    }
    let marker = "PRIVATE_ACTOR_MARKER\n";
    let error = AuditEvent::new(
        AuditFields {
            actor: marker,
            ..fields()
        },
        (),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "invalid audit actor code");
    assert!(!format!("{error:?} {error}").contains("PRIVATE_ACTOR_MARKER"));
}

#[test]
fn outcome_codes_distinguish_declared_dispositions_from_invalid_values() {
    for (outcome, code) in [
        (AuditOutcome::Committed, "committed"),
        (AuditOutcome::Rejected, "rejected"),
        (AuditOutcome::Failed, "failed"),
        (AuditOutcome::Unknown, "unknown"),
    ] {
        assert_eq!(outcome.as_str(), code);
        assert_eq!(AuditOutcome::parse(code), Ok(outcome));
        let selected = AuditFields {
            outcome,
            ..fields()
        };
        assert_eq!(AuditEvent::new(selected, ()).unwrap().fields(), selected);
    }
    for invalid in [
        "",
        "success",
        "COMMITTED",
        "unknown ",
        "PRIVATE_OUTCOME_MARKER",
    ] {
        let error = AuditOutcome::parse(invalid).unwrap_err();
        assert_eq!(error, AuditError::InvalidOutcome);
        assert_eq!(error.to_string(), "invalid audit outcome code");
    }
}

#[test]
fn readback_fields_compare_every_declared_fact_exactly() {
    let event = AuditEvent::new(fields(), ()).unwrap();
    for changed in [
        AuditFields {
            actor: "other_operator",
            ..fields()
        },
        AuditFields {
            action: "reset_limit",
            ..fields()
        },
        AuditFields {
            target: "other_policy",
            ..fields()
        },
        AuditFields {
            outcome: AuditOutcome::Failed,
            ..fields()
        },
        AuditFields {
            correlation: Some("0123456789abcdef0123456789abcdef/2"),
            ..fields()
        },
        AuditFields {
            correlation: None,
            ..fields()
        },
        AuditFields {
            recorded_at_unix_seconds: 1_700_000_001,
            ..fields()
        },
    ] {
        assert_ne!(event.fields(), changed);
    }
}

#[test]
fn wrapper_debug_never_formats_raw_metadata_or_caller_payload() {
    struct ApplicationPayload(String); // no Debug or Serialize requirement
    let raw = AuditFields {
        actor: "PRIVATE_ACTOR_MARKER",
        correlation: Some("PRIVATE_CORRELATION_MARKER"),
        ..fields()
    };
    let event = AuditEvent::new(raw, ApplicationPayload("PRIVATE_PAYLOAD_MARKER".into())).unwrap();
    assert_eq!(format!("{raw:?}"), "AuditFields { .. }");
    assert_eq!(format!("{event:?}"), "AuditEvent { .. }");
    assert_eq!(format!("{:?}", event.fields()), "AuditFields { .. }");
    assert_eq!(event.payload().0, "PRIVATE_PAYLOAD_MARKER");
}
