//! PMAT-237: A PR RUNS WHAT ITS CHANGE CAN BREAK, AND THE RELEASE RUNS
//! EVERYTHING.
//!
//! Measured on the ten most recently merged PRs: eight touched no `src/` at
//! all, and every one still spent about 131 job-minutes on jobs that build the
//! binary — ledger-replay 34, dogfood 26, bench 18, the workspace suite 14,
//! coverage 12. The release gate (`make dogfood-release`) is untouched and
//! still runs all of it; what changes is what a PR pays for what it changed.
//!
//! `scripts/ci/changed-class.sh` is the single decision, and it is an
//! ALLOW-LIST of the harmless rather than a deny-list of the heavy: a path
//! nobody classified must read as code, because being wrong that way costs CI
//! minutes and being wrong the other way ships untested code. These cases pin
//! both directions, and three of them are the paths that LOOK harmless and are
//! not — `README.md`, which gate D executes; `docs/audits/surface_audit.csv`,
//! which gate C diffs the live surface against; and `contracts/**`, which gate
//! G validates.

mod changed_class_fixture;
use changed_class_fixture::{assert_code, assert_harmless, assert_roadmaps, class_of, workflow};

use std::path::Path;

#[test]
fn source_and_tests_and_the_manifests_are_code() {
    assert_code(&["src/lib.rs"], "a source file is code");
    assert_code(
        &["crates/forjar-contracts/src/lib.rs"],
        "a workspace member is code",
    );
    assert_code(&["tests/falsification_something.rs"], "a test is code");
    assert_code(&["benches/store_bench.rs"], "a benchmark is code");
    assert_code(&["Cargo.toml"], "the manifest is code");
    assert_code(&["Cargo.lock"], "the lockfile is code");
}

#[test]
fn the_things_that_run_the_gates_are_code() {
    assert_code(&["scripts/dogfood/surface.sh"], "a gate script is code");
    assert_code(
        &[".github/workflows/ci.yml"],
        "the workflow that runs the jobs is code",
    );
    assert_code(
        &["Makefile"],
        "the target the gates are invoked through is code",
    );
    assert_code(
        &["scripts/ci/changed-class.sh"],
        "the classifier itself is code",
    );
}

/// The three that look harmless because of where they live.
#[test]
fn the_paths_that_look_harmless_and_are_not() {
    assert_code(
        &["README.md"],
        "gate D runs every fenced forjar block in the README",
    );
    assert_code(
        &["docs/audits/surface_audit.csv"],
        "gate C diffs the live surface against that ledger",
    );
    assert_code(
        &["contracts/forjar-dogfood-coverage-v1.yaml"],
        "gate G validates the corpus",
    );
    assert_code(&["CHANGELOG.md"], "the crux-gate tests read the changelog");
    assert_code(
        &["docs/audits/crux-1.26.0.md"],
        "falsification_crux_audit_shape reads it by name",
    );
    assert_code(
        &["docs/specifications/forjar-state-generation-ownership.md"],
        "a test reads that specification by name",
    );
    assert_code(
        &["docs/book/src/06-mcp.md"],
        "the book is asserted against the live surface",
    );
    assert_code(&[".quorum/enforce.json"], "the quorum gate reads it");
}

/// THE RULE THAT KEEPS THE LIST TRUE.
///
/// The exclusions above were not guessed: they are every `CARGO_MANIFEST_DIR`-
/// joined path under `docs/` or `.quorum/` that appears in `tests/` or `src/`.
/// This case re-derives that set from the tree and asserts the classifier calls
/// every one of them code. A test that starts reading a new record file turns
/// this red rather than blinding itself, which is the only way an allow-list of
/// this kind stays honest as the suite grows.
#[test]
fn every_record_path_a_test_reads_is_classified_as_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut named: Vec<String> = Vec::new();
    for dir in ["tests", "src"] {
        collect_manifest_joins(&root.join(dir), &mut named);
    }
    named.sort();
    named.dedup();
    assert!(
        !named.is_empty(),
        "PMAT-237: found no CARGO_MANIFEST_DIR-joined record path at all, so this \
         rule is matching nothing and passing for the wrong reason"
    );
    for path in &named {
        assert_eq!(
            class_of(&[path]),
            "code=true",
            "PMAT-237: `{path}` is read by name from tests/ or src/ and the \
             classifier calls it harmless — a change to it would skip the very \
             suite that reads it. Add it to the first group of the case in \
             scripts/ci/changed-class.sh."
        );
    }
}

