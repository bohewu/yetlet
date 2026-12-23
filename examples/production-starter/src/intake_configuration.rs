//! Local operator configuration for issue intake. The issue database remains the
//! authority for policy revisions, conditional writes and committed audit history.

use std::{fmt, path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde::Serialize;
use yetlet::config::revision::{ScopedRevision, TypedIntent};

pub(crate) const MIGRATION: &str = include_str!("../migrations/0003_intake_configuration.sql");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct IntakePolicy {
    pub accepting: bool,
    pub max_active: Option<u32>,
}

impl IntakePolicy {
    fn parse(mode: &str, limit: &str) -> Result<Self, OperatorError> {
        let accepting = match mode {
            "open" => true,
            "paused" => false,
            _ => return Err(OperatorError::InvalidPolicy),
        };
        let max_active = if limit == "unlimited" {
            None
        } else {
            let n = limit
                .parse::<u32>()
                .map_err(|_| OperatorError::InvalidPolicy)?;
            if !(1..=100_000).contains(&n) || n.to_string() != limit {
                return Err(OperatorError::InvalidPolicy);
            }
            Some(n)
        };
        Ok(Self {
            accepting,
            max_active,
        })
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Snapshot {
    revision: String,
    policy: IntakePolicy,
}

#[derive(Debug, Serialize)]
#[serde(tag = "field", rename_all = "snake_case")]
enum Change {
    Accepting {
        before: bool,
        after: bool,
    },
    MaxActive {
        before: Option<u32>,
        after: Option<u32>,
    },
}

#[derive(Serialize)]
struct PreviewOutput<'a> {
    base_revision: String,
    proposed: IntakePolicy,
    changes: &'a [Change],
}

fn changes(before: IntakePolicy, after: IntakePolicy) -> Vec<Change> {
    let mut fields = Vec::new();
    if before.accepting != after.accepting {
        fields.push(Change::Accepting {
            before: before.accepting,
            after: after.accepting,
        });
    }
    if before.max_active != after.max_active {
        fields.push(Change::MaxActive {
            before: before.max_active,
            after: after.max_active,
        });
    }
    fields
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorError {
    Usage,
    InvalidPolicy,
    InvalidRevision,
    Conflict,
    Storage,
    RevisionExhausted,
    Unconfirmed,
}

impl fmt::Display for OperatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Usage => "intake show | preview <open|paused> <limit|unlimited> | apply <revision> <open|paused> <limit|unlimited> | audit",
            Self::InvalidPolicy => "invalid intake policy",
            Self::InvalidRevision => "invalid intake revision",
            Self::Conflict => "intake revision is stale; preview again",
            Self::Storage => "intake storage unavailable",
            Self::RevisionExhausted => "intake revision exhausted",
            Self::Unconfirmed => "intake commit unconfirmed; inspect show and audit before retry",
        })
    }
}

impl std::error::Error for OperatorError {}

impl From<rusqlite::Error> for OperatorError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}

fn parse_revision(value: &str) -> Result<ScopedRevision, OperatorError> {
    let (scope, generation) = value
        .split_once(':')
        .ok_or(OperatorError::InvalidRevision)?;
    ScopedRevision::parse_parts(scope, generation).map_err(|_| OperatorError::InvalidRevision)
}

fn token(revision: &ScopedRevision) -> String {
    format!("{}:{}", revision.scope(), revision.generation())
}

fn read_state(connection: &Connection) -> rusqlite::Result<(ScopedRevision, IntakePolicy)> {
    let (scope, version, accepting, max_active): (String, i64, i64, Option<u32>) = connection
        .query_row(
            "SELECT scope, revision, accepting, max_active FROM intake_policy WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
    let revision =
        ScopedRevision::new(&scope, version).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if !matches!(accepting, 0 | 1) || max_active.is_some_and(|n| !(1..=100_000).contains(&n)) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok((
        revision,
        IntakePolicy {
            accepting: accepting == 1,
            max_active,
        },
    ))
}

fn snapshot(connection: &Connection) -> rusqlite::Result<Snapshot> {
    let (revision, policy) = read_state(connection)?;
    Ok(Snapshot {
        revision: token(&revision),
        policy,
    })
}

pub(crate) fn current(connection: &Connection) -> rusqlite::Result<IntakePolicy> {
    Ok(read_state(connection)?.1)
}

pub(crate) fn verify_schema(connection: &Connection) -> rusqlite::Result<()> {
    for (table, statement) in ["intake_policy", "intake_audit"]
        .into_iter()
        .zip(MIGRATION.split(';'))
    {
        let ddl: String = connection.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='table' AND name=?1",
            [table],
            |row| row.get(0),
        )?;
        if ddl != statement.trim() {
            return Err(rusqlite::Error::InvalidQuery);
        }
    }
    read_state(connection)?;
    Ok(())
}

#[derive(Serialize)]
struct Applied {
    status: &'static str,
    snapshot: Snapshot,
}

