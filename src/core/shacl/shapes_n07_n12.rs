//! Neutral SHACL shapes N07 through N12 (FJ-SERVERLESS-001 3.3).

use super::{Constraint as C, Path, Shape, Term, XSD_STRING};

pub const FJ_NS: &str = "https://paiml.com/ns/forjar#";
pub const XSD_BOOL: &str = "http://www.w3.org/2001/XMLSchema#boolean";
pub const XSD_INT: &str = "http://www.w3.org/2001/XMLSchema#integer";

pub const N07_IRI: &str = "https://paiml.com/ns/forjar#N07_ReleaseChannel";
pub const N08_IRI: &str = "https://paiml.com/ns/forjar#N08_StepHandlesFailure";
pub const N09_IRI: &str = "https://paiml.com/ns/forjar#N09_QueueEncryptedLongPoll";
pub const N10_IRI: &str = "https://paiml.com/ns/forjar#N10_WorkflowObservable";
pub const N11_IRI: &str = "https://paiml.com/ns/forjar#N11_EndpointAnswersInTime";
pub const N12_IRI: &str = "https://paiml.com/ns/forjar#N12_ImageByDigest";

fn fj(local: &str) -> String {
    format!("{FJ_NS}{local}")
}

fn prop(local: &str, cs: Vec<C>) -> C {
    C::Property(Path::Pred(fj(local)), cs)
}

fn lit(v: &str, dt: &str) -> Term {
    Term::Lit {
        value: v.into(),
        datatype: dt.into(),
    }
}

fn is_true(local: &str) -> C {
    prop(
        local,
        vec![C::MinCount(1), C::HasValue(lit("true", XSD_BOOL))],
    )
}

fn shape(cls: &str, iri: &str, msg: &str, mut cs: Vec<C>) -> Shape {
    let mut constraints = vec![C::ShapeMeta {
        iri: iri.into(),
        message: msg.into(),
    }];
    constraints.append(&mut cs);
    Shape {
        iri: iri.into(),
        target_class: fj(cls),
        message: String::new(),
        constraints,
    }
}

/// Extract the shape IRI from a shape's `ShapeMeta` constraint, if present.
pub fn shape_iri(s: &Shape) -> Option<&str> {
    s.constraints.iter().find_map(|c| match c {
        C::ShapeMeta { iri, .. } => Some(iri.as_str()),
        _ => None,
    })
}

/// N07: every `fj:Function` and `fj:Workflow` declares `fj:releaseChannel`.
pub fn shape_n07() -> Shape {
    let cs = vec![
        C::AlsoTargetClass(fj("Workflow")),
        prop("releaseChannel", vec![C::MinCount(1)]),
    ];
    shape("Function", N07_IRI, "N07: requires releaseChannel", cs)
}

/// N08: every `fj:TaskStep` is a terminal DLQ send or has catch + retry.
pub fn shape_n08() -> Shape {
    let b1 = vec![is_true("isTerminalDeadLetterSend")];
    let b2 = vec![is_true("hasCatch"), is_true("hasRetry")];
    let cs = vec![C::Or(vec![b1, b2])];
    shape("TaskStep", N08_IRI, "N08: requires DLQ or catch+retry", cs)
}

/// N09: every `fj:Queue` is encrypted and uses long polling (`>= 1`).
pub fn shape_n09() -> Shape {
    let cs = vec![
        is_true("encrypted"),
        prop("longPollSeconds", vec![C::MinCount(1), C::MinInclusive(1)]),
    ];
    shape("Queue", N09_IRI, "N09: requires encrypted+longPoll>=1", cs)
}

/// N10: every `fj:Workflow` has a `fj:logSink` and `fj:tracing true`.
pub fn shape_n10() -> Shape {
    let cs = vec![prop("logSink", vec![C::MinCount(1)]), is_true("tracing")];
    shape("Workflow", N10_IRI, "N10: requires logSink+tracing", cs)
}

/// N11: any `fj:Function` with an endpoint has `timeoutSeconds <= 10` and `envelope "trimmed"`.
pub fn shape_n11() -> Shape {
    let b1 = vec![prop("endpoint", vec![C::MaxCount(0)])];
    let b2 = vec![
        prop("timeoutSeconds", vec![C::MinCount(1), C::MaxInclusive(10)]),
        prop(
            "envelope",
            vec![C::MinCount(1), C::HasValue(lit("trimmed", XSD_STRING))],
        ),
    ];
    let cs = vec![C::Or(vec![b1, b2])];
    shape("Function", N11_IRI, "N11: endpoint timeout<=10+trimmed", cs)
}

/// N12: every `fj:ImageRef` pins its `fj:ref` by `@sha256:<64 hex>`.
pub fn shape_n12() -> Shape {
    let cs = vec![prop(
        "ref",
        vec![C::MinCount(1), C::Pattern("@sha256:[0-9a-f]{64}$".into())],
    )];
    shape("ImageRef", N12_IRI, "N12: requires @sha256 digest pin", cs)
}

/// Return all six neutral SHACL shapes N07 through N12.
pub fn neutral_shapes_n07_n12() -> Vec<Shape> {
    vec![
        shape_n07(),
        shape_n08(),
        shape_n09(),
        shape_n10(),
        shape_n11(),
        shape_n12(),
    ]
}
