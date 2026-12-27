use super::{
    Decision, Job, JobId, Policy, RetryClaim, RetryStatus, RetryStore, State,
    storage::{CHECK, COLUMNS, Locked, READY, Record, Row, encode},
};
use crate::jobs::{
    MAX_PAYLOAD_BYTES,
    postgres::{Error, Layout, PostgresStore as Database, transaction},
};
use ::postgres::{
    Client, Socket, Transaction,
    tls::{MakeTlsConnect, TlsConnect},
    types::Type,
};

const VERSION: &str = "yetlet.jobs.postgres.v2";
const V2: Layout = Layout {
    version: VERSION,
    columns: &[
        "id:text!",
        "kind:text!",
        "payload:bytea!",
        "due:bigint!",
        "state:text!",
        "generation:bigint!",
        "expiry:bigint",
        "max_attempts:bigint!",
        "delay_ms:bigint!",
        "retry_at:bigint",
        "identity:text!",
    ],
    create: |schema, table| {
        format!(
            r#"
        CREATE SCHEMA "{schema}";
        CREATE TABLE {table} (
            id text COLLATE "C" PRIMARY KEY CHECK (octet_length(id) BETWEEN 1 AND 64),
            kind text NOT NULL CHECK (octet_length(kind) BETWEEN 1 AND 64),
            payload bytea NOT NULL CHECK (octet_length(payload) BETWEEN 1 AND {MAX_PAYLOAD_BYTES}),
            due bigint NOT NULL CHECK (due >= 0),
            state text COLLATE "C" NOT NULL DEFAULT 'pending',
            generation bigint NOT NULL DEFAULT 0,
            expiry bigint,
            max_attempts bigint NOT NULL,
            delay_ms bigint NOT NULL,
            retry_at bigint,
            identity text NOT NULL DEFAULT replace(gen_random_uuid()::text,'-',''),
            {CHECK}
        );
        CREATE INDEX jobs_ready ON {table}(due,id) WHERE state IN ('pending','waiting','claimed');
        COMMENT ON SCHEMA "{schema}" IS '{VERSION}';
        COMMENT ON TABLE {table} IS '{VERSION}';
    "#
        )
    },
};

/// One blocking PostgreSQL connection to a dedicated v2 schema.
/// Use the application's TLS, durability and timeout policy as for v1.
pub struct PostgresStore {
    db: Client,
    table: String,
}

impl PostgresStore {
    /// Create a missing schema or reopen the marked v2 layout. No migration.
    pub fn open<T>(dsn: &str, schema: &str, tls: T) -> Result<Self, Error>
    where
        T: MakeTlsConnect<Socket> + 'static + Send,
        T::TlsConnect: Send,
        T::Stream: Send,
        <T::TlsConnect as TlsConnect<Socket>>::Future: Send,
    {
        Self::connection(dsn, schema, tls, false).map(|(db, table)| Self { db, table })
    }

    pub(in crate::jobs) fn connection<T>(
        dsn: &str,
        schema: &str,
        tls: T,
        read_only: bool,
    ) -> Result<(Client, String), Error>
    where
        T: MakeTlsConnect<Socket> + 'static + Send,
        T::TlsConnect: Send,
        T::Stream: Send,
        <T::TlsConnect as TlsConnect<Socket>>::Future: Send,
    {
        Database::open_layout(dsn, schema, tls, read_only, V2)
    }

    fn begin(&mut self) -> Result<Write<'_>, Error> {
        let mut tx = transaction(&mut self.db)?;
        // Acquire UPDATE's table lock before sampling the clock. A plain
        // SELECT FOR UPDATE alone would still permit a competing SHARE lock.
        tx.batch_execute(&format!("LOCK TABLE {} IN ROW EXCLUSIVE MODE", self.table))?;
        Ok(Write {
            tx,
            table: &self.table,
        })
    }
}

