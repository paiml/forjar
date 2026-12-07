//! Neutral SHACL shapes N01 through N06 (FJ-SERVERLESS-001 §3.3, W12a).

use super::{Constraint as C, Path, Shape, Term, FJ_NS, XSD_BOOLEAN, XSD_STRING};

pub const N01_IRI: &str = "https://paiml.com/ns/forjar#N01_PublicEndpointVerified";
pub const N02_IRI: &str = "https://paiml.com/ns/forjar#N02_QueueHasDeadLetter";
pub const N03_IRI: &str = "https://paiml.com/ns/forjar#N03_GrantIsSpecific";
pub const N04_IRI: &str = "https://paiml.com/ns/forjar#N04_FunctionTraced";
pub const N05_IRI: &str = "https://paiml.com/ns/forjar#N05_AckCoversHandler";
pub const N06_IRI: &str = "https://paiml.com/ns/forjar#N06_LogRetention";

const GRANT_VERBS: &str = "read write send receive start invoke pull push scale \
    set_release merge delete change_visibility";

fn fj(local: &str) -> String {
    format!("{FJ_NS}{local}")
}

fn prop(local: &str, cs: Vec<C>) -> C {
    C::Property(Path::Pred(fj(local)), cs)
}

fn has_bool(v: &str) -> C {
    C::HasValue(Term::lit(v, XSD_BOOLEAN))
}

fn has_str(v: &str) -> C {
    C::HasValue(Term::lit(v, XSD_STRING))
}

fn cls_prop(p: &str, cls: &str) -> C {
    prop(p, vec![C::MinCount(1), C::Class(fj(cls))])
}

fn or(a: Vec<C>, b: Vec<C>) -> Vec<C> {
    vec![C::Or(vec![a, b])]
}

fn shape(iri: &str, cls: &str, msg: &str, cs: Vec<C>) -> Shape {
    Shape {
        iri: iri.into(),
        target_class: fj(cls),
        message: msg.into(),
        constraints: cs,
    }
}

/// N01: Public endpoints must declare HMAC-SHA256 verification and a secret.
pub fn shape_n01() -> Shape {
    let priv_ok = vec![prop("public", vec![has_bool("false")])];
    let hmac = vec![has_str("github_hmac_sha256"), C::MinCount(1)];
    let pub_ok = vec![
        prop("verify", hmac),
        prop("verifySecret", vec![C::MinCount(1)]),
    ];
    let msg = "N01: public Endpoint requires fj:verify github_hmac_sha256 and fj:verifySecret";
    shape(N01_IRI, "Endpoint", msg, or(priv_ok, pub_ok))
}

/// N02: Non-DLQ queues must reference a dead-letter Queue with maxDeliveries in 2..=10.
pub fn shape_n02() -> Shape {
    let is_dlq = vec![prop("isDeadLetter", vec![has_bool("true")])];
    let tries = prop(
        "maxDeliveries",
        vec![C::MinInclusive(2), C::MaxInclusive(10)],
    );
    let pub_q = vec![cls_prop("deadLetter", "Queue"), tries];
    let msg = "N02: non-DLQ Queue requires fj:deadLetter (fj:Queue) and fj:maxDeliveries 2..=10";
    shape(N02_IRI, "Queue", msg, or(is_dlq, pub_q))
}

/// N03: Grants must use an allowed verb and a single non-wildcard target.
pub fn shape_n03() -> Shape {
    let verbs = GRANT_VERBS
        .split_whitespace()
        .map(|v| Term::lit(v, XSD_STRING))
        .collect();
    let verb = prop("verb", vec![C::MinCount(1), C::In(verbs)]);
    let tgt = prop(
        "target",
        vec![C::MinCount(1), C::MaxCount(1), C::Pattern("^[^*]+$".into())],
    );
    let msg = "N03: Grant requires an allowed fj:verb and a single non-wildcard fj:target";
    shape(N03_IRI, "Grant", msg, vec![verb, tgt])
}

/// N04: Functions must enable tracing and reference a LogSink and ServiceIdentity.
pub fn shape_n04() -> Shape {
    let tr = prop("tracing", vec![has_bool("true"), C::MinCount(1)]);
    let cs = vec![
        tr,
        cls_prop("logSink", "LogSink"),
        cls_prop("identity", "ServiceIdentity"),
    ];
    let msg = "N04: Function requires fj:tracing true, fj:logSink, and fj:identity";
    shape(N04_IRI, "Function", msg, cs)
}

/// N05: Queue minimum ack timeout must be <= configured ackTimeoutSeconds.
pub fn shape_n05() -> Shape {
    let lte = vec![C::LessThanOrEquals(fj("ackTimeoutSeconds"))];
    let msg = "N05: Queue fj:minAckSeconds must be <= fj:ackTimeoutSeconds";
    shape(N05_IRI, "Queue", msg, vec![prop("minAckSeconds", lte)])
}

/// N06: LogSinks must specify retentionDays in 1..=365.
pub fn shape_n06() -> Shape {
    let range = vec![C::MinCount(1), C::MinInclusive(1), C::MaxInclusive(365)];
    let msg = "N06: LogSink requires fj:retentionDays in 1..=365";
    shape(N06_IRI, "LogSink", msg, vec![prop("retentionDays", range)])
}

/// Return all 6 neutral SHACL shapes for W12a (N01 through N06).
pub fn neutral_shapes_n01_n06() -> Vec<Shape> {
    vec![
        shape_n01(),
        shape_n02(),
        shape_n03(),
        shape_n04(),
        shape_n05(),
        shape_n06(),
    ]
}
