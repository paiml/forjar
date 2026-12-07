//! End-to-end stateful fake-AWS tests for `lambda_function::apply_script` (W08c #1660).
//!
//! Covers create + publish + alias-last, code-only/config-only/combined updates, idempotent
//! 0-write second apply, read-back `check_script` convergence, failure injection at every
//! step leaving the alias on the old version, `state: absent`, error safety, and hostile env.

use super::tests::sample_resource;
use super::tests_apply_harness::{has_aws_write, StatefulHarness};
use super::*;

#[test]
fn apply_absent_creates_publishes_waits_creates_alias_last_then_converges() {
    let h = StatefulHarness::new("create");
    let mut r = sample_resource("arm64");
    r.lambda
        .lambda_env
        .insert("LOG_LEVEL".into(), "info".into());

    let (rc, stdout, stderr, calls) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc, 0, "stdout={stdout}\nstderr={stderr}\ncalls={calls}");
    assert!(
        stdout.contains("lambda-created:gh-receiver:live:1"),
        "{stdout}"
    );
    assert_eq!(h.alias_ver("live").as_deref(), Some("1"));

    let i_create = calls.find("create-function").expect("create-function");
    let i_wait = calls.find("wait function-active-v2").expect("wait active");
    let i_alias = calls.find("create-alias").expect("create-alias");
    assert!(i_create < i_wait && i_wait < i_alias, "{calls}");
    assert!(calls.contains("--publish"), "{calls}");
    assert!(calls.contains("--runtime provided.al2023"), "{calls}");
    assert!(calls.contains("--handler bootstrap"), "{calls}");
    assert!(calls.contains("--tracing-config Mode=Active"), "{calls}");

    // Read-back check passes after apply.
    let (crc, cout, cerr, _) = h.run_with(&check_script(&r), &[]);
    assert_eq!(crc, 0, "check stdout={cout}\nstderr={cerr}");

    // Second apply is a 0-write no-op.
    let (rc2, out2, err2, calls2) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc2, 0, "stdout={out2}\nstderr={err2}");
    assert!(
        out2.contains("lambda-unchanged:gh-receiver:live:1"),
        "{out2}"
    );
    assert!(!has_aws_write(&calls2), "expected 0 writes:\n{calls2}");
}

#[test]
fn apply_present_code_only_config_only_and_combined_updates() {
    let h = StatefulHarness::new("updates");
    let mut r = sample_resource("arm64");
    r.lambda
        .lambda_env
        .insert("LOG_LEVEL".into(), "info".into());
    assert_eq!(h.run_with(&apply_script(&r), &[]).0, 0);

    // 1. Code-only change -> update-function-code --publish, NO update-function-configuration.
    h.set_src(b"elf-payload-v2");
    let (rc, out, err, calls) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc, 0, "stdout={out}\nstderr={err}\ncalls={calls}");
    assert_eq!(h.alias_ver("live").as_deref(), Some("2"));
    assert!(!calls.contains("update-function-configuration"), "{calls}");
    assert!(!calls.contains("publish-version"), "{calls}");
    let i_code = calls.find("update-function-code").expect("code");
    let i_wait = calls.find("wait function-updated-v2").expect("wait");
    let i_alias = calls.find("update-alias").expect("alias");
    assert!(i_code < i_wait && i_wait < i_alias, "{calls}");
    assert_eq!(h.run_with(&check_script(&r), &[]).0, 0);

    // 2. Config-only change (memory + env) -> update-function-configuration + publish-version, NO update-function-code.
    r.lambda.lambda_memory = Some(512);
    r.lambda
        .lambda_env
        .insert("LOG_LEVEL".into(), "debug".into());
    let (rc, out, err, calls) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc, 0, "stdout={out}\nstderr={err}\ncalls={calls}");
    assert_eq!(h.alias_ver("live").as_deref(), Some("3"));
    assert!(!calls.contains("update-function-code"), "{calls}");
    let i_cfg = calls.find("update-function-configuration").expect("cfg");
    let i_pub = calls.find("publish-version").expect("publish");
    let i_alias = calls.find("update-alias").expect("alias");
    assert!(i_cfg < i_pub && i_pub < i_alias, "{calls}");
    assert_eq!(h.run_with(&check_script(&r), &[]).0, 0);

    // 3. Combined code + config change -> config, wait, code --publish, wait, alias LAST.
    h.set_src(b"elf-payload-v3");
    r.lambda.lambda_timeout = Some(20);
    let (rc, out, err, calls) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc, 0, "stdout={out}\nstderr={err}\ncalls={calls}");
    assert_eq!(h.alias_ver("live").as_deref(), Some("4"));
    let i_cfg = calls.find("update-function-configuration").expect("cfg");
    let i_code = calls.find("update-function-code").expect("code");
    let i_alias = calls.find("update-alias").expect("alias");
    assert!(i_cfg < i_code && i_code < i_alias, "{calls}");
    assert_eq!(h.run_with(&check_script(&r), &[]).0, 0);
}