/// Every string literal under `docs/` or `.quorum/` within four lines of a
/// `CARGO_MANIFEST_DIR` in the same file: the shape a test uses to read the
/// real tree rather than to write a fixture.
fn collect_manifest_joins(dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_manifest_joins(&p, out);
        } else if p.extension().and_then(|x| x.to_str()) == Some("rs") {
            record_paths_in(&p, out);
        }
    }
}

/// The record paths one Rust file reads from the real tree.
fn record_paths_in(file: &Path, out: &mut Vec<String>) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if line.contains("CARGO_MANIFEST_DIR") {
            out.extend(
                lines
                    .iter()
                    .skip(i)
                    .take(4)
                    .flat_map(|p| record_literals(p)),
            );
        }
    }
}

/// The string literals in one line that name a record path.
fn record_literals(line: &str) -> Vec<String> {
    line.split('"')
        .skip(1)
        .step_by(2)
        .filter(|lit| lit.starts_with("docs/") || lit.starts_with(".quorum/"))
        .filter(|lit| !lit.contains('{') && !lit.ends_with('/'))
        .map(|lit| lit.to_string())
        .collect()
}

#[test]
fn the_record_is_harmless() {
    assert_harmless(
        &["docs/roadmaps/roadmap.yaml"],
        "a roadmap row changes no behaviour",
    );
    assert_harmless(
        &["docs/roadmaps/releases.yaml"],
        "the release ledger changes no behaviour",
    );
    assert_harmless(
        &["docs/audits/impl-PMAT-237-receipt.md"],
        "a receipt changes no behaviour",
    );
    assert_harmless(
        &[".quorum/PMAT-237-x.json"],
        "a quorum artifact changes no behaviour",
    );
    assert_harmless(
        &[
            "docs/roadmaps/roadmap.yaml",
            "docs/audits/logs/PMAT-237-x.log",
            ".quorum/evidence/x.md",
        ],
        "a whole triage-shaped change is harmless",
    );
}

/// The direction the classifier must fail in.
#[test]
fn an_unclassified_path_is_code() {
    assert_code(
        &["some-new-top-level-thing"],
        "a path nobody classified must read as code",
    );
    assert_code(&["rust-toolchain.toml"], "the toolchain is code");
    assert_code(&[".cargo/config.toml"], "cargo's own configuration is code");
    assert_code(
        &["docs/roadmaps/roadmap.yaml", "src/lib.rs"],
        "one code file among a hundred harmless ones is still code",
    );
}

#[test]
fn an_empty_file_list_is_code() {
    assert_code(
        &[],
        "a diff that could not be read is not a licence to skip anything",
    );
}

// ---------------------------------------------------------------------
// The wiring. The classifier decides nothing if no job asks it, and a job
// that skips without the gate re-checking the class is a hole rather than a
// saving. These rules read the workflow YAML at `env!("CARGO_MANIFEST_DIR")`,
// the same bytes GitHub Actions parses.
// ---------------------------------------------------------------------

/// Every workflow that gates a heavy job, and the jobs it gates.
/// Coverage is deliberately absent: the 95% line floor is a standing property
/// of the repository rather than of one diff, and it is measured on every
/// change. `coverage_is_never_gated` pins that.
const GATED: &[(&str, &[&str])] = &[
    (
        ".github/workflows/ci.yml",
        &[
            "ci",
            "examples-validate",
            "no-default-features",
            "doctests",
            "dogfood-surface",
            "dogfood-guards",
        ],
    ),
    (".github/workflows/proofs.yml", &["ledger-replay"]),
    (".github/workflows/bench.yml", &["benchmark"]),
];

#[test]
fn every_gated_workflow_computes_the_class_from_the_one_script() {
    for (rel, _) in GATED {
        let text = workflow(rel);
        assert!(
            text.contains("uses: ./.github/actions/changed-class"),
            "PMAT-237: {rel} gates a heavy job but computes the class some other \
             way. One decision, in one place, or the workflows drift apart and \
             the test below stops meaning anything."
        );
    }
    let action = workflow(".github/actions/changed-class/action.yml");
    assert!(
        action.contains("bash scripts/ci/changed-class.sh"),
        "PMAT-237: the composite action no longer calls the classifier script, so \
         the cases above test something the workflows do not run:\n{action}"
    );
}

