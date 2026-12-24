//! forjar#522: a ratchet measurement must not be able to eat the machine.
//!
//! # What happened
//!
//! `scripts/ratchets/comply-count.sh` measures one comply check by running
//! `pmat comply check --format json`. `pmat comply check` evaluates
//! `.pmat-ratchet.toml` (CB-2102) and RUNS every measurement command it
//! declares. A ratchet entry naming this script is therefore a cycle by
//! construction, and on 2026-09-11 one was declared. Measured on a 48-core box
//! that had been idle:
//!
//! | metric | value |
//! |---|---|
//! | total processes | 9,740 |
//! | `comply-count.sh` copies | 5,781 |
//! | `pmat comply check` copies | 1,462 |
//! | load average, 1 min | 379, peaking at 3,026 |
//!
//! It was killed by hand. The `.pmat-ratchet.toml` that caused it was never
//! committed, so the cycle cannot occur in this repository today — but that is
//! the absence of an input, not a safeguard, and the next person to declare a
//! ratchet metric would rediscover it.
//!
//! # What these pin
//!
//! The sentinel refuses the re-entry and exits NON-ZERO without printing a
//! count, because a `0` would read as "this check reports no findings" — the
//! largest improvement in the project's history, spelled identically to a
//! script eating the machine. And no committed ratchet config may name this
//! script, so the cycle cannot be re-declared without this test going red.

use std::path::PathBuf;
use std::process::Command;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run(env: &[(&str, &str)], args: &[&str]) -> (i32, String, String) {
    let mut c = Command::new("bash");
    c.arg(repo().join("scripts/ratchets/comply-count.sh"))
        .args(args)
        .current_dir(repo());
    for (k, v) in env {
        c.env(k, v);
    }
    let out = c.output().expect("bash must run");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Under the sentinel the script refuses, says why, and prints NO count.
#[test]
fn a_recursive_invocation_is_refused_and_prints_no_count() {
    let (code, stdout, stderr) = run(&[("COMPLY_COUNT_ACTIVE", "1")], &["CB-2110"]);
    assert_eq!(
        code, 3,
        "a re-entry must exit 3, not run:\nstdout={stdout}\nstderr={stderr}"
    );
    assert!(
        stdout.trim().is_empty(),
        "a refused measurement printed {stdout:?} on stdout — a count there is read as \
         the check's finding count, and 0 would read as perfection"
    );
    assert!(
        stderr.contains("refusing to run inside itself"),
        "the refusal does not say what it is refusing:\n{stderr}"
    );
}

/// The sentinel is EXPORTED, so the re-entry the guard is about is the one it
/// catches: the child `pmat comply check` must see it.
#[test]
fn the_sentinel_reaches_the_child_process() {
    let body = std::fs::read_to_string(repo().join("scripts/ratchets/comply-count.sh"))
        .expect("the script must exist");
    assert!(
        body.contains("export COMPLY_COUNT_ACTIVE=1"),
        "the sentinel is set but not exported, so the child pmat run would not see it and \
         the cycle would be unguarded"
    );
    let guard = body
        .find("COMPLY_COUNT_ACTIVE:-")
        .expect("the script must test the sentinel");
    let set = body
        .find("export COMPLY_COUNT_ACTIVE=1")
        .expect("the script must set the sentinel");
    assert!(
        guard < set,
        "the sentinel is exported before it is tested, so the script would refuse itself \
         on the first call"
    );
}

/// No committed ratchet config may name this script.
///
/// The cycle needs two halves: a script that runs comply, and a config that
/// makes comply run the script. The sentinel breaks the second entry into the
/// loop; this refuses the declaration that opens it.
#[test]
fn no_committed_ratchet_config_names_this_script() {
    let cfg = repo().join(".pmat-ratchet.toml");
    if let Ok(body) = std::fs::read_to_string(&cfg) {
        assert!(
            !body.contains("comply-count.sh"),
            ".pmat-ratchet.toml declares a metric measured by comply-count.sh, which runs \
             `pmat comply check`, which runs every metric in .pmat-ratchet.toml. That cycle \
             took a 48-core box to 9,740 processes and load 3,026 (forjar#522)."
        );
        assert!(
            !body.contains("pmat comply check") && !body.contains("pmat comply ratchet"),
            ".pmat-ratchet.toml declares a metric whose command runs pmat comply, which \
             evaluates .pmat-ratchet.toml — a cycle by construction (forjar#522)"
        );
    }
}

/// The process cap is REALLY APPLIED, and it fails closed.
///
/// The first version of this case asserted on the script's TEXT — that it
/// contained `ps -L` and a particular `ulimit` expression. Three review lanes
/// refuted it as a test of spelling rather than behaviour: a correct refactor
/// would fail it and a broken cap with the right words would pass. So the cap
/// is driven instead, with a stubbed `ps` first on `PATH`:
///
/// | stub says | expected |
/// |---|---|
/// | one thread | the cap is 513: a stubbed `pmat` reports the limit it runs under, or, on an account that already runs more threads, the script's own fork fails |
/// | nothing (exit 1) | refused, exit 4, no count |
/// | a normal count | measures |
///
/// The fail-closed half is the lanes' other finding: an unreadable count used
/// to print a warning on stderr and run unbounded anyway, which in a gate whose
/// caller captures stdout is indistinguishable from no cap at all.
#[test]
fn the_process_cap_is_applied_and_fails_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path();
    let stub = bin.join("ps");

    let with_stub = |body: &str, args: &[&str]| {
        std::fs::write(&stub, body).expect("write stub");
        let mut perms = std::fs::metadata(&stub).expect("stat").permissions();
        {
            use std::os::unix::fs::PermissionsExt;
            perms.set_mode(0o755);
        }
        std::fs::set_permissions(&stub, perms).expect("chmod");
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = Command::new("bash")
            .arg(repo().join("scripts/ratchets/comply-count.sh"))
            .args(args)
            .current_dir(repo())
            .env("PATH", path)
            .output()
            .expect("bash must run");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };

    // The stand-in for pmat writes down the limit it runs under. Its answer is
    // a valid count, so only the limit decides this case, on a quiet account as
    // on a busy one, and with or without pmat installed.
    let seen = bin.join("limit-seen");
    let pmat = bin.join("pmat");
    std::fs::write(
        &pmat,
        format!(
            "#!/usr/bin/env bash\nulimit -u >'{}'\nprintf '%s' '{{\"checks\":[{{\"name\":\"CB-2110: Fixture\",\"status\":\"Fail\",\"message\":\"7 finding(s)\"}}]}}'\n",
            seen.display()
        ),
    )
    .expect("write pmat stub");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&pmat, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    // A thread count of 1 puts the cap at 513.
    let (code, stdout, stderr) = with_stub("#!/usr/bin/env bash\nprintf 'x\\n'\n", &["CB-2110"]);
    match std::fs::read_to_string(&seen) {
        // The account runs fewer threads than that: the limit itself is the proof.
        Ok(limit) => assert_eq!(
            limit.trim(),
            "513",
            "the measurement ran under another limit, so `ulimit -u` never took effect:\n\
             stdout={stdout}\nstderr={stderr}"
        ),
        // It runs more: the script cannot fork, and must not print a count.
        Err(_) => {
            assert_ne!(
                code, 0,
                "no measurement ran, yet the script succeeded: {stdout}"
            );
            assert!(
                stdout.trim().parse::<i64>().is_err(),
                "a capped run printed {stdout:?}, which a caller reads as the check's finding count"
            );
        }
    }

    // A `ps` that cannot answer must REFUSE, not warn and run unbounded.
    let (code, stdout, stderr) = with_stub("#!/usr/bin/env bash\nexit 1\n", &["CB-2110"]);
    assert_eq!(
        code, 4,
        "an unreadable thread count must refuse the measurement:\nstdout={stdout}\nstderr={stderr}"
    );
    assert!(
        stdout.trim().is_empty(),
        "a refused measurement printed {stdout:?} on stdout"
    );
    assert!(
        stderr.contains("refusing to measure rather than run unguarded"),
        "the refusal does not say it is refusing rather than proceeding:\n{stderr}"
    );
}

