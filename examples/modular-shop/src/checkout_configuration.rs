//! Operator-selected order limits. The same SQL store decides both the
//! configuration transition and whether a new checkout may commit.

use std::{fmt, path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde::Serialize;
use yetlet::audit::{AuditError, AuditEvent, AuditFields, AuditOutcome};
use yetlet::config::revision::{ScopedRevision, TypedIntent};

pub(crate) const MIGRATION: &str = include_str!("../migrations/0002_checkout_configuration.sql");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckoutLimits {
    pub units: Option<u32>,
    pub total_cents: Option<u32>,
}

impl CheckoutLimits {
    fn parse(units: &str, cents: &str) -> Result<Self, EditError> {
        fn limit(value: &str, maximum: u32) -> Result<Option<u32>, EditError> {
            if value == "unlimited" {
                return Ok(None);
            }
            let value_number: u32 = value.parse().map_err(|_| EditError::InvalidLimits)?;
            if value_number == 0 || value_number > maximum || value_number.to_string() != value {
                return Err(EditError::InvalidLimits);
            }
            Ok(Some(value_number))
        }
        Ok(Self {
            units: limit(units, 1000)?,
            total_cents: limit(cents, 10_000_000)?,
        })
    }

    pub(crate) fn permits(self, units: u32, total_cents: u32) -> bool {
        self.units.is_none_or(|limit| units <= limit)
            && self.total_cents.is_none_or(|limit| total_cents <= limit)
    }
}

fn parse_revision(value: &str) -> Result<ScopedRevision, EditError> {
    let (scope, generation) = value.split_once('/').ok_or(EditError::InvalidRevision)?;
    ScopedRevision::parse_parts(scope, generation).map_err(|_| EditError::InvalidRevision)
}

fn reference(revision: &ScopedRevision) -> String {
    format!("{}/{}", revision.scope(), revision.generation())
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct CurrentLimits {
    revision: String,
    limits: CheckoutLimits,
}

#[derive(Serialize)]
struct LimitChange {
    field: &'static str,
    from: Option<u32>,
    to: Option<u32>,
}

fn compare(old: CheckoutLimits, new: CheckoutLimits) -> Vec<LimitChange> {
    [
        ("units", old.units, new.units),
        ("total_cents", old.total_cents, new.total_cents),
    ]
    .into_iter()
    .filter(|(_, from, to)| from != to)
    .map(|(field, from, to)| LimitChange { field, from, to })
    .collect()
}

#[derive(Serialize)]
struct ReviewPlan<'a> {
    expected_revision: String,
    limits: CheckoutLimits,
    changes: &'a [LimitChange],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    Usage,
    InvalidLimits,
    InvalidRevision,
    Stale,
    Storage,
    Exhausted,
    CommitUnknown,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Usage => "checkout-policy show | preview <units|unlimited> <cents|unlimited> | apply <revision> <units|unlimited> <cents|unlimited> | audit",
            Self::InvalidLimits => "invalid checkout limits",
            Self::InvalidRevision => "invalid checkout policy revision",
            Self::Stale => "checkout policy changed; prepare a fresh preview",
            Self::Storage => "checkout policy storage unavailable",
            Self::Exhausted => "checkout policy generation exhausted",
            Self::CommitUnknown => "checkout policy commit unconfirmed; inspect show and audit before retry",
        })
    }
}

impl std::error::Error for EditError {}

impl From<rusqlite::Error> for EditError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}

