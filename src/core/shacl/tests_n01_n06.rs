//! Unit tests for W12a neutral SHACL shapes N01–N06 (FJ-SERVERLESS-001 §3.3).

use super::shapes_n01_n06::{
    neutral_shapes_n01_n06, N01_IRI, N02_IRI, N03_IRI, N04_IRI, N05_IRI, N06_IRI,
};
use super::{validate, Graph, Term, FJ_NS, RDF_TYPE, XSD_BOOLEAN, XSD_INTEGER, XSD_STRING};

fn term(raw: &str) -> Term {
    if let Some(cls) = raw.strip_prefix('@') {
        Term::Iri(format!("{FJ_NS}{cls}"))
    } else if let Some(iri) = raw.strip_prefix(':') {
        Term::Iri(iri.into())
    } else if raw == "true" || raw == "false" {
        Term::lit(raw, XSD_BOOLEAN)
    } else if raw.parse::<i64>().is_ok() {
        Term::lit(raw, XSD_INTEGER)
    } else {
        Term::lit(raw, XSD_STRING)
    }
}

fn graph(spec: &str) -> Graph {
    let mut g = Graph::default();
    for line in spec.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut it = line.split_whitespace();
        let (s, p, o) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
        let pred = if p == "a" {
            RDF_TYPE.into()
        } else {
            format!("{FJ_NS}{p}")
        };
        g.add(s, &pred, term(o));
    }
    g
}

fn assert_only(spec: &str, iri: &str, id: &str) {
    let vs = validate(&graph(spec), &neutral_shapes_n01_n06());
    assert!(!vs.is_empty(), "expected {id} violation, got none");
    assert!(
        vs.iter().all(|v| v.shape == iri),
        "expected {iri}, got {vs:?}"
    );
    assert!(
        vs.iter().all(|v| v.message.contains(id)),
        "missing {id}: {vs:?}"
    );
}

#[test]
fn valid_graph_satisfies_all_n01_n06() {
    let g = graph(
        "u:ep1 a @Endpoint
         u:ep1 public true
         u:ep1 verify github_hmac_sha256
         u:ep1 verifySecret whsec_live
         u:ep2 a @Endpoint
         u:ep2 public false
         u:dlq a @Queue
         u:dlq isDeadLetter true
         u:q a @Queue
         u:q deadLetter :u:dlq
         u:q maxDeliveries 5
         u:q minAckSeconds 60
         u:q ackTimeoutSeconds 120
         u:gr a @Grant
         u:gr verb send
         u:gr target u:q
         u:log a @LogSink
         u:log retentionDays 30
         u:id a @ServiceIdentity
         u:fn a @Function
         u:fn tracing true
         u:fn logSink :u:log
         u:fn identity :u:id",
    );
    let vs = validate(&g, &neutral_shapes_n01_n06());
    assert!(vs.is_empty(), "expected no violations, got {vs:?}");
}

#[test]
fn bad_n01_public_endpoint_without_verification() {
    assert_only("u:ep a @Endpoint\nu:ep public true", N01_IRI, "N01");
}

#[test]
fn bad_n02_queue_without_dead_letter() {
    assert_only("u:q a @Queue\nu:q maxDeliveries 5", N02_IRI, "N02");
}

#[test]
fn bad_n03_grant_with_wildcard_target_and_bad_verb() {
    let spec = "u:gr a @Grant\nu:gr verb admin_all\nu:gr target arn:aws:sqs:*:*:*";
    assert_only(spec, N03_IRI, "N03");
}

#[test]
fn bad_n04_function_without_tracing_or_log_sink() {
    assert_only("u:fn a @Function\nu:fn tracing false", N04_IRI, "N04");
}

#[test]
fn bad_n05_queue_ack_shorter_than_min_ack() {
    let spec =
        "u:q a @Queue\nu:q isDeadLetter true\nu:q minAckSeconds 180\nu:q ackTimeoutSeconds 60";
    assert_only(spec, N05_IRI, "N05");
}

#[test]
fn bad_n06_log_sink_retention_exceeds_365_days() {
    assert_only("u:log a @LogSink\nu:log retentionDays 400", N06_IRI, "N06");
}
