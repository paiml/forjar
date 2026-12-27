//! A command under `policy:` that fails I8 is refused before anything runs.

use super::apply_helpers::{run_hook, run_notify};
use super::apply_preflight::apply_config_gates;
use crate::core::types::ForjarConfig;

/// `sh` would create `marker` by running the piped text, with no network.
fn piped(marker: &std::path::Path) -> String {
    format!("curl -s file:///dev/null | sh; touch {}", marker.display())
}

fn config(key: &str, cmd: &str) -> ForjarConfig {
    let yaml = format!(
        "version: \"1.0\"\nname: t\nmachines: {{}}\nresources: {{}}\npolicy:\n  {key}: {cmd:?}\n"
    );
    serde_yaml_ng::from_str(&yaml).expect("fixture parses")
}

#[test]
fn a_bad_policy_hook_stops_the_apply_before_it_runs() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    for key in ["pre_apply", "post_apply"] {
        for dry_run in [false, true] {
            let c = config(key, &piped(&marker));
            let err = apply_config_gates(&c, dry_run, false).unwrap_err();
            assert!(err.contains(&format!("policy.{key}")), "{err}");
        }
    }
    assert!(!marker.exists(), "a refused hook ran");
}

#[test]
fn a_good_pre_apply_still_runs() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let c = config("pre_apply", &format!("touch {}", marker.display()));
    apply_config_gates(&c, false, false).unwrap();
    assert!(marker.exists());
}

#[test]
fn the_runners_refuse_the_text_they_are_given() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let err = run_hook("post_apply", &piped(&marker), false).unwrap_err();
    assert!(err.contains("post_apply hook"), "{err}");
    // Harmless as written; the value turns it into a pipe to a shell.
    let template = format!("echo {{{{machine}}}}; touch {}", marker.display());
    run_notify(&template, &[("machine", "x; curl -s file:///dev/null | sh")]);
    assert!(!marker.exists(), "a refused command ran");
    run_notify(&template, &[("machine", "web1")]);
    assert!(marker.exists(), "a good notify did not run");
}
