use super::*;
use Readiness::{NotReady, Ready};

#[test]
fn declaration_validates_all_ids_and_ttls() {
    let valid = DependencySpec::required("Db.0-1_x", 1);
    let longest = "a".repeat(64);
    HealthRun::new(&[
        valid,
        DependencySpec::optional("db.0-1_x", 86_400_000),
        DependencySpec::required(&longest, 5),
        DependencySpec::required("1", 5),
    ])
    .unwrap();
    for id in [
        "",
        "self",
        "_db",
        ".db",
        "-db",
        "a b",
        "a/b",
        "dbé",
        &"a".repeat(65),
    ] {
        let invalid = DependencySpec::optional(id, 1);
        assert_eq!(
            HealthRun::new(&[valid, invalid]).unwrap_err(),
            HealthError::InvalidId
        );
    }
    for ttl in [0, 86_400_001, u64::MAX] {
        let invalid = DependencySpec::optional("cache", ttl);
        assert_eq!(
            HealthRun::new(&[valid, invalid]).unwrap_err(),
            HealthError::InvalidTtl
        );
    }
    assert_eq!(
        HealthRun::new(&[valid, DependencySpec::optional("Db.0-1_x", 5)]).unwrap_err(),
        HealthError::DuplicateDependency
    );
}

#[test]
fn maximum_roster_accepts_reversed_samples_and_rejects_excess() {
    let ids: Vec<_> = (0..129).map(|index| index.to_string()).collect();
    let specs: Vec<_> = ids
        .iter()
        .map(|id| DependencySpec::required(id, 5))
        .collect();
    assert_eq!(
        HealthRun::new(&specs).unwrap_err(),
        HealthError::LimitExceeded
    );
    let run = HealthRun::new(&specs[..128]).unwrap();
    let at = run.started_at;
    let mut samples: Vec<_> = ids[..128]
        .iter()
        .rev()
        .map(|id| run.observed(id, Verdict::Healthy, at).unwrap())
        .collect();
    let report = run.evaluate(Admission::Open, &samples, at).unwrap();
    assert_eq!(report.readiness, Ready);
    assert_eq!(report.dependencies.len(), 128);
    for (row, id) in report.dependencies.iter().zip(&ids) {
        assert_eq!(row.id, id);
    }
    samples.push(samples[0].clone());
    assert_eq!(
        run.evaluate(Admission::Open, &samples, at),
        Err(HealthError::LimitExceeded)
    );
}

#[test]
fn empty_roster_still_requires_open_admission() {
    let run = HealthRun::new(&[]).unwrap();
    for (gate, expected) in [
        (Admission::Open, Ready),
        (Admission::Closed, NotReady),
        (Admission::Unknown, NotReady),
    ] {
        let report = run.evaluate(gate, &[], run.started_at).unwrap();
        assert_eq!(report.admission, gate);
        assert_eq!(report.readiness, expected);
        assert!(report.dependencies.is_empty());
    }
}

#[test]
fn run_and_dependency_membership_cannot_be_substituted() {
    let specs = [
        DependencySpec::required("db", 10),
        DependencySpec::optional("cache", 10),
    ];
    let run = HealthRun::new(&specs).unwrap();
    let at = run.started_at;
    assert_eq!(
        run.observed("Db", Verdict::Healthy, at).unwrap_err(),
        HealthError::UnknownDependency
    );
    let sample = run.clone().observed("cache", Verdict::Healthy, at).unwrap();
    let report = run
        .evaluate(Admission::Open, std::slice::from_ref(&sample), at)
        .unwrap();
    assert_eq!(report.dependencies[0].outcome, Outcome::Missing);
    assert_eq!(report.readiness, NotReady);
    let refused = run.unavailable("cache", Unavailable::Capacity).unwrap();
    assert_eq!(
        run.evaluate(Admission::Open, &[sample, refused], at),
        Err(HealthError::DuplicateSample)
    );

    let db = run.observed("db", Verdict::Healthy, at).unwrap();
    let report = run.clone();
    assert_eq!(
        report
            .evaluate(Admission::Open, std::slice::from_ref(&db), at)
            .unwrap()
            .readiness,
        Ready
    );
    let next = HealthRun::new(&specs).unwrap();
    assert_eq!(
        next.evaluate(Admission::Open, &[], next.started_at)
            .unwrap()
            .readiness,
        NotReady
    );
    assert_eq!(
        next.evaluate(Admission::Open, &[db], next.started_at),
        Err(HealthError::ForeignRun)
    );
}

