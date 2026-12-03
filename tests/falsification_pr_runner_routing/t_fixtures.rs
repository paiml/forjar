//! Every fixture under tests/fixtures/ci-routing is ported here with its expected verdict.
//! The round-2 findings (agy lane on f01f9a71) are the r2-* fixtures; each was watched RED against
//! the old awk checker (tests/ci-pr-runner-routing.sh at f01f9a71) before this port.

use crate::check::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

enum Want {
    Pass,
    Fail(&'static str),
}
use Want::{Fail, Pass};

const FIXTURES: &[(&str, Want)] = &[
    // original fixtures: the round-1 bypass list (commit body of 2e41e76b0) lives here
    ("good", Pass),
    ("good-multiline", Pass),
    ("good-job-if-nonpr", Pass),
    ("bad-release-noclean", Fail(RELEASE_RULE)),
    ("bad-pr-clean", Fail(PR_RULE)),
    ("bad-expr-clean", Fail(PR_RULE)),
    ("pr-on-inline", Fail(PR_RULE)),
    ("pr-on-flow", Fail(PR_RULE)),
    ("pr-target", Fail(PR_RULE)),
    ("multiline-clean", Fail(PR_RULE)),
    ("bad-pr-same-indent-list", Fail(PR_RULE)),
    ("bad-pr-comment-runs-on", Fail(PR_RULE)),
    ("bad-pr-block-list-trigger", Fail(PR_RULE)),
    ("bad-pr-target-guard-arm", Fail(PR_RULE)),
    ("bad-pr-target-job-if", Fail(PR_RULE)),
    ("bad-job-if-or", Fail(PR_RULE)),
    // round 2, finding 1: "job header regex ignores trailing comments ... cross-job exemption leakage"
    ("r2-1-job-header-comment-bad", Fail(PR_RULE)),
    ("r2-1-job-header-comment-good", Pass),
    // round 2, finding 2: "0-indent YAML block lists and .yaml workflows" are not seen
    ("r2-2-on-list-same-indent", Fail(PR_RULE)),
    ("r2-2-yaml-extension", Fail(PR_RULE)),
    // round 2, finding 3: "blank lines ... and multiline flow/scalar runs-on values"
    ("r2-3-blank-line-in-list", Fail(PR_RULE)),
    ("r2-3-multiline-flow-list", Fail(PR_RULE)),
    ("r2-3-block-scalar", Fail(PR_RULE)),
    // round 2, finding 4: "unanchored expression guard stripping can strip truthy PR expressions"
    ("r2-4-unanchored-guard", Fail(PR_RULE)),
    // round 2 reasoning (a matrix runner could name clean-room on a PR): not modelled, so red
    ("r2-4-pr-matrix-runner", Fail(PR_RULE)),
    // spec: a YAML tag, a parse error and a duplicate key each fail closed
    ("spec-tag-fails-closed", Fail(JUDGE_RULE)),
    ("spec-parse-error-fails-closed", Fail(JUDGE_RULE)),
    ("spec-duplicate-key-fails-closed", Fail(JUDGE_RULE)),
];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ci-routing")
        .join(name)
}

#[test]
fn every_fixture_directory_is_ported() {
    let on_disk: BTreeSet<String> = fs::read_dir(fixture(""))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let ported: BTreeSet<String> = FIXTURES.iter().map(|(n, _)| n.to_string()).collect();
    assert_eq!(
        on_disk, ported,
        "every fixture directory is ported, and none is dropped"
    );
}

#[test]
fn fixtures_meet_their_expected_verdict() {
    let mut bad = Vec::new();
    for (name, want) in FIXTURES {
        let findings = check_dir(&fixture(name));
        match want {
            Pass => {
                if !findings.is_empty() {
                    bad.push(format!("{name}: want PASS, got:\n{}", render(&findings)));
                }
            }
            Fail(rule) => {
                let files: BTreeSet<&str> = findings.iter().map(|f| f.file.as_str()).collect();
                let only_rule = findings.iter().all(|f| f.rule == *rule);
                if findings.is_empty() || !only_rule || files.len() != 1 {
                    bad.push(format!(
                        "{name}: want exactly one file failing `{rule}`, got:\n{}",
                        render(&findings)
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
