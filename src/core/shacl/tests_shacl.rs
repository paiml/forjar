//! Pass and fail graph per W11 component (FJ-SERVERLESS-001 3.2).

use super::*;

const Q_TYPE: &str = "<e:q> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <e:Queue> .";

fn graph(extra: &str) -> Graph {
    Graph::parse_ntriples(&format!("{Q_TYPE}\n{extra}")).unwrap()
}

fn shape(cs: Vec<Constraint>) -> Shape {
    Shape {
        iri: String::new(),
        target_class: "e:Queue".into(),
        message: String::new(),
        constraints: cs,
    }
}

fn pred(p: &str) -> Path {
    Path::Pred(format!("e:{p}"))
}

fn prop(p: &str, cs: Vec<Constraint>) -> Constraint {
    Constraint::Property(pred(p), cs)
}

fn iri(s: &str) -> Term {
    Term::Iri(format!("e:{s}"))
}

fn lit(v: &str, dt: &str) -> Term {
    Term::Lit {
        value: v.into(),
        datatype: dt.into(),
    }
}

/// Assert the graph conforms to the shape.
fn conforms(extra: &str, cs: Vec<Constraint>) {
    let v = validate(&graph(extra), &[shape(cs)]);
    assert!(v.is_empty(), "expected conforming, got {v:?}");
}

/// Assert the graph violates the shape with the given component.
fn violates(extra: &str, cs: Vec<Constraint>, component: &str) {
    let v = validate(&graph(extra), &[shape(cs)]);
    assert!(
        v.iter().any(|x| x.component == component),
        "expected {component}, got {v:?}"
    );
}

#[test]
fn target_class_pass_and_fail() {
    conforms(
        "<e:q> <e:p> <e:v> .",
        vec![prop("p", vec![Constraint::MinCount(1)])],
    );
    violates(
        "",
        vec![prop("p", vec![Constraint::MinCount(1)])],
        "sh:minCount",
    );
}

#[test]
fn path_predicate_pass_and_fail() {
    conforms(
        "<e:q> <e:p> <e:v> .",
        vec![prop("p", vec![Constraint::MinCount(1)])],
    );
    violates(
        "<e:q> <e:other> <e:v> .",
        vec![prop("p", vec![Constraint::MinCount(1)])],
        "sh:minCount",
    );
}

#[test]
fn path_sequence_pass_and_fail() {
    let seq = || {
        Constraint::Property(
            Path::Seq(vec![pred("a"), pred("b")]),
            vec![Constraint::MinCount(1)],
        )
    };
    conforms("<e:q> <e:a> <e:m> .\n<e:m> <e:b> <e:v> .", vec![seq()]);
    violates("<e:q> <e:a> <e:m> .", vec![seq()], "sh:minCount");
}

#[test]
fn path_inverse_pass_and_fail() {
    let inv = || Constraint::Property(Path::Inv("e:owns".into()), vec![Constraint::MinCount(1)]);
    conforms("<e:team> <e:owns> <e:q> .", vec![inv()]);
    violates("<e:team> <e:owns> <e:other> .", vec![inv()], "sh:minCount");
}

#[test]
fn min_count_pass_and_fail() {
    conforms(
        "<e:q> <e:p> <e:v> .",
        vec![prop("p", vec![Constraint::MinCount(1)])],
    );
    violates(
        "",
        vec![prop("p", vec![Constraint::MinCount(1)])],
        "sh:minCount",
    );
}

#[test]
fn max_count_pass_and_fail() {
    conforms(
        "<e:q> <e:p> <e:v> .",
        vec![prop("p", vec![Constraint::MaxCount(1)])],
    );
    violates(
        "<e:q> <e:p> <e:v> .\n<e:q> <e:p> <e:w> .",
        vec![prop("p", vec![Constraint::MaxCount(1)])],
        "sh:maxCount",
    );
}

#[test]
fn has_value_pass_and_fail() {
    let hv = || prop("state", vec![Constraint::HasValue(iri("on"))]);
    conforms("<e:q> <e:state> <e:on> .", vec![hv()]);
    violates("<e:q> <e:state> <e:off> .", vec![hv()], "sh:hasValue");
}

