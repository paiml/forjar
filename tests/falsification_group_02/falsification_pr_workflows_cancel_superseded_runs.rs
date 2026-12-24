//! Refs fleet-sup 10:16Z (Noah order 10:14Z): every workflow triggered by
//! `pull_request` carries a top-level `concurrency` block, so a new push
//! cancels that PR's older queued or running runs, and ONLY a PR run is ever
//! cancelled.
//!
//! The required shape:
//!
//! ```yaml
//! concurrency:
//!   group: ${{ github.workflow }}-${{ github.event.pull_request.number || github.run_id }}
//!   # or, as #971 set it: ${{ github.workflow }}-${{ github.head_ref || github.run_id }}
//!   cancel-in-progress: ${{ github.event_name == 'pull_request' }}
//! ```
//!
//! Why `run_id` and not `ref` for the non-PR fallback: a group that two
//! non-PR runs share replaces the PENDING one even with
//! `cancel-in-progress: false`, so two quick pushes to main would silently
//! skip a main run; a unique group per run is never cancelled or replaced. That
//! replacement is wanted for some pushes to main (see `NEWEST_ONLY` below); tag,
//! schedule, hand start, merge_group, release and train/** runs keep their own
//! group (train/** runs are push events since #971, not pull_request).
//!
//! The rule is a pure function (`violations`) so the mutants below can prove
//! the test would catch each way of breaking it.

use serde_yaml_ng::Value;
use std::path::Path;

const CANCEL: &str = "${{ github.event_name == 'pull_request' }}";

