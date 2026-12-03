//! #1451: `forjar trigger <name>` runs only the named rulebook's actions.

use super::cmd_trigger;

/// Two manual rulebooks; triggering `alpha` must not run `beta`'s script.
#[test]
fn trigger_runs_only_the_named_rulebook() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("beta-ran.txt");
    let rules = dir.path().join("forjar-rules.yaml");
    std::fs::write(
        &rules,
        format!(
            "rulebooks:\n  - name: alpha\n    events:\n      - type: manual\n    actions:\n      - script: \"echo a\"\n    cooldown_secs: 0\n  - name: beta\n    events:\n      - type: manual\n    actions:\n      - script: \"echo b > {}\"\n    cooldown_secs: 0\n",
            marker.display()
        ),
    )
    .unwrap();
    let result = cmd_trigger("alpha", &rules, &[], false, false);
    assert!(result.is_ok(), "{result:?}");
    assert!(!marker.exists(), "beta ran when only alpha was triggered");
}
