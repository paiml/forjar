//! Parse-time validation of an `sqs_queue` declaration.
//!
//! A queue name or region holding a closed template (`{{ .. }}`) is unknown until resolve
//! time, so a valid stand-in takes its place and every literal field is still checked.

use super::*;

fn templated(v: &Option<String>) -> bool {
    v.as_deref()
        .and_then(|v| v.split_once("{{"))
        .is_some_and(|(_, rest)| rest.contains("}}"))
}

pub(super) fn validate_sqs_queue(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    let mut r = resource.clone();
    if templated(&r.sqs.queue) {
        r.sqs.queue = Some("x-queue".into());
    }
    if templated(&r.sqs.region) {
        r.sqs.region = Some("us-east-1".into());
    }
    if let Err(e) = crate::resources::sqs_queue::spec_of(&r) {
        errors.push(ValidationError {
            message: format!("resource '{id}' (sqs_queue): {e}"),
        });
    }
}
