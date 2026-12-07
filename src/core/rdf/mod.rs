//! FJ-SERVERLESS-001 W10: deterministic RDF / N-Triples emitter for the
//! author (neutral), plan (`ExecutionPlan`), and rendered (provider) layers.

pub mod ntriples;
pub use ntriples::*;

use crate::core::error::ForjarError;
use crate::core::neutral::{NeutralResource, NeutralSpec, RenderedResource};
use crate::core::shacl::{Graph, Term, RDF_TYPE, XSD_STRING};
use crate::core::types::{ExecutionPlan, PlanAction};
use serde_json::Value;

pub const FJ_NS: &str = "https://paiml.com/ns/forjar#";
pub const XSD_BOOL: &str = "http://www.w3.org/2001/XMLSchema#boolean";
pub const XSD_INT: &str = "http://www.w3.org/2001/XMLSchema#integer";
pub const XSD_DOUBLE: &str = "http://www.w3.org/2001/XMLSchema#double";

fn fj(local: &str) -> String {
    format!("{FJ_NS}{local}")
}
fn lit(v: impl ToString, dt: &str) -> Term {
    let value = v.to_string();
    Term::Lit {
        value,
        datatype: dt.into(),
    }
}
fn camel(key: &str, pfx: &str) -> String {
    let s = if key == "identity_for" {
        key
    } else {
        key.strip_prefix(pfx).unwrap_or(key)
    };
    let s = s
        .strip_suffix("_s")
        .map_or_else(|| s.into(), |b| format!("{b}_seconds"));
    let (mut out, mut up) = (String::new(), false);
    for c in s.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}
