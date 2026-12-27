//! Application-driven daily scheduling over a [JobStore].
//!
//! Use one scheduling owner per key. Reserve the key's occurrence IDs in the
//! store, retain its rows, and keep the schedule, time zone rules, job kind
//! and payload stable on replay. Durably save both checkpoint fields together
//! under that key after each tick, including partial progress on error, before
//! running another tick. Restart from the latest durable pair. This limits
//! replay to one unsaved batch. Older backups cannot guarantee overlap control.
//! No timer, worker or checkpoint storage is installed.

use super::{InvalidJob, Job, JobId, JobStore, Status, identifier};
use jiff::{
    Timestamp,
    civil::{Date, Time},
    tz::{AmbiguousOffset, TimeZone, TimeZoneDatabase},
};
use serde::Serialize;
use std::fmt;

/// Maximum number of civil dates processed per call, including skipped dates.
pub const MAX_DAYS_PER_TICK: usize = 32;

/// How to handle an occurrence that is already due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missed {
    /// Visit missed dates in order, continuing on subsequent ticks.
    CatchUp,
    /// Submit only through the specified lateness, inclusive.
    Skip { grace_ms: i64 },
}

/// Overlap checks span separate store calls and require a single scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlap {
    Allow,
    /// Skip while the previous accepted job is pending or claimed, including
    /// expired claims eligible for recovery.
    SkipWhileActive,
}

/// Application-owned progress for one schedule key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    key: String,
    next: Date,
    last: Option<JobId>,
}

impl Checkpoint {
    /// Next undecided local calendar date in YYYY-MM-DD form.
    pub fn next_date(&self) -> String {
        self.next.to_string()
    }

    /// Most recent accepted occurrence, including a previously submitted ID.
    pub fn last_id(&self) -> Option<&JobId> {
        self.last.as_ref()
    }
}

/// Counts for one completed scan. The three outcomes sum to `advanced`.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Tick {
    pub advanced: usize,
    pub submitted: usize,
    pub existing: usize,
    pub skipped: usize,
}

/// The failed day remains at the checkpoint for reconciliation.
#[derive(Debug, PartialEq, Eq)]
pub enum TickError<E> {
    Invalid(InvalidJob),
    Store(E),
    /// Overlap could not be determined because a previous row is absent.
    MissingPrevious,
}

impl<E> From<InvalidJob> for TickError<E> {
    fn from(error: InvalidJob) -> Self {
        Self::Invalid(error)
    }
}

impl<E> fmt::Display for TickError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(error) => error.fmt(f),
            Self::Store(_) => f.write_str("job schedule store error"),
            Self::MissingPrevious => f.write_str("previous scheduled job missing"),
        }
    }
}

impl<E: fmt::Debug> std::error::Error for TickError<E> {}

/// One local time each day. Nonexistent times are skipped. Repeated times
/// select only the earlier instant.
#[derive(Debug)]
pub struct Daily {
    key: String,
    zone: TimeZone,
    time: Time,
    missed: Missed,
    overlap: Overlap,
}

impl Daily {
    /// Use a [JobId] key of at most 44 bytes and a bundled IANA time zone.
    /// Hours are 0–23, minutes 0–59 and any grace must be nonnegative.
    pub fn new(
        key: &str,
        zone: &str,
        hour: u8,
        minute: u8,
        missed: Missed,
        overlap: Overlap,
    ) -> Result<Self, InvalidJob> {
        if key.len() > 44 || matches!(missed, Missed::Skip { grace_ms } if grace_ms < 0) {
            return Err(InvalidJob("invalid schedule key or grace"));
        }
        let key = identifier(key)?;
        let time = Time::new(hour as i8, minute as i8, 0, 0)
            .map_err(|_| InvalidJob("invalid daily time"))?;
        let zone = TimeZoneDatabase::bundled()
            .get(zone)
            .map_err(|_| InvalidJob("invalid schedule time zone"))?;
        if zone.is_unknown() {
            return Err(InvalidJob("unknown schedule time zone"));
        }
        Ok(Self {
            key,
            zone,
            time,
            missed,
            overlap,
        })
    }

    fn slot(&self, day: Date) -> Result<Option<i64>, InvalidJob> {
        let candidate = self.zone.to_ambiguous_timestamp(day.to_datetime(self.time));
        if matches!(candidate.offset(), AmbiguousOffset::Gap { .. }) {
            return Ok(None);
        }
        let ms = candidate
            .earlier()
            .map_err(|_| InvalidJob("schedule time out of range"))?
            .as_millisecond();
        Ok((ms >= 0).then_some(ms))
    }

