//! forjar#1090: a job that a pull request triggers must be served by a pool,
//! never by one architecture's few runners or by one named host.
//!
//! On 2026-11-15 the reusable `ci` job (`with: runs_on:`) and `examples-validate`
//! (`runs-on`) asked for ARM64 with no ARM64 runner online: every PR queued for
//! hours. The aarch64 smoke now runs in `ci.yml` as `arm64-smoke`, strictly
//! guarded off `pull_request` (main push / `workflow_dispatch` only).
//!
//! The rule: in a PR-triggered workflow no PR-reachable job runner (`runs-on`,
//! its matrix, a `with:` runner input) names an ARM architecture or a host label.

use serde_yaml_ng::Value;
use std::path::Path;

/// Labels that select one machine (or two or three of one kind), not a pool.
/// `.github/actionlint.yaml` documents them. Compared without case.
const HOST_LABELS: &str = "arm64 aarch64 gx10 intel yoga yoga-build mac-server t2yoga kfocus \
                           framework framework16 t2fw13 lambda mini mini-builder \
                           macos perf-solo ada blackwell gb10";

const PR_EXCLUDE: &str = "github.event_name != 'pull_request'";

fn has_trigger(doc: &Value, k: &str) -> bool {
    let on = doc.get("on").or_else(|| doc.get(Value::Bool(true)));
    match on {
        Some(Value::Mapping(m)) => m.contains_key(Value::from(k)),
        Some(Value::Sequence(s)) => s.iter().any(|v| v.as_str() == Some(k)),
        Some(Value::String(s)) => s == k,
        _ => false,
    }
}

fn pr_triggered(doc: &Value) -> bool {
    has_trigger(doc, "pull_request")
        || has_trigger(doc, "merge_group")
        || has_trigger(doc, "pull_request_target")
}

/// Fail-closed check: true ONLY when `job.if` is a single expression (no
/// multi-block string interpolation, no top-level `||`, balanced parens and
/// quotes) whose first top-level `&&` conjunct is `github.event_name != 'pull_request'`.
fn if_excludes_pr(job: &Value) -> bool {
    let Some(text) = job.get("if").and_then(Value::as_str) else {
        return false;
    };
    let whole = text.trim();
    let expr = if whole.starts_with("${{") {
        match whole.strip_prefix("${{").and_then(|r| r.strip_suffix("}}")) {
            Some(inner) => inner.trim(),
            None => return false,
        }
    } else {
        whole
    };
    if expr.contains("${{") || expr.contains("}}") {
        return false;
    }
    top_level_conjuncts(expr).is_some_and(|c| c.first() == Some(&PR_EXCLUDE))
}

#[derive(PartialEq)]
enum Scan {
    Plain,
    And,
}

fn scan_byte(b: &[u8], i: usize, depth: &mut i32, quoted: &mut bool) -> Option<Scan> {
    let top = *depth == 0 && !*quoted;
    let next = b.get(i + 1);
    match b[i] {
        b'\'' => {
            *quoted = !*quoted;
            Some(Scan::Plain)
        }
        _ if *quoted => Some(Scan::Plain),
        b'(' => {
            *depth += 1;
            Some(Scan::Plain)
        }
        b')' => {
            *depth -= 1;
            (*depth >= 0).then_some(Scan::Plain)
        }
        b'|' if top && next == Some(&b'|') => None,
        b'&' if top && next == Some(&b'&') => Some(Scan::And),
        _ => Some(Scan::Plain),
    }
}

/// Splits `expr` on top-level `&&`; returns `None` on any top-level `||`,
/// unbalanced parentheses, or unclosed single quote.
fn top_level_conjuncts(expr: &str) -> Option<Vec<&str>> {
    let b = expr.as_bytes();
    let (mut depth, mut quoted, mut start, mut i) = (0i32, false, 0usize, 0usize);
    let mut out = Vec::new();
    while i < b.len() {
        if scan_byte(b, i, &mut depth, &mut quoted)? == Scan::And {
            out.push(expr[start..i].trim());
            start = i + 2;
            i += 1;
        }
        i += 1;
    }
    if depth != 0 || quoted {
        return None;
    }
    out.push(expr[start..].trim());
    Some(out)
}

/// Every label a job can end up on, as lower-case tokens: `runs-on`, its
/// `strategy` (matrix legs) and any `with:` input that names a runner.
fn labels_of(job: &Value) -> Vec<String> {
    let mut parts: Vec<&Value> = ["runs-on", "strategy"]
        .iter()
        .filter_map(|k| job.get(*k))
        .collect();
    for (k, v) in job
        .get("with")
        .and_then(Value::as_mapping)
        .into_iter()
        .flatten()
    {
        let key = k
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase()
            .replace('-', "_");
        if key.contains("runs_on") || key.contains("runner") {
            parts.push(v);
        }
    }
    let text: String = parts
        .iter()
        .map(|v| serde_yaml_ng::to_string(v).expect("yaml"))
        .collect();
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .filter(|t| !t.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn offending(labels: &[String]) -> Vec<String> {
    let hit = |l: &&String| HOST_LABELS.split_whitespace().any(|h| h == l.as_str());
    labels.iter().filter(hit).cloned().collect()
}

fn scan_pr_workflow_jobs(name: &str, doc: &Value, findings: &mut Vec<String>) {
    let skip_blocked = has_trigger(doc, "pull_request_target") || has_trigger(doc, "merge_group");
    for (job, body) in doc
        .get("jobs")
        .and_then(Value::as_mapping)
        .into_iter()
        .flatten()
    {
        if !skip_blocked && if_excludes_pr(body) {
            continue;
        }
        let job = job.as_str().unwrap_or("?");
        for label in offending(&labels_of(body)) {
            findings.push(format!("{name}:{job}: {label}"));
        }
    }
}

#[test]
fn no_pull_request_job_names_arm64_or_a_host() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let (mut pr_workflows, mut findings) = (0, Vec::new());
    for entry in std::fs::read_dir(&dir).expect("workflow directory is readable") {
        let path = entry.expect("readable entry").path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("yml" | "yaml")
        ) {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&path).expect("workflow is readable");
        let doc: Value = serde_yaml_ng::from_str(&text).expect("workflow parses");
        if !pr_triggered(&doc) {
            continue;
        }
        pr_workflows += 1;
        scan_pr_workflow_jobs(&name, &doc, &mut findings);
    }
    assert!(pr_workflows >= 4, "found only {pr_workflows} PR workflows");
    assert!(
        findings.is_empty(),
        "a pull-request job names an ARM architecture or a host label; move it to a pool or \
         guard it off pull_request (like ci.yml:arm64-smoke):\n{}",
        findings.join("\n")
    );
}

