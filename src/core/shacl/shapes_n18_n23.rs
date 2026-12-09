//! FJ-SERVERLESS-001 M01: Merge queue SHACL shapes N18–N23 (§3.3) and §8.2 throughput model.

use super::{Constraint as C, Path, Shape, Term, FJ_NS, XSD_BOOLEAN, XSD_INTEGER, XSD_STRING};
use serde::{Deserialize, Serialize};

pub const N18_IRI: &str = "https://paiml.com/ns/forjar#N18_MqRequiredChecksDeclared";
pub const N19_IRI: &str = "https://paiml.com/ns/forjar#N19_MqBatchCapped";
pub const N20_IRI: &str = "https://paiml.com/ns/forjar#N20_MqMergeIdentityNotAuthor";
pub const N21_IRI: &str = "https://paiml.com/ns/forjar#N21_MqEventFedNoPolling";
pub const N22_IRI: &str = "https://paiml.com/ns/forjar#N22_MqHotfixActorsBounded";
pub const N23_IRI: &str = "https://paiml.com/ns/forjar#N23_MqEntryReceiptBound";

fn fj(local: &str) -> String {
    format!("{FJ_NS}{local}")
}

fn prop(local: &str, cs: Vec<C>) -> C {
    C::Property(Path::Pred(fj(local)), cs)
}

fn seq(parts: &[&str], cs: Vec<C>) -> C {
    C::Property(
        Path::Seq(parts.iter().map(|p| Path::Pred(fj(p))).collect()),
        cs,
    )
}

fn s_lit(v: &str) -> Term {
    Term::lit(v, XSD_STRING)
}

fn is_true(local: &str) -> C {
    prop(
        local,
        vec![
            C::MinCount(1),
            C::MaxCount(1),
            C::HasValue(Term::lit("true", XSD_BOOLEAN)),
        ],
    )
}

fn exact_str(local: &str, val: &str) -> C {
    prop(
        local,
        vec![C::MinCount(1), C::MaxCount(1), C::HasValue(s_lit(val))],
    )
}

fn mq_shape(iri: &str, msg: &str, mut cs: Vec<C>) -> Shape {
    let mut constraints = vec![C::ShapeMeta {
        iri: iri.into(),
        message: msg.into(),
    }];
    constraints.append(&mut cs);
    Shape {
        iri: iri.into(),
        target_class: fj("MergeQueue"),
        message: String::new(),
        constraints,
    }
}

/// N18: `fj:MergeQueue` declares >=1 non-whitespace `requiredCheck` and `checkTimeoutSeconds <= 7200`.
pub fn n18_mq_required_checks_declared() -> Shape {
    mq_shape(
        N18_IRI,
        "merge_queue must declare >=1 requiredCheck and checkTimeoutSeconds in 1..=7200",
        vec![
            prop(
                "requiredCheck",
                vec![C::MinCount(1), C::Pattern(r"^\S+$".into())],
            ),
            prop(
                "checkTimeoutSeconds",
                vec![
                    C::MinCount(1),
                    C::MaxCount(1),
                    C::Datatype(XSD_INTEGER.into()),
                    C::MinInclusive(1),
                    C::MaxInclusive(7200),
                ],
            ),
        ],
    )
}

/// N19: `fj:MergeQueue` caps `batchMax` (1..=16), `speculationDepth` (1..=4), and `bisect`.
pub fn n19_mq_batch_capped() -> Shape {
    mq_shape(
        N19_IRI,
        "merge_queue must bound batchMax (1..=16), speculationDepth (1..=4), and bisect",
        vec![
            prop(
                "batchMax",
                vec![
                    C::MinCount(1),
                    C::MaxCount(1),
                    C::Datatype(XSD_INTEGER.into()),
                    C::MinInclusive(1),
                    C::MaxInclusive(16),
                ],
            ),
            prop(
                "speculationDepth",
                vec![
                    C::MinCount(1),
                    C::MaxCount(1),
                    C::Datatype(XSD_INTEGER.into()),
                    C::MinInclusive(1),
                    C::MaxInclusive(4),
                ],
            ),
            prop(
                "bisect",
                vec![
                    C::MinCount(1),
                    C::MaxCount(1),
                    C::In(vec![s_lit("parallel_prefix"), s_lit("binary")]),
                ],
            ),
        ],
    )
}

/// N20: `fj:MergeQueue` merges via dedicated App identity (`identityFor = merge`) and fast-forward.
pub fn n20_mq_merge_identity_not_author() -> Shape {
    mq_shape(
        N20_IRI,
        "merge_queue must merge as app with merge identity and fast_forward_tested_commit",
        vec![
            exact_str("mergeAs", "app"),
            prop("identity", vec![C::MinCount(1), C::MaxCount(1)]),
            seq(
                &["identity", "identityFor"],
                vec![C::MinCount(1), C::MaxCount(1), C::HasValue(s_lit("merge"))],
            ),
            exact_str("method", "fast_forward_tested_commit"),
        ],
    )
}

