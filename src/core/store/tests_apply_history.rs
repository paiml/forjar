//! Tests for FJ-4b apply history (USF 12a M19, falsifier F21).

#[cfg(test)]
mod tests {
    use crate::core::store::apply_history::*;
    use crate::core::store::db::open_state_db;
    use tempfile::NamedTempFile;

    fn row(host: &str, before: Option<&str>, after: Option<&str>) -> ApplyRow {
        ApplyRow {
            ts: "2026-12-02T12:00:00Z".into(),
            host: host.into(),
            resource: "file:/etc/motd".into(),
            action: "apply".into(),
            hash_before: before.map(Into::into),
            hash_after: after.map(Into::into),
            result: "changed".into(),
            duration_ms: 42,
            who: "forjar".into(),
        }
    }

    fn open() -> (rusqlite::Connection, NamedTempFile) {
        let f = NamedTempFile::new().unwrap();
        let conn = open_state_db(f.path()).unwrap();
        ensure(&conn).unwrap();
        (conn, f)
    }

    /// F21: apply a change, then break the host: the query for that host
    /// returns the apply row with both hashes.
    #[test]
    fn f21_apply_row_with_both_hashes_is_returned_for_host() {
        let (conn, _f) = open();
        record(&conn, &row("web-1", Some("aaa111"), Some("bbb222"))).unwrap();
        record(&conn, &row("db-1", Some("ccc333"), Some("ddd444"))).unwrap();
        let rows = last_for_host(&conn, "web-1", 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hash_before.as_deref(), Some("aaa111"));
        assert_eq!(rows[0].hash_after.as_deref(), Some("bbb222"));
        assert_eq!(rows[0].result, "changed");
    }

    #[test]
    fn rows_are_append_only_and_rollback_is_a_new_row() {
        let (conn, _f) = open();
        let id = record(&conn, &row("web-1", Some("aaa111"), Some("bbb222"))).unwrap();
        assert!(conn
            .execute("UPDATE apply_history SET result = 'x' WHERE id = ?1", [id])
            .is_err());
        assert!(conn
            .execute("DELETE FROM apply_history WHERE id = ?1", [id])
            .is_err());
        let mut back = row("web-1", Some("bbb222"), Some("aaa111"));
        back.action = "rollback".into();
        record(&conn, &back).unwrap();
        let rows = last_for_host(&conn, "web-1", 10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].action, "rollback");
    }

    #[test]
    fn unknown_action_is_refused() {
        let (conn, _f) = open();
        let mut bad = row("web-1", None, None);
        bad.action = "edit".into();
        assert!(record(&conn, &bad).is_err());
    }

    /// Spool fact (#2100): the newest row across all hosts, None when empty.
    #[test]
    fn latest_is_none_on_an_empty_table() {
        let (conn, _f) = open();
        assert_eq!(latest(&conn).unwrap(), None);
    }

    #[test]
    fn latest_is_the_highest_id_across_hosts() {
        let (conn, _f) = open();
        record(&conn, &row("web-1", Some("aaa111"), Some("bbb222"))).unwrap();
        record(&conn, &row("db-1", Some("ccc333"), Some("ddd444"))).unwrap();
        let newest = latest(&conn).unwrap().expect("two rows were recorded");
        assert_eq!(newest.host, "db-1");
        assert_eq!(newest.hash_after.as_deref(), Some("ddd444"));
    }

    #[test]
    fn latest_sees_a_rollback_row_as_newest() {
        let (conn, _f) = open();
        record(&conn, &row("web-1", Some("aaa111"), Some("bbb222"))).unwrap();
        let mut back = row("web-1", Some("bbb222"), Some("aaa111"));
        back.action = "rollback".into();
        record(&conn, &back).unwrap();
        let newest = latest(&conn).unwrap().expect("two rows were recorded");
        assert_eq!(newest.action, "rollback");
    }
}
