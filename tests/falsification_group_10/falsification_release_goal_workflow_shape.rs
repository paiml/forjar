//! PMAT-225: the daily release-goal workflow has the shape that makes a missed
//! release visible — a schedule, gate T with a token, one issue kept open while
//! red and closed when green, nothing swallowed. Each rule is asserted against
//! the YAML GitHub parses, never against a description of it.

use std::path::{Path, PathBuf};

const WORKFLOW: &str = ".github/workflows/release-goal.yml";

fn read() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(WORKFLOW);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

fn yaml() -> serde_yaml_ng::Value {
    serde_yaml_ng::from_str(&read()).unwrap_or_else(|e| panic!("parse {WORKFLOW}: {e}"))
}

fn steps() -> Vec<serde_yaml_ng::Value> {
    yaml()["jobs"]["release-goal"]["steps"]
        .as_sequence()
        .expect("jobs.release-goal.steps is a sequence")
        .to_vec()
}

fn step_running(needle: &str) -> serde_yaml_ng::Value {
    steps()
        .into_iter()
        .find(|s| s["run"].as_str().is_some_and(|r| r.contains(needle)))
        .unwrap_or_else(|| panic!("no step runs {needle}"))
}

#[test]
fn rule_1_it_runs_every_day_and_on_demand() {
    let y = yaml();
    let cron = y["on"]["schedule"][0]["cron"]
        .as_str()
        .expect("on.schedule[0].cron");
    let fields: Vec<&str> = cron.split_whitespace().collect();
    assert_eq!(fields.len(), 5, "a cron has five fields: {cron}");
    assert_eq!(
        (fields[2], fields[3], fields[4]),
        ("*", "*", "*"),
        "daily: day-of-month, month and day-of-week are all `*` in {cron} — a cadence of \
         two days is measured by the gate from the tag's age, not by firing every other day"
    );
    assert!(
        y["on"]["workflow_dispatch"].is_mapping() || y["on"]["workflow_dispatch"].is_null(),
        "workflow_dispatch is present"
    );
    assert!(
        read().contains("workflow_dispatch:"),
        "an operator can fire it by hand"
    );
}

#[test]
fn rule_2_gate_t_runs_first_with_a_token_and_a_full_clone() {
    let gate = step_running("scripts/dogfood/tagged.sh");
    assert!(
        gate["env"]["GH_TOKEN"].as_str().is_some(),
        "the gate asks GitHub for the PR windows and needs GH_TOKEN"
    );
    let checkout = steps()
        .into_iter()
        .find(|s| {
            s["uses"]
                .as_str()
                .is_some_and(|u| u.starts_with("actions/checkout@"))
        })
        .expect("a checkout step");
    assert_eq!(
        checkout["with"]["fetch-depth"].as_u64(),
        Some(0),
        "ancestry needs the whole history"
    );
    assert_eq!(
        checkout["with"]["fetch-tags"].as_bool(),
        Some(true),
        "the tags are the measured side"
    );
    let gate_index = steps()
        .iter()
        .position(|s| s["run"].as_str().is_some_and(|r| r.contains("tagged.sh")))
        .expect("gate T");
    let build_index = steps()
        .iter()
        .position(|s| s["run"].as_str().is_some_and(|r| r.contains("cargo build")))
        .expect("the build");
    assert!(
        gate_index < build_index,
        "gate T takes seconds and runs before the release build"
    );
}

#[test]
fn rule_3_one_issue_is_kept_open_while_red_and_closed_when_green() {
    let red = steps()
        .into_iter()
        .find(|s| s["if"].as_str() == Some("failure()"))
        .expect("a step that runs on failure");
    let run = red["run"].as_str().expect("run");
    assert!(
        run.contains("--label release-goal") && run.contains("gh issue create"),
        "red creates the labelled issue"
    );
    assert!(
        run.contains("gh issue comment"),
        "red comments on the open one instead of opening a second"
    );
    let green = steps()
        .into_iter()
        .find(|s| s["if"].as_str() == Some("success()"))
        .expect("a step that runs on success");
    assert!(
        green["run"]
            .as_str()
            .is_some_and(|r| r.contains("gh issue close")),
        "green closes it"
    );
    assert_eq!(
        yaml()["permissions"]["issues"].as_str(),
        Some("write"),
        "the token can write issues"
    );
}

#[test]
fn rule_4_nothing_is_swallowed() {
    // Comments may NAME the forbidden shapes (the header does); code may not use them.
    for line in read().lines() {
        let l = line.trim();
        if l.starts_with('#') {
            continue;
        }
        assert!(
            !l.contains("continue-on-error"),
            "a red gate is a red run: {l}"
        );
        assert!(!l.contains("|| true"), "no measurement is forgiven: {l}");
    }
    let gate = step_running("scripts/dogfood/tagged.sh");
    assert!(
        gate["run"]
            .as_str()
            .is_some_and(|r| r.contains("set -o pipefail")),
        "tee must not hide the gate's exit code"
    );
}

#[test]
fn rule_5_the_gate_and_the_dogfood_half_that_a_hosted_runner_can_run() {
    let _ = step_running("scripts/dogfood/surface.sh");
    let _ = step_running("scripts/dogfood/docs.sh");
    let p: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/dogfood/tagged.sh");
    assert!(p.is_file(), "the gate the workflow runs exists");
}