#[test]
fn failure_injection_at_each_update_step_leaves_alias_on_old_version() {
    let steps: &[(&str, &str, bool)] = &[
        (
            "update-function-configuration",
            "lambda-update-config-failed",
            true,
        ),
        ("wait-1", "lambda-wait-updated-failed", true),
        ("update-function-code", "lambda-update-code-failed", true),
        ("wait-2", "lambda-wait-updated-failed", true),
        ("publish-version", "lambda-publish-failed", false),
        ("bad-sha", "lambda-published-sha-mismatch", true),
        ("update-alias", "lambda-update-alias-failed", true),
    ];
    for &(fault, want_err, change_code) in steps {
        let h = StatefulHarness::new(fault);
        let mut r = sample_resource("arm64");
        assert_eq!(h.run_with(&apply_script(&r), &[]).0, 0);
        assert_eq!(h.alias_ver("live").as_deref(), Some("1"));

        r.lambda.lambda_memory = Some(512);
        if change_code {
            h.set_src(b"elf-payload-v2-fault");
        }
        let env = if fault == "bad-sha" {
            vec![("FAKE_BAD_SHA", "1")]
        } else {
            vec![("FAKE_FAIL", fault)]
        };
        let (rc, _, stderr, _) = h.run_with(&apply_script(&r), &env);
        assert_eq!(rc, 3, "{fault}: stderr={stderr}");
        assert!(stderr.contains(want_err), "{fault}: stderr={stderr}");
        assert_eq!(
            h.alias_ver("live").as_deref(),
            Some("1"),
            "{fault}: alias must remain on v1"
        );
    }
}

#[test]
fn failure_injection_on_create_leaves_no_alias() {
    for (fault, env, want_err) in [
        (
            "create",
            vec![("FAKE_FAIL", "create-function")],
            "lambda-create-failed",
        ),
        (
            "wait",
            vec![("FAKE_FAIL", "function-active-v2")],
            "lambda-wait-active-failed",
        ),
        (
            "bad-sha",
            vec![("FAKE_BAD_SHA", "1")],
            "lambda-published-sha-mismatch",
        ),
    ] {
        let h = StatefulHarness::new(fault);
        let r = sample_resource("arm64");
        let (rc, _, stderr, _) = h.run_with(&apply_script(&r), &env);
        assert_eq!(rc, 3, "{fault}: {stderr}");
        assert!(stderr.contains(want_err), "{fault}: {stderr}");
        assert_eq!(h.alias_ver("live"), None, "{fault}: alias must not exist");
    }
}

#[test]
fn apply_state_absent_deletes_is_idempotent_and_refuses_access_denied() {
    let h = StatefulHarness::new("absent");
    let mut r = sample_resource("arm64");
    assert_eq!(h.run_with(&apply_script(&r), &[]).0, 0);

    r.state = Some("absent".into());
    let (rc, out, err, calls) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc, 0, "stdout={out}\nstderr={err}");
    assert!(calls.contains("delete-function"), "{calls}");
    assert_eq!(h.run_with(&check_script(&r), &[]).0, 0);

    // Second apply on absent function makes 0 writes.
    let (rc2, out2, _, calls2) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc2, 0);
    assert!(out2.contains("lambda-absent:gh-receiver"), "{out2}");
    assert!(!has_aws_write(&calls2), "{calls2}");

    // Real AWS error (AccessDenied) exits 3 with 0 writes.
    let (rc3, _, err3, calls3) = h.run_with(&apply_script(&r), &[("FAKE_FAIL", "lookup-denied")]);
    assert_eq!(rc3, 3, "{err3}");
    assert!(err3.contains("AccessDeniedException"), "{err3}");
    assert!(!has_aws_write(&calls3), "{calls3}");
}

