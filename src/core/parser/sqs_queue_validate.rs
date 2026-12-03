//! Parse-time validation of an `sqs_queue` declaration.
//!
//! A queue name or DLQ holding a closed template (`{{ .. }}`) is unknown until resolve time.
//! Each closed span is replaced by a short stand-in and the literal text around it is kept,
//! so every literal part is still checked. A region holding a template is replaced whole.

use super::*;

fn templated(v: &Option<String>) -> bool {
    v.as_deref()
        .and_then(|v| v.split_once("{{"))
        .is_some_and(|(_, rest)| rest.contains("}}"))
}

/// Replace each closed `{{ .. }}` span by `standin`. An unclosed `{{` is not a template and
/// stays as written. A FIFO value that ends in a span gets the `.fifo` suffix.
fn stand_in(v: &str, standin: &str, fifo: bool) -> String {
    let mut out = String::new();
    let mut rest = v;
    let mut replaced = false;
    while let Some(open) = rest.find("{{") {
        let Some(close) = rest[open..].find("}}") else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(standin);
        rest = &rest[open + close + 2..];
        replaced = true;
    }
    out.push_str(rest);
    if fifo && replaced && v.ends_with("}}") {
        out.push_str(".fifo");
    }
    out
}

pub(super) fn validate_sqs_queue(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    let mut r = resource.clone();
    let fifo = r.sqs.fifo.unwrap_or(false);
    r.sqs.queue = r.sqs.queue.as_deref().map(|q| stand_in(q, "x", fifo));
    r.sqs.dlq = r.sqs.dlq.as_deref().map(|d| stand_in(d, "y", fifo));
    if templated(&r.sqs.region) {
        r.sqs.region = Some("us-east-1".into());
    }
    if let Err(e) = crate::resources::sqs_queue::spec_of(&r) {
        errors.push(ValidationError {
            message: format!("resource '{id}' (sqs_queue): {e}"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{Resource, ResourceType, SqsSpec};

    fn declared(queue: &str) -> Resource {
        Resource {
            resource_type: ResourceType::SqsQueue,
            sqs: SqsSpec {
                queue: Some(queue.into()),
                region: Some("us-east-1".into()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn refusals(r: &Resource) -> usize {
        let mut errors = Vec::new();
        validate_sqs_queue("r", r, &mut errors);
        errors.len()
    }

    #[test]
    fn templated_fifo_name_keeps_its_suffix() {
        let mut r = declared("{{ params.prefix }}-agents.fifo");
        r.sqs.fifo = Some(true);
        assert_eq!(refusals(&r), 0);
    }

    #[test]
    fn templated_dlq_is_accepted() {
        let mut r = declared("gh-agents");
        r.sqs.dlq = Some("{{ params.dlq }}".into());
        r.sqs.max_receive = Some(5);
        assert_eq!(refusals(&r), 0);
    }

    #[test]
    fn literal_text_around_template_is_checked() {
        assert!(refusals(&declared("bad name{{ params.x }}")) > 0);
    }

    #[test]
    fn templated_fifo_name_needs_suffix() {
        let mut r = declared("{{ params.prefix }}-agents");
        r.sqs.fifo = Some(true);
        assert!(refusals(&r) > 0);
    }

    #[test]
    fn two_templates_are_two_queues() {
        let mut r = declared("{{ params.a }}");
        r.sqs.dlq = Some("{{ params.b }}".into());
        r.sqs.max_receive = Some(5);
        assert_eq!(refusals(&r), 0);
    }
}