    /// Start with the first local day (YYYY-MM-DD from 1970) and None, or
    /// restore the next day and last accepted ID from the same schedule.
    pub fn checkpoint(
        &self,
        next_date: &str,
        last_id: Option<&str>,
    ) -> Result<Checkpoint, InvalidJob> {
        let invalid = InvalidJob("invalid schedule checkpoint");
        let next = next_date.parse::<Date>().map_err(|_| invalid)?;
        if next.year() < 1970 || next.to_string() != next_date {
            return Err(invalid);
        }
        let last = last_id.map(JobId::new).transpose()?;
        if let Some(id) = &last {
            let (key, suffix) = id.as_str().rsplit_once('.').ok_or(invalid)?;
            let ms = suffix.parse::<i64>().map_err(|_| invalid)?;
            if key != self.key || ms < 0 || ms.to_string() != suffix {
                return Err(invalid);
            }
            let timestamp = Timestamp::from_millisecond(ms).map_err(|_| invalid)?;
            let day = self.zone.to_datetime(timestamp).date();
            if day >= next || self.slot(day)? != Some(ms) {
                return Err(invalid);
            }
        }
        Ok(Checkpoint {
            key: self.key.clone(),
            next,
            last,
        })
    }

    /// Poll with trusted UTC milliseconds. Each due job uses `key.utc_millis`
    /// as its ID and its original slot time as availability. Dates preceding
    /// the Unix epoch are skipped. Call again to continue a capped scan.
    ///
    /// Advance only past completed decisions, even on error. A stale checkpoint
    /// rediscovers committed jobs before applying grace or overlap rules.
    /// Skips have no job row and can be reconsidered after a lost checkpoint.
    /// Under [Overlap::SkipWhileActive], a later accepted occurrence in this
    /// batch proves earlier absent dates were skipped. Preserve those skips
    /// even if that occurrence has settled or the clock has moved backward.
    pub fn tick<S: JobStore, T: Serialize + ?Sized>(
        &self,
        store: &mut S,
        checkpoint: &mut Checkpoint,
        now_ms: i64,
        kind: &str,
        payload: &T,
    ) -> Result<Tick, TickError<S::Error>> {
        if checkpoint.key != self.key || now_ms < 0 {
            return Err(InvalidJob("invalid schedule key or clock").into());
        }
        let now = Timestamp::from_millisecond(now_ms)
            .map_err(|_| InvalidJob("schedule clock out of range"))?;
        let today = self.zone.to_datetime(now).date();
        let mut result = Tick::default();
        let mut replay_through = None;
        while result.advanced < MAX_DAYS_PER_TICK {
            let slot = self.slot(checkpoint.next)?;
            // A fold can move the local date back after the earlier slot was due.
            if slot.map_or(checkpoint.next > today, |ms| ms > now_ms) {
                break;
            }
            let next = checkpoint
                .next
                .tomorrow()
                .map_err(|_| InvalidJob("schedule date out of range"))?;
            if let Some(ms) = slot {
                let id = JobId::new(&format!("{}.{ms}", self.key))?;
                if store.status(&id).map_err(TickError::Store)?.is_some() {
                    result.existing += 1;
                    checkpoint.last = Some(id);
                } else if matches!(self.missed, Missed::Skip { grace_ms } if now_ms - ms > grace_ms)
                    || self.blocked(store, checkpoint, result.advanced, &mut replay_through)?
                {
                    result.skipped += 1;
                } else {
                    let job = Job::new(id.as_str(), kind, ms, payload)?;
                    if store.submit(&job).map_err(TickError::Store)? {
                        result.submitted += 1;
                    } else {
                        result.existing += 1;
                    }
                    checkpoint.last = Some(id);
                }
            } else {
                result.skipped += 1;
            }
            checkpoint.next = next;
            result.advanced += 1;
        }
        Ok(result)
    }

    fn blocked<S: JobStore>(
        &self,
        store: &mut S,
        checkpoint: &Checkpoint,
        advanced: usize,
        replay_through: &mut Option<Date>,
    ) -> Result<bool, TickError<S::Error>> {
        if self.overlap == Overlap::Allow {
            return Ok(false);
        }
        if let Some(id) = checkpoint.last_id() {
            match store.status(id).map_err(TickError::Store)? {
                Some(Status::Pending { .. } | Status::Claimed { .. }) => return Ok(true),
                Some(Status::Succeeded | Status::Failed) => {}
                None => return Err(TickError::MissingPrevious),
            }
        }
        // Scan once before the first possible admission. Only the normal
        // due-date loop can advance the checkpoint or change its last ID.
        if replay_through.is_none() {
            let mut day = checkpoint.next;
            let mut latest = day;
            for _ in advanced + 1..MAX_DAYS_PER_TICK {
                // A prior tick could not have submitted beyond the calendar.
                let Ok(next) = day.tomorrow() else { break };
                day = next;
                let Ok(slot) = self.slot(day) else { break };
                if let Some(ms) = slot {
                    let id = JobId::new(&format!("{}.{ms}", self.key))?;
                    if store.status(&id).map_err(TickError::Store)?.is_some() {
                        latest = day;
                    }
                }
            }
            *replay_through = Some(latest);
        }
        Ok(replay_through.is_some_and(|day| checkpoint.next < day))
    }
}