fn load(connection: &Connection) -> rusqlite::Result<(ScopedRevision, CheckoutLimits)> {
    let (store, generation, units, total_cents): (String, i64, Option<u32>, Option<u32>) = connection.query_row(
        "SELECT store_identity, generation, unit_limit, value_limit_cents FROM checkout_limits WHERE id=1", [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let revision =
        ScopedRevision::new(&store, generation).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if units.is_some_and(|value| !(1..=1000).contains(&value))
        || total_cents.is_some_and(|value| !(1..=10_000_000).contains(&value))
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok((revision, CheckoutLimits { units, total_cents }))
}

pub(crate) fn current(connection: &Connection) -> rusqlite::Result<CheckoutLimits> {
    Ok(load(connection)?.1)
}

pub(crate) fn verify_schema(connection: &Connection) -> rusqlite::Result<()> {
    for (table, expected) in ["checkout_limits", "checkout_limit_history"]
        .into_iter()
        .zip(MIGRATION.split(';'))
    {
        let actual: String = connection.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='table' AND name=?1",
            [table],
            |row| row.get(0),
        )?;
        if actual != expected.trim() {
            return Err(rusqlite::Error::InvalidQuery);
        }
    }
    load(connection)?;
    Ok(())
}

#[derive(Serialize)]
struct Confirmation {
    result: &'static str,
    current: CurrentLimits,
}

struct LimitTransition {
    before: CheckoutLimits,
    after: CheckoutLimits,
}

fn limit_event(
    correlation: &str,
    recorded_at_unix_seconds: i64,
    change: LimitTransition,
) -> Result<AuditEvent<LimitTransition>, AuditError> {
    AuditEvent::new(
        AuditFields {
            actor: "local_operator",
            action: "set_checkout_limits",
            target: "checkout_limits",
            outcome: AuditOutcome::Committed,
            correlation: Some(correlation),
            recorded_at_unix_seconds,
        },
        change,
    )
}

fn commit_limits(
    connection: &mut Connection,
    intent: &TypedIntent<CheckoutLimits>,
) -> Result<Confirmation, EditError> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    crate::database::verify_schema(&tx).map_err(|_| EditError::Storage)?;
    let (actual, prior) = load(&tx)?;
    intent
        .check_current(&actual)
        .map_err(|_| EditError::Stale)?;
    let new = *intent.proposed();
    if new == prior {
        return Ok(Confirmation {
            result: "unchanged",
            current: CurrentLimits {
                revision: reference(&actual),
                limits: prior,
            },
        });
    }
    let next = actual.checked_next().map_err(|_| EditError::Exhausted)?;
    let count = tx.execute("UPDATE checkout_limits SET generation=?1, unit_limit=?2, value_limit_cents=?3 WHERE id=1 AND store_identity=?4 AND generation=?5", params![next.generation(), new.units, new.total_cents, actual.scope(), actual.generation()])?;
    if count != 1 {
        return Err(EditError::Stale);
    }
    let correlation = reference(&next);
    // The shop samples its database clock and owns both the history append
    // and the authoritative conditional write. No event is considered
    // committed separately from the configuration transaction.
    let recorded_at = tx.query_row("SELECT unixepoch()", [], |row| row.get(0))?;
    let event = limit_event(
        &correlation,
        recorded_at,
        LimitTransition {
            before: prior,
            after: new,
        },
    )
    .map_err(|_| EditError::Storage)?;
    let fields = event.fields();
    let change = event.payload();
    tx.execute("INSERT INTO checkout_limit_history(generation, actor, action, target, outcome, correlation, old_units, new_units, old_value, new_value, recorded_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![next.generation(), fields.actor, fields.action, fields.target, fields.outcome.as_str(), fields.correlation, change.before.units, change.after.units, change.before.total_cents, change.after.total_cents, fields.recorded_at_unix_seconds])?;
    tx.commit().map_err(|_| EditError::CommitUnknown)?;
    Ok(Confirmation {
        result: "committed",
        current: CurrentLimits {
            revision: correlation,
            limits: new,
        },
    })
}

#[derive(Serialize)]
struct HistoryProjection<'a> {
    actor: &'a str,
    action: &'a str,
    target: &'a str,
    outcome: &'static str,
    correlation: Option<&'a str>,
    changes: Vec<LimitChange>,
    recorded_at: i64,
}

