//! Minimal `FromRow` trait and `prepare_cached` query helpers to eliminate
//! repetitive repository boilerplate while keeping raw `rusqlite` speed.

use rusqlite::{Connection, OptionalExtension, Params, Row};

use crate::infra::error::AppResult;

/// Deserialize one SQLite row into a typed domain record.
pub trait FromRow: Sized {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self>;
}

/// Single-column scalar rows (for example `SELECT id FROM ...`) can be read
/// directly as `String` through [`query_one`].
impl FromRow for String {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        row.get(0)
    }
}

/// Execute a parameterized SELECT using `prepare_cached` and collect all rows.
pub fn query_list<T: FromRow, P: Params>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> AppResult<Vec<T>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params, T::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Execute a parameterized SELECT using `prepare_cached` and return at most one row.
pub fn query_one<T: FromRow, P: Params>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> AppResult<Option<T>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let row = stmt.query_row(params, T::from_row).optional()?;
    Ok(row)
}