fn decode(row: ::postgres::Row) -> Result<Record, Error> {
    Row {
        id: row.try_get(0)?,
        kind: row.try_get(1)?,
        payload: row.try_get(2)?,
        due: row.try_get(3)?,
        state: row.try_get(4)?,
        generation: row.try_get(5)?,
        expiry: row.try_get(6)?,
        max_attempts: row.try_get(7)?,
        delay_ms: row.try_get(8)?,
        retry_at: row.try_get(9)?,
        identity: row.try_get(10)?,
    }
    .decode()
    .ok_or(Error::InvalidRecord)
}

struct Write<'a> {
    tx: Transaction<'a>,
    table: &'a str,
}

impl Locked for Write<'_> {
    type Error = Error;
    const INVALID_TIME: Error = Error::InvalidTime;
    const INVALID_RECORD: Error = Error::InvalidRecord;

    fn ready(&mut self, cutoff: i64) -> Result<Option<Record>, Error> {
        self.tx
            .query_opt(
                &format!(
                    "SELECT {COLUMNS} FROM {} {READY} FOR UPDATE SKIP LOCKED",
                    self.table
                ),
                &[&cutoff],
            )?
            .map(decode)
            .transpose()
    }

    fn find(&mut self, id: &JobId) -> Result<Option<Record>, Error> {
        self.tx
            .query_opt(
                &format!(
                    "SELECT {COLUMNS} FROM {} WHERE id=$1 FOR UPDATE",
                    self.table
                ),
                &[&id.as_str()],
            )?
            .map(decode)
            .transpose()
    }

    fn write(&mut self, id: &JobId, attempts: i64, state: State) -> Result<(), Error> {
        let (name, expiry, retry_at) = encode(state);
        if self.tx.execute(
            &format!(
                "UPDATE {} SET state=$1,generation=$2,expiry=$3,retry_at=$4 WHERE id=$5",
                self.table
            ),
            &[&name, &attempts, &expiry, &retry_at, &id.as_str()],
        )? != 1
        {
            return Err(Error::InvalidRecord);
        }
        Ok(())
    }
}

impl RetryStore for PostgresStore {
    type Error = Error;

    fn submit(&mut self, job: &Job, policy: &Policy) -> Result<bool, Error> {
        if policy.kind != job.kind() {
            return Err(Error::InvalidRecord);
        }
        let mut tx = transaction(&mut self.db)?;
        let inserted = tx
            .query_typed_opt(
                &format!(
                    "INSERT INTO {} (id,kind,payload,due,max_attempts,delay_ms)
                 VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO NOTHING RETURNING 1",
                    self.table
                ),
                &[
                    (&job.id().as_str(), Type::TEXT),
                    (&job.kind(), Type::TEXT),
                    (&job.payload(), Type::BYTEA),
                    (&job.available_at_ms(), Type::INT8),
                    (&policy.max_attempts, Type::INT8),
                    (&policy.delay_ms, Type::INT8),
                ],
            )?
            .is_some();
        tx.commit()?;
        Ok(inserted)
    }

    fn status(&mut self, id: &JobId) -> Result<Option<RetryStatus>, Error> {
        self.db
            .query_opt(
                &format!("SELECT {COLUMNS} FROM {} WHERE id=$1", self.table),
                &[&id.as_str()],
            )?
            .map(|row| decode(row).map(|record| record.status))
            .transpose()
    }

    fn claim(
        &mut self,
        clock: impl Fn() -> i64,
        lease_ms: i64,
    ) -> Result<Option<RetryClaim>, Error> {
        let mut write = self.begin()?;
        let claim = write.claim(clock, lease_ms)?;
        write.tx.commit()?;
        Ok(claim)
    }

    fn settle(
        &mut self,
        claim: &RetryClaim,
        clock: impl Fn() -> i64,
        decision: Decision,
    ) -> Result<bool, Error> {
        let mut write = self.begin()?;
        let changed = write.settle(claim, clock, decision)?;
        write.tx.commit()?;
        Ok(changed)
    }
}