#[test]
fn every_heavy_job_runs_only_when_the_change_can_reach_it() {
    for (rel, jobs) in GATED {
        let text = workflow(rel);
        for job in *jobs {
            let start = text
                .find(&format!("\n  {job}:\n"))
                .unwrap_or_else(|| panic!("PMAT-237: {rel} has no job `{job}`"))
                + 1;
            let rest = &text[start..];
            let end = rest[1..]
                .find("\n  ")
                .map(|i| i + 1)
                .and_then(|i| {
                    rest[i..]
                        .lines()
                        .next()
                        .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
                        .map(|_| i)
                })
                .unwrap_or(rest.len());
            let block = &rest[..end];
            assert!(
                block.contains("needs.classify.outputs.code == 'true'"),
                "PMAT-237: {rel}'s `{job}` runs on every change. It is one of the \
                 jobs that builds the binary, and eight of the ten most recently \
                 merged PRs touched no code at all:\n{block}"
            );
        }
    }
}

#[test]
fn a_skip_is_refused_when_the_change_is_code() {
    let ci = workflow(".github/workflows/ci.yml");
    assert!(
        ci.contains("was skipped on a change the classifier called code"),
        "PMAT-237: ci.yml's gate accepts a skipped job without re-reading the \
         class. Trusting the skip is how a saving becomes a hole: the gate must \
         refuse a heavy job that did not run on a change that touches code."
    );
    let proofs = workflow(".github/workflows/proofs.yml");
    assert!(
        proofs.contains("skipped on a change the classifier called code"),
        "PMAT-237: proofs.yml's aggregator reads every skip as `not selected`. \
         ledger-replay is now skipped by CLASS, and a class-driven skip on a code \
         change must fail it."
    );
}

/// PMAT-237: an unmeasured class is code.
///
/// If the `classify` job fails or is cancelled its output is empty, every heavy
/// job's `if` is false so they all skip, and a gate that read an empty class as
/// "not code" would pass over a change nothing tested. A review lane found
/// exactly that, and it is the worst outcome this design has.
#[test]
fn a_class_that_was_not_measured_is_refused() {
    let ci = workflow(".github/workflows/ci.yml");
    assert!(
        ci.contains("needs.classify.result") && ci.contains("classify did not run"),
        "PMAT-237: ci.yml's gate does not check that classify SUCCEEDED. A failed \
         classifier skips every heavy job, and a gate that does not notice passes \
         over a change nothing tested."
    );
    assert!(
        ci.contains("the class is empty"),
        "PMAT-237: ci.yml's gate does not refuse an empty class:\n"
    );
    let proofs = workflow(".github/workflows/proofs.yml");
    assert!(
        proofs.contains("${CODE:-true}"),
        "PMAT-237: proofs.yml's aggregator defaults an absent class to permissive. \
         An absent class means nothing measured it, which is code."
    );
}

/// PMAT-237: a rename out of the source tree is a deletion, and deletions are code.
#[test]
fn a_rename_cannot_hide_a_deleted_source_file() {
    let action = workflow(".github/actions/changed-class/action.yml");
    assert!(
        action.contains("--no-renames"),
        "PMAT-237: the class is computed from a rename-detecting diff, which \
         reports `src/thing.rs -> docs/thing.rs` as the new path alone. The \
         harmless path would then stand for a deleted source file."
    );
    assert_code(
        &["docs/thing.rs", "src/thing.rs"],
        "a rename split into a delete and an add is code",
    );
}

/// PMAT-237: the coverage floor is measured on every change, never inferred.
#[test]
fn coverage_is_never_gated() {
    let cov = workflow(".github/workflows/coverage.yml");
    assert!(
        !cov.contains("needs.classify.outputs.code"),
        "PMAT-237: the coverage job is conditional. The 95% line floor is a \
         standing property of the repository, not of one diff; the cheapest way \
         to keep a floor is to measure it every time rather than to reason about \
         when it could not have moved."
    );
    assert!(
        cov.contains("95"),
        "PMAT-237: the coverage workflow no longer names the floor it enforces:\n{cov}"
    );
}

#[test]
fn roadmap_only_change_sets_roadmaps_true_and_code_false() {
    for files in [
        &["docs/roadmaps/roadmap.yaml"][..],
        &["docs/roadmaps/releases.yaml"][..],
        &["docs/roadmaps/roadmap.yaml", "docs/roadmaps/releases.yaml"][..],
        &[
            "docs/roadmaps/releases.yaml",
            "docs/audits/impl-PMAT-237-receipt.md",
        ][..],
    ] {
        assert_harmless(files, "roadmap-only change must stay code=false");
        assert_roadmaps(files, "true", "roadmap files must trigger alias-map-guard");
    }
}

