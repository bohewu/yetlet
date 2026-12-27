//! Synchronous PostgreSQL storage in a dedicated schema of an application database.
//! Use one connection per worker, outside async runtime threads. The application
//! chooses credentials, TLS verification, timeouts and server durability settings.
//! Protect the schema from unrelated writers and concurrent DDL.

use super::{Claim, Job, JobId, JobStore, MAX_PAYLOAD_BYTES, Outcome, Status, lease_expiry};
use ::postgres::{
    Client, Config, IsolationLevel, Row, Socket, Transaction,
    tls::{MakeTlsConnect, TlsConnect},
    types::Type,
};
use std::fmt;

/// Errors omit connection strings, server diagnostics and job payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidSchema,
    IncompatibleSchema,
    InvalidTime,
    InvalidRecord,
    Database,
}

impl From<::postgres::Error> for Error {
    fn from(_: ::postgres::Error) -> Self {
        Self::Database
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSchema => "invalid PostgreSQL jobs schema name",
            Self::IncompatibleSchema => "expected a dedicated PostgreSQL jobs schema",
            Self::InvalidTime => "invalid job timestamp or lease",
            Self::InvalidRecord => "invalid stored job or exhausted generation",
            Self::Database => "PostgreSQL job storage error",
        })
    }
}

impl std::error::Error for Error {}

/// One blocking connection. No transaction spans application handler work.
pub struct PostgresStore {
    db: Client,
    table: String,
}

impl PostgresStore {
    /// Connect with an application-supplied DSN and TLS connector. Create a
    /// missing schema or reopen this adapter's version. No schema is migrated.
    ///
    /// Use 1–63 lowercase ASCII letters, digits or underscores, starting with
    /// a letter or underscore. Names beginning with `pg_`, `public` itself
    /// and `information_schema` are reserved. Keep the schema separate from
    /// application tables. Call from a blocking thread outside a Tokio runtime.
    pub fn open<T>(dsn: &str, schema: &str, tls: T) -> Result<Self, Error>
    where
        T: MakeTlsConnect<Socket> + 'static + Send,
        T::TlsConnect: Send,
        T::Stream: Send,
        <T::TlsConnect as TlsConnect<Socket>>::Future: Send,
    {
        Self::connection(dsn, schema, tls, false).map(|(db, table)| Self { db, table })
    }

    pub(super) fn connection<T>(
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
        Self::open_layout(dsn, schema, tls, read_only, V1)
    }

    pub(super) fn open_layout<T>(
        dsn: &str,
        schema: &str,
        tls: T,
        read_only: bool,
        layout: Layout,
    ) -> Result<(Client, String), Error>
    where
        T: MakeTlsConnect<Socket> + 'static + Send,
        T::TlsConnect: Send,
        T::Stream: Send,
        <T::TlsConnect as TlsConnect<Socket>>::Future: Send,
    {
        if !(1..=63).contains(&schema.len())
            || schema.as_bytes()[0].is_ascii_digit()
            || !schema
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            || schema.starts_with("pg_")
            || matches!(schema, "public" | "information_schema")
        {
            return Err(Error::InvalidSchema);
        }
        let mut config: Config = dsn.parse()?;
        let mut db = config.notice_callback(|_| {}).connect(tls)?;
        db.batch_execute("SET search_path TO pg_catalog, pg_temp")?;
        let table = format!(r#""{schema}".jobs"#);
        if read_only {
            db.batch_execute("SET default_transaction_read_only = on")?;
        }
        initialize(&mut db, schema, &table, read_only, layout)?;
        Ok((db, table))
    }
}

pub(super) fn transaction(db: &mut Client) -> Result<Transaction<'_>, Error> {
    let mut tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()?;
    tx.batch_execute("SET LOCAL synchronous_commit = on")?;
    Ok(tx)
}

const VERSION: &str = "yetlet.jobs.postgres.v1";

pub(super) struct Layout {
    pub version: &'static str,
    pub columns: &'static [&'static str],
    pub create: fn(&str, &str) -> String,
}

fn initialize(
    db: &mut Client,
    schema: &str,
    table: &str,
    read_only: bool,
    layout: Layout,
) -> Result<(), Error> {
    let mut tx = transaction(db)?;
    // Serialize first opens per database and schema. The next READ COMMITTED
    // statement sees the preceding opener's commit even if this one waited.
    if !read_only {
        tx.query_one(
            "SELECT pg_advisory_xact_lock(1498696258, hashtext($1))",
            &[&schema],
        )?;
    }
    let existing = tx.query_opt(
        r#"SELECT obj_description(n.oid, 'pg_namespace') = $2 AND EXISTS (
            SELECT FROM pg_class c WHERE c.relnamespace = n.oid AND c.relname = 'jobs'
              AND c.relkind = 'r' AND c.relpersistence = 'p'
              AND NOT c.relrowsecurity AND NOT c.relhasrules AND NOT c.relhastriggers
              AND obj_description(c.oid, 'pg_class') = $2
              AND EXISTS (SELECT FROM pg_index i WHERE i.indrelid = c.oid
                          AND i.indisprimary AND i.indisvalid AND i.indkey::text = '1')
              AND (SELECT array_agg(a.attname::text || ':' || a.atttypid::regtype::text
                                      || CASE WHEN a.attnotnull THEN '!' ELSE '' END
                                      ORDER BY a.attnum)
                   FROM pg_attribute a WHERE a.attrelid = c.oid AND a.attnum > 0
                     AND NOT a.attisdropped)
                  = $3::text[]
              AND (SELECT a.attcollation FROM pg_attribute a
                   WHERE a.attrelid = c.oid AND a.attnum = 1) = '"C"'::regcollation
        ) FROM pg_namespace n WHERE n.nspname = $1"#,
        &[&schema, &layout.version, &layout.columns],
    )?;
    match existing {
        None if !read_only => tx.batch_execute(&(layout.create)(schema, table))?,
        Some(row) if row.try_get::<_, Option<bool>>(0)? == Some(true) => {}
        _ => return Err(Error::IncompatibleSchema),
    }
    tx.commit()?;
    Ok(())
}

