//! A synchronous store for a dedicated, application-owned local SQLite file.
//! Use one connection per worker. Claims commit before returning to the handler.

use super::{Claim, Job, JobId, JobStore, MAX_PAYLOAD_BYTES, Outcome, Status, lease_expiry};
use rusqlite::{Connection, OpenFlags, Row, TransactionBehavior, params};
use std::{fmt, path::Path, time::Duration};

const APP_ID: i32 = i32::from_be_bytes(*b"YTJB");
const VERSION: i32 = 1;
const TABLE: &str = "CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    payload BLOB NOT NULL,
    due INTEGER NOT NULL CHECK (due >= 0),
    state TEXT NOT NULL DEFAULT 'pending',
    generation INTEGER NOT NULL DEFAULT 0,
    expiry INTEGER,
    CHECK ((state = 'pending' AND generation = 0 AND expiry IS NULL)
        OR (state = 'claimed' AND generation > 0 AND expiry IS NOT NULL AND expiry > due)
        OR (state IN ('succeeded','failed') AND generation > 0 AND expiry IS NULL))
) STRICT, WITHOUT ROWID";
const READY: &str = "CREATE INDEX jobs_ready ON jobs(due,id) WHERE state IN ('pending','claimed')";

/// A storage error is distinct from a duplicate submission or a stale lease.
#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    IncompatibleDatabase,
    InvalidTime,
    InvalidRecord,
}

impl From<rusqlite::Error> for Error {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Sqlite(_) => "SQLite job storage error",
            Self::IncompatibleDatabase => "expected a dedicated SQLite job database",
            Self::InvalidTime => "invalid job timestamp or lease",
            Self::InvalidRecord => "invalid stored job or exhausted generation",
        })
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(err) => Some(err),
            _ => None,
        }
    }
}

/// A durable store. Contention waits up to 500 ms in SQLite's busy handler.
pub struct SqliteStore {
    db: Connection,
}

impl SqliteStore {
    /// Initialize a fresh file or reopen a store with the same schema.
    /// The application provides a trusted path. No existing schemas are migrated.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::connection(path.as_ref(), false).map(|db| Self { db })
    }

    pub(super) fn connection(path: &Path, read_only: bool) -> Result<Connection, Error> {
        Self::open_layout(path, read_only, VERSION, TABLE, READY)
    }

    pub(super) fn open_layout(
        path: &Path,
        read_only: bool,
        expected: i32,
        table: &str,
        ready: &str,
    ) -> Result<Connection, Error> {
        if path.as_os_str().is_empty()
            || path == Path::new(":memory:")
            || path.as_os_str().as_encoded_bytes().starts_with(b"file:")
        {
            return Err(Error::IncompatibleDatabase);
        }
        let (flags, behavior) = if read_only {
            (
                OpenFlags::SQLITE_OPEN_READ_ONLY,
                TransactionBehavior::Deferred,
            )
        } else {
            (
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
                TransactionBehavior::Immediate,
            )
        };
        let mut db = Connection::open_with_flags(path, flags)?;
        db.busy_timeout(Duration::from_millis(500))?;
        let tx = db.transaction_with_behavior(behavior)?;
        let app: i32 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let (objects, known): (i64, i64) = tx.query_row(
            "SELECT count(*), count(*) FILTER (WHERE sql IN (?1,?2)) FROM sqlite_schema",
            [table, ready],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        match (app, version, objects, known) {
            (0, 0, 0, 0) if !read_only => {
                tx.execute(table, [])?;
                tx.execute(ready, [])?;
                tx.pragma_update(None, "application_id", APP_ID)?;
                tx.pragma_update(None, "user_version", expected)?;
            }
            (APP_ID, v, 2, 2) if v == expected => {}
            _ => return Err(Error::IncompatibleDatabase),
        }
        tx.commit()?;
        Ok(db)
    }
}

