//! Which pull requests wait for `dogfood-surface` (gates C and D), and what `gate` makes
//! of each way that job can end.

#![cfg(unix)]

mod changed_class_fixture;
use changed_class_fixture::{field, gates_of, workflow};

/// The paths that make gates C and D required on a pull request, and paths beside them
/// that do not. mutation: drop any arm of `surface_pr` in changed-class.sh.
#[test]
fn a_pull_request_needs_the_surface_gates_only_for_the_named_paths() {
    for due in [
        "src/cli/mod.rs",
        "src/mcp/server.rs",
        "src/verb/registry.rs",
        "src/main.rs",
        "Cargo.toml",
        "README.md",
        "docs/audits/surface_audit.csv",
        "tests/fixtures/dogfood/local-files.yaml",
        "scripts/dogfood/lib/binary.sh",
        "scripts/dogfood/surface.sh",
        "scripts/dogfood/docs.sh",
        "scripts/ci/cookbook.sh",
        "scripts/ci/cookbook-pr-ref.txt",
        ".github/workflows/ci.yml",
    ] {
        assert_eq!(field(&["docs/x.md", due], "surface_pr"), "true", "{due}");
        assert_ne!(gates_of(&[due]), "none", "{due}: due, but no gate selected");
    }
    for not_due in ["src/core/mod.rs", "tests/a.rs", "docs/x.md", "Cargo.lock"] {
        assert_eq!(field(&[not_due], "surface_pr"), "false", "{not_due}");
    }
    assert_eq!(field(&[], "surface_pr"), "true", "no file list: unmeasured");
}

/// Runs the real script of `gate` for one state of `dogfood-surface`; true = green.
fn gate_is_green(event: &str, gates: &str, surface_pr: &str, result: &str) -> bool {
    let lint = if event == "pull_request" {
        "success"
    } else {
        "skipped"
    };
    gate_run(event, "true", gates, surface_pr, result, lint)
}

/// The real script of `gate` with every result it reads; the others are `success`.
fn gate_run(
    event: &str,
    code: &str,
    gates: &str,
    surface_pr: &str,
    surface: &str,
    lint: &str,
) -> bool {
    let doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&workflow(".github/workflows/ci.yml")).expect("ci.yml parses");
    let run = doc["jobs"]["gate"]["steps"][0]["run"]
        .as_str()
        .expect("run")
        .replace("${{ needs.dogfood-surface.result }}", surface)
        .replace("${{ needs.lint.result }}", lint)
        .replace("${{ needs.classify.result }}", "success")
        .replace("${{ needs.ci.result }}", "success")
        .replace("${{ needs.lockfile.result }}", "success");
    assert!(!run.contains("${{"), "an expression is left in the script");
    std::process::Command::new("bash")
        .args(["-e", "-c", &run])
        .envs([("CODE", code), ("ROADMAPS", "false"), ("GATES", gates)])
        .envs([("EVENT", event), ("SURFACE_PR", surface_pr)])
        .output()
        .expect("bash")
        .status
        .success()
}

/// Skipped because of the path is green; skipped although due, failed, cancelled and
/// unmeasured are red. mutation: `skipped) exit 0` or a `cancelled)` arm that passes.
#[test]
fn a_path_skip_is_not_a_failed_or_cancelled_surface_job() {
    let pr = "pull_request";
    assert!(gate_is_green(pr, "C,D", "false", "skipped"));
    assert!(gate_is_green(pr, "C,D", "true", "success"));
    assert!(gate_is_green("push", "none", "false", "skipped"));
    assert!(gate_is_green("push", "C,D", "false", "success"));
    assert!(!gate_is_green(pr, "C,D", "true", "skipped"));
    assert!(!gate_is_green("push", "C,D", "false", "skipped"));
    assert!(!gate_is_green(pr, "C,D", "", "skipped"));
    for bad in ["failure", "cancelled", ""] {
        for (event, due) in [(pr, "true"), (pr, "false"), ("push", "false")] {
            assert!(
                !gate_is_green(event, "C,D", due, bad),
                "{event} {due} {bad}"
            );
        }
    }
}

/// The commit of the cookbook that pull requests use is one full commit id and no more.
#[test]
fn the_cookbook_commit_for_pull_requests_is_one_full_id() {
    let text = workflow("scripts/ci/cookbook-pr-ref.txt");
    let id = text.strip_suffix('\n').expect("one line");
    assert_eq!(id.len(), 40, "{text:?}");
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{text:?}");
    assert!(!workflow(".github/workflows/ci.yml").contains(id));
}

/// The value goes from the classifier through the action and the job to `gate`. mutation:
/// point one of the two outputs at `roadmaps`; `gate` would then accept a skip that is due.
#[test]
fn the_surface_decision_reaches_the_gate_under_its_own_name() {
    let parse =
        |rel| -> serde_yaml_ng::Value { serde_yaml_ng::from_str(&workflow(rel)).expect("parses") };
    let action = parse(".github/actions/changed-class/action.yml");
    let ci = parse(".github/workflows/ci.yml");
    assert_eq!(
        action["outputs"]["surface_pr"]["value"].as_str(),
        Some("${{ steps.classify.outputs.surface_pr }}")
    );
    assert_eq!(
        ci["jobs"]["classify"]["outputs"]["surface_pr"].as_str(),
        Some("${{ steps.class.outputs.surface_pr }}")
    );
}

/// A red `clippy` or `file-health` makes the call of lint.yml red, and `gate` with it (#2544
/// was merged while file-health was red). mutation: `skipped) exit 0`, or no `*)` arm.
#[test]
fn a_red_lint_run_makes_the_gate_red() {
    let gate = |event, code, lint| gate_run(event, code, "none", "false", "skipped", lint);
    assert!(gate("pull_request", "true", "success"));
    assert!(gate("push", "true", "skipped"), "main has its own Lint run");
    for bad in ["failure", "cancelled", "skipped", ""] {
        assert!(!gate("pull_request", "true", bad), "lint: {bad:?}");
    }
    for bad in ["failure", "cancelled", ""] {
        assert!(!gate("push", "true", bad), "push, lint: {bad:?}");
    }
}
