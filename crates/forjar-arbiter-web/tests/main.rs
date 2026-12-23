//! Runs the built program: one line per demo row, dated to now.

use std::process::Command;

#[test]
fn the_program_prints_one_line_per_demo_row() {
    let out = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter-web"))
        .output()
        .expect("the program runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).expect("text");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 6, "{text}");
    for want in [
        "demo-alpha.load | 0.42 | fresh | 5s",
        "demo-alpha.disk | 71 | stale | 1m 40s",
        "demo-alpha.uptime | not measured | not measured | 10s",
    ] {
        assert!(lines.contains(&want), "{want} missing in:\n{text}");
    }
}
