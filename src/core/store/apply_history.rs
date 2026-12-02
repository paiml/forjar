//! FJ-4b (USF 12a M19): optional apply history. One append-only row per forjar
//! transaction, with the resource hash before and after, so a factory query can
//! answer "what changed on this host before it broke" (falsifier F21).
//!
//! Stub: the functions are filled in after the failing test is red.

use rusqlite::Connection;

pub const APPLY_HISTORY_SQL: &str = "";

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

pub fn ensure(_conn: &Connection) -> Result<(), String> {
    Ok(())
}

pub fn record(_conn: &Connection, _row: &ApplyRow) -> Result<i64, String> {
    Err("stub".into())
}

pub fn last_for_host(
    _conn: &Connection,
    _host: &str,
    _limit: u32,
) -> Result<Vec<ApplyRow>, String> {
    Err("stub".into())
}