fn decode(row: &Row<'_>) -> Result<(Job, Status, i64), Error> {
    let due: i64 = row.get(3)?;
    let text = |index: usize| {
        row.get_ref(index)?
            .as_str()
            .map_err(|_| Error::InvalidRecord)
    };
    let payload = row
        .get_ref(2)?
        .as_blob()
        .map_err(|_| Error::InvalidRecord)?;
    let (id, kind) = (text(0)?, text(1)?);
    if id.len() > 64 || kind.len() > 64 || payload.len() > MAX_PAYLOAD_BYTES {
        return Err(Error::InvalidRecord);
    }
    let job = Job::from_json(id, kind, due, payload.to_vec()).map_err(|_| Error::InvalidRecord)?;
    let generation: i64 = row.get(5)?;
    let expiry: Option<i64> = row.get(6)?;
    let status = match (text(4)?, generation, expiry) {
        ("pending", 0, None) => Status::Pending {
            available_at_ms: due,
        },
        ("claimed", 1.., Some(expires_at_ms)) if expires_at_ms > due => Status::Claimed {
            generation,
            expires_at_ms,
        },
        ("succeeded", 1.., None) => Status::Succeeded,
        ("failed", 1.., None) => Status::Failed,
        _ => return Err(Error::InvalidRecord),
    };
    Ok((job, status, generation))
}

impl JobStore for SqliteStore {
    type Error = Error;

    fn submit(&mut self, job: &Job) -> Result<bool, Error> {
        Ok(self.db.execute(
            "INSERT INTO jobs(id,kind,payload,due) VALUES (?1,?2,?3,?4) ON CONFLICT(id) DO NOTHING",
            params![
                job.id().as_str(),
                job.kind(),
                job.payload(),
                job.available_at_ms()
            ],
        )? == 1)
    }

    fn status(&mut self, id: &JobId) -> Result<Option<Status>, Error> {
        let mut statement = self
            .db
            .prepare("SELECT id,kind,payload,due,state,generation,expiry FROM jobs WHERE id=?1")?;
        let mut rows = statement.query([id.as_str()])?;
        rows.next()?
            .map(|row| decode(row).map(|(_, status, _)| status))
            .transpose()
    }

    fn claim(&mut self, now_ms: i64, lease_ms: i64) -> Result<Option<Claim>, Error> {
        let expires_at_ms = lease_expiry(now_ms, lease_ms).map_err(|_| Error::InvalidTime)?;
        // Acquire the write reservation before selecting or decoding a candidate.
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (job, _, generation) = {
            let mut statement = tx.prepare(
                "SELECT id,kind,payload,due,state,generation,expiry FROM jobs
                 WHERE state IN ('pending','claimed') AND due<=?1 AND (expiry IS NULL OR expiry<=?1)
                 ORDER BY due,id LIMIT 1",
            )?;
            let mut rows = statement.query([now_ms])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            decode(row)?
        };
        let generation = generation.checked_add(1).ok_or(Error::InvalidRecord)?;
        tx.execute(
            "UPDATE jobs SET state='claimed',generation=?1,expiry=?2 WHERE id=?3",
            params![generation, expires_at_ms, job.id().as_str()],
        )?;
        tx.commit()?;
        Ok(Some(Claim {
            job,
            generation,
            expires_at_ms,
        }))
    }

    fn finish(&mut self, claim: &Claim, now_ms: i64, outcome: Outcome) -> Result<bool, Error> {
        if now_ms < 0 {
            return Err(Error::InvalidTime);
        }
        // Validate the current delivery under the same write reservation as settlement.
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut statement = tx.prepare(
                "SELECT id,kind,payload,due,state,generation,expiry FROM jobs
                 WHERE id=?1 AND state='claimed' AND generation=?2 AND expiry=?3 AND expiry>?4",
            )?;
            let mut rows = statement.query(params![
                claim.job.id().as_str(),
                claim.generation,
                claim.expires_at_ms,
                now_ms
            ])?;
            let Some(row) = rows.next()? else {
                return Ok(false);
            };
            decode(row)?;
        }
        let state = match outcome {
            Outcome::Succeeded => "succeeded",
            Outcome::Failed => "failed",
        };
        let changed = tx.execute(
            "UPDATE jobs SET state=?1,expiry=NULL WHERE id=?2 AND state='claimed'
             AND generation=?3 AND expiry=?4 AND expiry>?5",
            params![
                state,
                claim.job.id().as_str(),
                claim.generation,
                claim.expires_at_ms,
                now_ms
            ],
        )?;
        tx.commit()?;
        Ok(changed == 1)
    }
}
