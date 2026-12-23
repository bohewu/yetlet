#![cfg(any(
    feature = "config-revision",
    all(feature = "config", not(target_arch = "wasm32"))
))]

use std::cell::Cell;

use yetlet::config::revision::{RevisionError, ScopedRevision, TypedIntent};

const SCOPE_A: &str = "0123456789abcdef0123456789abcdef";
const SCOPE_B: &str = "89abcdef0123456789abcdef01234567";

fn revision(scope: &str, generation: i64) -> ScopedRevision {
    ScopedRevision::new(scope, generation).unwrap()
}

#[test]
fn scoped_generations_validate_bounded_canonical_parts() {
    let first = ScopedRevision::new(SCOPE_A, 1).unwrap();
    assert_eq!(first.scope(), SCOPE_A);
    assert_eq!(first.generation(), 1);
    assert_eq!(ScopedRevision::parse_parts(SCOPE_A, "1"), Ok(first.clone()));
    assert_eq!(
        ScopedRevision::parse_parts(SCOPE_A, &i64::MAX.to_string()),
        Ok(revision(SCOPE_A, i64::MAX))
    );
    for invalid in [
        "",
        "0123456789abcdef0123456789abcde",
        "0123456789abcdef0123456789abcdeF",
        "0123456789abcde:0123456789abcdef",
        "PRIVATE_SCOPE_MARKER",
        &"a".repeat(1024),
    ] {
        let error = ScopedRevision::new(invalid, 1).unwrap_err();
        assert_eq!(error, RevisionError::InvalidScope);
        assert_eq!(error.to_string(), "invalid revision scope");
    }
    for invalid in [i64::MIN, -1, 0] {
        assert_eq!(
            ScopedRevision::new(SCOPE_A, invalid),
            Err(RevisionError::InvalidGeneration)
        );
    }
    for invalid in [
        "",
        "0",
        "01",
        "-1",
        "+1",
        " 1",
        "1 ",
        "１",
        "9223372036854775808",
        "999999999999999999999999999999",
        "PRIVATE_GENERATION_MARKER",
    ] {
        assert_eq!(
            ScopedRevision::parse_parts(SCOPE_A, invalid),
            Err(RevisionError::InvalidGeneration)
        );
    }
    assert_eq!(format!("{first:?}"), "ScopedRevision { .. }");
    assert_eq!(
        ScopedRevision::parse_parts("PRIVATE_SCOPE_MARKER", "1")
            .unwrap_err()
            .to_string(),
        "invalid revision scope"
    );
}

#[test]
fn scoped_generation_comparison_and_candidate_advancement_are_explicit() {
    let initial = revision(SCOPE_A, 4);
    let next = initial.checked_next().unwrap();
    assert_eq!(next.scope(), initial.scope());
    assert_eq!(next.generation(), 5);
    assert_eq!(initial.generation(), 4);
    assert_eq!(initial.check_current(&initial), Ok(()));
    assert_eq!(initial.check_current(&next), Err(RevisionError::Stale));
    assert_eq!(next.check_current(&initial), Err(RevisionError::Stale));
    assert_eq!(
        initial.check_current(&revision(SCOPE_B, 4)),
        Err(RevisionError::ScopeMismatch)
    );
    assert_eq!(
        revision(SCOPE_A, i64::MAX).checked_next(),
        Err(RevisionError::Exhausted)
    );
}

// An owned, non-Copy, non-Debug business value. Only an allowlisted field is
// projected by the comparison. The SDK does not require Serialize or Debug.
struct Settings {
    public_limit: u32,
    private_marker: String,
}

struct LimitChange {
    before: u32,
    after: u32,
}

#[test]
fn preview_holds_the_exact_intent_and_explicit_change_projection() {
    let base = revision(SCOPE_A, 7);
    let current = Settings {
        public_limit: 3,
        private_marker: "PRIVATE_CURRENT_MARKER".into(),
    };
    let proposed = Settings {
        public_limit: 8,
        private_marker: "PRIVATE_PROPOSED_MARKER".into(),
    };
    let called = Cell::new(0);
    let intent = TypedIntent::new(base.clone(), proposed);
    assert_eq!(intent.base_revision(), &base);
    assert_eq!(intent.proposed().public_limit, 8);
    assert_eq!(format!("{intent:?}"), "TypedIntent { .. }");
    let preview = intent
        .preview(&base, &current, |old, new| {
            called.set(called.get() + 1);
            LimitChange {
                before: old.public_limit,
                after: new.public_limit,
            }
        })
        .unwrap();
    assert_eq!(called.get(), 1);
    assert_eq!(preview.intent().base_revision(), &base);
    assert_eq!(preview.intent().proposed().public_limit, 8);
    assert_eq!(
        preview.intent().proposed().private_marker,
        "PRIVATE_PROPOSED_MARKER"
    );
    assert_eq!(preview.changes().before, 3);
    assert_eq!(preview.changes().after, 8);
    assert_eq!(format!("{preview:?}"), "Preview { .. }");
    assert_eq!(current.private_marker, "PRIVATE_CURRENT_MARKER");
    assert_eq!(preview.intent().check_current(&base), Ok(()));
    // The caller must repeat this comparison inside its transaction after approval.
    assert_eq!(
        preview
            .intent()
            .check_current(&base.checked_next().unwrap()),
        Err(RevisionError::Stale)
    );
}

#[test]
fn comparison_is_skipped_for_stale_or_cross_scope_plans() {
    let base = revision(SCOPE_A, 3);
    for (actual, error) in [
        (revision(SCOPE_A, 4), RevisionError::Stale),
        (revision(SCOPE_B, 3), RevisionError::ScopeMismatch),
    ] {
        let called = Cell::new(false);
        let preview = TypedIntent::new(base.clone(), 8).preview(&actual, &4, |_, _| {
            called.set(true);
        });
        assert_eq!(preview.unwrap_err(), error);
        assert!(!called.get());
    }
}

#[test]
fn debug_never_formats_caller_owned_projection_payload() {
    let base = revision(SCOPE_A, 1);
    let preview = TypedIntent::new(base.clone(), 3)
        .preview(&base, &2, |_, _| String::from("PRIVATE_PROJECTION_MARKER"))
        .unwrap();
    assert_eq!(preview.changes(), "PRIVATE_PROJECTION_MARKER");
    assert_eq!(format!("{preview:?}"), "Preview { .. }");
}
