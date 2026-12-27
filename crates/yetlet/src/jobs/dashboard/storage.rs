//! Metadata-only queries. Both v1 primary keys use bytewise ID order.

use super::{Counts, Item, ReadResult, unavailable};
use crate::jobs::identifier;
use axum::http::StatusCode;

pub(super) enum Reader {
    #[cfg(feature = "jobs-sqlite")]
    Sqlite(rusqlite::Connection),
    #[cfg(feature = "jobs-postgres")]
    Postgres(Box<::postgres::Client>, String),
}

impl Reader {
    fn table(&self) -> &str {
        match self {
            #[cfg(feature = "jobs-sqlite")]
            Self::Sqlite(_) => "jobs",
            #[cfg(feature = "jobs-postgres")]
            Self::Postgres(_, table) => table,
        }
    }

    // With a limit, read strictly after the cursor. Otherwise match one ID.
    pub(super) fn select(&mut self, id: &str, limit: Option<i64>) -> ReadResult<Vec<Item>> {
        let predicate = if limit.is_some() {
            "id > $1"
        } else {
            "id = $1"
        };
        let limit = limit.unwrap_or(1);
        let sql = format!(
            "SELECT id, kind, state FROM {} WHERE {predicate} ORDER BY id LIMIT $2",
            self.table()
        );
        match self {
            #[cfg(feature = "jobs-sqlite")]
            Self::Sqlite(db) => {
                let mut stmt = db.prepare(&sql).map_err(unavailable)?;
                let mut rows = stmt
                    .query(rusqlite::params![id, limit])
                    .map_err(unavailable)?;
                let mut items = Vec::new();
                while let Some(row) = rows.next().map_err(unavailable)? {
                    let text = |i: usize| {
                        row.get_ref(i)
                            .map_err(unavailable)?
                            .as_str()
                            .map_err(unavailable)
                    };
                    items.push(item(text(0)?, text(1)?, text(2)?)?);
                }
                Ok(items)
            }
            #[cfg(feature = "jobs-postgres")]
            Self::Postgres(db, _) => db
                .query(&sql, &[&id, &limit])
                .map_err(unavailable)?
                .iter()
                .map(|row| {
                    let text = |i: usize| row.try_get(i).map_err(unavailable);
                    item(text(0)?, text(1)?, text(2)?)
                })
                .collect(),
        }
    }

    pub(super) fn counts(&mut self) -> ReadResult<Counts> {
        let sql = format!(
            "SELECT count(*) FILTER (WHERE state='pending'),
                    count(*) FILTER (WHERE state='claimed'),
                    count(*) FILTER (WHERE state='succeeded'),
                    count(*) FILTER (WHERE state='failed') FROM {}",
            self.table()
        );
        let [pending, claimed, succeeded, failed] = match self {
            #[cfg(feature = "jobs-sqlite")]
            Self::Sqlite(db) => db
                .query_row(&sql, [], |row| {
                    Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
                })
                .map_err(unavailable)?,
            #[cfg(feature = "jobs-postgres")]
            Self::Postgres(db, _) => {
                let row = db.query_one(&sql, &[]).map_err(unavailable)?;
                let count = |i: usize| row.try_get(i).map_err(unavailable);
                [count(0)?, count(1)?, count(2)?, count(3)?]
            }
        };
        Ok(Counts {
            pending,
            claimed,
            succeeded,
            failed,
        })
    }
}

fn item(id: &str, kind: &str, state: &str) -> ReadResult<Item> {
    if !matches!(state, "pending" | "claimed" | "succeeded" | "failed") {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(Item {
        id: identifier(id).map_err(unavailable)?,
        kind: identifier(kind).map_err(unavailable)?,
        state: state.to_owned(),
    })
}
