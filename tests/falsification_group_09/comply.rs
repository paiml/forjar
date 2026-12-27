//! `forjar comply` reads what the old flags found, and never passes what it can not read (#1555, #1558).

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn forjar(dir: &Path, args: &str) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.args(args.split_whitespace()).current_dir(dir);
    cmd.stdin(Stdio::null()).output().expect("forjar must run")
}

fn code(dir: &Path, args: &str) -> Option<i32> {
    forjar(dir, args).status.code()
}

/// Two resources that write one path, one of them world-writable.
fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let config = "version: \"1.0\"\nname: fx\n\
        machines:\n  m1: {hostname: localhost, addr: 127.0.0.1}\n\
        resources:\n  a: {type: file, machine: m1, path: /etc/x, content: x, mode: \"0777\"}\n  \
        b: {type: file, machine: m1, path: /etc/x, content: y}\n";
    std::fs::write(tmp.path().join("forjar.yaml"), config).unwrap();
    std::fs::write(tmp.path().join("broken.yaml"), "resources: [\n").unwrap();
    tmp
}

#[test]
fn findings_that_the_old_flags_let_pass_fail_here_all_in_one_pass() {
    let fx = fixture();
    let dir = fx.path();
    for rule in ["duplicate-paths", "permissions", "resource-overlap"] {
        assert_eq!(
            code(dir, &format!("validate --json --check-{rule}")),
            Some(0)
        );
        assert_eq!(code(dir, &format!("comply --rule {rule}")), Some(1));
    }
    let out = forjar(dir, "host comply --format json");
    assert_eq!(out.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["verdict"], "fail");
    let verdict = |rule: &str| {
        let rows = doc["rules"].as_array().unwrap();
        let row = rows.iter().find(|r| r["rule"] == rule);
        row.map(|r| r["verdict"].clone()).unwrap()
    };
    assert_eq!(verdict("duplicate-paths"), "fail");
    assert_eq!(verdict("permissions"), "fail");
    assert_eq!(verdict("secrets"), "pass");
}

#[test]
fn no_check_flag_is_left_out_in_silence_and_each_judged_one_can_be_read() {
    let fx = fixture();
    let help = String::from_utf8(forjar(fx.path(), "validate --help").stdout).unwrap();
    let words = help.split_whitespace();
    let flags: std::collections::BTreeSet<_> =
        words.filter_map(|w| w.strip_prefix("--check-")).collect();
    assert!(flags.len() >= 133, "only {} flags in the help", flags.len());
    let doc = forjar(fx.path(), "comply --format json").stdout;
    let doc: Value = serde_json::from_slice(&doc).unwrap();
    let named = |list: &str, flag: &str| {
        let rows = doc[list].as_array().unwrap();
        rows.iter().filter(|r| r["rule"] == flag).count()
    };
    for flag in flags {
        assert_eq!(
            named("rules", flag) + named("not_judged", flag),
            1,
            "{flag}"
        );
    }
    for row in doc["rules"].as_array().unwrap() {
        let read = row["verdict"] == "pass" || row["verdict"] == "fail";
        assert!(read, "{row}");
    }
}

#[test]
fn the_exit_code_says_pass_fail_or_no_verdict() {
    let fx = fixture();
    for (args, want) in [
        ("--rule secrets --rule naming", 0),
        ("--rule secrets --rule permissions", 1),
        ("--rule resource-count=5", 0),
        ("--rule resource-count=1", 1),
        ("--rule resource-count", 2),
        ("--rule resource-count=many", 2),
        ("--rule secrets=1", 2),
        ("--rule no-such-rule", 2),
        ("--rule drift-risk", 2),
        ("--rule connectivity", 2),
        ("-f broken.yaml", 2),
        ("-f absent.yaml", 2),
    ] {
        assert_eq!(
            code(fx.path(), &format!("comply {args}")),
            Some(want),
            "{args}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_name_is_a_name_whatever_it_looks_like() {
    use std::os::unix::ffi::OsStringExt;
    let fx = fixture();
    for name in [b"-x.yaml".to_vec(), b"caf\xe9.yaml".to_vec()] {
        let name = std::ffi::OsString::from_vec(name);
        std::fs::copy(fx.path().join("forjar.yaml"), fx.path().join(&name)).unwrap();
        let mut file = std::ffi::OsString::from("--file=");
        file.push(&name);
        for (rule, want) in [("secrets", 0), ("permissions", 1)] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
            cmd.args(["comply", "--format", "json", "--rule", rule]);
            let out = cmd.arg(&file).current_dir(fx.path()).output().unwrap();
            assert_eq!(out.status.code(), Some(want), "{name:?}: {out:?}");
            serde_json::from_slice::<Value>(&out.stdout).expect("one document");
        }
    }
}
