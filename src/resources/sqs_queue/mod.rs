//! W04: `sqs_queue` — one SQS queue as declared state. The aws CLI is shelled out to
//! (operator PULL, 3 Dec), not the SDK crate in the spec. `state: absent` deletes the
//! queue and its messages.

mod check;
#[cfg(test)]
mod gate_tests;
mod script;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod tests_apply;
#[cfg(all(test, unix))]
mod tests_check;
#[cfg(all(test, unix))]
mod tests_mutants;
#[cfg(all(test, unix))]
mod tests_state;
pub use check::check_script;
pub use script::{apply_script, state_query_script};

use crate::core::types::Resource;

/// A validated `sqs_queue` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqsQueue {
    pub queue: String,
    pub region: String,
    pub fifo: bool,
    pub visibility_timeout_s: u32,
    pub retention_s: u32,
    pub receive_wait_s: u32,
    pub dlq: Option<(String, u32)>,
    pub tags: std::collections::BTreeMap<String, String>,
    pub absent: bool,
}

const FIFO_SUFFIX: &str = ".fifo";

/// Queue name: 1-80 of `A-Za-z0-9_-`, plus a `.fifo` suffix that only a FIFO queue carries.
pub(crate) fn is_queue_name(n: &str, fifo: bool) -> bool {
    let base = n.strip_suffix(FIFO_SUFFIX).unwrap_or(n);
    let suffix_ok = n.ends_with(FIFO_SUFFIX) == fifo;
    (1..=80).contains(&n.len())
        && !base.is_empty()
        && suffix_ok
        && base
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Tag key 1-128 chars, value 0-256 chars, no control characters.
fn is_tag(k: &str, v: &str) -> bool {
    (1..=128).contains(&k.len())
        && k.len() == k.trim().len()
        && v.len() <= 256
        && !k.chars().chain(v.chars()).any(char::is_control)
}

/// Validate a declaration.
///
/// # Errors
///
/// Returns `Err` for a bad queue name or region, a timing value outside its AWS range,
/// a DLQ not paired with `sqs_max_receive` or of the other FIFO kind, `sqs_sse: false`,
/// an invalid tag, or a state other than present or absent.
pub fn spec_of(resource: &Resource) -> Result<SqsQueue, String> {
    let s = &resource.sqs;
    let queue = s
        .queue
        .as_deref()
        .filter(|q| !q.is_empty())
        .ok_or("sqs_queue requires `sqs_queue`")?;
    let fifo = s.fifo.unwrap_or(false);
    if !is_queue_name(queue, fifo) {
        return Err(format!(
            "sqs_queue: `{queue}` is not a valid queue name (fifo: {fifo})"
        ));
    }
    let region = s
        .region
        .as_deref()
        .filter(|r| !r.is_empty())
        .ok_or("sqs_queue requires `sqs_region`")?;
    if !crate::resources::s3_bucket::is_region(region) {
        return Err(format!("sqs_queue: `{region}` is not a valid region"));
    }
    let visibility_timeout_s = s.visibility_timeout_s.unwrap_or(30);
    let retention_s = s.retention_s.unwrap_or(345_600);
    let receive_wait_s = s.receive_wait_s.unwrap_or(0);
    if visibility_timeout_s > 43_200 {
        return Err("sqs_queue: `sqs_visibility_timeout_s` must be 0..=43200".into());
    }
    if !(60..=1_209_600).contains(&retention_s) {
        return Err("sqs_queue: `sqs_retention_s` must be 60..=1209600".into());
    }
    if receive_wait_s > 20 {
        return Err("sqs_queue: `sqs_receive_wait_s` must be 0..=20".into());
    }
    if s.sse == Some(false) {
        return Err(
            "sqs_queue: `sqs_sse: false` is refused; encryption is always SQS-managed".into(),
        );
    }
    let dlq = dlq_of(s, queue, fifo)?;
    validate_tags(&s.tags)?;
    match resource.state.as_deref() {
        None | Some("present" | "absent") => {}
        Some(other) => {
            return Err(format!(
                "sqs_queue: state `{other}` is not present or absent"
            ))
        }
    }
    Ok(SqsQueue {
        queue: queue.to_string(),
        region: region.to_string(),
        fifo,
        visibility_timeout_s,
        retention_s,
        receive_wait_s,
        dlq,
        tags: s.tags.clone(),
        absent: resource.state.as_deref() == Some("absent"),
    })
}

/// The dead-letter pair: both `sqs_dlq` and `sqs_max_receive`, or neither.
fn dlq_of(
    s: &crate::core::types::SqsSpec,
    queue: &str,
    fifo: bool,
) -> Result<Option<(String, u32)>, String> {
    match (s.dlq.as_deref(), s.max_receive) {
        (None, None) => Ok(None),
        (Some(d), Some(n)) if is_queue_name(d, fifo) && d != queue && (1..=1_000).contains(&n) => {
            Ok(Some((d.to_string(), n)))
        }
        (Some(_), Some(_)) => Err("sqs_queue: `sqs_dlq` must be another queue of the same FIFO kind; `sqs_max_receive` 1..=1000".into()),
        _ => Err("sqs_queue: `sqs_dlq` and `sqs_max_receive` must be set together".into()),
    }
}

/// Refuse a tag that cannot round-trip. Length and control-character rules come first;
/// then the key alphabet (the read-back query quotes each key), then the value `None`,
/// which `--output text` prints for an absent tag and so cannot be read back exactly.
fn validate_tags(tags: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
    if let Some((k, _)) = tags.iter().find(|(k, v)| !is_tag(k, v)) {
        return Err(format!("sqs_queue: tag `{k}` is not a valid key or value"));
    }
    if let Some(k) = tags.keys().find(|k| {
        !k.chars()
            .all(|c| c.is_ascii_alphanumeric() || " _.:/=+-@".contains(c))
    }) {
        return Err(format!(
            "sqs_queue: tag key `{k}` is outside the AWS tag-key alphabet"
        ));
    }
    if let Some((k, _)) = tags.iter().find(|(_, v)| v.as_str() == "None") {
        return Err(format!(
            "sqs_queue: tag `{k}` value `None` is refused (read-back ambiguity)"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod is_queue_name_tests {
    use super::is_queue_name;

    #[test]
    fn length_limit_accepts_80_characters_and_rejects_81() {
        assert!(is_queue_name(&"a".repeat(80), false));
        assert!(!is_queue_name(&"a".repeat(81), false));
    }

    #[test]
    fn fifo_suffix_must_match_the_fifo_flag() {
        assert!(is_queue_name("orders.fifo", true));
        assert!(!is_queue_name("orders.fifo", false));
        assert!(!is_queue_name("orders", true));
        assert!(is_queue_name("orders", false));
    }

    #[test]
    fn bare_fifo_suffix_is_not_a_queue_name() {
        assert!(!is_queue_name(".fifo", true));
        assert!(!is_queue_name(".fifo", false));
    }

    #[test]
    fn base_accepts_hyphen_and_underscore_and_refuses_dot_and_space() {
        assert!(is_queue_name("a-b_c9", false));
        assert!(!is_queue_name("a.b", false));
        assert!(!is_queue_name("a b", false));
    }
}
