//! FJ-4b (USF 12a M19): optional apply history. One append-only row per forjar
//! transaction, with the resource hash before and after, so a factory query can
//! answer "what changed on this host before it broke" (falsifier F21).

use rusqlite::{params, Connection};

use crate::core::error::ForjarError;

/// Schema for the append-only history. UPDATE and DELETE are refused by
/// triggers; `action` is limited to apply or rollback (a rollback is a new row).
pub const APPLY_HISTORY_SQL: &str = "
CREATE TABLE IF NOT EXISTS apply_history (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    ts          TEXT NOT NULL,
    host        TEXT NOT NULL,
    resource    TEXT NOT NULL,
    action      TEXT NOT NULL CHECK (action IN ('apply', 'rollback')),
    hash_before TEXT,
    hash_after  TEXT,
    result      TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    who         TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS apply_history_host ON apply_history (host, id);
CREATE TRIGGER IF NOT EXISTS apply_history_no_update BEFORE UPDATE ON apply_history
BEGIN SELECT RAISE(ABORT, 'apply_history is append-only'); END;
CREATE TRIGGER IF NOT EXISTS apply_history_no_delete BEFORE DELETE ON apply_history
BEGIN SELECT RAISE(ABORT, 'apply_history is append-only'); END;
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyRow {
    pub ts: String,
    pub host: String,
    pub resource: String,
    pub action: String,
    pub hash_before: Option<String>,
    pub hash_after: Option<String>,
    pub result: String,
    pub duration_ms: i64,
    pub who: String,
}

pub fn ensure(conn: &Connection) -> Result<(), ForjarError> {
    conn.execute_batch(APPLY_HISTORY_SQL)
        .map_err(|e| ForjarError::other(e.to_string()))
}

/// Append one row and return its id. The CHECK constraint refuses any
/// action other than apply or rollback.
pub fn record(conn: &Connection, row: &ApplyRow) -> Result<i64, ForjarError> {
    conn.execute(
        "INSERT INTO apply_history (ts, host, resource, action, hash_before, hash_after, result, duration_ms, who)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            row.ts,
            row.host,
            row.resource,
            row.action,
            row.hash_before,
            row.hash_after,
            row.result,
            row.duration_ms,
            row.who
        ],
    )
    .map_err(|e| ForjarError::other(e.to_string()))?;
    Ok(conn.last_insert_rowid())
}

/// The newest row across all hosts, or `None` on an empty table. This is what
/// the spool fact reports: one record an observer can read without knowing
/// which host changed last.
pub fn latest(conn: &Connection) -> Result<Option<ApplyRow>, ForjarError> {
    let mut stmt = conn
        .prepare(
            "SELECT ts, host, resource, action, hash_before, hash_after, result, duration_ms, who
             FROM apply_history ORDER BY id DESC LIMIT 1",
        )
        .map_err(|e| ForjarError::other(e.to_string()))?;
    let mut rows = stmt
        .query_map([], |r| {
            Ok(ApplyRow {
                ts: r.get(0)?,
                host: r.get(1)?,
                resource: r.get(2)?,
                action: r.get(3)?,
                hash_before: r.get(4)?,
                hash_after: r.get(5)?,
                result: r.get(6)?,
                duration_ms: r.get(7)?,
                who: r.get(8)?,
            })
        })
        .map_err(|e| ForjarError::other(e.to_string()))?;
    rows.next()
        .transpose()
        .map_err(|e| ForjarError::other(e.to_string()))
}

/// Newest rows first for one host, at most `limit`.
pub fn last_for_host(
    conn: &Connection,
    host: &str,
    limit: u32,
) -> Result<Vec<ApplyRow>, ForjarError> {
    let mut stmt = conn
        .prepare(
            "SELECT ts, host, resource, action, hash_before, hash_after, result, duration_ms, who
             FROM apply_history WHERE host = ?1 ORDER BY id DESC LIMIT ?2",
        )
        .map_err(|e| ForjarError::other(e.to_string()))?;
    let rows = stmt
        .query_map(params![host, limit], |r| {
            Ok(ApplyRow {
                ts: r.get(0)?,
                host: r.get(1)?,
                resource: r.get(2)?,
                action: r.get(3)?,
                hash_before: r.get(4)?,
                hash_after: r.get(5)?,
                result: r.get(6)?,
                duration_ms: r.get(7)?,
                who: r.get(8)?,
            })
        })
        .map_err(|e| ForjarError::other(e.to_string()))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| ForjarError::other(e.to_string()))
}
