//! Unit tests for neutral SHACL shapes N07 through N12 (FJ-SERVERLESS-001 3.3).

use super::shapes_n07_n12::*;
use super::*;

fn ls(v: &str) -> Term {
    Term::Lit {
        value: v.into(),
        datatype: XSD_STRING.into(),
    }
}
fn lb(v: bool) -> Term {
    Term::Lit {
        value: v.to_string(),
        datatype: XSD_BOOL.into(),
    }
}
fn li(v: i64) -> Term {
    Term::Lit {
        value: v.to_string(),
        datatype: XSD_INT.into(),
    }
}
fn cls(name: &str) -> Term {
    Term::Iri(format!("{FJ_NS}{name}"))
}
fn iri(s: &str) -> Term {
    Term::Iri(s.into())
}

fn graph(rows: &[(&str, &str, Term)]) -> Graph {
    let mut g = Graph::default();
    for (s, p, o) in rows {
        let pred = if *p == "a" {
            RDF_TYPE.into()
        } else {
            format!("{FJ_NS}{p}")
        };
        g.add(s, &pred, o.clone());
    }
    g
}

fn check_bad(rows: &[(&str, &str, Term)], n: usize, id: &str, comps: &[&str]) -> Vec<Violation> {
    let vs = validate(&graph(rows), &neutral_shapes_n07_n12());
    assert_eq!(vs.len(), n, "expected {n} for {id}, got {vs:?}");
    assert!(vs.iter().all(|v| v.message.contains(id)), "{vs:?}");
    for c in comps {
        assert!(vs.iter().any(|v| v.component == *c), "no {c} in {vs:?}");
    }
    vs
}

#[test]
fn shape_catalog_has_six_shapes_with_iris() {
    let shapes = neutral_shapes_n07_n12();
    let iris: Vec<_> = shapes.iter().filter_map(shape_iri).collect();
    assert_eq!(
        iris,
        vec![N07_IRI, N08_IRI, N09_IRI, N10_IRI, N11_IRI, N12_IRI]
    );
}

#[test]
fn valid_graph_passes_all_n07_n12() {
    let d =
        "ghcr.io/paiml/r@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let g = graph(&[
        ("urn:fn:recv", "a", cls("Function")),
        ("urn:fn:recv", "releaseChannel", ls("live")),
        ("urn:fn:recv", "endpoint", iri("urn:ep:recv")),
        ("urn:fn:recv", "timeoutSeconds", li(5)),
        ("urn:fn:recv", "envelope", ls("trimmed")),
        ("urn:fn:work", "a", cls("Function")),
        ("urn:fn:work", "releaseChannel", ls("live")),
        ("urn:fn:work", "timeoutSeconds", li(60)),
        ("urn:wf:rt", "a", cls("Workflow")),
        ("urn:wf:rt", "releaseChannel", ls("live")),
        ("urn:wf:rt", "logSink", iri("urn:log:rt")),
        ("urn:wf:rt", "tracing", lb(true)),
        ("urn:step:dlq", "a", cls("TaskStep")),
        ("urn:step:dlq", "isTerminalDeadLetterSend", lb(true)),
        ("urn:step:snd", "a", cls("TaskStep")),
        ("urn:step:snd", "hasCatch", lb(true)),
        ("urn:step:snd", "hasRetry", lb(true)),
        ("urn:q:ag", "a", cls("Queue")),
        ("urn:q:ag", "encrypted", lb(true)),
        ("urn:q:ag", "longPollSeconds", li(20)),
        ("urn:img:r", "a", cls("ImageRef")),
        ("urn:img:r", "ref", ls(d)),
    ]);
    let vs = validate(&g, &neutral_shapes_n07_n12());
    assert!(vs.is_empty(), "expected 0 violations, got {vs:?}");
}

#[test]
fn bad_n07_missing_release_channel_fires() {
    let rows = [
        ("urn:fn:bad", "a", cls("Function")),
        ("urn:wf:bad", "a", cls("Workflow")),
        ("urn:wf:bad", "logSink", iri("urn:log:wf")),
        ("urn:wf:bad", "tracing", lb(true)),
    ];
    let vs = check_bad(&rows, 2, N07_IRI, &["sh:minCount"]);
    assert!(vs.iter().any(|v| v.focus == "urn:fn:bad"));
    assert!(vs.iter().any(|v| v.focus == "urn:wf:bad"));
}

#[test]
fn bad_n08_step_without_failure_handling_fires() {
    let rows = [
        ("urn:step:bad", "a", cls("TaskStep")),
        ("urn:step:bad", "hasRetry", lb(true)),
    ];
    let vs = check_bad(&rows, 1, N08_IRI, &["sh:or"]);
    assert_eq!(vs[0].focus, "urn:step:bad");
}

#[test]
fn bad_n09_unencrypted_zero_long_poll_queue_fires() {
    let rows = [
        ("urn:q:bad", "a", cls("Queue")),
        ("urn:q:bad", "encrypted", lb(false)),
        ("urn:q:bad", "longPollSeconds", li(0)),
    ];
    let vs = check_bad(&rows, 2, N09_IRI, &["sh:hasValue", "sh:minInclusive"]);
    assert!(vs.iter().all(|v| v.focus == "urn:q:bad"));
}

#[test]
fn bad_n10_unobservable_workflow_fires() {
    let rows = [
        ("urn:wf:bad", "a", cls("Workflow")),
        ("urn:wf:bad", "releaseChannel", ls("live")),
        ("urn:wf:bad", "tracing", lb(false)),
    ];
    let vs = check_bad(&rows, 2, N10_IRI, &["sh:minCount", "sh:hasValue"]);
    assert!(vs.iter().all(|v| v.focus == "urn:wf:bad"));
}

#[test]
fn bad_n11_slow_endpoint_function_fires() {
    let rows = [
        ("urn:fn:slow", "a", cls("Function")),
        ("urn:fn:slow", "releaseChannel", ls("live")),
        ("urn:fn:slow", "endpoint", iri("urn:ep:slow")),
        ("urn:fn:slow", "timeoutSeconds", li(30)),
        ("urn:fn:slow", "envelope", ls("trimmed")),
    ];
    let vs = check_bad(&rows, 1, N11_IRI, &["sh:or"]);
    assert_eq!(vs[0].focus, "urn:fn:slow");
}

#[test]
fn bad_n12_mutable_image_tag_fires() {
    let rows = [
        ("urn:img:bad", "a", cls("ImageRef")),
        ("urn:img:bad", "ref", ls("ghcr.io/paiml/runner:latest")),
    ];
    let vs = check_bad(&rows, 1, N12_IRI, &["sh:pattern"]);
    assert_eq!(vs[0].focus, "urn:img:bad");
}