fn history(connection: &Connection) -> rusqlite::Result<Vec<AuditEvent<LimitTransition>>> {
    let mut statement = connection.prepare("SELECT actor, action, target, outcome, correlation, old_units, new_units, old_value, new_value, recorded_at, h.generation, l.store_identity FROM checkout_limit_history h CROSS JOIN checkout_limits l WHERE l.id=1 ORDER BY h.generation DESC LIMIT 50")?;
    statement
        .query_map([], |row| {
            let generation: i64 = row.get(10)?;
            let store: String = row.get(11)?;
            let revision = ScopedRevision::new(&store, generation)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            let correlation = reference(&revision);
            if revision.generation() < 2 {
                return Err(rusqlite::Error::InvalidQuery);
            }
            let before = CheckoutLimits {
                units: row.get(5)?,
                total_cents: row.get(7)?,
            };
            let after = CheckoutLimits {
                units: row.get(6)?,
                total_cents: row.get(8)?,
            };
            let recorded_at: i64 = row.get(9)?;
            let event = limit_event(&correlation, recorded_at, LimitTransition { before, after })
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            let (actor, action, target, outcome, stored_correlation): (
                String,
                String,
                String,
                String,
                String,
            ) = (
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            );
            let stored = AuditFields {
                actor: &actor,
                action: &action,
                target: &target,
                outcome: AuditOutcome::parse(&outcome)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                correlation: Some(&stored_correlation),
                recorded_at_unix_seconds: recorded_at,
            };
            if stored != event.fields() {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(event)
        })?
        .collect()
}

fn open_existing(path: &Path, writable: bool) -> Result<Connection, EditError> {
    let path = path.canonicalize().map_err(|_| EditError::Storage)?;
    if !path.is_file() {
        return Err(EditError::Storage);
    }
    let flags = if writable {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let connection = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    if writable {
        connection.pragma_update(None, "synchronous", "FULL")?;
    }
    crate::database::verify_schema(&connection).map_err(|_| EditError::Storage)?;
    Ok(connection)
}

fn output(value: &impl Serialize) -> Result<String, EditError> {
    serde_json::to_string_pretty(value).map_err(|_| EditError::Storage)
}

/// A separate local-operator command, using permissions on the selected shop
/// database as its authority. No customer/session route has access to edits.
pub fn command(path: &Path, args: &[String]) -> Result<String, EditError> {
    match args {
        [verb] if verb == "show" => {
            let (revision, limits) = load(&open_existing(path, false)?)?;
            output(&CurrentLimits {
                revision: reference(&revision),
                limits,
            })
        }
        [verb] if verb == "audit" => {
            let history = history(&open_existing(path, false)?)?;
            let projection: Vec<_> = history
                .iter()
                .map(|event| {
                    let fields = event.fields();
                    let change = event.payload();
                    HistoryProjection {
                        actor: fields.actor,
                        action: fields.action,
                        target: fields.target,
                        outcome: fields.outcome.as_str(),
                        correlation: fields.correlation,
                        changes: compare(change.before, change.after),
                        recorded_at: fields.recorded_at_unix_seconds,
                    }
                })
                .collect();
            output(&projection)
        }
        [verb, units, cents] if verb == "preview" => {
            let limits = CheckoutLimits::parse(units, cents)?;
            let (revision, prior) = load(&open_existing(path, false)?)?;
            let intent = TypedIntent::new(revision.clone(), limits);
            let preview = intent
                .preview(&revision, &prior, |before, after| compare(*before, *after))
                .map_err(|_| EditError::Stale)?;
            output(&ReviewPlan {
                expected_revision: reference(preview.intent().base_revision()),
                limits: *preview.intent().proposed(),
                changes: preview.changes(),
            })
        }
        [verb, revision, units, cents] if verb == "apply" => {
            let expected = parse_revision(revision)?;
            let new = CheckoutLimits::parse(units, cents)?;
            let intent = TypedIntent::new(expected, new);
            output(&commit_limits(&mut open_existing(path, true)?, &intent)?)
        }
        _ => Err(EditError::Usage),
    }
}
