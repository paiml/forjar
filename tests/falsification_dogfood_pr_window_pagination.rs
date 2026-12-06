//! PMAT-1164: gate A pages a window past 200 PRs; a read that cannot finish is UNMEASURED.
#![cfg(unix)]
#[path = "dogfood_gates_harness/mod.rs"]
mod harness;
use harness::*;
fn go(n: usize, mid: usize, mode: &str) -> Run {
    let fx = fixture(Some(&good_impl_receipt()), Some(good_quorum_receipt()));
    let ct = |r: &str| -> i64 {
        stdout_of(&git(&fx.root, &["log", "-1", "--format=%ct", r]))
            .parse()
            .unwrap()
    };
    let (a, b) = (ct(&fx.tagged), ct(&fx.head) + 86_400);
    let t = |i: usize| match i < n {
        true => a + 1 + (i as i64) * (b - a - 2) / (n as i64 - 1),
        false => (a + b) / 2,
    };
    let row = |i: usize| {
        let (num, t, h) = (i + 1, t(i), &fx.head);
        format!(
            r#"{{"number":{num},"t":{t},"mergedAt":"x","mergeCommit":{{"oid":"{h}"}},"headRefName":"{HEAD_REF}","title":"t","body":"b"}}"#
        )
    };
    let rows = format!("[{}]", (0..n + mid).map(row).collect::<Vec<_>>().join(","));
    let gh = stub_gh_paged(fx.root.parent().expect("dir"), &rows, mode);
    run(&fx, "harness.sh", &gh)
}
#[test]
fn a_450_pr_window_is_fully_measured_and_loses_none_at_the_seams() {
    go(450, 0, "honest").assert_green("A", "450 PRs are read to the end");
    go(450, 3, "honest").assert_says("453 of 453");
}
#[test]
fn a_read_that_cannot_finish_is_unmeasured() {
    for (n, mode, says) in [
        (450, "always-full", "single second"),
        (450, "fail-second-call", "UNMEASURED"),
        (450, "child-drops-a-row", "UNMEASURED"),
        (6000, "honest", "more than 40"),
    ] {
        let r = go(n, 0, mode);
        r.assert_not_green("A", mode);
        r.assert_says(says);
    }
}
#[test]
fn a_page_that_is_not_an_array_of_prs_is_unmeasured() {
    for (i, body) in ["[1]", "", "[] []", r#"{"m":1}"#].into_iter().enumerate() {
        let fx = fixture(Some(&good_impl_receipt()), Some(good_quorum_receipt()));
        let r = run(
            &fx,
            "harness.sh",
            &stub_gh(fx.root.parent().unwrap(), &format!("bad{i}"), body),
        );
        r.assert_not_green("A", body);
        r.assert_says("one JSON array of PRs");
    }
}

#[test]
fn a_450_pr_window_uses_constant_jq_calls_and_preserves_multiline_fields() {
    use std::os::unix::fs::PermissionsExt;
    let fx = fixture(Some(&good_impl_receipt()), Some(good_quorum_receipt()));
    let ct = |r: &str| -> i64 {
        stdout_of(&git(&fx.root, &["log", "-1", "--format=%ct", r]))
            .parse()
            .unwrap()
    };
    let n = 450usize;
    let (a, b) = (ct(&fx.tagged), ct(&fx.head) + 86_400);
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        let num = i + 1;
        let t = a + 1 + (i as i64) * (b - a - 2) / (n as i64 - 1);
        let h = &fx.head;
        if num == n {
            // Final PR carries ticket only in a multiline body with tabs/quotes.
            rows.push(format!(
                r#"{{"number":{num},"t":{t},"mergedAt":"x","mergeCommit":{{"oid":"{h}"}},"headRefName":"chore/no-id-in-branch","title":"no id\t\"quoted\"","body":"line 1\nrefs {TICKET}\nline 3"}}"#
            ));
        } else {
            rows.push(format!(
                r#"{{"number":{num},"t":{t},"mergedAt":"x","mergeCommit":{{"oid":"{h}"}},"headRefName":"{HEAD_REF}","title":"t","body":"b"}}"#
            ));
        }
    }
    let dir = fx.root.parent().expect("dir");
    let gh = stub_gh_paged(dir, &format!("[{}]", rows.join(",")), "honest");
    let shim_dir = dir.join("jq-shim");
    std::fs::create_dir_all(&shim_dir).expect("mkdir shim");
    let log = dir.join("jq-calls.log");
    let real_jq = stdout_of(
        &std::process::Command::new("which")
            .arg("jq")
            .output()
            .expect("which jq"),
    );
    let shim = shim_dir.join("jq");
    std::fs::write(
        &shim,
        format!(
            "#!/usr/bin/env bash\necho x >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real_jq
        ),
    )
    .expect("write jq shim");
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let path_env = format!(
        "{}:{}",
        shim_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let r = run_env(&fx, "harness.sh", &gh, &[("PATH", &path_env)]);
    r.assert_green("A", "450 PRs including multiline body ticket must pass");
    r.assert_says("450 of 450");
    let jq_calls = std::fs::read_to_string(&log).map_or(0, |s| s.lines().count());
    assert!(
        jq_calls <= 50,
        "450-PR window forked jq {jq_calls} times (O(N^2) per-PR rescanning); expected <= 50"
    );
}