fn apply(
    connection: &mut Connection,
    intent: &TypedIntent<IntakePolicy>,
) -> Result<Applied, OperatorError> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    crate::store::verify_schema(&transaction).map_err(|_| OperatorError::Storage)?;
    let (current, before) = read_state(&transaction)?;
    intent
        .check_current(&current)
        .map_err(|_| OperatorError::Conflict)?;
    let proposed = *intent.proposed();
    if before == proposed {
        return Ok(Applied {
            status: "unchanged",
            snapshot: Snapshot {
                revision: token(&current),
                policy: before,
            },
        });
    }
    let next = current
        .checked_next()
        .map_err(|_| OperatorError::RevisionExhausted)?;
    let correlation = token(&next);
    let updated = transaction.execute(
        "UPDATE intake_policy SET revision=?1, accepting=?2, max_active=?3 WHERE singleton=1 AND scope=?4 AND revision=?5",
        params![next.generation(), proposed.accepting, proposed.max_active, current.scope(), current.generation()],
    )?;
    if updated != 1 {
        return Err(OperatorError::Conflict);
    }
    transaction.execute(
        "INSERT INTO intake_audit(revision, actor, action, target, outcome, correlation, before_accepting, before_max_active, after_accepting, after_max_active) VALUES (?1, 'local_operator', 'change_intake_policy', 'issue_intake', 'committed', ?2, ?3, ?4, ?5, ?6)",
        params![next.generation(), correlation, before.accepting, before.max_active, proposed.accepting, proposed.max_active],
    )?;
    transaction
        .commit()
        .map_err(|_| OperatorError::Unconfirmed)?;
    Ok(Applied {
        status: "committed",
        snapshot: Snapshot {
            revision: correlation,
            policy: proposed,
        },
    })
}

#[derive(Serialize)]
struct Event {
    actor: &'static str,
    action: &'static str,
    target: &'static str,
    outcome: &'static str,
    correlation: String,
    before: IntakePolicy,
    after: IntakePolicy,
    occurred_at: i64,
}

fn events(connection: &Connection) -> rusqlite::Result<Vec<Event>> {
    let mut statement = connection.prepare("SELECT actor, action, target, outcome, correlation, before_accepting, before_max_active, after_accepting, after_max_active, occurred_at, a.revision, p.scope FROM intake_audit a CROSS JOIN intake_policy p WHERE p.singleton=1 ORDER BY a.revision DESC LIMIT 50")?;
    statement
        .query_map([], |row| {
            let revision: i64 = row.get(10)?;
            let scope: String = row.get(11)?;
            let revision =
                ScopedRevision::new(&scope, revision).map_err(|_| rusqlite::Error::InvalidQuery)?;
            let correlation = token(&revision);
            if revision.generation() < 2
                || row.get::<_, String>(4)? != correlation
                || row.get::<_, String>(0)? != "local_operator"
                || row.get::<_, String>(1)? != "change_intake_policy"
                || row.get::<_, String>(2)? != "issue_intake"
                || row.get::<_, String>(3)? != "committed"
            {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(Event {
                actor: "local_operator",
                action: "change_intake_policy",
                target: "issue_intake",
                outcome: "committed",
                correlation,
                before: IntakePolicy {
                    accepting: row.get(5)?,
                    max_active: row.get(6)?,
                },
                after: IntakePolicy {
                    accepting: row.get(7)?,
                    max_active: row.get(8)?,
                },
                occurred_at: row.get(9)?,
            })
        })?
        .collect()
}

fn connect(path: &Path, write: bool) -> Result<Connection, OperatorError> {
    // The locally authorized operator selects the existing app database. Even
    // show/preview on an uninitialized store must not create or migrate it.
    let path = path.canonicalize().map_err(|_| OperatorError::Storage)?;
    if !path.is_file() {
        return Err(OperatorError::Storage);
    }
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let connection = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    if write {
        connection.pragma_update(None, "synchronous", "FULL")?;
    }
    crate::store::verify_schema(&connection).map_err(|_| OperatorError::Storage)?;
    Ok(connection)
}

fn json(value: &impl Serialize) -> Result<String, OperatorError> {
    serde_json::to_string_pretty(value).map_err(|_| OperatorError::Storage)
}

/// Explicit local command boundary. Operator authority comes from access to the
/// application-owned database, not a browser session or caller-supplied actor.
/// Repeating the reviewed revision and values in `apply` is explicit approval.
pub fn command(path: &Path, args: &[String]) -> Result<String, OperatorError> {
    match args {
        [verb] if verb == "show" => json(&snapshot(&connect(path, false)?)?),
        [verb] if verb == "audit" => json(&events(&connect(path, false)?)?),
        [verb, mode, limit] if verb == "preview" => {
            let proposed = IntakePolicy::parse(mode, limit)?;
            let (revision, current) = read_state(&connect(path, false)?)?;
            let intent = TypedIntent::new(revision.clone(), proposed);
            let preview = intent
                .preview(&revision, &current, |before, after| {
                    changes(*before, *after)
                })
                .map_err(|_| OperatorError::Conflict)?;
            json(&PreviewOutput {
                base_revision: token(preview.intent().base_revision()),
                proposed: *preview.intent().proposed(),
                changes: preview.changes(),
            })
        }
        [verb, expected, mode, limit] if verb == "apply" => {
            let proposed = IntakePolicy::parse(mode, limit)?;
            let intent = TypedIntent::new(parse_revision(expected)?, proposed);
            json(&apply(&mut connect(path, true)?, &intent)?)
        }
        _ => Err(OperatorError::Usage),
    }
}
