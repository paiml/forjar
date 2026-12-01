//! #1452: `environments history` reads the keys the event writer emits.
use super::environments::history_line;

/// The writer stores `ts` and the event name under `event`; the text view must show both.
#[test]
fn history_line_shows_ts_and_event_name() {
    let ev: serde_json::Value = serde_json::from_str(
        r#"{"ts":"2026-01-02T03:04:05Z","event":"rollback_triggered","environment":"prod","failed_step":1,"reason":"manual rollback"}"#,
    )
    .unwrap();
    let line = history_line(&ev);
    assert!(line.contains("2026-01-02T03:04:05Z"), "{line}");
    assert!(line.contains("rollback_triggered"), "{line}");
    assert!(line.contains("manual rollback"), "{line}");
    assert!(!line.contains('?'), "{line}");
}
