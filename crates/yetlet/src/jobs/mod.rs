//! Application-owned jobs with replaceable synchronous storage.
//!
//! Select a store and handler for each job kind in the application. Run blocking
//! store calls off async executor threads. Bound worker concurrency and handler
//! time separately: a lease fences settlement, but cannot stop a handler.
//! On shutdown stop claiming, then finish in-flight work within its lease or
//! let the lease expire for recovery. A crash after an external effect and
//! before settlement can cause duplicate delivery. Use the original [JobId]
//! for application-level idempotency or reconciliation.
//!
//! All timestamps are nonnegative UTC milliseconds since the Unix epoch.
//! Workers sharing a store must supply trusted, consistent current times
//! on each call. Neither a job ID nor a [Claim] is an authorization token.

use serde::{Serialize, de::DeserializeOwned};
use std::fmt;

#[cfg(all(
    feature = "jobs-dashboard",
    any(feature = "jobs-sqlite", feature = "jobs-postgres"),
    not(target_arch = "wasm32")
))]
pub mod dashboard;
#[cfg(all(feature = "jobs-postgres", not(target_arch = "wasm32")))]
pub mod postgres;
#[cfg(feature = "jobs-retry")]
pub mod retry;
#[cfg(all(feature = "jobs-runner", not(target_arch = "wasm32")))]
pub mod runner;
#[cfg(feature = "jobs-schedule")]
pub mod schedule;
#[cfg(all(feature = "jobs-sqlite", not(target_arch = "wasm32")))]
pub mod sqlite;

/// Maximum encoded size of a single job payload, including JSON syntax.
pub const MAX_PAYLOAD_BYTES: usize = 65_536;

/// Invalid identity, schedule, payload, decode target or lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidJob(&'static str);

impl fmt::Display for InvalidJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for InvalidJob {}

fn identifier(value: &str) -> Result<String, InvalidJob> {
    if value.len() > 64
        || !value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err(InvalidJob("invalid job ID or kind"));
    }
    Ok(value.to_owned())
}

/// Stable, case-sensitive, application-supplied ID within one store.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(String);

impl JobId {
    /// Use 1–64 ASCII characters. Start with a letter or digit, followed by
    /// letters, digits, dots, underscores or hyphens.
    pub fn new(value: &str) -> Result<Self, InvalidJob> {
        identifier(value).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Immutable submission. The application owns kind routing and payload schemas.
#[derive(Clone, PartialEq, Eq)]
pub struct Job {
    id: JobId,
    kind: String,
    available_at_ms: i64,
    payload: Box<[u8]>,
}

impl fmt::Debug for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Job")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("available_at_ms", &self.available_at_ms)
            .field("payload_bytes", &self.payload.len())
            .finish()
    }
}

impl Job {
    /// Encode the payload as bounded JSON. Kind follows the [JobId] grammar.
    /// Set availability to zero for immediate eligibility or supply a due time.
    pub fn new<T: Serialize + ?Sized>(
        id: &str,
        kind: &str,
        available_at_ms: i64,
        payload: &T,
    ) -> Result<Self, InvalidJob> {
        let mut bytes = vec![0; MAX_PAYLOAD_BYTES];
        let mut remaining = bytes.as_mut_slice();
        serde_json::to_writer(&mut remaining, payload)
            .map_err(|_| InvalidJob("unencodable or oversized job payload"))?;
        let written = MAX_PAYLOAD_BYTES - remaining.len();
        bytes.truncate(written);
        Self::from_json(id, kind, available_at_ms, bytes)
    }

    /// Restore validated fields and the original JSON bytes from storage.
    /// Adapters should check stored lengths before allocating buffers.
    pub fn from_json(
        id: &str,
        kind: &str,
        available_at_ms: i64,
        payload: Vec<u8>,
    ) -> Result<Self, InvalidJob> {
        if available_at_ms < 0 {
            return Err(InvalidJob("negative job availability"));
        }
        if payload.len() > MAX_PAYLOAD_BYTES
            || serde_json::from_slice::<serde_json::Value>(&payload).is_err()
        {
            return Err(InvalidJob("invalid or oversized job payload"));
        }
        Ok(Self {
            id: JobId::new(id)?,
            kind: identifier(kind)?,
            available_at_ms,
            payload: payload.into_boxed_slice(),
        })
    }

    pub fn id(&self) -> &JobId {
        &self.id
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn available_at_ms(&self) -> i64 {
        self.available_at_ms
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Decode using the schema selected by the application for this job kind.
    pub fn decode<T: DeserializeOwned>(&self) -> Result<T, InvalidJob> {
        serde_json::from_slice(&self.payload)
            .map_err(|_| InvalidJob("job payload does not match schema"))
    }
}

/// Compute an exclusive lease expiry. Duration is 1 ms through 24 hours.
pub fn lease_expiry(now_ms: i64, lease_ms: i64) -> Result<i64, InvalidJob> {
    if now_ms < 0 || !(1..=86_400_000).contains(&lease_ms) {
        return Err(InvalidJob("invalid job clock or lease duration"));
    }
    now_ms
        .checked_add(lease_ms)
        .ok_or(InvalidJob("job lease expiry overflow"))
}

/// One delivery from a specific store. Return it only to the same store.
/// The store checks its persisted fence on every settlement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub job: Job,
    /// Starts at one and increases on each reclaim of this job.
    pub generation: i64,
    pub expires_at_ms: i64,
}

/// Durable state for one original job ID. Expiry makes a claimed job eligible
/// for recovery but does not itself change the recorded generation or state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending { available_at_ms: i64 },
    Claimed { generation: i64, expires_at_ms: i64 },
    Succeeded,
    Failed,
}

/// A terminal handler decision. Neither outcome schedules more work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Failed,
}

/// Synchronous, replaceable storage for one durable job namespace.
///
/// Each mutation must be atomic across workers and durable before reporting
/// success. Reject invalid inputs, corrupt records and overflow without partial
/// updates. If a storage error leaves the outcome uncertain, reconcile by ID.
/// Do not infer that a handler is safe to repeat from a storage error.
pub trait JobStore {
    type Error;

    /// Insert a pending job once. Return true for a new ID, false for any
    /// existing ID. Never overwrite the original submission or reset its state.
    fn submit(&mut self, job: &Job) -> Result<bool, Self::Error>;

    /// Read the recorded state by its original ID, or None for an unknown ID.
    fn status(&mut self, id: &JobId) -> Result<Option<Status>, Self::Error>;

    /// Atomically claim at most one pending job due at or before now or one
    /// expired claim. Use [lease_expiry] and increment the per-job generation
    /// without wrapping. Return None if no job is eligible. Terminal jobs
    /// cannot be claimed. Selection order is store-specific.
    fn claim(&mut self, now_ms: i64, lease_ms: i64) -> Result<Option<Claim>, Self::Error>;

    /// Settle only a currently claimed job, strictly before its expiry. Check
    /// persisted ID, generation and expiry atomically. Return true for the
    /// transition or false without mutation for a stale, absent or settled
    /// claim. A handler whose lease expired must not acknowledge a newer claim.
    fn finish(&mut self, claim: &Claim, now_ms: i64, outcome: Outcome)
    -> Result<bool, Self::Error>;
}
