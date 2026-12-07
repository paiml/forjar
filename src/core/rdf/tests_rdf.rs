//! W10 RDF emitter tests: golden N-Triples, determinism, escaping, and W11 SHACL bridge.
use super::*;
use crate::core::error::ErrorClass;
use crate::core::shacl::{validate, Constraint as C, Path, Shape};
use crate::core::types::{PlannedChange, ResourceType};

fn mk(id: &str, y: &str) -> NeutralResource {
    NeutralResource {
        id: id.into(),
        spec: serde_yaml_ng::from_str(y).expect(id),
    }
}
fn fixture() -> Vec<NeutralResource> {
    vec![
        mk("rx", "type: function\nfn_timeout_s: 5\nfn_identity: rx-id\nfn_log_sink: rx-logs\nfn_tracing: true\nfn_endpoint: {public: true, verify: github_hmac_sha256}"),
        mk("q", "type: queue\nqueue_ack_timeout_s: 180\nqueue_consumer_timeout_s: 30"),
        mk("rx-id", "type: service_identity\nidentity_grants: [{to: rx-logs, verbs: [write]}]"),
    ]
}
fn has(nt: &str, s: &str, p: &str, o: &str) {
    let w = format!("<urn:forjar:s:{s}> <{p}> {o} .");
    assert!(nt.lines().any(|l| l == w), "missing: {w}");
}
fn emit_r(k: &str, body: Value) -> SealedRdf {
    let rr = RenderedResource {
        kind: k.into(),
        id: "rx".into(),
        body,
    };
    emit_rendered("s", "aws", "rx", &[rr]).expect("rendered")
}
#[test]
fn golden_author_plan_and_rendered() {
    let a = emit_author("s", &fixture()).expect("author");
    let (an, int) = (&a.ntriples, |n: u32| format!("\"{n}\"^^<{XSD_INT}>"));
    let (ft, vp) = (format!("<{FJ_NS}Function>"), fj("verify"));
    has(an, "rx", RDF_TYPE, &ft);
    has(an, "q", &fj("minAckSeconds"), &int(180));
    has(an, "rx/endpoint", &vp, "\"github_hmac_sha256\"");
    let rt = Graph::parse_ntriples(an).expect("parse");
    assert_eq!(format_ntriples(&rt).expect("reformat"), *an);
    let ch = PlannedChange {
        resource_id: "rx".into(),
        machine: "localhost".into(),
        resource_type: ResourceType::Function,
        action: PlanAction::Create,
        description: "new".into(),
    };
    let plan = ExecutionPlan {
        name: "s".into(),
        changes: vec![ch],
        execution_order: vec!["rx".into()],
        to_create: 1,
        to_update: 0,
        to_destroy: 0,
        unchanged: 0,
        unprobed: vec![],
    };
    let p = emit_plan(&plan).expect("plan");
    let (pn, act) = (&p.ntriples, fj("action"));
    has(pn, "plan", &fj("toCreate"), &int(1));
    has(pn, "plan/change/localhost/rx", &act, "\"create\"");
    let b = serde_json::json!({"layers": ["l1", "l2"], "tracing": {"mode": "Active"}});
    let r = emit_r("lambda_function", b);
    let (rn, aws) = (&r.ntriples, "https://paiml.com/ns/aws#");
    has(rn, "rendered:aws:rx", &fj("renders"), "<urn:forjar:s:rx>");
    has(rn, "rendered:aws:rx", &format!("{aws}layers"), "\"l1\"");
    let mp = format!("{aws}mode");
    has(rn, "rendered:aws:rx/tracing", &mp, "\"Active\"");
}
#[test]
fn determinism_escaping_and_shacl_bridge() {
    let mut rev = fixture();
    rev.reverse();
    let a1 = emit_author("s", &fixture()).expect("a1");
    let a2 = emit_author("s", &rev).expect("a2");
    assert_eq!((&a1.ntriples, &a1.blake3), (&a2.ntriples, &a2.blake3));
    assert_eq!(a1.blake3.len(), 64);
    let r1 = emit_r("iam", serde_json::json!({"b": 2, "a": 1}));
    let r2 = emit_r("iam", serde_json::json!({"a": 1, "b": 2}));
    assert_eq!((&r1.ntriples, &r1.blake3), (&r2.ntriples, &r2.blake3));
    assert_ne!(a1.blake3, r1.blake3);
    let esc = escape_literal("a\"b\\c\nd\re\tf\x00\x1b");
    assert_eq!(esc, "a\\\"b\\\\c\\nd\\re\\tf\\u0000\\u001B");
    let mut g = Graph::default();
    g.add("urn:forjar:s:1", &fj("d"), lit("l1\n\"q\"\\e", XSD_STRING));
    let nt = format_ntriples(&g).expect("esc");
    assert!(nt.contains("\"l1\\n\\\"q\\\"\\\\e\" ."));
    for bad in ["", "urn:a b", "urn:a<x>", "urn:a\"x", "urn:a\\x"] {
        let e = validate_iri(bad).expect_err(bad);
        assert_eq!((e.class(), e.exit_code()), (ErrorClass::Validation, 3));
    }
    let err = emit_author("s", &[mk("bad id", "type: log_sink")]).expect_err("bad");
    assert_eq!(err.class(), ErrorClass::Validation);
    let n05_bad = mk(
        "q-bad",
        "type: queue\nqueue_ack_timeout_s: 60\nqueue_consumer_timeout_s: 30",
    );
    let n05_err = emit_author("s", &[n05_bad]).expect_err("N05 ack < 6x consumer");
    assert_eq!(n05_err.class(), ErrorClass::Validation);
    assert!(n05_err.to_string().contains("N05"));
    let pr = |p: &str, c: C| C::Property(Path::Pred(fj(p)), vec![c]);
    let sh = |t: &str, cs| Shape {
        iri: String::new(),
        target_class: fj(t),
        message: String::new(),
        constraints: cs,
    };
    let (v_in, pat) = (
        C::In(vec![lit("write", XSD_STRING)]),
        C::Pattern("^[^*]+$".into()),
    );
    let n03 = sh("Grant", vec![pr("verb", v_in), pr("target", pat)]);
    let (hv, mc) = (C::HasValue(lit(true, XSD_BOOL)), C::MinCount(1));
    let n04 = sh("Function", vec![pr("tracing", hv), pr("logSink", mc)]);
    assert!(validate(&a1.graph, &[n03.clone(), n04]).is_empty());
    let y = "type: service_identity\nidentity_grants: [{to: '*', verbs: [write]}]";
    let bad = emit_author("s", &[mk("id", y)]).expect("bad");
    assert!(validate(&bad.graph, &[n03])
        .iter()
        .any(|v| v.component == "sh:pattern"));
}
