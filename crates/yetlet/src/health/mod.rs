//! Passive readiness evaluation for one application run. Applications own
//! checks, deadlines, attempt ordering, admission gates and liveness signals.
//! Capture the run before dispatch and replace old evidence on newer failure.
//! Discard superseded completions, including late successes after a timeout.

use std::sync::Arc;
use std::time::{Duration, Instant};

const LIMIT: usize = 128;

/// Current local responsiveness, independent of readiness and dependencies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Liveness {
    Live,
    NotLive,
    Unknown,
}

/// Combined application and host admission at the decision instant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    Open,
    Closed,
    Unknown,
}

/// A point-in-time assessment. The actual admission gate remains authoritative.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Readiness {
    Ready,
    NotReady,
}

/// A completed observation. An inconclusive result is distinct from no sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Healthy,
    Degraded,
    Unhealthy,
    Unknown,
}

/// A check could not provide usable evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unavailable {
    SourceUnavailable,
    Timeout,
    Capacity,
    ClockUnknown,
}

/// A check is unsupported for this dependency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unsupported {
    NotApplicable,
    NotInstrumented,
}

/// Elapsed age rounded up to milliseconds. Equality with the TTL is stale.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Freshness {
    Fresh {
        age_ms: u64,
    },
    Stale {
        age_ms: u64,
    },
    /// Before the run, in the future or outside the representable age range.
    Unknown,
}

/// One declared dependency's evidence at evaluation time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Observed {
        verdict: Verdict,
        freshness: Freshness,
    },
    Missing,
    Unavailable(Unavailable),
    Unsupported(Unsupported),
}

/// Declaration and input errors never echo supplied identifiers or details.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HealthError {
    LimitExceeded,
    InvalidId,
    InvalidTtl,
    DuplicateDependency,
    UnknownDependency,
    DuplicateSample,
    ForeignRun,
}

impl std::fmt::Display for HealthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "health error: {self:?}")
    }
}

impl std::error::Error for HealthError {}

#[derive(Clone, Copy, Debug)]
enum Policy {
    Required,
    AllowDegraded,
    Optional,
}

impl Policy {
    fn accepts(self, outcome: Outcome) -> bool {
        if matches!(self, Self::Optional) {
            return true;
        }
        let Outcome::Observed {
            verdict,
            freshness: Freshness::Fresh { .. },
        } = outcome
        else {
            return false;
        };
        verdict == Verdict::Healthy
            || (matches!(self, Self::AllowDegraded) && verdict == Verdict::Degraded)
    }
}

/// A declaration validated by [`HealthRun::new`]. Use stable, public IDs.
#[derive(Clone, Copy, Debug)]
pub struct DependencySpec<'a> {
    id: &'a str,
    ttl_ms: u64,
    policy: Policy,
}

impl<'a> DependencySpec<'a> {
    /// Require a fresh healthy verdict.
    pub fn required(id: &'a str, ttl_ms: u64) -> Self {
        Self {
            id,
            ttl_ms,
            policy: Policy::Required,
        }
    }

    /// Report the dependency without gating readiness.
    pub fn optional(id: &'a str, ttl_ms: u64) -> Self {
        Self {
            id,
            ttl_ms,
            policy: Policy::Optional,
        }
    }

    /// Also accept a fresh degraded verdict. Optional dependencies stay optional.
    #[must_use]
    pub fn allow_degraded(mut self) -> Self {
        if matches!(self.policy, Policy::Required) {
            self.policy = Policy::AllowDegraded;
        }
        self
    }
}

#[derive(Debug)]
struct Declaration {
    id: String,
    ttl_ms: u64,
    policy: Policy,
}

/// Immutable roster and start time. Clones share the same run identity.
#[derive(Clone, Debug)]
pub struct HealthRun {
    identity: Arc<()>,
    started_at: Instant,
    roster: Arc<[Declaration]>,
}

/// Evidence bound to exactly one run and one declared dependency.
#[derive(Clone, Debug)]
pub struct Sample {
    identity: Arc<()>,
    index: usize,
    evidence: Evidence,
}

#[derive(Clone, Copy, Debug)]
enum Evidence {
    Observed(Verdict, Instant),
    Unavailable(Unavailable),
    Unsupported(Unsupported),
}

/// Application admission and dependency results in declaration order.
#[derive(Debug, Eq, PartialEq)]
pub struct Report<'a> {
    pub admission: Admission,
    pub readiness: Readiness,
    pub dependencies: Vec<Dependency<'a>>,
}

/// The declared identity and TTL accompany each evaluated outcome.
#[derive(Debug, Eq, PartialEq)]
pub struct Dependency<'a> {
    pub id: &'a str,
    pub ttl_ms: u64,
    pub outcome: Outcome,
}