#[test]
fn a_450_pr_window_still_fails_when_the_last_pr_lacks_its_receipt() {
    let fx = fixture(Some(&good_impl_receipt()), Some(good_quorum_receipt()));
    write(
        &fx.root,
        "docs/roadmaps/roadmap.yaml",
        &roadmap(&[(TICKET, &[]), ("PMAT-888", &[])]),
    );
    git(&fx.root, &["add", "docs/roadmaps/roadmap.yaml"]);
    git(&fx.root, &["commit", "-qm", "add PMAT-888 row"]);
    let head = stdout_of(&git(&fx.root, &["rev-parse", "HEAD"]));
    let ct = |r: &str| -> i64 {
        stdout_of(&git(&fx.root, &["log", "-1", "--format=%ct", r]))
            .parse()
            .unwrap()
    };
    let n = 450usize;
    let (a, b) = (ct(&fx.tagged), ct(&head) + 86_400);
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        let num = i + 1;
        let t = a + 1 + (i as i64) * (b - a - 2) / (n as i64 - 1);
        let href = if num == n {
            "PMAT-888/missing-receipt"
        } else {
            HEAD_REF
        };
        rows.push(format!(
            r#"{{"number":{num},"t":{t},"mergedAt":"x","mergeCommit":{{"oid":"{head}"}},"headRefName":"{href}","title":"t","body":"b"}}"#
        ));
    }
    let gh = stub_gh_paged(
        fx.root.parent().expect("dir"),
        &format!("[{}]", rows.join(",")),
        "honest",
    );
    let r = run(&fx, "harness.sh", &gh);
    r.assert_not_green(
        "A",
        "PR #450 missing impl-PMAT-888-receipt.md must still fail",
    );
    r.assert_says("#450");
    r.assert_says("PMAT-888");
}

/// A PR body carrying NUL bytes (the JSON escape \u0000) used to shift the
/// NUL-framed PR fields: the attacker's oids landed in mergeCommit.oid and
/// headRefOid while the unpacked count still matched. The index must refuse.
#[test]
fn a_pr_field_with_a_nul_byte_is_unmeasured_not_shifted() {
    let lib = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/dogfood/lib/window.sh");
    let script = format!(
        r#"set -u
fail() {{ echo "FAILED: $*"; exit 3; }}
source "{lib}"
DOGFOOD_PR_JSON='[{{"number":1,"headRefName":"x","title":"t","body":"x\u0000AAAA\u0000BBBB","mergeCommit":{{"oid":"HEADOID"}},"headRefOid":"HEADOID"}}]'
DOGFOOD_PR_COUNT=1
_dogfood_pr_index
echo "moid=${{_DF_MOID[0]:-}} hoid=${{_DF_HOID[0]:-}}"
"#
    );
    let out = std::process::Command::new("bash")
        .args(["-c", &script])
        .output()
        .expect("bash");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success() && stdout.contains("UNMEASURED"),
        "NUL in a PR body must refuse (UNMEASURED); got rc={:?} stdout={stdout} stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!stdout.contains("AAAA"), "attacker oid was read: {stdout}");
}

/// Wire the standalone neon-1743 shell falsifier (covering store.sh EXIT trap
/// chaining under `set -euo pipefail` on zero and non-zero exits, real-HEAD
/// empty-merge guard, and window.sh empty-number/NUL/cache/empty-window checks)
/// into `cargo test` so CI exercises it on every run.
#[test]
fn neon_1743_store_and_window_falsifier_script_passes() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let script = format!("{manifest_dir}/scripts/dogfood/test-lib-neon-1743.sh");
    let out = std::process::Command::new("bash")
        .arg(&script)
        .current_dir(manifest_dir)
        .output()
        .expect("bash test-lib-neon-1743.sh");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "test-lib-neon-1743.sh failed (rc={:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status.code(),
    );
    assert!(
        stdout.contains("fail=0") && stdout.contains("pass=12"),
        "expected pass=12 fail=0 from test-lib-neon-1743.sh; got:\n{stdout}"
    );
}
