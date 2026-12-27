#![cfg(feature = "jobs")]

use serde::{Deserialize, Serialize};
use yetlet::jobs::{Claim, Job, JobId, MAX_PAYLOAD_BYTES, Status, lease_expiry};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Index {
    record: String,
    version: u32,
}

#[test]
fn adapter_can_reconstruct_the_original_typed_job_and_claim() {
    let payload = Index {
        record: "item-1".into(),
        version: 3,
    };
    let job = Job::new("id-1", "index.v1", 500, &payload).unwrap();
    let restored = Job::from_json(
        job.id().as_str(),
        job.kind(),
        job.available_at_ms(),
        job.payload().to_vec(),
    )
    .unwrap();
    assert_eq!(restored, job);
    let claim = Claim {
        job: restored,
        generation: 2,
        expires_at_ms: lease_expiry(700, 100).unwrap(),
    };
    assert_eq!(claim.job.id(), &JobId::new("id-1").unwrap());
    assert_eq!(claim.job.decode::<Index>().unwrap(), payload);
    assert!(claim.job.decode::<String>().is_err());
    assert_eq!(claim.expires_at_ms, 800);
    assert!(!format!("{claim:?}").contains("item-1"));
    let active = Status::Claimed {
        generation: claim.generation,
        expires_at_ms: claim.expires_at_ms,
    };
    assert_eq!(
        active,
        Status::Claimed {
            generation: 2,
            expires_at_ms: 800
        }
    );
}

#[test]
fn stable_ids_and_schedules_are_checked_on_submission_and_restore() {
    let limit = "x".repeat(64);
    let job = Job::new(&limit, "index_1.v2-async", 0, &true).unwrap();
    assert_eq!(job.available_at_ms(), 0);
    assert_ne!(JobId::new("a").unwrap(), JobId::new("A").unwrap());
    for bad in ["", ".start", "not valid", "a/b", "é", &"x".repeat(65)] {
        assert!(JobId::new(bad).is_err());
        assert!(Job::new("id", bad, 0, &true).is_err());
        assert!(Job::from_json(bad, "kind", 0, b"true".to_vec()).is_err());
    }
    assert!(Job::new("id", "kind", -1, &true).is_err());
    assert!(Job::from_json("id", "kind", -1, b"true".to_vec()).is_err());
}

#[test]
fn encoded_limit_includes_escaping_and_json_framing() {
    let exact = "x".repeat(MAX_PAYLOAD_BYTES - 2);
    let job = Job::new("id", "kind", 0, &exact).unwrap();
    assert_eq!(job.payload().len(), MAX_PAYLOAD_BYTES);
    assert_eq!(job.decode::<String>().unwrap(), exact);
    assert!(Job::new("id", "kind", 0, &(exact + "x")).is_err());
    assert!(Job::new("id", "kind", 0, &"\n".repeat(MAX_PAYLOAD_BYTES / 2)).is_err());
    let mut oversized = job.payload().to_vec();
    oversized.push(b' ');
    assert!(Job::from_json("id", "kind", 0, oversized).is_err());
    for malformed in [&b""[..], b"1 2", b"{", b"\"\xff\""] {
        assert!(Job::from_json("id", "kind", 0, malformed.to_vec()).is_err());
    }
}

#[test]
fn exclusive_lease_uses_checked_unix_milliseconds() {
    assert_eq!(lease_expiry(0, 1).unwrap(), 1);
    assert_eq!(lease_expiry(10, 86_400_000).unwrap(), 86_400_010);
    assert_eq!(lease_expiry(i64::MAX - 1, 1).unwrap(), i64::MAX);
    for (now, lease) in [(-1, 1), (0, 0), (0, -1), (0, 86_400_001), (i64::MAX, 1)] {
        assert!(lease_expiry(now, lease).is_err());
    }
}