impl HealthRun {
    /// Start a new run with up to 128 unique case-sensitive ASCII IDs.
    /// Use 1–64 bytes, alphanumeric first, then alphanumerics or `.`, `_`, `-`.
    /// The ID `self` is reserved. TTLs must be 1–86,400,000 milliseconds.
    pub fn new(specs: &[DependencySpec<'_>]) -> Result<Self, HealthError> {
        if specs.len() > LIMIT {
            return Err(HealthError::LimitExceeded);
        }
        let mut roster = Vec::<Declaration>::with_capacity(specs.len());
        for spec in specs {
            let id = spec.id;
            if !(1..=64).contains(&id.len())
                || id == "self"
                || !id.as_bytes()[0].is_ascii_alphanumeric()
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err(HealthError::InvalidId);
            }
            if !(1..=86_400_000).contains(&spec.ttl_ms) {
                return Err(HealthError::InvalidTtl);
            }
            if roster.iter().any(|entry| entry.id == id) {
                return Err(HealthError::DuplicateDependency);
            }
            roster.push(Declaration {
                id: id.to_owned(),
                ttl_ms: spec.ttl_ms,
                policy: spec.policy,
            });
        }
        Ok(Self {
            identity: Arc::new(()),
            started_at: Instant::now(),
            roster: roster.into(),
        })
    }

    /// Supply the actual observation instant, even for delayed results.
    pub fn observed(
        &self,
        id: &str,
        verdict: Verdict,
        sampled_at: Instant,
    ) -> Result<Sample, HealthError> {
        self.sample(id, Evidence::Observed(verdict, sampled_at))
    }

    /// Record failure to obtain usable evidence for the current attempt.
    pub fn unavailable(&self, id: &str, reason: Unavailable) -> Result<Sample, HealthError> {
        self.sample(id, Evidence::Unavailable(reason))
    }

    /// Report an unsupported check for this dependency.
    pub fn unsupported(&self, id: &str, reason: Unsupported) -> Result<Sample, HealthError> {
        self.sample(id, Evidence::Unsupported(reason))
    }

    fn sample(&self, id: &str, evidence: Evidence) -> Result<Sample, HealthError> {
        let index = self
            .roster
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(HealthError::UnknownDependency)?;
        Ok(Sample {
            identity: self.identity.clone(),
            index,
            evidence,
        })
    }

    /// Evaluate at most one current sample per declaration. Omissions are
    /// missing, even after a prior success. Treat errors as a failed probe.
    /// Recheck admission after awaits and refresh evidence if clock continuity
    /// or elapsed time cannot be trusted.
    pub fn evaluate(
        &self,
        admission: Admission,
        samples: &[Sample],
        now: Instant,
    ) -> Result<Report<'_>, HealthError> {
        if samples.len() > LIMIT {
            return Err(HealthError::LimitExceeded);
        }
        let mut dependencies: Vec<_> = self
            .roster
            .iter()
            .map(|entry| Dependency {
                id: &entry.id,
                ttl_ms: entry.ttl_ms,
                outcome: Outcome::Missing,
            })
            .collect();
        for sample in samples {
            if !Arc::ptr_eq(&sample.identity, &self.identity) {
                return Err(HealthError::ForeignRun);
            }
            // Only this immutable roster can issue a sample with this identity.
            let dependency = &mut dependencies[sample.index];
            if dependency.outcome != Outcome::Missing {
                return Err(HealthError::DuplicateSample);
            }
            dependency.outcome = match sample.evidence {
                Evidence::Observed(verdict, at) => Outcome::Observed {
                    verdict,
                    freshness: self.freshness(at, now, dependency.ttl_ms),
                },
                Evidence::Unavailable(reason) => Outcome::Unavailable(reason),
                Evidence::Unsupported(reason) => Outcome::Unsupported(reason),
            };
        }
        let ready = admission == Admission::Open
            && self
                .roster
                .iter()
                .zip(&dependencies)
                .all(|(entry, dependency)| entry.policy.accepts(dependency.outcome));
        Ok(Report {
            admission,
            readiness: if ready {
                Readiness::Ready
            } else {
                Readiness::NotReady
            },
            dependencies,
        })
    }

    fn freshness(&self, at: Instant, now: Instant, ttl_ms: u64) -> Freshness {
        let age = at
            .checked_duration_since(self.started_at)
            .and_then(|_| now.checked_duration_since(at))
            .and_then(rounded_ms);
        match age {
            Some(age_ms) if age_ms < ttl_ms => Freshness::Fresh { age_ms },
            Some(age_ms) => Freshness::Stale { age_ms },
            None => Freshness::Unknown,
        }
    }
}

fn rounded_ms(elapsed: Duration) -> Option<u64> {
    elapsed.as_nanos().div_ceil(1_000_000).try_into().ok()
}

#[cfg(test)]
mod tests;
