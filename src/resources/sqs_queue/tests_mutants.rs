//! Mutant proof for `sqs_queue` guards, drift checks, absent branch, I8 gate, and quoting.
//! Each test mutates a generated script (verified valid shell via `sh -n`) and proves the
//! mutant breaks the property the real script upholds.

use super::tests::{res, run_logged_aws};
use super::*;

const GUARD: &str = "if grep -Fq 'AWS.SimpleQueueService.NonExistentQueue' \"$errf\"; then";

fn bash_n(script: &str) {
    let out = std::process::Command::new("sh")
        .arg("-n")
        .arg("-c")
        .arg(script)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mutant is not valid shell: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn mutate_once(real: &str, from: &str, to: &str) -> String {
    assert!(real.contains(from), "pattern `{from}` not found in script");
    let mutant = real.replacen(from, to, 1);
    assert_ne!(mutant, real);
    bash_n(&mutant);
    mutant
}

#[test]
fn removing_nonexistent_guard_misclassifies_access_denied_as_absent() {
    let real_apply = apply_script(&res());
    let mut_apply = mutate_once(&real_apply, GUARD, "if true; then");
    let (rc_real, log_real) = run_logged_aws(real_apply, "denied");
    assert_eq!(rc_real, 2, "{log_real}");
    assert!(!log_real.contains("create-queue"), "{log_real}");
    let (_, log_mut) = run_logged_aws(mut_apply, "denied");
    assert!(
        log_mut.contains("create-queue"),
        "mutant must misclassify AccessDenied as absent and create: {log_mut}"
    );

    let mut abs = res();
    abs.state = Some("absent".into());
    let real_del = apply_script(&abs);
    let mut_del = mutate_once(&real_del, GUARD, "if true; then");
    assert_eq!(run_logged_aws(real_del, "denied").0, 2);
    let (rc_mut_del, log_mut_del) = run_logged_aws(mut_del, "denied");
    assert_eq!(rc_mut_del, 0, "{log_mut_del}");
    assert!(
        log_mut_del.contains("queue=gh-agents absent"),
        "{log_mut_del}"
    );

    let real_check = check_script(&res());
    let mut_check = mutate_once(&real_check, GUARD, "if true; then");
    assert_eq!(run_logged_aws(real_check, "denied").0, 2);
    let (rc_mut_chk, log_mut_chk) = run_logged_aws(mut_check, "denied");
    assert_eq!(rc_mut_chk, 1, "{log_mut_chk}");
    assert!(log_mut_chk.contains("present=no"), "{log_mut_chk}");

    let real_state = state_query_script(&res());
    let mut_state = mutate_once(&real_state, GUARD, "if true; then");
    assert_eq!(run_logged_aws(real_state, "denied").0, 2);
    let (rc_mut_st, log_mut_st) = run_logged_aws(mut_state, "denied");
    assert_eq!(rc_mut_st, 0, "{log_mut_st}");
    assert!(log_mut_st.contains("present=no"), "{log_mut_st}");
}

#[test]
fn reverting_fixed_string_grep_allows_regex_dot_spoof() {
    let real = apply_script(&res());
    let mutant = mutate_once(
        &real,
        "grep -Fq 'AWS.SimpleQueueService.NonExistentQueue'",
        "grep -q 'AWS.SimpleQueueService.NonExistentQueue'",
    );
    let (rc_real, log_real) = run_logged_aws(real, "dot_spoof");
    assert_eq!(rc_real, 2, "{log_real}");
    assert!(!log_real.contains("create-queue"), "{log_real}");
    let (_, log_mut) = run_logged_aws(mutant, "dot_spoof");
    assert!(
        log_mut.contains("create-queue"),
        "regex-dot mutant must falsely match spoofed error: {log_mut}"
    );
}

#[test]
fn weakening_check_drift_predicates_masks_live_drift() {
    let real_attr = check_script(&res());
    let mut_attr = mutate_once(&real_attr, "attr_drift=1", "attr_drift=0");
    assert_eq!(run_logged_aws(real_attr, "attrs_drift").0, 1);
    assert_eq!(run_logged_aws(mut_attr, "attrs_drift").0, 0);

    let mut tagged = res();
    tagged.sqs.tags.insert("Owner".into(), "team a".into());
    let real_tag = check_script(&tagged);
    let mut_tag = mutate_once(&real_tag, "tags_drift=1", "tags_drift=0");
    assert_eq!(run_logged_aws(real_tag, "tags=team b").0, 1);
    assert_eq!(run_logged_aws(mut_tag, "tags=team b").0, 0);

    let mut dlq = res();
    dlq.sqs.dlq = Some("gh-dlq".into());
    dlq.sqs.max_receive = Some(5);
    let real_rp = check_script(&dlq);
    let mut_rp = mutate_once(&real_rp, "redrive_drift=1", "redrive_drift=0");
    assert_eq!(run_logged_aws(real_rp, "present").0, 1);
    assert_eq!(run_logged_aws(mut_rp, "present").0, 0);
}

#[test]
fn weakening_apply_diff_guards_causes_unnecessary_writes_on_second_apply() {
    let real_attr = apply_script(&res());
    let mut_attr = mutate_once(&real_attr, "attr_drift=0", "attr_drift=1");
    let (_, log_real) = run_logged_aws(real_attr, "present");
    assert!(!log_real.contains("set-queue-attributes"), "{log_real}");
    let (_, log_mut) = run_logged_aws(mut_attr, "present");
    assert!(log_mut.contains("set-queue-attributes"), "{log_mut}");

    let mut tagged = res();
    tagged.sqs.tags.insert("Owner".into(), "team a".into());
    let real_tag = apply_script(&tagged);
    let mut_tag = mutate_once(&real_tag, "tags_drift=0", "tags_drift=1");
    let (_, log_real) = run_logged_aws(real_tag, "tags=team a");
    assert!(!log_real.contains("tag-queue"), "{log_real}");
    let (_, log_mut) = run_logged_aws(mut_tag, "tags=team a");
    assert!(log_mut.contains("tag-queue"), "{log_mut}");

    let mut dlq = res();
    dlq.sqs.dlq = Some("gh-dlq".into());
    dlq.sqs.max_receive = Some(5);
    let real_rp = apply_script(&dlq);
    let mut_rp = mutate_once(&real_rp, "redrive_drift=0", "redrive_drift=1");
    let (_, log_real) = run_logged_aws(real_rp, "redrive_match");
    assert!(!log_real.contains("set-queue-attributes"), "{log_real}");
    let (_, log_mut) = run_logged_aws(mut_rp, "redrive_match");
    assert!(log_mut.contains("set-queue-attributes"), "{log_mut}");
}

#[test]
fn removing_absent_check_branch_flips_verdict() {
    let mut abs = res();
    abs.state = Some("absent".into());
    let real_absent = check_script(&abs);
    let without_absent_branch = check_script(&res());

    assert_eq!(run_logged_aws(real_absent.clone(), "missing").0, 0);
    assert_eq!(
        run_logged_aws(without_absent_branch.clone(), "missing").0,
        1
    );

    assert_eq!(run_logged_aws(real_absent.clone(), "present").0, 1);
    assert_eq!(run_logged_aws(without_absent_branch, "present").0, 0);

    let mut_absent = mutate_once(&real_absent, "exit 1", "exit 0");
    assert_eq!(run_logged_aws(mut_absent, "present").0, 0);
}

#[test]
fn inlining_file_cleanup_onto_aws_line_trips_the_i8_gate() {
    let mut r = res();
    r.sqs.queue = Some("user-file-dir".into());
    r.sqs.dlq = Some("input-path-dlq".into());
    r.sqs.max_receive = Some(5);
    let gate =
        |s: &str| crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(s));

    for script in [apply_script(&r), check_script(&r)] {
        assert!(gate(&script).is_ok(), "real script must pass I8 gate");
        // Revert #1766: inline `cat "$errt"` onto the `dlqurl`/`dlqarn`/`redrive` aws lines.
        let mutant = script
            .replace(
                "{ show_err; die 'dlq-lookup-failed'; }",
                "{ cat \"$errt\" >&2; rm -f \"$errf\" \"$errt\"; echo 'dlq-lookup-failed' >&2; exit 2; }",
            )
            .replace(
                "{ show_err; die 'redrive-read-failed'; }",
                "{ cat \"$errt\" >&2; rm -f \"$errt\"; echo 'redrive-read-failed' >&2; exit 2; }",
            );
        assert_ne!(mutant, script);
        bash_n(&mutant);
        assert!(
            gate(&mutant).is_err(),
            "reverted #1766 mutant must fail I8 gate:\n{mutant}"
        );
    }
}

