use super::*;

pub(crate) type Files = Vec<(&'static str, String)>;

pub(crate) fn workflow(trigger: &str, jobs: &[(&str, &str)]) -> String {
    let mut s = format!("on:\n{trigger}jobs:\n");
    for (name, runs_on) in jobs {
        s.push_str(&format!(
            "  {name}:\n    runs-on: {runs_on}\n    steps:\n      - run: echo ok\n"
        ));
    }
    s
}

pub(crate) const PR_TRIGGER: &str = "  push:\n    branches: [main]\n  pull_request:\n";
pub(crate) const TAG_TRIGGER: &str = "  push:\n    tags: ['v*']\n";
pub(crate) const DISPATCH: &str = "  workflow_dispatch:\n";
pub(crate) const SCHEDULE: &str = "  schedule:\n    - cron: '0 1 * * *'\n";
pub(crate) const CLEAN: &str = "[self-hosted, clean-room, X64]";
pub(crate) const TIER2_EXPR: &str = r#"${{ (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#;

pub(crate) fn ci_yml(lockfile_runs_on: &str) -> String {
    format!(
        r#"on:
{PR_TRIGGER}jobs:
  classify:
    runs-on: [self-hosted, gate-light]
    steps:
      - run: echo ok
  ci:
    needs: classify
    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d
    with:
      runs_on: '["self-hosted","clean-room","X64"]'
  lockfile:
    runs-on: {lockfile_runs_on}
    steps:
      - run: echo ok
"#
    )
}

pub(crate) fn release_yml(build_runs_on: &str, publish_runs_on: &str) -> String {
    let mut s = format!("on:\n{TAG_TRIGGER}jobs:\n");
    for (name, runs_on) in [
        ("verify", CLEAN),
        ("create-release", CLEAN),
        ("build-binaries", build_runs_on),
        ("checksums", CLEAN),
        ("dist-artifacts", CLEAN),
        ("publish-release", publish_runs_on),
    ] {
        s.push_str(&format!(
            "  {name}:\n    runs-on: {runs_on}\n    steps:\n      - run: echo ok\n"
        ));
    }
    s
}

pub(crate) fn good() -> Files {
    vec![
        ("ci.yml", ci_yml(TIER2_EXPR)),
        (
            "lint.yml",
            workflow(
                PR_TRIGGER,
                &[("clippy", TIER2_EXPR), ("file-health", TIER2_EXPR)],
            ),
        ),
        ("audit.yml", workflow(PR_TRIGGER, &[("audit", TIER2_EXPR)])),
        (
            "release.yml",
            release_yml(
                "${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, clean-room, X64]",
                CLEAN,
            ),
        ),
        ("binary-release.yml", workflow(DISPATCH, &[("ensure-release", CLEAN), ("build", CLEAN), ("checksums", CLEAN), ("summary", CLEAN)])),
        ("nightly.yml", workflow(SCHEDULE, &[("release", CLEAN)])),
    ]
}

pub(crate) fn run(f: &Files) -> Vec<String> {
    let refs: Vec<(&str, &str)> = f.iter().map(|(n, t)| (*n, t.as_str())).collect();
    check_files(&refs)
}

pub(crate) fn edit(f: &mut Files, name: &str, from: &str, to: &str) {
    let text = &mut f
        .iter_mut()
        .find(|(n, _)| *n == name)
        .expect("fixture file")
        .1;
    assert!(text.contains(from), "fixture drift in {name}: {from:?}");
    *text = text.replacen(from, to, 1);
}

pub(crate) fn assert_pass(f: &Files) {
    let d = run(f);
    assert!(d.is_empty(), "expected PASS, got: {d:#?}");
}

pub(crate) fn assert_fail(f: &Files, needle: &str) {
    let d = run(f);
    assert!(
        d.iter().any(|x| x.contains(needle)),
        "no defect naming {needle:?}; got: {d:#?}"
    );
}
