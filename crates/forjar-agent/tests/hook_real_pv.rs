//! End-to-end check against the real `pv` binary. Ignored by default because it
//! needs `pv` on PATH (or `FORJAR_AGENT_PV`). Run with:
//! `cargo test -p forjar-agent --test hook_real_pv -- --ignored`

use forjar_agent::hook::judge;
use std::path::{Path, PathBuf};

fn pv_bin() -> PathBuf {
    std::env::var_os("FORJAR_AGENT_PV")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("pv"))
}

fn shapes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("shapes")
}

fn event(command: &str) -> String {
    serde_json::json!({
        "tool_name": "Bash",
        "tool_input": { "command": command }
    })
    .to_string()
}

#[test]
#[ignore = "needs the pv binary; run with --ignored"]
fn real_pv_refuses_and_passes_as_expected() {
    let cases = [
        ("git push origin main", 0),
        ("git push --force origin main", 1),
        ("git push -f", 1),
        ("cd x && git push -f", 1),
        ("git push origin $BRANCH", 2),
    ];
    for (command, want) in cases {
        let verdict = judge(&event(command), &shapes(), &pv_bin());
        assert_eq!(verdict.code, want, "{command}: {}", verdict.reason);
    }
}