/// N21: `fj:MergeQueue` is event-fed from an ordered `fj:Queue` with zero polling.
pub fn n21_mq_event_fed_no_polling() -> Shape {
    mq_shape(
        N21_IRI,
        "merge_queue must consume an ordered fj:Queue with no pollIntervalSeconds",
        vec![
            prop(
                "events",
                vec![C::MinCount(1), C::MaxCount(1), C::Class(fj("Queue"))],
            ),
            is_true("eventsQueueOrdered"),
            prop("pollIntervalSeconds", vec![C::MaxCount(0)]),
        ],
    )
}

/// N22: `fj:MergeQueue` bounds priorities (`hotfix`/`normal`) and `hotfixActors`.
pub fn n22_mq_hotfix_actors_bounded() -> Shape {
    mq_shape(
        N22_IRI,
        "merge_queue priorities and hotfixActors must be bounded to approved operators",
        vec![
            prop(
                "priorities",
                vec![
                    C::MinCount(1),
                    C::In(vec![s_lit("hotfix"), s_lit("normal")]),
                ],
            ),
            prop(
                "hotfixActors",
                vec![
                    C::MinCount(1),
                    C::In(vec![s_lit("arbiter-cop"), s_lit("noahgift")]),
                ],
            ),
        ],
    )
}

/// N23: `fj:MergeQueue` requires `prah-quorum` receipt bound to `head_sha` and `Pmat-Ticket` trailer.
pub fn n23_mq_entry_receipt_bound() -> Shape {
    mq_shape(
        N23_IRI,
        "merge_queue entry requires prah-quorum receipt bound to head_sha and Pmat-Ticket",
        vec![
            exact_str("entryReceipt", "prah-quorum"),
            exact_str("entryReceiptBoundTo", "head_sha"),
            exact_str("entryTrailer", "Pmat-Ticket"),
        ],
    )
}

/// All six merge-queue SHACL shapes N18–N23.
pub fn merge_queue_shapes_n18_n23() -> Vec<Shape> {
    vec![
        n18_mq_required_checks_declared(),
        n19_mq_batch_capped(),
        n20_mq_merge_identity_not_author(),
        n21_mq_event_fed_no_polling(),
        n22_mq_hotfix_actors_bounded(),
        n23_mq_entry_receipt_bound(),
    ]
}

/// Measured per-repo CI parameters (`T` minutes, `f` failure rate) for §8.2 throughput estimation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoCiMetrics {
    pub repo: String,
    pub check_wall_minutes: f64,
    pub pr_failure_rate: f64,
}

