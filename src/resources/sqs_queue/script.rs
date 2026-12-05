//! Script generators for `sqs_queue`. W04b, first slice: only the read-only check is
//! wired (`aws sqs get-queue-url`). The state query and apply still refuse by name.

use super::spec_of;
use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;

const NOT_YET: &str = "echo 'REFUSED: sqs_queue codegen is not implemented yet (W04b)' >&2; exit 1";

/// A refused declaration is a failure, not drift: exit 2, never 1 (which means absent).
fn reject(msg: &str) -> String {
    format!("echo {} >&2; exit 2", sh_squote(&format!("REFUSED: {msg}")))
}

/// Read-only probe of one queue. Found: exit 0. `NonExistentQueue`: drift, exit 1.
/// Any other failure (expired credentials, throttling, a missing `aws`) is exit 2 and
/// is never read as "absent", or apply would try to create a queue it cannot own.
pub fn check_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e),
    };
    format!(
        "LC_ALL=C; export LC_ALL\n\
         if err=\"$(aws sqs get-queue-url --queue-name {q} --region {r} 2>&1)\"; then\n  \
         echo {found}\n\
         else\n  \
         case \"$err\" in\n    \
         *'(AWS.SimpleQueueService.NonExistentQueue)'*) echo {missing}; exit 1;;\n    \
         *) echo 'queue-lookup-failed' >&2; echo \"$err\" >&2; exit 2;;\n  \
         esac\n\
         fi\n",
        q = sh_squote(&s.queue),
        r = sh_squote(&s.region),
        found = sh_squote(&format!("queue={} present=yes", s.queue)),
        missing = sh_squote(&format!("queue={} present=no", s.queue)),
    )
}

/// Not implemented yet (W04b later slice).
pub fn state_query_script(_resource: &Resource) -> String {
    NOT_YET.to_string()
}

/// Not implemented yet (W04b later slice).
pub fn apply_script(_resource: &Resource) -> String {
    NOT_YET.to_string()
}
