//! Read-only check script generator for `sqs_queue`.
//!
//! - `state: present`: exit 0 only when the queue exists and all declared attributes,
//!   tags, and redrive policy match live state; exit 1 on absence or any drift; exit 2
//!   on any other `aws` error (never misread as absent).
//! - `state: absent`: exit 0 when `NonExistentQueue`; exit 1 when the queue still
//!   exists; exit 2 on any other `aws` error.

use super::script::{dlq_prelude, redrive_read, reject, tag_checks, FAILURE_HELPERS, NON_EXISTENT};
use super::{spec_of, SqsQueue};
use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;

/// Read-only check of one queue against its declaration.
pub fn check_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e),
    };
    if s.absent {
        check_absent(&s)
    } else {
        check_present(&s)
    }
}

/// Check for `state: absent`: `NonExistentQueue` is converged (0), present is drift (1),
/// and any other error is a failure (2).
fn check_absent(s: &SqsQueue) -> String {
    format!(
        "LC_ALL=C; export LC_ALL\n\
         errf=\"$(mktemp)\"\n\
         if aws sqs get-queue-url --queue-name {q} --region {r} --query QueueUrl --output text >/dev/null 2>\"$errf\"; then\n  \
         rm -f \"$errf\"\n  \
         echo {present}\n  \
         exit 1\n\
         else\n  \
         if grep -Fq '{NON_EXISTENT}' \"$errf\"; then\n    \
         rm -f \"$errf\"\n    \
         echo {absent}\n  \
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\"; echo 'queue-lookup-failed' >&2; exit 2\n  \
         fi\n\
         fi\n",
        q = sh_squote(&s.queue),
        r = sh_squote(&s.region),
        present = sh_squote(&format!("queue={} present=yes", s.queue)),
        absent = sh_squote(&format!("queue={} present=no", s.queue)),
    )
}

/// Check for `state: present`: verify queue existence, declared numeric attributes,
/// declared tags, and declared redrive policy.
fn check_present(s: &SqsQueue) -> String {
    format!(
        "LC_ALL=C; export LC_ALL\n\
         errf=\"$(mktemp)\"\n\
         errt=\"$(mktemp)\"\n\
         {FAILURE_HELPERS}\
         if url=\"$(aws sqs get-queue-url --queue-name {q} --region {r} --query QueueUrl --output text 2>\"$errf\")\"; then\n  \
         if attrs=\"$(aws sqs get-queue-attributes --queue-url \"$url\" --region {r} \
         --attribute-names VisibilityTimeout MessageRetentionPeriod ReceiveMessageWaitTimeSeconds \
         --query 'Attributes.[VisibilityTimeout,MessageRetentionPeriod,ReceiveMessageWaitTimeSeconds]' \
         --output text 2>\"$errf\")\"; then\n    \
         set -- $attrs\n    \
         if [ \"$#\" -ne 3 ]; then\n      \
         rm -f \"$errf\" \"$errt\"; echo 'queue-attributes-malformed' >&2; exit 2\n    \
         fi\n    \
         rm -f \"$errf\"\n    \
         attr_drift=0\n    \
         if [ \"$1\" != {vt} ] || [ \"$2\" != {ret} ] || [ \"$3\" != {rw} ]; then attr_drift=1; fi\n    \
         tags_drift=0\n    \
         {tag_checks}\
         redrive_drift=0\n    \
         {dlq_prelude}\
         {redrive_read}\
         rm -f \"$errt\"\n    \
         if [ \"$attr_drift\" = 1 ] || [ \"$tags_drift\" = 1 ] || [ \"$redrive_drift\" = 1 ]; then\n      \
         echo {drifted}\n      \
         exit 1\n    \
         fi\n    \
         echo {found}\n  \
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\" \"$errt\"; echo 'queue-attributes-failed' >&2; exit 2\n  \
         fi\n\
         else\n  \
         if grep -Fq '{NON_EXISTENT}' \"$errf\"; then\n    \
         rm -f \"$errf\" \"$errt\"\n    \
         echo {missing}\n    \
         exit 1\n  \
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\" \"$errt\"; echo 'queue-lookup-failed' >&2; exit 2\n  \
         fi\n\
         fi\n",
        q = sh_squote(&s.queue),
        r = sh_squote(&s.region),
        vt = s.visibility_timeout_s,
        ret = s.retention_s,
        rw = s.receive_wait_s,
        tag_checks = tag_checks(s),
        dlq_prelude = dlq_prelude(s),
        redrive_read = redrive_read(s),
        drifted = sh_squote(&format!("queue={} present=yes drifted=yes", s.queue)),
        found = sh_squote(&format!("queue={} present=yes", s.queue)),
        missing = sh_squote(&format!("queue={} present=no", s.queue)),
    )
}
