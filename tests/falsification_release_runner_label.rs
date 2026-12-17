//! Release jobs require the `release` runner label.
//!
//! WHAT THIS GUARDS. A clean-room seat that does not carry the `release` label
//! must never be handed a release job. So every non-macOS job, and every
//! non-macOS matrix leg, of release.yml and binary-release.yml must ask for
//! `release` in its `runs-on` labels. macOS legs run on the mac host and are
//! out of scope. Reusable-workflow callers have no runner of their own and are
//! skipped. Checked on the parsed YAML, never on lines.

use std::fs;
use std::path::Path;

const WORKFLOWS: [&str; 2] = [
    ".github/workflows/release.yml",
    ".github/workflows/binary-release.yml",
];

fn workflow(rel: &str) -> serde_yaml_ng::Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("parse {rel} as YAML: {e}"))
}

/// The label list of a `runs-on` (or matrix `runner`) value, or None when it
/// is an expression rather than a list.
fn labels(value: &serde_yaml_ng::Value) -> Option<Vec<String>> {
    value.as_sequence().map(|seq| {
        seq.iter()
            .filter_map(|l| l.as_str().map(str::to_string))
            .collect()
    })
}

/// One `(location, labels)` pair per job and per matrix leg a workflow asks for.
fn asked_runners(rel: &str) -> Vec<(String, Vec<String>)> {
    let doc = workflow(rel);
    let jobs = doc
        .get("jobs")
        .and_then(|j| j.as_mapping())
        .unwrap_or_else(|| panic!("{rel} has no jobs mapping"));
    let mut out = Vec::new();
    for (id, job) in jobs {
        let id = id.as_str().expect("job id is a string").to_string();
        if job.get("uses").is_some() {
            continue;
        }
        let runs_on = job
            .get("runs-on")
            .unwrap_or_else(|| panic!("{rel}: job `{id}` has no runs-on"));
        if let Some(l) = labels(runs_on) {
            out.push((format!("{rel} job `{id}`"), l));
            continue;
        }
        // An expression runs-on: each matrix leg names its own runner.
        let legs = job
            .get("strategy")
            .and_then(|s| s.get("matrix"))
            .and_then(|m| m.get("include"))
            .and_then(|i| i.as_sequence())
            .unwrap_or_else(|| {
                panic!("{rel}: job `{id}` has an expression runs-on and no matrix.include")
            });
        for leg in legs {
            let target = leg.get("target").and_then(|t| t.as_str()).unwrap_or("?");
            let runner = leg
                .get("runner")
                .unwrap_or_else(|| panic!("{rel}: job `{id}` leg `{target}` has no runner"));
            let l = labels(runner).unwrap_or_else(|| {
                panic!("{rel}: job `{id}` leg `{target}` runner is not a label list")
            });
            out.push((format!("{rel} job `{id}` leg `{target}`"), l));
        }
    }
    out
}

#[test]
fn every_non_macos_release_job_and_leg_requires_the_release_label() {
    let mut checked = 0;
    let mut missing = Vec::new();
    for rel in WORKFLOWS {
        for (loc, l) in asked_runners(rel) {
            if l.iter().any(|x| x == "macOS") {
                continue;
            }
            checked += 1;
            if !l.iter().any(|x| x == "release") {
                missing.push(loc);
            }
        }
    }
    // release.yml: 5 non-macOS jobs + 4 X64 matrix legs; binary-release.yml: 4 jobs.
    assert!(
        checked >= 13,
        "only {checked} non-macOS runners were checked; the parse went vacuous"
    );
    assert!(
        missing.is_empty(),
        "non-macOS runs-on without the `release` label: {missing:#?}"
    );
}