#[test]
fn removing_tag_quoting_breaks_hostile_tag_values() {
    let mut r = res();
    r.sqs
        .tags
        .insert("K".into(), "a'b; echo SQS_INJECTED".into());
    let json = serde_json::to_string(&r.sqs.tags).unwrap();
    let quoted = crate::core::shell_escape::sh_squote(&json);

    let real = apply_script(&r);
    let (rc_real, log_real) = run_logged_aws(real.clone(), "tags=other");
    assert_eq!(rc_real, 0, "{log_real}");
    let stdout_real = &log_real[..log_real.find("\ncalls:").unwrap()];
    assert!(
        !stdout_real.contains("SQS_INJECTED"),
        "real script must not execute injected shell: {stdout_real}"
    );
    assert!(log_real.contains(&json), "want {json} in {log_real}");

    // Mutant: drop single-quoting around `--tags` so `;` splits the shell command.
    let needle = format!("--tags {quoted}");
    let unquoted = format!("--tags {json}");
    assert!(real.contains(&needle), "missing {needle}");
    let mutant = real.replace(&needle, &unquoted);
    assert_ne!(mutant, real);
    let (rc_mut, log_mut) = run_logged_aws(mutant, "tags=other");
    let stdout_mut = &log_mut[..log_mut.find("\ncalls:").unwrap()];
    assert!(
        rc_mut != 0 || stdout_mut.contains("SQS_INJECTED") || !log_mut.contains(&json),
        "unquoted mutant must break hostile value handling: rc={rc_mut}\n{log_mut}"
    );
}