#[test]
fn policy_applies_only_to_fresh_verdicts() {
    let strict = DependencySpec::required("db", 10);
    let optional = DependencySpec::optional("db", 10);
    for (spec, degraded, failed) in [
        (strict, NotReady, NotReady),
        (strict.allow_degraded(), Ready, NotReady),
        (optional, Ready, Ready),
    ] {
        let run = HealthRun::new(&[spec]).unwrap();
        let at = run.started_at;
        for (verdict, expected) in [
            (Verdict::Healthy, Ready),
            (Verdict::Degraded, degraded),
            (Verdict::Unhealthy, failed),
            (Verdict::Unknown, failed),
        ] {
            let samples = [run.observed("db", verdict, at).unwrap()];
            let report = run.evaluate(Admission::Open, &samples, at).unwrap();
            assert_eq!(report.readiness, expected);
            assert_eq!(
                report.dependencies[0].outcome,
                Outcome::Observed {
                    verdict,
                    freshness: Freshness::Fresh { age_ms: 0 },
                }
            );
            let stale = run
                .evaluate(Admission::Open, &samples, at + Duration::from_millis(10))
                .unwrap();
            assert_eq!(stale.readiness, failed);
        }
    }
}

#[test]
fn current_failures_and_omissions_replace_prior_success() {
    for (spec, expected) in [
        (DependencySpec::required("db", 10), NotReady),
        (DependencySpec::optional("db", 10), Ready),
    ] {
        let run = HealthRun::new(&[spec]).unwrap();
        let at = run.started_at;
        let good = run.observed("db", Verdict::Healthy, at).unwrap();
        assert_eq!(
            run.evaluate(Admission::Open, &[good], at)
                .unwrap()
                .readiness,
            Ready
        );
        let check = |samples: &[Sample], outcome| {
            let report = run.evaluate(Admission::Open, samples, at).unwrap();
            assert_eq!(report.readiness, expected);
            assert_eq!(report.dependencies[0].outcome, outcome);
        };
        check(&[], Outcome::Missing);
        for reason in [
            Unavailable::Timeout,
            Unavailable::Capacity,
            Unavailable::ClockUnknown,
            Unavailable::SourceUnavailable,
        ] {
            check(
                &[run.unavailable("db", reason).unwrap()],
                Outcome::Unavailable(reason),
            );
        }
        for reason in [Unsupported::NotApplicable, Unsupported::NotInstrumented] {
            check(
                &[run.unsupported("db", reason).unwrap()],
                Outcome::Unsupported(reason),
            );
        }
    }
}

#[test]
fn conservative_age_and_invalid_timing_preserve_verdict() {
    let run = HealthRun::new(&[DependencySpec::required("db", 2)]).unwrap();
    let at = run.started_at;
    for (sampled, now, freshness, expected) in [
        (
            at,
            at + Duration::from_nanos(1),
            Freshness::Fresh { age_ms: 1 },
            Ready,
        ),
        (
            at,
            at + Duration::from_millis(1),
            Freshness::Fresh { age_ms: 1 },
            Ready,
        ),
        (
            at,
            at + Duration::from_nanos(1_000_001),
            Freshness::Stale { age_ms: 2 },
            NotReady,
        ),
        (
            at,
            at + Duration::from_millis(2),
            Freshness::Stale { age_ms: 2 },
            NotReady,
        ),
        (
            at,
            at + Duration::from_millis(3),
            Freshness::Stale { age_ms: 3 },
            NotReady,
        ),
        (
            at,
            at - Duration::from_millis(1),
            Freshness::Unknown,
            NotReady,
        ),
        (
            at - Duration::from_millis(1),
            at,
            Freshness::Unknown,
            NotReady,
        ),
    ] {
        let sample = run.observed("db", Verdict::Healthy, sampled).unwrap();
        let report = run.evaluate(Admission::Open, &[sample], now).unwrap();
        assert_eq!(
            report.dependencies[0].outcome,
            Outcome::Observed {
                verdict: Verdict::Healthy,
                freshness
            }
        );
        assert_eq!(report.readiness, expected);
    }
    let max = Duration::from_millis(u64::MAX);
    assert_eq!(rounded_ms(max), Some(u64::MAX));
    assert_eq!(rounded_ms(max + Duration::from_nanos(1)), None);
}
