//! Optional durable retry for explicitly selected, duplicate-safe kinds.
//!
//! Route each ID to its original store. Use a fresh dedicated v2 file or
//! schema, separate from ordinary jobs and their dashboard. A claimed job can
//! be recovered even when its handler already performed an external effect.
//! Deduplication and reconciliation remain the application's responsibility.

use super::{Claim, InvalidJob, Job, JobId, Outcome, identifier};
use std::ops::Deref;

#[cfg(all(feature = "jobs-runner", not(target_arch = "wasm32")))]
pub use super::runner::RetryHandlers as Handlers;

#[cfg(all(feature = "jobs-sqlite", not(target_arch = "wasm32")))]
mod sqlite;
#[cfg(all(
    any(feature = "jobs-sqlite", feature = "jobs-postgres"),
    not(target_arch = "wasm32")
))]
mod storage;
#[cfg(all(feature = "jobs-sqlite", not(target_arch = "wasm32")))]
pub use sqlite::SqliteStore;
#[cfg(all(feature = "jobs-postgres", not(target_arch = "wasm32")))]
mod postgres;
#[cfg(all(feature = "jobs-postgres", not(target_arch = "wasm32")))]
pub use postgres::PostgresStore;

/// Per-kind opt-in, saved with the first accepted submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    kind: String,
    max_attempts: i64,
    delay_ms: i64,
}

impl Policy {
    /// Count the initial claim and every recovery against the positive limit.
    /// The fixed delay in milliseconds must also be positive.
    pub fn new(kind: &str, max_attempts: i64, delay_ms: i64) -> Result<Self, InvalidJob> {
        if max_attempts <= 0 || delay_ms <= 0 {
            return Err(InvalidJob("invalid job attempt limit or retry delay"));
        }
        Ok(Self {
            kind: identifier(kind)?,
            max_attempts,
            delay_ms,
        })
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }
    pub fn max_attempts(&self) -> i64 {
        self.max_attempts
    }
    pub fn delay_ms(&self) -> i64 {
        self.delay_ms
    }
}

/// Only an explicit retryable failure can schedule another delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Succeeded,
    /// Permanent, including an unclassified handler failure.
    Failed,
    /// At the saved limit this becomes a terminal failure.
    Retryable,
}

impl From<Outcome> for Decision {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Succeeded => Self::Succeeded,
            Outcome::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Pending,
    Waiting { retry_at_ms: i64 },
    Claimed { expires_at_ms: i64 },
    Succeeded,
    Failed,
}

/// Read back by original ID after interruption or an uncertain commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryStatus {
    pub policy: Policy,
    /// The generation, including claims committed before a worker stopped.
    pub attempts: i64,
    /// Immutable original due time. Waiting jobs use their retry time instead.
    pub available_at_ms: i64,
    pub state: State,
}

/// An immutable delivery bound to the original stored submission.
/// Return it to the same namespace, including after reopening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryClaim {
    claim: Claim,
    identity: String,
}

impl Deref for RetryClaim {
    type Target = Claim;

    fn deref(&self) -> &Claim {
        &self.claim
    }
}

/// Blocking v2 storage. Mutations are atomic and report success after commit.
/// Supply a fast, trusted clock returning nonnegative Unix UTC milliseconds.
/// The store may sample it repeatedly, including under its write lock. Do
/// not call back into storage from the clock or run handler code there.
pub trait RetryStore {
    type Error;

    /// Require a matching kind. A duplicate returns false without changes.
    fn submit(&mut self, job: &Job, policy: &Policy) -> Result<bool, Self::Error>;

    fn status(&mut self, id: &JobId) -> Result<Option<RetryStatus>, Self::Error>;

    /// Fail expired final attempts and deliver at most one eligible job.
    /// The built-in stores process at most 16 rows per transaction. A scan
    /// that only clears expired final attempts returns None. Continue polling
    /// to resume recovery. Leases use the bounds of [super::lease_expiry].
    fn claim(
        &mut self,
        clock: impl Fn() -> i64,
        lease_ms: i64,
    ) -> Result<Option<RetryClaim>, Self::Error>;

    /// Return false for a foreign, stale, expired or repeated delivery.
    /// Eligibility after a retryable failure starts at settlement plus delay.
    fn settle(
        &mut self,
        claim: &RetryClaim,
        clock: impl Fn() -> i64,
        decision: Decision,
    ) -> Result<bool, Self::Error>;
}