#[test]
fn non_roadmap_docs_change_sets_roadmaps_false() {
    for files in [
        &["docs/audits/impl-PMAT-237-receipt.md"][..],
        &["docs/roadmaps/notes.md"][..],
        &["docs/specifications/forjar-state-generation-ownership.md"][..],
        &["README.md"][..],
        &["src/lib.rs"][..],
        &[][..],
    ] {
        assert_roadmaps(
            files,
            "false",
            "non-roadmap change must not select roadmaps",
        );
    }
}

#[test]
fn ci_wires_alias_map_guard_for_roadmap_changes() {
    assert!(workflow(".github/actions/changed-class/action.yml")
        .contains("steps.classify.outputs.roadmaps"));
    let doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&workflow(".github/workflows/ci.yml")).expect("ci.yml parses");
    assert_eq!(
        doc["jobs"]["classify"]["outputs"]["roadmaps"].as_str(),
        Some("${{ steps.class.outputs.roadmaps }}")
    );
    let job = &doc["jobs"]["alias-map-guard"];
    assert_eq!(job["needs"].as_str(), Some("classify"));
    // Main-only since the gate cut in #1592: runs on every push to main.
    assert_eq!(
        job["if"].as_str(),
        Some("github.event_name != 'pull_request' && (needs.classify.outputs.roadmaps == 'true')")
    );
    assert_eq!(
        job["runs-on"],
        serde_yaml_ng::from_str::<serde_yaml_ng::Value>("[self-hosted, clean-room, X64]").unwrap()
    );
    assert_eq!(job["permissions"]["contents"].as_str(), Some("read"));
    assert!(job["env"]["CARGO_HOME"].as_str().is_some());
    let steps = job["steps"].as_sequence().expect("alias-map-guard steps");
    assert_eq!(steps[0]["with"]["fetch-depth"].as_u64(), Some(0));
    assert_eq!(
        steps[0]["with"]["persist-credentials"].as_bool(),
        Some(false)
    );
    let cmd = "cargo test --locked --test falsification_gate_t_pr_ticket_aliases";
    assert!(steps.iter().any(|s| s["run"].as_str() == Some(cmd)));
    let dg = doc["jobs"]["dogfood-guards"]["steps"]
        .as_sequence()
        .unwrap();
    let flag = "--test falsification_gate_t_pr_ticket_aliases";
    assert!(dg
        .iter()
        .any(|s| s["run"].as_str().is_some_and(|r| r.contains(flag))));
    // Blocking on main: a red alias guard fails main, so no continue-on-error.
    assert!(
        job["continue-on-error"].as_bool() != Some(true),
        "alias-map-guard must not be continue-on-error on main"
    );
}

#[test]
fn alias_map_guard_blocks_on_main_when_roadmaps_changed() {
    // The gate no longer lists alias-map-guard (gate cut in #1592), so the
    // gate script no longer reads its result. The guard blocks on main instead:
    // the job runs on every push there and cannot be skipped by a PR-only filter.
    let doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&workflow(".github/workflows/ci.yml")).expect("ci.yml parses");
    let cond = doc["jobs"]["alias-map-guard"]["if"]
        .as_str()
        .unwrap_or_default();
    assert!(
        cond.starts_with("github.event_name != 'pull_request' &&"),
        "alias-map-guard must run on every push to main: `if: {cond}`"
    );
}

/// #1836: what only main ran went red only after the merge. A job that can go red
/// for a code change has the class as its whole `if`, so a pull request runs it.
/// mutation: put `heavy_on: train` or `github.event_name != 'pull_request' &&` back.
#[test]
fn a_pull_request_runs_the_tests_that_main_runs() {
    let doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&workflow(".github/workflows/ci.yml")).unwrap();
    let jobs = &doc["jobs"];
    for (job, _) in jobs.as_mapping().unwrap() {
        let name = job.as_str().unwrap();
        let heavy = GATED[0].1.contains(&name) && name != "dogfood-surface";
        let when = jobs[name]["if"].as_str();
        assert!(
            !heavy || when == Some("needs.classify.outputs.code == 'true'"),
            "{name} is not run on every pull request that is code: {when:?}"
        );
    }
    assert!(
        jobs["ci"]["with"].get("heavy_on").is_none(),
        "heavy_on switches `ci / test` off on a pull request"
    );
    let guards = serde_yaml_ng::to_string(&jobs["dogfood-guards"]).unwrap();
    assert!(guards.contains("--test falsification_pr_spot_labels "));
}
