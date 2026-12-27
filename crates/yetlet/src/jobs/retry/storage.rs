//! Both adapters hold an exclusive write reservation or a row lock from
//! selection through validation, state change and commit.

use super::{Claim, Decision, Job, JobId, Policy, RetryClaim, RetryStatus, State};
use crate::jobs::{MAX_PAYLOAD_BYTES, lease_expiry};

pub(super) const CHECK: &str = "
    CHECK (max_attempts > 0 AND delay_ms > 0 AND generation BETWEEN 0 AND max_attempts),
    CHECK ((state = 'pending' AND generation = 0 AND expiry IS NULL AND retry_at IS NULL)
        OR (state = 'claimed' AND generation > 0 AND expiry IS NOT NULL AND expiry > due AND retry_at IS NULL)
        OR (state = 'waiting' AND generation > 0 AND generation < max_attempts
            AND expiry IS NULL AND retry_at IS NOT NULL AND retry_at > due)
        OR (state IN ('succeeded','failed') AND generation > 0 AND expiry IS NULL AND retry_at IS NULL))";

pub(super) const COLUMNS: &str =
    "id,kind,payload,due,state,generation,expiry,max_attempts,delay_ms,retry_at,identity";

// Drain expired final attempts first, even with a backlog of due jobs.
pub(super) const READY: &str = "WHERE state IN ('pending','waiting','claimed') AND due <= $1
       AND (expiry IS NULL OR expiry <= $1) AND (retry_at IS NULL OR retry_at <= $1)
     ORDER BY (generation = max_attempts) DESC,due,id LIMIT 1";

pub(super) struct Row<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub payload: &'a [u8],
    pub due: i64,
    pub state: &'a str,
    pub generation: i64,
    pub expiry: Option<i64>,
    pub max_attempts: i64,
    pub delay_ms: i64,
    pub retry_at: Option<i64>,
    pub identity: &'a str,
}

impl Row<'_> {
    pub fn decode(self) -> Option<Record> {
        if self.id.len() > 64
            || self.kind.len() > 64
            || self.payload.len() > MAX_PAYLOAD_BYTES
            || self.identity.len() != 32
            || !self.identity.bytes().all(|c| c.is_ascii_hexdigit())
            || self.generation > self.max_attempts
        {
            return None;
        }
        let job = Job::from_json(self.id, self.kind, self.due, self.payload.to_vec()).ok()?;
        let policy = Policy::new(self.kind, self.max_attempts, self.delay_ms).ok()?;
        let state = match (self.state, self.generation, self.expiry, self.retry_at) {
            ("pending", 0, None, None) => State::Pending,
            ("claimed", 1.., Some(expires_at_ms), None) if expires_at_ms > self.due => {
                State::Claimed { expires_at_ms }
            }
            ("waiting", 1.., None, Some(retry_at_ms))
                if self.generation < self.max_attempts
                    && retry_at_ms >= self.due.checked_add(self.delay_ms)? =>
            {
                State::Waiting { retry_at_ms }
            }
            ("succeeded", 1.., None, None) => State::Succeeded,
            ("failed", 1.., None, None) => State::Failed,
            _ => return None,
        };
        Some(Record {
            job,
            status: RetryStatus {
                policy,
                attempts: self.generation,
                available_at_ms: self.due,
                state,
            },
            identity: self.identity.to_owned(),
        })
    }
}

pub(super) struct Record {
    job: Job,
    pub status: RetryStatus,
    identity: String,
}

pub(super) fn encode(state: State) -> (&'static str, Option<i64>, Option<i64>) {
    match state {
        State::Pending => ("pending", None, None),
        State::Claimed { expires_at_ms } => ("claimed", Some(expires_at_ms), None),
        State::Waiting { retry_at_ms } => ("waiting", None, Some(retry_at_ms)),
        State::Succeeded => ("succeeded", None, None),
        State::Failed => ("failed", None, None),
    }
}

/// A transaction on a single store. Only the adapter commits, after the
/// entire scan or settlement succeeds.
pub(super) trait Locked {
    type Error;
    const INVALID_TIME: Self::Error;
    const INVALID_RECORD: Self::Error;

    fn ready(&mut self, cutoff: i64) -> Result<Option<Record>, Self::Error>;
    fn find(&mut self, id: &JobId) -> Result<Option<Record>, Self::Error>;
    fn write(&mut self, id: &JobId, attempts: i64, state: State) -> Result<(), Self::Error>;

    fn claim(
        &mut self,
        clock: impl Fn() -> i64,
        lease_ms: i64,
    ) -> Result<Option<RetryClaim>, Self::Error> {
        let cutoff = clock();
        lease_expiry(cutoff, lease_ms).map_err(|_| Self::INVALID_TIME)?;
        // Bound the number of rows locked and decoded during backlog recovery.
        for _ in 0..16 {
            let Some(Record {
                job,
                status,
                identity,
            }) = self.ready(cutoff)?
            else {
                break;
            };
            let now = clock();
            if now < cutoff {
                return Err(Self::INVALID_TIME);
            }
            if status.attempts == status.policy.max_attempts {
                self.write(job.id(), status.attempts, State::Failed)?;
                continue;
            }
            let generation = status.attempts.checked_add(1).ok_or(Self::INVALID_RECORD)?;
            let expires_at_ms = lease_expiry(now, lease_ms).map_err(|_| Self::INVALID_TIME)?;
            self.write(job.id(), generation, State::Claimed { expires_at_ms })?;
            return Ok(Some(RetryClaim {
                claim: Claim {
                    job,
                    generation,
                    expires_at_ms,
                },
                identity,
            }));
        }
        Ok(None)
    }

    fn settle(
        &mut self,
        claim: &RetryClaim,
        clock: impl Fn() -> i64,
        decision: Decision,
    ) -> Result<bool, Self::Error> {
        let row = self.find(claim.job.id())?;
        let now = clock();
        if now < 0 {
            return Err(Self::INVALID_TIME);
        }
        let Some(Record {
            job,
            status,
            identity,
        }) = row
        else {
            return Ok(false);
        };
        if identity != claim.identity
            || job != claim.job
            || status.attempts != claim.generation
            || status.state
                != (State::Claimed {
                    expires_at_ms: claim.expires_at_ms,
                })
            || now >= claim.expires_at_ms
        {
            return Ok(false);
        }
        if now < status.available_at_ms {
            return Err(Self::INVALID_TIME);
        }
        let state = match decision {
            Decision::Succeeded => State::Succeeded,
            Decision::Failed => State::Failed,
            Decision::Retryable if status.attempts == status.policy.max_attempts => State::Failed,
            Decision::Retryable => State::Waiting {
                retry_at_ms: now
                    .checked_add(status.policy.delay_ms)
                    .ok_or(Self::INVALID_TIME)?,
            },
        };
        self.write(job.id(), status.attempts, state)?;
        Ok(true)
    }
}
