//! #1451: `forjar trigger <name>` runs only the named rulebook's actions.
use super::trigger::cmd_trigger;

/// Both rulebooks match a manual event; only `alpha` is named, so `beta`'s
/// marker-creating script must not run.
#[test]
fn trigger_runs_only_the_named_rulebook() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("beta-ran");
    let rules = dir.path().join("forjar-rules.yaml");
    std::fs::write(
        &rules,
        format!(
            "rulebooks:\n  - name: alpha\n    events:\n      - type: manual\n    actions:\n      - script: \"true\"\n    cooldown_secs: 0\n  - name: beta\n    events:\n      - type: manual\n    actions:\n      - script: \"touch {}\"\n    cooldown_secs: 0\n",
            marker.display()
        ),
    )
    .unwrap();
    cmd_trigger("alpha", &rules, &[], false, false).unwrap();
    assert!(!marker.exists(), "beta's action ran for a trigger of alpha");
}