/// Compute §8.2 upper-bound merges/hour/repo for parallel-prefix bisect (`T > 0`, `f in [0, 1)`).
pub fn parallel_prefix_merges_per_hour(m: &RepoCiMetrics, batch_size: u32, depth: u32) -> f64 {
    if !m.check_wall_minutes.is_finite()
        || m.check_wall_minutes <= 0.0
        || !(0.0..1.0).contains(&m.pr_failure_rate)
    {
        return 0.0;
    }
    let b = f64::from(batch_size);
    let d = f64::from(depth);
    let p_green = (1.0 - m.pr_failure_rate).powf(b);
    let expected_merged = b * (1.0 - m.pr_failure_rate);
    let time_per_batch = m.check_wall_minutes * (1.0 + (1.0 - p_green));
    d * expected_merged * 60.0 / time_per_batch
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::shacl::{validate, Graph, RDF_TYPE};

    fn valid_mq_graph() -> Graph {
        let mut g = Graph::default();
        let (mq, q, id) = ("urn:forjar:mq", "urn:forjar:q", "urn:forjar:id");
        g.add(mq, RDF_TYPE, Term::Iri(fj("MergeQueue")));
        g.add(q, RDF_TYPE, Term::Iri(fj("Queue")));
        g.add(mq, &fj("requiredCheck"), s_lit("gate"));
        g.add(
            mq,
            &fj("checkTimeoutSeconds"),
            Term::lit("1800", XSD_INTEGER),
        );
        g.add(mq, &fj("batchMax"), Term::lit("8", XSD_INTEGER));
        g.add(mq, &fj("speculationDepth"), Term::lit("2", XSD_INTEGER));
        g.add(mq, &fj("bisect"), s_lit("parallel_prefix"));
        g.add(mq, &fj("mergeAs"), s_lit("app"));
        g.add(mq, &fj("identity"), Term::Iri(id.into()));
        g.add(id, &fj("identityFor"), s_lit("merge"));
        g.add(mq, &fj("method"), s_lit("fast_forward_tested_commit"));
        g.add(mq, &fj("events"), Term::Iri(q.into()));
        g.add(
            mq,
            &fj("eventsQueueOrdered"),
            Term::lit("true", XSD_BOOLEAN),
        );
        g.add(mq, &fj("priorities"), s_lit("hotfix"));
        g.add(mq, &fj("hotfixActors"), s_lit("arbiter-cop"));
        g.add(mq, &fj("entryReceipt"), s_lit("prah-quorum"));
        g.add(mq, &fj("entryReceiptBoundTo"), s_lit("head_sha"));
        g.add(mq, &fj("entryTrailer"), s_lit("Pmat-Ticket"));
        g
    }

    #[test]
    fn valid_merge_queue_passes_all_n18_n23() {
        let g = valid_mq_graph();
        let v = validate(&g, &merge_queue_shapes_n18_n23());
        assert!(v.is_empty(), "expected 0 violations, got: {v:?}");
        let m = RepoCiMetrics {
            repo: "paiml/forjar".into(),
            check_wall_minutes: 15.0,
            pr_failure_rate: 0.05,
        };
        let rate = parallel_prefix_merges_per_hour(&m, 8, 1);
        assert!((rate - 22.7).abs() < 0.2, "got {rate}");
        for (t, f, b, d) in [
            (0.0, 0.05, 8, 1),
            (-1.0, 0.05, 8, 1),
            (f64::NAN, 0.05, 8, 1),
            (f64::INFINITY, 0.05, 8, 1),
            (15.0, 1.0, 8, 1),
            (15.0, -0.1, 8, 1),
            (15.0, 0.05, 0, 1),
            (15.0, 0.05, 8, 0),
        ] {
            let bad = RepoCiMetrics {
                repo: "r".into(),
                check_wall_minutes: t,
                pr_failure_rate: f,
            };
            assert_eq!(parallel_prefix_merges_per_hour(&bad, b, d), 0.0);
        }
        // Contradictory multi-valued scalar fields must fail MaxCount(1)
        for &(iri, pred, extra, dt) in &[
            (N18_IRI, "checkTimeoutSeconds", "60", XSD_INTEGER),
            (N19_IRI, "batchMax", "4", XSD_INTEGER),
            (N19_IRI, "bisect", "binary", XSD_STRING),
            (N20_IRI, "mergeAs", "author", XSD_STRING),
        ] {
            let mut multi = valid_mq_graph();
            multi.add("urn:forjar:mq", &fj(pred), Term::lit(extra, dt));
            assert!(validate(&multi, &merge_queue_shapes_n18_n23())
                .iter()
                .any(|v| v.shape == iri));
        }
    }

    #[test]
    fn each_shape_n18_n23_rejects_bad_fixture() {
        let cases: &[(&str, &str, &str, &str)] = &[
            (N18_IRI, "checkTimeoutSeconds", "9999", XSD_INTEGER),
            (N18_IRI, "checkTimeoutSeconds", "60", XSD_STRING),
            (N19_IRI, "batchMax", "32", XSD_INTEGER),
            (N19_IRI, "batchMax", "8", XSD_STRING),
            (N19_IRI, "speculationDepth", "5", XSD_INTEGER),
            (N19_IRI, "speculationDepth", "2", XSD_STRING),
            (N20_IRI, "method", "squash", XSD_STRING),
            (N21_IRI, "pollIntervalSeconds", "30", XSD_INTEGER),
            (N22_IRI, "hotfixActors", "rogue-bot", XSD_STRING),
            (N23_IRI, "entryTrailer", "None", XSD_STRING),
        ];
        let shapes = merge_queue_shapes_n18_n23();
        for &(iri, pred, bad_val, dt) in cases {
            let mut g = Graph::default();
            for (s, p, o) in valid_mq_graph().triples() {
                if *p != fj(pred) {
                    g.add(s, p, o.clone());
                }
            }
            g.add("urn:forjar:mq", &fj(pred), Term::lit(bad_val, dt));
            let viols = validate(&g, &shapes);
            assert!(
                viols.iter().any(|v| v.shape == iri),
                "expected {iri} violation for {pred}={bad_val}, got {viols:?}"
            );
        }
    }

    #[test]
    fn repo_ci_metrics_denies_unknown_fields() {
        let m = RepoCiMetrics {
            repo: "paiml/forjar".into(),
            check_wall_minutes: 15.0,
            pr_failure_rate: 0.05,
        };
        let val = serde_json::to_value(&m).expect("serialize RepoCiMetrics");
        assert_eq!(
            serde_json::from_value::<RepoCiMetrics>(val.clone()).expect("valid roundtrip"),
            m
        );
        let mut bad = val;
        bad["unexpected_metrics_field"] = serde_json::json!(true);
        let err = serde_json::from_value::<RepoCiMetrics>(bad)
            .expect_err("unknown field on RepoCiMetrics must fail closed");
        assert!(
            err.to_string()
                .contains("unknown field `unexpected_metrics_field`"),
            "unexpected error: {err}"
        );
    }
}