#[test]
fn the_scanner_sees_every_form_a_runner_is_named_in() {
    let matrix: Value = serde_yaml_ng::from_str(
        "runs-on: ${{ matrix.runner }}\nstrategy:\n  matrix:\n    include:\n      \
         - runner: [self-hosted, clean-room, ARM64]\n      - runner: [self-hosted, Intel]\n",
    )
    .unwrap();
    assert_eq!(offending(&labels_of(&matrix)), ["arm64", "intel"]);
    // The form that queued every PR: a reusable workflow's runner input.
    let reusable: Value = serde_yaml_ng::from_str(
        "uses: o/r/.github/workflows/w.yml@abc\nwith:\n  \
         runs_on: '[\"self-hosted\",\"clean-room\",\"ARM64\"]'\n  note: intel\n",
    )
    .unwrap();
    assert_eq!(offending(&labels_of(&reusable)), ["arm64"]);
    let pool: Value = serde_yaml_ng::from_str("runs-on: [self-hosted, clean-room, X64]").unwrap();
    assert!(offending(&labels_of(&pool)).is_empty());
    let pr: Value = serde_yaml_ng::from_str("on:\n  pull_request:\n  push:\n").unwrap();
    assert!(pr_triggered(&pr));
    let nightly: Value =
        serde_yaml_ng::from_str("on:\n  schedule:\n    - cron: '0 4 * * *'\n").unwrap();
    assert!(!pr_triggered(&nightly));

    // PR-exclusion guard checks: fail-closed on bypasses.
    let guarded: Value = serde_yaml_ng::from_str(
        "if: github.event_name != 'pull_request' && ((github.event_name == 'push' && github.ref == 'refs/heads/main') || github.event_name == 'workflow_dispatch')\n",
    )
    .unwrap();
    assert!(if_excludes_pr(&guarded));
    let or_bypass: Value =
        serde_yaml_ng::from_str("if: github.event_name != 'pull_request' || true\n").unwrap();
    assert!(!if_excludes_pr(&or_bypass));
    let interp_bypass: Value =
        serde_yaml_ng::from_str("if: ${{ github.event_name != 'pull_request' }} extra\n").unwrap();
    assert!(!if_excludes_pr(&interp_bypass));
    assert!(!if_excludes_pr(&pool));
}

#[test]
fn the_aarch64_smoke_runs_on_main_and_does_not_hold_the_release() {
    // R297/R298a: nightly.yml is retired so nightly prereleases cannot breach DP-5.
    let nightly = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/nightly.yml");
    assert!(
        !nightly.exists(),
        "R297/R298a: nightly.yml must remain retired (found {})",
        nightly.display()
    );

    // arm64-smoke coverage is preserved in ci.yml, strictly guarded off pull_request
    // to main push / workflow_dispatch only.
    let ci_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/ci.yml");
    let ci: Value = serde_yaml_ng::from_str(&std::fs::read_to_string(ci_path).unwrap()).unwrap();
    let smoke = &ci["jobs"]["arm64-smoke"];
    assert!(
        smoke.is_mapping(),
        "ci.yml must preserve the arm64-smoke job after retiring nightly.yml"
    );
    assert!(
        if_excludes_pr(smoke),
        "ci.yml:arm64-smoke must provably exclude pull_request events"
    );
    let cond = smoke["if"].as_str().unwrap_or("");
    assert!(
        cond.contains("github.event_name == 'push'")
            && cond.contains("github.ref == 'refs/heads/main'")
            && cond.contains("github.event_name == 'workflow_dispatch'"),
        "ci.yml:arm64-smoke must be scoped to main push or workflow_dispatch: {cond}"
    );
    assert!(
        labels_of(smoke).iter().any(|l| l == "arm64"),
        "ci.yml:arm64-smoke must target ARM64"
    );
    let run = serde_yaml_ng::to_string(&smoke["steps"]).unwrap();
    assert!(run.contains("--test examples_validate"), "{run}");
    assert!(run.contains("FORJAR_REQUIRE_SUDO_TESTS"), "{run}");
    assert!(
        run.contains("--test falsification_sudo_transport_survives_closefrom"),
        "{run}"
    );
    let gate_needs = serde_yaml_ng::to_string(&ci["jobs"]["gate"]["needs"]).unwrap();
    assert!(
        !gate_needs.contains("arm64-smoke"),
        "gate must not wait on arm64-smoke: {gate_needs}"
    );

    // The macOS clippy legs (one seat) have their own nightly-only workflow.
    let mac = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/lint-macos.yml");
    let mac: Value = serde_yaml_ng::from_str(&std::fs::read_to_string(mac).unwrap()).unwrap();
    assert!(!pr_triggered(&mac) && labels_of(&mac["jobs"]["clippy"]).contains(&"macos".into()));
}