#[test]
fn rule_6_a_red_gate_hides_no_later_gate() {
    let after_build = "${{ !cancelled() && steps.build.outcome == 'success' }}";
    let after_checkout = "${{ !cancelled() && steps.checkout.outcome == 'success' }}";
    let checkout = steps()
        .into_iter()
        .find(|s| {
            s["uses"]
                .as_str()
                .is_some_and(|u| u.starts_with("actions/checkout@"))
        })
        .expect("a checkout step");
    assert_eq!(checkout["id"].as_str(), Some("checkout"));
    let build = step_running("cargo build");
    assert_eq!(build["id"].as_str(), Some("build"));
    assert_eq!(build["if"].as_str(), Some(after_checkout));
    let clone = step_running("git clone");
    assert_eq!(clone["if"].as_str(), Some(after_checkout));
    for script in ["scripts/dogfood/surface.sh", "scripts/dogfood/docs.sh"] {
        let gate = step_running(script);
        assert_eq!(gate["if"].as_str(), Some(after_build), "{script}");
    }
}

#[test]
fn rule_7_tee_hides_no_gate_exit_code() {
    let mut piped = 0;
    for step in steps() {
        let Some(run) = step["run"].as_str().filter(|r| r.contains("| tee ")) else {
            continue;
        };
        assert!(run.starts_with("set -o pipefail\n"), "{run}");
        piped += 1;
    }
    assert_eq!(piped, 3, "gates T, C and D each keep a log");
}

#[test]
fn rule_8_verdict_extractors_do_not_sigpipe_under_pipefail() {
    use std::os::unix::fs::PermissionsExt;

    let red_run = steps()
        .into_iter()
        .find(|s| s["if"].as_str() == Some("failure()"))
        .expect("a step that runs on failure")["run"]
        .as_str()
        .expect("red run")
        .to_owned();
    let green_run = steps()
        .into_iter()
        .find(|s| s["if"].as_str() == Some("success()"))
        .expect("a step that runs on success")["run"]
        .as_str()
        .expect("green run")
        .to_owned();

    let dir = tempfile::tempdir().expect("tempdir");
    let bin_dir = dir.path().join("bin");
    std::fs::create_dir_all(&bin_dir).expect("mkdir bin");
    let gh_stub = bin_dir.join("gh");
    std::fs::write(
        &gh_stub,
        "#!/usr/bin/env bash\nif [ \"${1:-} ${2:-}\" = \"issue list\" ]; then\n  echo 1696\nelse\n  printf '%s\\n' \"$*\" >> \"$GH_LOG\"\nfi\n",
    )
    .expect("write gh stub");
    std::fs::set_permissions(&gh_stub, std::fs::Permissions::from_mode(0o755))
        .expect("chmod gh stub");

    let gh_log = dir.path().join("gh.log");
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let test_path = format!("{}:{orig_path}", bin_dir.display());
    let run_step = |script: &str| {
        std::fs::write(&gh_log, "").expect("truncate gh.log");
        let out = std::process::Command::new("bash")
            .args(["-e", "-c", script])
            .current_dir(dir.path())
            .env("PATH", &test_path)
            .env("GH_LOG", &gh_log)
            .env("GH_TOKEN", "stub")
            .env("GITHUB_REPOSITORY", "example/repo")
            .env("GITHUB_SHA", "deadbeef")
            .env("RUN_URL", "https://example.invalid/runs/1")
            .output()
            .expect("run workflow step");
        let recorded = std::fs::read_to_string(&gh_log).expect("read gh.log");
        (out, recorded)
    };

    // Subtest A: failure() with >200 KB gate-t.log (overflows pipe buffer if cat | awk).
    let mut big_fail = String::from("GATE T FAIL v1.34.2: sample failure\n");
    for i in 0..3000 {
        big_fail.push_str(&format!(
            "padding line {i:04}: bytes to overflow the OS pipe buffer if cat were piped\n"
        ));
    }
    std::fs::write(dir.path().join("gate-t.log"), &big_fail).expect("write gate-t.log");
    let (out, recorded) = run_step(&red_run);
    assert!(
        out.status.success(),
        "red_run failed on >200 KB log: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(recorded.contains("issue comment 1696"), "{recorded}");
    assert!(
        recorded.contains("GATE T FAIL v1.34.2: sample failure"),
        "{recorded}"
    );

    // Subtest B: failure() with zero log files falls back cleanly under set -u.
    std::fs::remove_file(dir.path().join("gate-t.log")).expect("rm gate-t.log");
    let (out, recorded) = run_step(&red_run);
    assert!(
        out.status.success(),
        "red_run failed with 0 logs: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        recorded.contains("a step failed before any gate printed its verdict"),
        "{recorded}"
    );

    // Subtest C: success() with >200 KB of matching GATE T PASS lines (overflows grep | head -1).
    let mut big_pass = String::from("GATE T PASS v1.36.0: first verdict\n");
    for i in 0..3000 {
        big_pass.push_str(&format!(
            "GATE T PASS padding {i:04}: matching line to overflow pipe buffer if grep were piped\n"
        ));
    }
    std::fs::write(dir.path().join("gate-t.log"), &big_pass).expect("write pass gate-t.log");
    let (out, recorded) = run_step(&green_run);
    assert!(
        out.status.success(),
        "green_run failed on >200 KB matching log: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(recorded.contains("issue close 1696"), "{recorded}");
    assert!(
        recorded.contains("green again at deadbeef: GATE T PASS v1.36.0: first verdict"),
        "{recorded}"
    );
    assert!(!recorded.contains("padding"), "{recorded}");
}
