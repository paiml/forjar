//! Release jobs require the `release` runner label.
//!
//! WHAT THIS GUARDS. A clean-room seat that does not carry the `release` label
//! must never be handed a release job. Every job and matrix leg of release.yml
//! and binary-release.yml must ask for `release` in its `runs-on` labels, with
//! one exception: the macOS build seat, whose label set is exactly
//! `[self-hosted, macOS, mini-builder]`. No macOS runner carries `release`, so
//! those legs stay as they are. Any other label set that names `macOS` is
//! checked like every other runner.
//!
//! Fails closed. A reusable-workflow call (`uses:`) is refused. A `runs-on`
//! expression is allowed only as exactly `${{ matrix.runner }}`, and then the
//! matrix may hold only `include` and `exclude`, and each `include` entry must
//! carry a `runner` label list. Checked on parsed YAML, never on lines.

use std::fs;
use std::path::Path;

const WORKFLOWS: [&str; 2] = [
    ".github/workflows/release.yml",
    ".github/workflows/binary-release.yml",
];

/// The one label set exempt from the `release` rule (macOS build seat).
const MAC_SEAT: [&str; 3] = ["self-hosted", "macOS", "mini-builder"];

/// The only `runs-on` expression allowed: a matrix leg's own runner.
const MATRIX_RUNNER: &str = "${{ matrix.runner }}";

fn workflow(rel: &str) -> serde_yaml_ng::Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("parse {rel} as YAML: {e}"))
}

/// The label list of a `runs-on` (or matrix `runner`) value, or None when it
/// is not a sequence.
fn labels(value: &serde_yaml_ng::Value) -> Option<Vec<String>> {
    value.as_sequence().map(|seq| {
        seq.iter()
            .filter_map(|l| l.as_str().map(str::to_string))
            .collect()
    })
}

/// True only for the exact macOS seat label set (order-insensitive, no extras).
fn is_mac_seat(l: &[String]) -> bool {
    l.len() == MAC_SEAT.len() && MAC_SEAT.iter().all(|m| l.iter().any(|x| x == m))
}

/// What one workflow asks for: the runners it names, and every way it escapes
/// the rules (each problem is a failure, never a skip).
struct Audit {
    runners: Vec<(String, Vec<String>)>,
    problems: Vec<String>,
}

fn audit(rel: &str) -> Audit {
    let doc = workflow(rel);
    let jobs = doc
        .get("jobs")
        .and_then(|j| j.as_mapping())
        .unwrap_or_else(|| panic!("{rel} has no jobs mapping"));
    let mut a = Audit {
        runners: Vec::new(),
        problems: Vec::new(),
    };
    for (id, job) in jobs {
        let id = id.as_str().expect("job id is a string");
        audit_job(&format!("{rel} job `{id}`"), job, &mut a);
    }
    a
}

fn audit_job(at: &str, job: &serde_yaml_ng::Value, a: &mut Audit) {
    if job.get("uses").is_some() {
        a.problems.push(format!(
            "{at} is a reusable-workflow call (`uses:`); every job here must run on a seat"
        ));
        return;
    }
    let Some(runs_on) = job.get("runs-on") else {
        a.problems.push(format!("{at} has no runs-on"));
        return;
    };
    if let Some(l) = labels(runs_on) {
        a.runners.push((at.to_string(), l));
    } else if runs_on.as_str() != Some(MATRIX_RUNNER) {
        a.problems.push(format!(
            "{at} runs-on is {runs_on:?}; only a label list or `{MATRIX_RUNNER}` is allowed"
        ));
    } else {
        audit_matrix(at, job, a);
    }
}

/// A job whose runs-on is `${{ matrix.runner }}`. Its matrix must be a mapping
/// whose only keys are `include` (required) and `exclude`, so that every leg
/// comes from an include entry that names its own seat. Any other axis, or a
/// matrix given as an expression, could generate legs this audit never reads.
fn audit_matrix(at: &str, job: &serde_yaml_ng::Value, a: &mut Audit) {
    let Some(matrix) = job.get("strategy").and_then(|s| s.get("matrix")) else {
        a.problems.push(format!(
            "{at} runs on `{MATRIX_RUNNER}` but has no strategy.matrix"
        ));
        return;
    };
    let Some(map) = matrix.as_mapping() else {
        a.problems.push(format!(
            "{at} strategy.matrix must be a mapping, not {matrix:?}"
        ));
        return;
    };
    for key in map.keys() {
        if !matches!(key.as_str(), Some("include" | "exclude")) {
            a.problems.push(format!(
                "{at} strategy.matrix has key {key:?}; only include and exclude are allowed"
            ));
        }
    }
    let Some(legs) = matrix
        .get("include")
        .and_then(|i| i.as_sequence())
        .filter(|s| !s.is_empty())
    else {
        a.problems
            .push(format!("{at} strategy.matrix.include is missing or empty"));
        return;
    };
    for leg in legs {
        let target = leg.get("target").and_then(|t| t.as_str()).unwrap_or("?");
        audit_leg(&format!("{at} leg `{target}`"), leg, a);
    }
}

fn audit_leg(at: &str, leg: &serde_yaml_ng::Value, a: &mut Audit) {
    let Some(runner) = leg.get("runner") else {
        a.problems.push(format!("{at} has no runner"));
        return;
    };
    match labels(runner) {
        Some(l) => a.runners.push((at.to_string(), l)),
        None => a.problems.push(format!("{at} runner is not a label list")),
    }
}

#[test]
fn every_non_mac_seat_release_job_and_leg_requires_the_release_label() {
    let mut checked = 0;
    let mut problems = Vec::new();
    let mut missing = Vec::new();
    for rel in WORKFLOWS {
        let a = audit(rel);
        problems.extend(a.problems);
        for (loc, l) in a.runners {
            if is_mac_seat(&l) {
                continue;
            }
            checked += 1;
            if !l.iter().any(|x| x == "release") {
                missing.push(loc);
            }
        }
    }
    assert!(
        problems.is_empty(),
        "release workflows escape the runner rules: {problems:#?}"
    );
    // release.yml: 5 non-macOS jobs + 4 X64 matrix legs; binary-release.yml: 4 jobs.
    assert!(
        checked >= 13,
        "only {checked} runners were checked; the parse went vacuous"
    );
    assert!(
        missing.is_empty(),
        "runs-on without the `release` label: {missing:#?}"
    );
}
