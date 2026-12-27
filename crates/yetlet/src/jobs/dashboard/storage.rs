//! Metadata-only queries. Both store versions use bytewise ID order.

use super::{Counts, Item, ReadResult, RetryInfo, StatusFilter, unavailable};
use crate::jobs::identifier;
use axum::http::StatusCode;

pub(super) enum Reader {
    #[cfg(feature = "jobs-sqlite")]
    Sqlite {
        db: rusqlite::Connection,
        retry: bool,
    },
    #[cfg(feature = "jobs-postgres")]
    Postgres {
        db: Box<::postgres::Client>,
        table: String,
        retry: bool,
    },
}

impl Reader {
    fn source(&self) -> (&str, bool) {
        match self {
            #[cfg(feature = "jobs-sqlite")]
            Self::Sqlite { retry, .. } => ("jobs", *retry),
            #[cfg(feature = "jobs-postgres")]
            Self::Postgres { table, retry, .. } => (table, *retry),
        }
    }

    pub(super) fn select(
        &mut self,
        after: &str,
        id: Option<&str>,
        status: Option<StatusFilter>,
        limit: i64,
    ) -> ReadResult<Vec<Item>> {
        // Keep exact lookups on the primary key even when a cursor is supplied.
        let (predicate, key) = match id {
            Some(id) if id <= after => return Ok(Vec::new()),
            Some(id) => ("id = $1", id),
            None => ("id > $1", after),
        };
        let (table, retry) = self.source();
        let (state, extra) = match status {
            Some(StatusFilter::Waiting | StatusFilter::Exhausted) if !retry => {
                return Ok(Vec::new());
            }
            Some(StatusFilter::Exhausted) => (Some("failed"), " AND generation=max_attempts"),
            _ => (status.map(StatusFilter::as_str), ""),
        };
        let columns = if retry {
            "id, kind, state, generation, max_attempts, retry_at"
        } else {
            "id, kind, state"
        };
        let sql = format!(
            "SELECT {columns} FROM {table}
             WHERE {predicate} AND (state = $2 OR $2 IS NULL){extra}
             ORDER BY id LIMIT $3"
        );
        match self {
            #[cfg(feature = "jobs-sqlite")]
            Self::Sqlite { db, .. } => {
                let mut stmt = db.prepare(&sql).map_err(unavailable)?;
                let mut rows = stmt
                    .query(rusqlite::params![key, state, limit])
                    .map_err(unavailable)?;
                let mut items = Vec::new();
                while let Some(row) = rows.next().map_err(unavailable)? {
                    let text = |i: usize| {
                        row.get_ref(i)
                            .map_err(unavailable)?
                            .as_str()
                            .map_err(unavailable)
                    };
                    let metadata = if retry {
                        Some((
                            row.get(3).map_err(unavailable)?,
                            row.get(4).map_err(unavailable)?,
                            row.get(5).map_err(unavailable)?,
                        ))
                    } else {
                        None
                    };
                    items.push(item(text(0)?, text(1)?, text(2)?, metadata)?);
                }
                Ok(items)
            }
            #[cfg(feature = "jobs-postgres")]
            Self::Postgres { db, .. } => db
                .query(&sql, &[&key, &state, &limit])
                .map_err(unavailable)?
                .iter()
                .map(|row| {
                    let text = |i: usize| row.try_get(i).map_err(unavailable);
                    let metadata = if retry {
                        Some((
                            row.try_get(3).map_err(unavailable)?,
                            row.try_get(4).map_err(unavailable)?,
                            row.try_get(5).map_err(unavailable)?,
                        ))
                    } else {
                        None
                    };
                    item(text(0)?, text(1)?, text(2)?, metadata)
                })
                .collect(),
        }
    }

    pub(super) fn counts(&mut self) -> ReadResult<Counts> {
        let (table, retry) = self.source();
        let extra = if retry {
            "count(*) FILTER (WHERE state='waiting'),
             count(*) FILTER (WHERE state='failed' AND generation=max_attempts)"
        } else {
            "CAST(NULL AS BIGINT), CAST(NULL AS BIGINT)"
        };
        let sql = format!(
            "SELECT count(*) FILTER (WHERE state='pending'),
                    count(*) FILTER (WHERE state='claimed'),
                    count(*) FILTER (WHERE state='succeeded'),
                    count(*) FILTER (WHERE state='failed'), {extra} FROM {table}"
        );
        match self {
            #[cfg(feature = "jobs-sqlite")]
            Self::Sqlite { db, .. } => db
                .query_row(&sql, [], |row| {
                    Ok(Counts {
                        pending: row.get(0)?,
                        claimed: row.get(1)?,
                        succeeded: row.get(2)?,
                        failed: row.get(3)?,
                        waiting: row.get(4)?,
                        exhausted: row.get(5)?,
                    })
                })
                .map_err(unavailable),
            #[cfg(feature = "jobs-postgres")]
            Self::Postgres { db, .. } => {
                let row = db.query_one(&sql, &[]).map_err(unavailable)?;
                Ok(Counts {
                    pending: row.try_get(0).map_err(unavailable)?,
                    claimed: row.try_get(1).map_err(unavailable)?,
                    succeeded: row.try_get(2).map_err(unavailable)?,
                    failed: row.try_get(3).map_err(unavailable)?,
                    waiting: row.try_get(4).map_err(unavailable)?,
                    exhausted: row.try_get(5).map_err(unavailable)?,
                })
            }
        }
    }
}

fn item(
    id: &str,
    kind: &str,
    state: &str,
    metadata: Option<(i64, i64, Option<i64>)>,
) -> ReadResult<Item> {
    let retry = if let Some((attempts, max_attempts, next_retry_at_ms)) = metadata {
        let valid = match (state, attempts, next_retry_at_ms) {
            ("pending", 0, None) => true,
            ("waiting", 1.., Some(1..)) => attempts < max_attempts,
            ("claimed" | "succeeded" | "failed", 1.., None) => attempts <= max_attempts,
            _ => false,
        };
        if max_attempts <= 0 || !valid {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        Some(RetryInfo {
            attempts,
            max_attempts,
            next_retry_at_ms,
            exhausted: state == "failed" && attempts == max_attempts,
        })
    } else if matches!(state, "pending" | "claimed" | "succeeded" | "failed") {
        None
    } else {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    };
    Ok(Item {
        id: identifier(id).map_err(unavailable)?,
        kind: identifier(kind).map_err(unavailable)?,
        state: state.to_owned(),
        retry,
    })
}