/// The guard does not stop the measurement it guards.
///
/// This is the case that would have caught `ulimit -u 256`, which killed the
/// script's own fork on a host already running 2,352 threads. A guard that
/// stops the thing it guards is not a guard.
///
/// `pmat` is STUBBED rather than resolved from `PATH`, for two reasons. The
/// hosted runner has no pmat, so the real one made this case die rather than
/// measure — and dying is not a verdict. And the subject here is the CAP, not
/// the roster: an earlier version named `CB-2110`, which left the roster when
/// pmat was rebuilt locally, and the case then failed for a reason that had
/// nothing to do with the guard.
///
/// The stub still forks, and the cap still applies to this account's real
/// thread count, so a cap set too tight fails here exactly as it did on the
/// machine.
#[test]
fn the_guard_does_not_stop_the_measurement() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path();
    let stub = bin.join("pmat");
    std::fs::write(
        &stub,
        "#!/usr/bin/env bash\nprintf '%s' '{\"checks\":[{\"name\":\"CB-0001: Fixture\",\"status\":\"Fail\",\"message\":\"7 finding(s) — SOMETHING 7: a line\"}]}'\n",
    )
    .expect("write stub");
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&stub).expect("stat").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&stub, perms).expect("chmod");
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("bash")
        .arg(repo().join("scripts/ratchets/comply-count.sh"))
        .arg("CB-0001")
        .current_dir(repo())
        .env("PATH", path)
        .output()
        .expect("bash must run");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(
        out.status.code().unwrap_or(-1),
        0,
        "the guard stopped a measurement it should have allowed:\n{stdout}\n{stderr}"
    );
    assert_eq!(
        stdout.trim(),
        "7",
        "the measurement printed {stdout:?} rather than the count the check reported"
    );
}
