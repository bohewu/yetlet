use super::{
    Decision, Job, JobId, Policy, RetryClaim, RetryStatus, RetryStore, State,
    storage::{CHECK, COLUMNS, Locked, READY, Record, Row, encode},
};
use crate::jobs::sqlite::{Error, SqliteStore as Database};
use rusqlite::{Connection, Params, Transaction, TransactionBehavior, params};
use std::path::Path;

/// SQLite v2 storage in a dedicated file with the same busy timeout as v1.
pub struct SqliteStore {
    db: Connection,
}

impl SqliteStore {
    /// Initialize a fresh file or reopen an exact v2 layout. No migration.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::connection(path.as_ref(), false).map(|db| Self { db })
    }

    pub(in crate::jobs) fn connection(path: &Path, read_only: bool) -> Result<Connection, Error> {
        let table = format!(
            "CREATE TABLE jobs (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            payload BLOB NOT NULL,
            due INTEGER NOT NULL CHECK (due >= 0),
            state TEXT NOT NULL DEFAULT 'pending',
            generation INTEGER NOT NULL DEFAULT 0,
            expiry INTEGER,
            max_attempts INTEGER NOT NULL,
            delay_ms INTEGER NOT NULL,
            retry_at INTEGER,
            identity TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
            {CHECK}
        ) STRICT, WITHOUT ROWID"
        );
        let ready = "CREATE INDEX jobs_ready ON jobs(due,id) WHERE state IN ('pending','waiting','claimed')";
        Database::open_layout(path, read_only, 2, &table, ready)
    }
}

fn read(db: &Connection, predicate: &str, args: impl Params) -> Result<Option<Record>, Error> {
    let mut statement = db.prepare(&format!("SELECT {COLUMNS} FROM jobs {predicate}"))?;
    let mut rows = statement.query(args)?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let text = |index: usize| {
        row.get_ref(index)?
            .as_str()
            .map_err(|_| Error::InvalidRecord)
    };
    Row {
        id: text(0)?,
        kind: text(1)?,
        payload: row
            .get_ref(2)?
            .as_blob()
            .map_err(|_| Error::InvalidRecord)?,
        due: row.get(3)?,
        state: text(4)?,
        generation: row.get(5)?,
        expiry: row.get(6)?,
        max_attempts: row.get(7)?,
        delay_ms: row.get(8)?,
        retry_at: row.get(9)?,
        identity: text(10)?,
    }
    .decode()
    .map(Some)
    .ok_or(Error::InvalidRecord)
}

impl Locked for Transaction<'_> {
    type Error = Error;
    const INVALID_TIME: Error = Error::InvalidTime;
    const INVALID_RECORD: Error = Error::InvalidRecord;

    fn ready(&mut self, cutoff: i64) -> Result<Option<Record>, Error> {
        read(self, READY, [cutoff])
    }

    fn find(&mut self, id: &JobId) -> Result<Option<Record>, Error> {
        read(self, "WHERE id=?1", [id.as_str()])
    }

    fn write(&mut self, id: &JobId, attempts: i64, state: State) -> Result<(), Error> {
        let (name, expiry, retry_at) = encode(state);
        if self.execute(
            "UPDATE jobs SET state=?1,generation=?2,expiry=?3,retry_at=?4 WHERE id=?5",
            params![name, attempts, expiry, retry_at, id.as_str()],
        )? != 1
        {
            return Err(Error::InvalidRecord);
        }
        Ok(())
    }
}

impl RetryStore for SqliteStore {
    type Error = Error;

    fn submit(&mut self, job: &Job, policy: &Policy) -> Result<bool, Error> {
        if policy.kind != job.kind() {
            return Err(Error::InvalidRecord);
        }
        Ok(self.db.execute(
            "INSERT INTO jobs(id,kind,payload,due,max_attempts,delay_ms)
             VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO NOTHING",
            params![
                job.id().as_str(),
                job.kind(),
                job.payload(),
                job.available_at_ms(),
                policy.max_attempts,
                policy.delay_ms
            ],
        )? == 1)
    }

    fn status(&mut self, id: &JobId) -> Result<Option<RetryStatus>, Error> {
        Ok(read(&self.db, "WHERE id=?1", [id.as_str()])?.map(|row| row.status))
    }

    fn claim(
        &mut self,
        clock: impl Fn() -> i64,
        lease_ms: i64,
    ) -> Result<Option<RetryClaim>, Error> {
        let mut tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let claim = tx.claim(clock, lease_ms)?;
        tx.commit()?;
        Ok(claim)
    }

    fn settle(
        &mut self,
        claim: &RetryClaim,
        clock: impl Fn() -> i64,
        decision: Decision,
    ) -> Result<bool, Error> {
        let mut tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.settle(claim, clock, decision)?;
        tx.commit()?;
        Ok(changed)
    }
}