#[test]
fn in_pass_and_fail() {
    let inn = || {
        prop(
            "verb",
            vec![Constraint::In(vec![
                lit("read", XSD_STRING),
                lit("write", XSD_STRING),
            ])],
        )
    };
    conforms("<e:q> <e:verb> \"read\" .", vec![inn()]);
    violates("<e:q> <e:verb> \"delete\" .", vec![inn()], "sh:in");
}

#[test]
fn pattern_pass_and_fail() {
    let pat = || prop("target", vec![Constraint::Pattern("^[^*]+$".into())]);
    conforms("<e:q> <e:target> \"orders\" .", vec![pat()]);
    violates("<e:q> <e:target> \"orders*\" .", vec![pat()], "sh:pattern");
}

#[test]
fn datatype_pass_and_fail() {
    let dt = || prop("p", vec![Constraint::Datatype("xsd:integer".into())]);
    conforms("<e:q> <e:p> \"5\"^^<xsd:integer> .", vec![dt()]);
    violates("<e:q> <e:p> \"5\" .", vec![dt()], "sh:datatype");
}

#[test]
fn duplicate_triple_counts_one_value() {
    // Value nodes are a set: the same triple twice is one value.
    let dup = "<e:q> <e:p> <e:v> .\n<e:q> <e:p> <e:v> .";
    conforms(dup, vec![prop("p", vec![Constraint::MaxCount(1)])]);
    violates(
        dup,
        vec![prop("p", vec![Constraint::MinCount(2)])],
        "sh:minCount",
    );
}

#[test]
fn sequence_reaching_one_value_twice_counts_once() {
    // Two intermediate nodes reach the same value: one value, one sh:in violation.
    let seq = || {
        Constraint::Property(
            Path::Seq(vec![pred("a"), pred("b")]),
            vec![Constraint::MaxCount(1), Constraint::In(vec![iri("other")])],
        )
    };
    let extra =
        "<e:q> <e:a> <e:m1> .\n<e:q> <e:a> <e:m2> .\n<e:m1> <e:b> <e:v> .\n<e:m2> <e:b> <e:v> .";
    conforms(
        extra,
        vec![Constraint::Property(
            Path::Seq(vec![pred("a"), pred("b")]),
            vec![Constraint::MaxCount(1)],
        )],
    );
    let v = validate(&graph(extra), &[shape(vec![seq()])]);
    assert_eq!(
        v.iter().filter(|x| x.component == "sh:in").count(),
        1,
        "expected one sh:in violation, got {v:?}"
    );
}

#[test]
fn target_class_ignores_nodes_outside_the_class() {
    // <e:z> breaks the constraint but is not an e:Queue, so it is not targeted.
    let v = validate(
        &graph("<e:z> <e:p> <e:v> .\n<e:z> <e:other> <e:w> ."),
        &[shape(vec![prop("missing", vec![Constraint::MinCount(1)])])],
    );
    assert_eq!(v.iter().filter(|x| x.focus == "e:z").count(), 0);
    assert_eq!(v.iter().filter(|x| x.focus == "e:q").count(), 1);
}

#[test]
fn datatype_lexical_form_is_not_checked_today() {
    // Deferred to W11b (sh:datatype lexical-form check). This pins today's behaviour:
    // an ill-formed literal conforms because only the datatype IRI is compared.
    conforms(
        "<e:q> <e:p> \"abc\"^^<xsd:integer> .",
        vec![prop("p", vec![Constraint::Datatype("xsd:integer".into())])],
    );
}

#[test]
fn malformed_ntriples_is_a_typed_validation_error() {
    // forjar#417: a parse failure must carry its class (Validation, exit 3),
    // not cross the boundary as an untyped String.
    let err = Graph::parse_ntriples("not a triple").unwrap_err();
    assert!(matches!(
        err.class(),
        crate::core::error::ErrorClass::Validation
    ));
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn parse_int_reads_a_signed_integer_literal() {
    assert_eq!(parse_int(&lit("42", XSD_INTEGER)), Some(42));
    assert_eq!(parse_int(&lit("-7", XSD_INTEGER)), Some(-7));
}

#[test]
fn parse_int_is_none_for_an_iri() {
    assert_eq!(parse_int(&iri("x")), None);
}

#[test]
fn parse_int_is_none_for_a_non_integer_literal() {
    assert_eq!(parse_int(&lit("abc", XSD_INTEGER)), None);
    assert_eq!(parse_int(&lit("4.5", XSD_INTEGER)), None);
    assert_eq!(parse_int(&lit("", XSD_INTEGER)), None);
}