const V1: Layout = Layout {
    version: VERSION,
    columns: &[
        "id:text!",
        "kind:text!",
        "payload:bytea!",
        "due:bigint!",
        "state:text!",
        "generation:bigint!",
        "expiry:bigint",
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
                CHECK ((state = 'pending' AND generation = 0 AND expiry IS NULL)
                    OR (state = 'claimed' AND generation > 0 AND expiry IS NOT NULL AND expiry > due)
                    OR (state IN ('succeeded','failed') AND generation > 0 AND expiry IS NULL))
            );
            CREATE INDEX jobs_ready ON {table}(due,id) WHERE state IN ('pending','claimed');
            COMMENT ON SCHEMA "{schema}" IS '{VERSION}';
            COMMENT ON TABLE {table} IS '{VERSION}';
        "#
        )
    },
};

fn decode(row: &Row) -> Result<(Job, Status, i64), Error> {
    let id: &str = row.try_get(0)?;
    let kind: &str = row.try_get(1)?;
    let payload: &[u8] = row.try_get(2)?;
    if id.len() > 64 || kind.len() > 64 || payload.len() > MAX_PAYLOAD_BYTES {
        return Err(Error::InvalidRecord);
    }
    let due: i64 = row.try_get(3)?;
    let job = Job::from_json(id, kind, due, payload.to_vec()).map_err(|_| Error::InvalidRecord)?;
    let generation: i64 = row.try_get(5)?;
    let expiry: Option<i64> = row.try_get(6)?;
    let status = match (row.try_get::<_, &str>(4)?, generation, expiry) {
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

impl JobStore for PostgresStore {
    type Error = Error;

    fn submit(&mut self, job: &Job) -> Result<bool, Error> {
        let mut tx = transaction(&mut self.db)?;
        // Typed binding keeps payload bytes out of the driver's statement
        // parameter debug formatting. Only the validated schema is interpolated.
        let inserted = tx
            .query_typed_opt(
                &format!(
                    "INSERT INTO {} (id, kind, payload, due) VALUES ($1, $2, $3, $4)
                      ON CONFLICT (id) DO NOTHING RETURNING 1",
                    self.table
                ),
                &[
                    (&job.id().as_str(), Type::TEXT),
                    (&job.kind(), Type::TEXT),
                    (&job.payload(), Type::BYTEA),
                    (&job.available_at_ms(), Type::INT8),
                ],
            )?
            .is_some();
        tx.commit()?;
        Ok(inserted)
    }

    fn status(&mut self, id: &JobId) -> Result<Option<Status>, Error> {
        self.db
            .query_opt(
                &format!(
                    "SELECT id,kind,payload,due,state,generation,expiry FROM {} WHERE id=$1",
                    self.table
                ),
                &[&id.as_str()],
            )?
            .map(|row| decode(&row).map(|(_, status, _)| status))
            .transpose()
    }

    fn claim(&mut self, now_ms: i64, lease_ms: i64) -> Result<Option<Claim>, Error> {
        let expires_at_ms = lease_expiry(now_ms, lease_ms).map_err(|_| Error::InvalidTime)?;
        let mut tx = transaction(&mut self.db)?;
        let Some(row) = tx.query_opt(
            &format!(
                "SELECT id,kind,payload,due,state,generation,expiry FROM {}
                      WHERE state IN ('pending','claimed') AND due <= $1
                        AND (expiry IS NULL OR expiry <= $1)
                      ORDER BY due,id LIMIT 1 FOR UPDATE SKIP LOCKED",
                self.table
            ),
            &[&now_ms],
        )?
        else {
            return Ok(None);
        };
        let (job, _, generation) = decode(&row)?;
        let generation = generation.checked_add(1).ok_or(Error::InvalidRecord)?;
        if tx.execute(
            &format!(
                "UPDATE {} SET state='claimed',generation=$1,expiry=$2 WHERE id=$3",
                self.table
            ),
            &[&generation, &expires_at_ms, &job.id().as_str()],
        )? != 1
        {
            return Err(Error::InvalidRecord);
        }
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
        let mut tx = transaction(&mut self.db)?;
        let Some(row) = tx.query_opt(
            &format!(
                "SELECT id,kind,payload,due,state,generation,expiry FROM {}
                      WHERE id=$1 AND state='claimed' AND generation=$2 AND expiry=$3
                        AND expiry>$4 FOR UPDATE",
                self.table
            ),
            &[
                &claim.job.id().as_str(),
                &claim.generation,
                &claim.expires_at_ms,
                &now_ms,
            ],
        )?
        else {
            return Ok(false);
        };
        // The row lock keeps this exact validated claim fenced through commit.
        decode(&row)?;
        let state = match outcome {
            Outcome::Succeeded => "succeeded",
            Outcome::Failed => "failed",
        };
        if tx.execute(
            &format!("UPDATE {} SET state=$1,expiry=NULL WHERE id=$2", self.table),
            &[&state, &claim.job.id().as_str()],
        )? != 1
        {
            return Err(Error::InvalidRecord);
        }
        tx.commit()?;
        Ok(true)
    }
}