fn trigger_names(doc: &Value) -> Vec<String> {
    // YAML 1.1 reads the key `on` as the boolean true; accept either spelling.
    let on = doc
        .get("on")
        .or_else(|| doc.get(Value::Bool(true)))
        .cloned()
        .unwrap_or(Value::Null);
    match on {
        Value::String(s) => vec![s],
        Value::Sequence(v) => v
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        Value::Mapping(m) => m
            .keys()
            .filter_map(|k| k.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// Every way `text` (a workflow file) breaks the cancel-superseded rule.
fn violations(text: &str) -> Vec<String> {
    let doc: Value = serde_yaml_ng::from_str(text).expect("workflow parses as YAML");
    if !trigger_names(&doc).iter().any(|t| t == "pull_request") {
        return Vec::new();
    }
    let Some(c) = doc.get("concurrency") else {
        return vec!["no top-level `concurrency` block".into()];
    };
    let mut out = Vec::new();
    let group = c.get("group").and_then(Value::as_str).unwrap_or("");
    let per_pr =
        group.contains("github.event.pull_request.number") || group.contains("github.head_ref");
    if !group.contains("github.workflow") || !per_pr {
        out.push(format!(
            "group `{group}` is not per workflow and per PR (number or head_ref)"
        ));
    }
    if group.contains("github.ref") && !per_pr {
        out.push("group is per ref only".into());
    }
    match c.get("cancel-in-progress") {
        Some(Value::String(s)) if s == CANCEL => {}
        other => out.push(format!(
            "cancel-in-progress is {other:?}, want `{CANCEL}` (a bare true would cancel main/train runs)"
        )),
    }
    out
}

const GOOD: &str = "on:\n  push:\n    branches: [main]\n  pull_request:\nconcurrency:\n  group: ${{ github.workflow }}-${{ github.event.pull_request.number || github.run_id }}\n  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\njobs: {}\n";

#[test]
fn every_pull_request_workflow_cancels_superseded_runs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let mut seen = Vec::new();
    let mut bad = Vec::new();
    for e in std::fs::read_dir(&dir).expect("read .github/workflows") {
        let p = e.expect("dir entry").path();
        if !p.extension().is_some_and(|x| x == "yml" || x == "yaml") {
            continue;
        }
        let text = std::fs::read_to_string(&p).expect("read workflow");
        let v = violations(&text);
        if trigger_names(&serde_yaml_ng::from_str(&text).expect("yaml"))
            .iter()
            .any(|t| t == "pull_request")
        {
            seen.push(p.file_stem().unwrap().to_string_lossy().into_owned());
        }
        for m in v {
            bad.push(format!("{}: {m}", p.file_name().unwrap().to_string_lossy()));
        }
    }
    // fleet-sup 17:05Z: after #953/#971 the PR workflows are audit, ci, lint (and any others
    // that still trigger on pull_request); the floor is 3, down from 9, so discovery still
    // fails if the glob stops finding them.
    assert!(
        seen.len() >= 3,
        "discovery found only {} pull_request workflows (floor 3): {seen:?}",
        seen.len()
    );
    assert!(
        bad.is_empty(),
        "superseded runs are not cancelled:\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_rule_accepts_the_required_shape() {
    assert!(violations(GOOD).is_empty());
}

#[test]
fn mutant_missing_block_is_caught() {
    let m = GOOD.replace("concurrency:\n  group: ${{ github.workflow }}-${{ github.event.pull_request.number || github.run_id }}\n  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n", "");
    assert_eq!(
        violations(&m),
        vec!["no top-level `concurrency` block".to_string()]
    );
}

#[test]
fn mutant_unconditional_cancel_is_caught() {
    let m = GOOD.replace("${{ github.event_name == 'pull_request' }}", "true");
    assert!(violations(&m)
        .iter()
        .any(|v| v.contains("cancel-in-progress")));
}

#[test]
fn mutant_group_per_ref_only_is_caught() {
    let m = GOOD.replace(
        "${{ github.event.pull_request.number || github.run_id }}",
        "${{ github.ref }}",
    );
    assert!(!violations(&m).is_empty());
}

#[test]
fn the_rule_accepts_head_ref_groups() {
    let m = GOOD.replace("github.event.pull_request.number", "github.head_ref");
    assert!(violations(&m).is_empty());
}

#[test]
fn mutant_group_without_workflow_is_caught() {
    let m = GOOD.replace("github.workflow", "x");
    assert!(!violations(&m).is_empty());
}

#[test]
fn a_workflow_without_a_pull_request_trigger_is_exempt() {
    let m = "on:\n  push:\n    branches: [main]\njobs: {}\n";
    assert!(violations(m).is_empty());
}

/// A PR gate makes no network fetch and uses no floating toolchain (Noah, 2026-11-10).
#[test]
fn pr_workflows_install_nothing_over_the_network() {
    let banned = [
        "dtolnay/rust-toolchain",
        "toolchain install",
        "cargo install",
    ];
    for name in ["behavior", "convergence", "mutation", "quorum"] {
        let path = format!(
            "{}/.github/workflows/{name}.yml",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            for b in banned {
                assert!(
                    !line.contains(b),
                    "{name}.yml:{} fetches over the network: {line}",
                    n + 1
                );
            }
        }
    }
}

/// The group of the workflows where only the newest merge needs to wait: a PR
/// by its branch, a first-attempt push to main one shared name (`:` is not legal
/// in a branch name, so no PR can join it), everything else (tag, schedule, hand
/// start, re-run, train/**) by its own run id.
const NEWEST_ONLY: &str = "${{ github.workflow }}-${{ github.head_ref || (github.event_name == 'push' && github.ref == 'refs/heads/main' && github.run_attempt == 1 && 'push:main') || github.run_id }}";

/// lint.yml is not here: its file-health job judges `event.before..HEAD`, so
/// every push to main needs a run of its own.
const NEWEST_ONLY_WORKFLOWS: [&str; 6] =
    ["behavior", "ci", "convergence", "docs", "msrv", "proofs"];

fn main_queue_violations(text: &str) -> Vec<String> {
    let doc: Value = serde_yaml_ng::from_str(text).expect("workflow parses as YAML");
    let get = |k: &str| doc.get("concurrency").and_then(|c| c.get(k));
    let mut out = Vec::new();
    if get("group").and_then(Value::as_str) != Some(NEWEST_ONLY) {
        out.push("a push to main has a group of its own, or shares one it must not".into());
    }
    if get("cancel-in-progress").and_then(Value::as_str) != Some(CANCEL) {
        out.push("a started run on main can be cut off".into());
    }
    out
}

fn repo_file(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).expect("read")
}

#[test]
fn pushes_to_main_share_one_waiting_place() {
    for name in NEWEST_ONLY_WORKFLOWS {
        let text = repo_file(&format!(".github/workflows/{name}.yml"));
        let got = main_queue_violations(&text);
        assert!(got.is_empty(), "{name}.yml: {got:?}");
        for (planted, from, to) in [
            (
                "run_id again",
                NEWEST_ONLY,
                "${{ github.workflow }}-${{ github.head_ref || github.run_id }}",
            ),
            ("cancel on main", CANCEL, "true"),
            (
                "tags share main's place",
                "github.ref == 'refs/heads/main' && ",
                "",
            ),
            (
                "hand starts share main's place",
                "github.event_name == 'push' && ",
                "",
            ),
        ] {
            let mutant = text.replace(from, to);
            assert_ne!(mutant, text, "{name}.yml: {planted} planted nothing");
            assert!(
                !main_queue_violations(&mutant).is_empty(),
                "{name}.yml: {planted} is not caught"
            );
        }
    }
}

/// A replaced run never judges its commits, so the run that takes its place
/// cannot classify from its own push range: on main it classifies everything.
#[test]
fn a_push_to_main_is_classified_as_unmeasured() {
    let action: Value =
        serde_yaml_ng::from_str(&repo_file(".github/actions/changed-class/action.yml"))
            .expect("yaml");
    let script = action["runs"]["steps"][0]["run"].as_str().expect("script");
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let sh = |cmd: &str, envs: &[(&str, &str)]| {
        let mut c = std::process::Command::new("bash");
        c.arg("-c").arg(cmd).current_dir(root);
        for (k, v) in envs {
            c.env(k, v);
        }
        let o = c.output().expect("bash");
        assert!(o.status.success(), "{cmd}: {o:?}");
    };
    std::fs::create_dir_all(root.join("scripts/ci")).expect("mkdir");
    std::fs::write(
        root.join("scripts/ci/changed-class.sh"),
        repo_file("scripts/ci/changed-class.sh"),
    )
    .expect("copy classifier");
    let git = "git -c user.name=t -c user.email=t@example.invalid";
    sh(
        &format!("git init -q . && git add -A && {git} commit -qm a"),
        &[],
    );
    sh(
        &format!("mkdir docs && echo x > docs/note.md && git add -A && {git} commit -qm b"),
        &[],
    );
    let before = std::process::Command::new("git")
        .args(["rev-parse", "HEAD~1"])
        .current_dir(root)
        .output()
        .expect("git");
    let before = String::from_utf8_lossy(&before.stdout).trim().to_string();
    for (git_ref, want) in [
        ("refs/heads/main", "code=true"),
        ("refs/heads/main", "gate_c=true"),
        ("refs/heads/main", "gate_d=true"),
        ("refs/heads/main", "gates=C,D"),
        ("refs/heads/main", "roadmaps=true"),
        ("refs/heads/train/1", "code=false"),
        ("refs/heads/train/1", "roadmaps=false"),
    ] {
        let out = root.join(".git/out");
        std::fs::write(&out, "").expect("out");
        sh(
            script,
            &[
                ("PR_BASE", ""),
                ("PUSH_BEFORE", &before),
                ("GITHUB_EVENT_NAME", "push"),
                ("GITHUB_REF", git_ref),
                ("GITHUB_OUTPUT", out.to_str().expect("utf8")),
            ],
        );
        let got = std::fs::read_to_string(&out).expect("out");
        assert!(got.lines().any(|l| l == want), "{git_ref}: {got}");
    }
}

/// bench and coverage run on tags and hand starts only and cancel what shares
/// their group, so each run needs a group of its own.
#[test]
fn a_tag_and_a_hand_start_never_share_a_place() {
    for name in ["bench", "coverage"] {
        let text = repo_file(&format!(".github/workflows/{name}.yml"));
        let want = format!("\n  group: {name}-${{{{ github.run_id }}}}\n");
        assert!(text.contains(&want), "{name}.yml: a run shares its group");
    }
}