#[test]
fn apply_error_safety_and_hostile_env_round_trip() {
    let h = StatefulHarness::new("safety");
    let mut r = sample_resource("arm64");

    // AccessDenied on present lookup -> exit 3, 0 writes.
    let (rc, _, err, calls) = h.run_with(&apply_script(&r), &[("FAKE_FAIL", "lookup-denied")]);
    assert_eq!(rc, 3, "{err}");
    assert!(!has_aws_write(&calls), "{calls}");

    // Dynamic ELF refused BEFORE any AWS call.
    let (rc, _, err, calls) =
        h.run_with(&apply_script(&r), &[("FAKE_READELF", "dyn_interp_arm64")]);
    assert_eq!(rc, 3, "{err}");
    assert!(err.contains("elf-not-static-interp"), "{err}");
    assert!(!calls.contains("aws "), "{calls}");

    // Hostile env value round-trips literally without shell expansion.
    r.lambda
        .lambda_env
        .insert("HOSTILE".into(), r#"it's "q" $(echo PWNED) a;b"#.into());
    let (rc, out, err, _) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc, 0, "stdout={out}\nstderr={err}");
    let stored = std::fs::read_to_string(h.state_dir.join("v1.env")).expect("v1.env");
    assert!(stored.contains("$(echo PWNED)"), "expanded! {stored}");
    let (rc2, out2, _, calls2) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc2, 0, "{out2}");
    assert!(!has_aws_write(&calls2), "expected 0 writes:\n{calls2}");

    // AccessDenied on get-alias -> exit 3, 0 writes.
    let (rc, _, err, calls) = h.run_with(&apply_script(&r), &[("FAKE_FAIL", "alias-denied")]);
    assert_eq!(rc, 3, "{err}");
    assert!(err.contains("lambda-alias-lookup-failed"), "{err}");
    assert!(!has_aws_write(&calls), "{calls}");
}

#[test]
fn apply_env_value_none_detects_missing_key_with_same_count_then_converges() {
    let h = StatefulHarness::new("env-none");
    let mut live = sample_resource("arm64");
    live.lambda.lambda_env.insert("BAR".into(), "x".into());
    assert_eq!(h.run_with(&apply_script(&live), &[]).0, 0);
    assert_eq!(h.alias_ver("live").as_deref(), Some("1"));

    // Declared env has same count (1), but key FOO is absent and its desired value is "None".
    let mut desired = sample_resource("arm64");
    desired
        .lambda
        .lambda_env
        .insert("FOO".into(), "None".into());
    let (rc, out, err, calls) = h.run_with(&apply_script(&desired), &[]);
    assert_eq!(rc, 0, "stdout={out}\nstderr={err}\ncalls={calls}");
    assert!(!out.contains("lambda-unchanged"), "{out}");
    assert!(
        calls.contains("update-function-configuration"),
        "expected env drift update:\n{calls}"
    );
    assert!(calls.contains(r#""FOO":"None""#), "{calls}");
    assert_eq!(h.alias_ver("live").as_deref(), Some("2"));

    // Second apply with FOO="None" now present is a 0-write no-op.
    let (rc2, out2, err2, calls2) = h.run_with(&apply_script(&desired), &[]);
    assert_eq!(rc2, 0, "stdout={out2}\nstderr={err2}");
    assert!(
        out2.contains("lambda-unchanged:gh-receiver:live:2"),
        "{out2}"
    );
    assert!(!has_aws_write(&calls2), "expected 0 writes:\n{calls2}");
}

#[test]
fn apply_no_env_function_converges_and_adds_first_env_var() {
    let h = StatefulHarness::new("no-env");
    let mut r = sample_resource("arm64");
    assert!(r.lambda.lambda_env.is_empty());

    // Initial create of a function with no env vars.
    let (rc, out, err, _) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc, 0, "stdout={out}\nstderr={err}");
    assert_eq!(h.alias_ver("live").as_deref(), Some("1"));

    // Second apply of no-env function prints lambda-unchanged with 0 AWS writes.
    let (rc2, out2, err2, calls2) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc2, 0, "stdout={out2}\nstderr={err2}\ncalls={calls2}");
    assert!(
        out2.contains("lambda-unchanged:gh-receiver:live:1"),
        "{out2}"
    );
    assert!(!has_aws_write(&calls2), "expected 0 writes:\n{calls2}");

    // Adding the first env var updates config, advances alias, and converges on repeat apply.
    r.lambda.lambda_env.insert("FIRST_KEY".into(), "v1".into());
    let (rc3, out3, err3, calls3) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc3, 0, "stdout={out3}\nstderr={err3}\ncalls={calls3}");
    assert!(calls3.contains("update-function-configuration"), "{calls3}");
    assert!(calls3.contains(r#""FIRST_KEY":"v1""#), "{calls3}");
    assert_eq!(h.alias_ver("live").as_deref(), Some("2"));

    let (rc4, out4, err4, calls4) = h.run_with(&apply_script(&r), &[]);
    assert_eq!(rc4, 0, "stdout={out4}\nstderr={err4}");
    assert!(
        out4.contains("lambda-unchanged:gh-receiver:live:2"),
        "{out4}"
    );
    assert!(!has_aws_write(&calls4), "expected 0 writes:\n{calls4}");
}
