//! `sqs_queue` spec validation (W04a).

use super::*;
use crate::core::types::{ResourceType, SqsSpec};

pub(super) fn res() -> Resource {
    let sqs = SqsSpec {
        queue: Some("gh-agents".into()),
        region: Some("us-east-1".into()),
        ..Default::default()
    };
    Resource {
        resource_type: ResourceType::SqsQueue,
        sqs,
        ..Default::default()
    }
}

#[test]
fn a_minimal_declaration_is_accepted_with_defaults() {
    let s = spec_of(&res()).unwrap();
    assert!(!s.fifo && !s.absent && s.dlq.is_none());
    assert_eq!((s.visibility_timeout_s, s.retention_s), (30, 345_600));
}

#[test]
fn a_fifo_queue_needs_the_suffix_and_a_fifo_dlq() {
    let mut r = res();
    r.sqs.fifo = Some(true);
    assert!(spec_of(&r).is_err(), "fifo without .fifo suffix");
    r.sqs.queue = Some("gh-agents.fifo".into());
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    assert!(spec_of(&r).is_err(), "fifo with a standard dlq");
    r.sqs.dlq = Some("gh-dlq.fifo".into());
    assert!(spec_of(&r).is_ok());
    r.sqs.fifo = None;
    assert!(spec_of(&r).is_err(), "standard queue must not end in .fifo");
}

/// One declaration mutation: edits a valid resource into a refused one.
type Mutation = fn(&mut Resource);

#[test]
fn bad_declarations_are_refused() {
    let cases: Vec<(&str, Mutation)> = vec![
        ("no region", |r| r.sqs.region = None),
        ("name too long", |r| r.sqs.queue = Some("a".repeat(81))),
        ("name with a quote", |r| r.sqs.queue = Some("a'b".into())),
        ("visibility over 12h", |r| {
            r.sqs.visibility_timeout_s = Some(43_201)
        }),
        ("retention under 60s", |r| r.sqs.retention_s = Some(59)),
        ("receive wait over 20s", |r| r.sqs.receive_wait_s = Some(21)),
        ("dlq without max", |r| r.sqs.dlq = Some("x-dlq".into())),
        ("dlq is the queue", |r| {
            r.sqs.dlq = Some("gh-agents".into());
            r.sqs.max_receive = Some(5);
        }),
        ("sse off", |r| r.sqs.sse = Some(false)),
        ("tag value with newline", |r| {
            r.sqs.tags.insert("k".into(), "a\nb".into());
        }),
        ("unknown state", |r| r.state = Some("paused".into())),
    ];
    for (label, break_it) in cases {
        let mut r = res();
        break_it(&mut r);
        assert!(spec_of(&r).is_err(), "{label} must be refused");
    }
}

#[test]
fn tag_keys_outside_the_aws_alphabet_and_the_none_value_are_refused() {
    let mut r = res();
    r.sqs.tags.insert("bad\"key".into(), "v".into());
    assert!(super::spec_of(&r).is_err());
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "None".into());
    assert!(super::spec_of(&r).is_err());
}

#[test]
fn check_script_probes_the_named_queue_in_its_region() {
    let s = check_script(&res());
    assert!(
        s.contains("aws sqs get-queue-url --queue-name 'gh-agents' --region 'us-east-1'"),
        "{s}"
    );
    assert!(!s.contains("not implemented yet"), "{s}");
}

#[test]
fn check_script_refuses_a_bad_declaration() {
    let mut r = res();
    r.sqs.queue = Some("a'b".into());
    let s = check_script(&r);
    assert!(s.starts_with("echo 'REFUSED"), "{s}");
    assert!(s.ends_with("exit 2"), "{s}");
    assert!(!s.contains("exit 1"), "{s}");
}

#[cfg(unix)]
#[test]
fn check_script_refusal_runs_to_exit_2() {
    let mut r = res();
    r.sqs.queue = Some("a'b".into());
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(check_script(&r))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Runs the generated check with a fake `aws` whose answer is `mode`:
/// `ok` (queue found), `missing` (NonExistentQueue) or `denied` (any other error).
#[cfg(unix)]
fn run_check(mode: &str) -> (i32, String) {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("forjar-sqs-check-{}-{mode}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let aws = dir.join("aws");
    std::fs::write(
        &aws,
        "#!/bin/sh\n\
         if [ \"$2\" = get-queue-attributes ]; then printf '30\\t345600\\t0\\n'; exit 0; fi\n\
         case \"$FAKE_AWS\" in\n\
         ok) echo https://sqs.us-east-1.amazonaws.com/1/gh-agents; exit 0;;\n\
         missing) echo 'An error occurred (AWS.SimpleQueueService.NonExistentQueue) when calling the GetQueueUrl operation' >&2; exit 254;;\n\
         *) echo 'An error occurred (AccessDenied) when calling the GetQueueUrl operation' >&2; exit 255;;\n\
         esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&aws, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(check_script(&res()))
        .env("PATH", path)
        .env("FAKE_AWS", mode)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap_or(-1), text)
}

#[cfg(unix)]
#[test]
fn check_found_queue_converges() {
    let (code, text) = run_check("ok");
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("present=yes"), "{text}");
}

#[cfg(unix)]
#[test]
fn check_missing_queue_is_drift_not_error() {
    let (code, text) = run_check("missing");
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("present=no"), "{text}");
}