fn emit_grants(g: &mut Graph, s: &str, arr: &[Value]) {
    for (i, item) in arr.iter().enumerate() {
        let gi = format!("{s}/grant/{i}");
        g.add(s, &fj("grant"), Term::Iri(gi.clone()));
        g.add(&gi, RDF_TYPE, Term::Iri(fj("Grant")));
        if let Some(to) = item.get("to").and_then(Value::as_str) {
            g.add(&gi, &fj("target"), lit(to, XSD_STRING));
        }
        if let Some(vs) = item.get("verbs").and_then(Value::as_array) {
            vs.iter()
                .filter_map(Value::as_str)
                .for_each(|vb| g.add(&gi, &fj("verb"), lit(vb, XSD_STRING)));
        }
    }
}
fn emit_field(g: &mut Graph, ctx: (&str, &str, &str), (k, v): (&str, &Value)) {
    let (cfg, s, pfx) = ctx;
    if k == "type" || v.is_null() {
        return;
    }
    if k == "identity_grants" {
        if let Some(arr) = v.as_array() {
            emit_grants(g, s, arr);
        }
        return;
    }
    if k == "fn_endpoint" {
        let ep = format!("{s}/endpoint");
        g.add(s, &fj("endpoint"), Term::Iri(ep.clone()));
        g.add(&ep, RDF_TYPE, Term::Iri(fj("Endpoint")));
        for (ek, ev) in v.as_object().into_iter().flatten() {
            emit_json(g, &ep, FJ_NS, &camel(ek, ""), ev);
        }
        return;
    }
    let n = camel(k, pfx);
    let is_ref = matches!(n.as_str(), "identity" | "logSink" | "deadLetter");
    match (is_ref, v.as_str()) {
        (true, Some(id)) => g.add(s, &fj(&n), Term::Iri(format!("urn:forjar:{cfg}:{id}"))),
        _ => emit_json(g, s, FJ_NS, &n, v),
    }
}
/// Emit the author-layer RDF graph for neutral resources.
pub fn emit_author(cfg: &str, resources: &[NeutralResource]) -> Result<SealedRdf, ForjarError> {
    let mut g = Graph::default();
    for r in resources {
        let s = format!("urn:forjar:{cfg}:{}", r.id);
        let (cls, pfx) = match &r.spec {
            NeutralSpec::Function(_) => ("Function", "fn_"),
            NeutralSpec::Queue(_) => ("Queue", "queue_"),
            NeutralSpec::Workflow(_) => ("Workflow", "wf_"),
            NeutralSpec::ServiceIdentity(_) => ("ServiceIdentity", "identity_"),
            NeutralSpec::LogSink(_) => ("LogSink", "log_"),
        };
        g.add(&s, RDF_TYPE, Term::Iri(fj(cls)));
        let val =
            serde_json::to_value(&r.spec).map_err(|e| ForjarError::validation(e.to_string()))?;
        for (k, v) in val.as_object().into_iter().flatten() {
            emit_field(&mut g, (cfg, &s, pfx), (k, v));
        }
        // FJ-SERVERLESS-001 §5 (shape N05): queue ack/visibility timeout must be >= 6 * consumer timeout.
        if let NeutralSpec::Queue(q) = &r.spec {
            if let Some(t) = q.queue_consumer_timeout_s {
                let min_ack = u64::from(t).saturating_mul(6);
                if let Some(ack) = q.queue_ack_timeout_s {
                    if u64::from(ack) < min_ack {
                        return Err(ForjarError::validation(format!(
                            "N05: queue '{}' ack_timeout_s ({ack}) < 6 * consumer_timeout_s ({min_ack})",
                            r.id
                        )));
                    }
                }
                g.add(&s, &fj("minAckSeconds"), lit(min_ack, XSD_INT));
            }
        }
    }
    seal_graph(g)
}
/// Emit the plan-layer RDF graph for an [`ExecutionPlan`].
pub fn emit_plan(plan: &ExecutionPlan) -> Result<SealedRdf, ForjarError> {
    let mut g = Graph::default();
    let root = format!("urn:forjar:{}:plan", plan.name);
    g.add(&root, RDF_TYPE, Term::Iri(fj("Plan")));
    g.add(&root, &fj("name"), lit(&plan.name, XSD_STRING));
    g.add(&root, &fj("toCreate"), lit(plan.to_create, XSD_INT));
    g.add(&root, &fj("toUpdate"), lit(plan.to_update, XSD_INT));
    g.add(&root, &fj("toDestroy"), lit(plan.to_destroy, XSD_INT));
    g.add(&root, &fj("unchanged"), lit(plan.unchanged, XSD_INT));
    for c in &plan.changes {
        let ch = format!("{root}/change/{}/{}", c.machine, c.resource_id);
        let act = match c.action {
            PlanAction::Create => "create",
            PlanAction::Update => "update",
            PlanAction::Destroy => "destroy",
            PlanAction::NoOp => "no_op",
        };
        g.add(&root, &fj("change"), Term::Iri(ch.clone()));
        g.add(&ch, RDF_TYPE, Term::Iri(fj("PlannedChange")));
        let res = format!("urn:forjar:{}:{}", plan.name, c.resource_id);
        g.add(&ch, &fj("resource"), Term::Iri(res));
        g.add(&ch, &fj("machine"), lit(&c.machine, XSD_STRING));
        g.add(&ch, &fj("resourceType"), lit(&c.resource_type, XSD_STRING));
        g.add(&ch, &fj("action"), lit(act, XSD_STRING));
        g.add(&ch, &fj("description"), lit(&c.description, XSD_STRING));
    }
    seal_graph(g)
}
fn emit_json(g: &mut Graph, node: &str, ns: &str, key: &str, val: &Value) {
    let pred = format!("{ns}{key}");
    match val {
        Value::Null => {}
        Value::Bool(b) => g.add(node, &pred, lit(*b, XSD_BOOL)),
        Value::Number(n) if n.is_i64() || n.is_u64() => g.add(node, &pred, lit(n, XSD_INT)),
        Value::Number(n) => g.add(node, &pred, lit(n, XSD_DOUBLE)),
        Value::String(s) => g.add(node, &pred, lit(s, XSD_STRING)),
        Value::Object(m) => {
            let child = format!("{node}/{key}");
            g.add(node, &pred, Term::Iri(child.clone()));
            for (k, v) in m {
                emit_json(g, &child, ns, k, v);
            }
        }
        Value::Array(items) => items.iter().enumerate().for_each(|(i, it)| {
            let k = if it.is_object() {
                format!("{key}/{i}")
            } else {
                key.into()
            };
            emit_json(g, node, ns, &k, it);
        }),
    }
}
/// Emit the rendered-layer RDF graph for provider resources expanded from `neutral_id`.
pub fn emit_rendered(
    cfg: &str,
    provider: &str,
    neutral_id: &str,
    rendered: &[RenderedResource],
) -> Result<SealedRdf, ForjarError> {
    let mut g = Graph::default();
    let ns = format!("https://paiml.com/ns/{provider}#");
    let neutral = format!("urn:forjar:{cfg}:{neutral_id}");
    for r in rendered {
        let node = format!("urn:forjar:{cfg}:rendered:{provider}:{}", r.id);
        g.add(&node, RDF_TYPE, Term::Iri(format!("{ns}{}", r.kind)));
        g.add(&node, &fj("renders"), Term::Iri(neutral.clone()));
        g.add(&node, &fj("provider"), lit(provider, XSD_STRING));
        for (k, v) in r.body.as_object().into_iter().flatten() {
            emit_json(&mut g, &node, &ns, k, v);
        }
    }
    seal_graph(g)
}
#[cfg(test)]
#[path = "tests_rdf.rs"]
mod tests_rdf;