#[cfg(unix)]
#[test]
fn check_denied_lookup_is_an_error_never_absent() {
    let (code, text) = run_check("denied");
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("queue-lookup-failed"), "{text}");
    assert!(!text.contains("present=no"), "{text}");
}

/// Runs a generated script with a fake `aws` that dispatches on the subcommand.
/// `FAKE_AWS` modes: `ok` (queue found, attributes read), `missing`
/// (NonExistentQueue), `denied` (lookup refused), `attrs_denied` (lookup ok,
/// attribute read refused), `warn` (both calls exit 0 but write a warning to
/// stderr), `attrs_empty` (attribute read exits 0 with no output).
#[cfg(unix)]
fn run_fake_aws(script: String, mode: &str) -> (i32, String) {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("forjar-sqs-fake-{}-{mode}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let aws = dir.join("aws");
    std::fs::write(
        &aws,
        "#!/bin/sh\n\
         denied='An error occurred (AccessDenied) when calling the operation'\n\
         if [ \"$2\" = get-queue-attributes ]; then\n  \
         case \"$FAKE_AWS\" in\n    \
         attrs_denied) echo \"$denied\" >&2; exit 255;;\n    \
         warn) echo 'WARNING: deprecated flag' >&2; printf '30\\t345600\\t0\\n'; exit 0;;\n    \
         attrs_empty) exit 0;;\n    \
         *) printf '30\\t345600\\t0\\n'; exit 0;;\n  \
         esac\n\
         fi\n\
         case \"$FAKE_AWS\" in\n\
         warn) echo 'WARNING: deprecated flag' >&2; echo https://sqs.us-east-1.amazonaws.com/1/gh-agents; exit 0;;\n\
         ok|attrs_denied|attrs_empty) echo https://sqs.us-east-1.amazonaws.com/1/gh-agents; exit 0;;\n\
         missing) echo 'An error occurred (AWS.SimpleQueueService.NonExistentQueue) when calling the GetQueueUrl operation' >&2; exit 254;;\n\
         *) echo \"$denied\" >&2; exit 255;;\n\
         esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&aws, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(script)
        .env("PATH", path)
        .env("FAKE_AWS", mode)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap_or(-1), text)
}

#[cfg(unix)]
#[test]
fn state_query_found_reports_the_live_attributes() {
    let (code, text) = run_fake_aws(state_query_script(&res()), "ok");
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains(
            "queue=gh-agents present=yes visibility_timeout_s=30 retention_s=345600 receive_wait_s=0"
        ),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn state_query_missing_queue_reports_absent_and_exits_zero() {
    let (code, text) = run_fake_aws(state_query_script(&res()), "missing");
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("queue=gh-agents present=no"), "{text}");
}

#[cfg(unix)]
#[test]
fn state_query_denied_lookup_is_an_error_never_absent() {
    let (code, text) = run_fake_aws(state_query_script(&res()), "denied");
    assert_eq!(code, 2, "{text}");
    assert!(!text.contains("present=no"), "{text}");
}

#[cfg(unix)]
#[test]
fn state_query_denied_attribute_read_is_an_error() {
    let (code, text) = run_fake_aws(state_query_script(&res()), "attrs_denied");
    assert_eq!(code, 2, "{text}");
    assert!(!text.contains("present=yes"), "{text}");
}

#[cfg(unix)]
#[test]
fn state_query_stderr_warning_on_success_is_not_read_as_a_field() {
    let (code, text) = run_fake_aws(state_query_script(&res()), "warn");
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains(
            "queue=gh-agents present=yes visibility_timeout_s=30 retention_s=345600 receive_wait_s=0"
        ),
        "{text}"
    );
    assert!(
        !text.contains("present=yes visibility_timeout_s=WARNING"),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn state_query_empty_attributes_is_an_error_never_present() {
    let (code, text) = run_fake_aws(state_query_script(&res()), "attrs_empty");
    assert_eq!(code, 2, "{text}");
    assert!(!text.contains("present=yes"), "{text}");
}

/// Fake `aws` that records every call in `$FAKE_LOG`. `missing` answers the lookup with
/// NonExistentQueue; `present` answers it with the queue URL and attributes that match
/// the declaration (30, 345600, 0).
#[cfg(unix)]
pub(super) fn run_logged_aws(script: String, mode: &str) -> (i32, String) {
    use std::os::unix::fs::PermissionsExt;
    // One dir per call: parallel tests with the same mode must not share a script or log.
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "forjar-sqs-apply-{}-{seq}-{}",
        std::process::id(),
        mode.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let aws = dir.join("aws");
    std::fs::write(
        &aws,
        "#!/bin/sh\n\
         printf '%s\\n' \"$*\" >> \"$FAKE_LOG\"\n\
         case \"$2\" in\n  \
         get-queue-url)\n    \
         case \"$*\" in *gh-dlq*) case \"$FAKE_AWS\" in *dlq_missing*) echo 'An error occurred (AWS.SimpleQueueService.NonExistentQueue) when calling the GetQueueUrl operation' >&2; exit 254;; esac; case \"$*\" in *.fifo*) echo https://sqs.us-east-1.amazonaws.com/1/gh-dlq.fifo;; *) echo https://sqs.us-east-1.amazonaws.com/1/gh-dlq;; esac; exit 0;; esac\n    \
         case \"$FAKE_AWS\" in\n      \
         missing*) echo 'An error occurred (AWS.SimpleQueueService.NonExistentQueue) when calling the GetQueueUrl operation' >&2; exit 254;;\n      \
         denied*) echo 'An error occurred (AccessDenied) when calling the GetQueueUrl operation' >&2; exit 255;;\n      \
         dot_spoof*) echo 'An error occurred (AWSxSimpleQueueServicexNonExistentQueue) when calling the GetQueueUrl operation' >&2; exit 254;;\n    \
         esac\n    \
         case \"$*\" in *.fifo*) echo https://sqs.us-east-1.amazonaws.com/1/gh-agents.fifo;; *) echo https://sqs.us-east-1.amazonaws.com/1/gh-agents;; esac; exit 0;;\n  \
         get-queue-attributes)\n    \
         case \"$*\" in\n      \
         *QueueArn*) [ \"$FAKE_AWS\" = dlq_arn_fail ] && { echo boom >&2; exit 255; }; case \"$*\" in *.fifo*) echo arn:aws:sqs:us-east-1:1:gh-dlq.fifo;; *) echo arn:aws:sqs:us-east-1:1:gh-dlq;; esac; exit 0;;\n      \
         *RedrivePolicy*) case \"$FAKE_AWS\" in redrive_match) case \"$*\" in *.fifo*) echo '{\"deadLetterTargetArn\":\"arn:aws:sqs:us-east-1:1:gh-dlq.fifo\",\"maxReceiveCount\":5}';; *) echo '{\"deadLetterTargetArn\":\"arn:aws:sqs:us-east-1:1:gh-dlq\",\"maxReceiveCount\":5}';; esac; exit 0;; *redrive_read_fail*) echo boom >&2; exit 255;; *) echo None; exit 0;; esac;;\n    \
         esac\n    \
         case \"$FAKE_AWS\" in *attrs_denied*) echo 'An error occurred (AccessDenied) when calling the GetQueueAttributes operation' >&2; exit 255;; *attrs_drift*) printf '60\\t86400\\t5\\n';; *) printf '30\\t345600\\t0\\n';; esac; exit 0;;\n  \
         create-queue) case \"$*\" in *.fifo*) echo https://sqs.us-east-1.amazonaws.com/1/gh-agents.fifo;; *) echo https://sqs.us-east-1.amazonaws.com/1/gh-agents;; esac; exit 0;;\n  \
         list-queue-tags) case \"$FAKE_AWS\" in *tag_read_fail*) echo boom >&2; exit 1;; esac; if [ \"$FAKE_TAG\" = FAIL ]; then echo boom >&2; exit 1; fi; printf '%s\\n' \"$FAKE_TAG\"; exit 0;;\n  \
         set-queue-attributes) case \"$FAKE_AWS\" in *set_fail*) echo boom >&2; exit 255;; esac; exit 0;;\n  \
         delete-queue|tag-queue) exit 0;;\n  \
         *) exit 255;;\n\
         esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&aws, std::fs::Permissions::from_mode(0o755)).unwrap();
    let log = dir.join("calls.log");
    let path = format!(
        "{}:{}",
        dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(script)
        .env("PATH", path)
        .env("FAKE_AWS", mode)
        .env("FAKE_LOG", &log)
        .env("FAKE_TAG", mode.strip_prefix("tags=").unwrap_or("None"))
        .output()
        .unwrap();
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}\ncalls:\n{calls}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}
