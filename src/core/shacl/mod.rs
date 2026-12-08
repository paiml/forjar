//! In-house SHACL-core subset over an in-memory triple set (FJ-SERVERLESS-001 3.2).
//!
//! W11/W12a/W12b scope: `targetClass`, property paths (predicate, sequence, inverse),
//! `minCount`, `maxCount`, `hasValue`, `in`, `pattern`, `datatype`, `class`,
//! `minInclusive`, `maxInclusive`, `lessThanOrEquals`, `or`. No SHACL-SPARQL.

use regex::Regex;

pub mod ntriples;
pub mod shapes_aws;
pub mod shapes_n01_n06;
pub mod shapes_n07_n12;
pub mod shapes_n18_n23;

pub const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
pub const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
pub const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";
pub const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";
pub const FJ_NS: &str = "https://paiml.com/ns/forjar#";

/// An RDF node. Subjects are always IRIs; literals carry a datatype IRI.
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Iri(String),
    Lit { value: String, datatype: String },
}

impl Term {
    /// Construct a typed literal.
    pub fn lit(value: impl Into<String>, datatype: &str) -> Self {
        Self::Lit {
            value: value.into(),
            datatype: datatype.into(),
        }
    }

    /// Lexical form (IRI text or literal value).
    pub fn text(&self) -> &str {
        match self {
            Term::Iri(s) => s,
            Term::Lit { value, .. } => value,
        }
    }
}

/// The triple set a shape set is validated against.
#[derive(Debug, Default, Clone)]
pub struct Graph {
    triples: Vec<(String, String, Term)>,
}

impl Graph {
    pub fn add(&mut self, s: &str, p: &str, o: Term) {
        self.triples.push((s.to_string(), p.to_string(), o));
    }

    /// Borrow all triples in insertion order.
    pub fn triples(&self) -> &[(String, String, Term)] {
        &self.triples
    }

    /// Objects `o` with `(s, p, o)` in the graph.
    pub fn objects(&self, s: &str, p: &str) -> Vec<Term> {
        self.triples
            .iter()
            .filter(|(ts, tp, _)| ts == s && tp == p)
            .map(|(_, _, o)| o.clone())
            .collect()
    }

    /// Subjects `s` with `(s, p, o)` in the graph.
    pub fn subjects(&self, p: &str, o: &Term) -> Vec<Term> {
        self.triples
            .iter()
            .filter(|(_, tp, to)| tp == p && to == o)
            .map(|(s, _, _)| Term::Iri(s.clone()))
            .collect()
    }
}

/// SHACL property path: predicate, sequence, or inverse predicate.
#[derive(Debug, Clone)]
pub enum Path {
    Pred(String),
    Seq(Vec<Path>),
    Inv(String),
}

/// Value nodes are a SET (SHACL 2.3.1): keep the first occurrence of each, in order.
fn dedup(vals: Vec<Term>) -> Vec<Term> {
    let mut out: Vec<Term> = Vec::with_capacity(vals.len());
    for v in vals {
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

impl Path {
    fn eval(&self, g: &Graph, from: &Term) -> Vec<Term> {
        let vals = match (self, from) {
            (Path::Pred(p), Term::Iri(s)) => g.objects(s, p),
            (Path::Seq(ps), _) => ps.iter().fold(vec![from.clone()], |cur, p| {
                dedup(cur.iter().flat_map(|t| p.eval(g, t)).collect())
            }),
            (Path::Inv(p), _) => g.subjects(p, from),
            _ => vec![],
        };
        dedup(vals)
    }

    fn label(&self) -> String {
        match self {
            Path::Pred(p) => p.clone(),
            Path::Seq(ps) => ps.iter().map(Path::label).collect::<Vec<_>>().join("/"),
            Path::Inv(p) => format!("^{p}"),
        }
    }
}

/// One SHACL constraint component.
#[derive(Debug, Clone)]
pub enum Constraint {
    /// `sh:property`: constraints over the value set of a path.
    Property(Path, Vec<Constraint>),
    /// `sh:or`: disjunction of node-level constraint branches.
    Or(Vec<Vec<Constraint>>),
    MinCount(usize),
    MaxCount(usize),
    HasValue(Term),
    In(Vec<Term>),
    Pattern(String),
    Datatype(String),
    Class(String),
    MinInclusive(i64),
    MaxInclusive(i64),
    LessThanOrEquals(String),
    /// Additional `sh:targetClass` IRI for multi-class shapes.
    AlsoTargetClass(String),
    /// Shape IRI and human-readable message attached to violations.
    ShapeMeta {
        iri: String,
        message: String,
    },
}

/// A node shape: targets every instance of `target_class` (`sh:targetClass`).
#[derive(Debug, Clone)]
pub struct Shape {
    pub iri: String,
    pub target_class: String,
    pub message: String,
    pub constraints: Vec<Constraint>,
}

/// One failed constraint.
#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub shape: String,
    pub focus: String,
    pub path: String,
    pub component: &'static str,
    pub message: String,
}

/// Validate every instance of each shape's target class. Empty result means conforming.
pub fn validate(g: &Graph, shapes: &[Shape]) -> Vec<Violation> {
    let mut out = Vec::new();
    for s in shapes {
        let start = out.len();
        for focus in &shape_focuses(g, s) {
            check_node(g, s, focus, &s.constraints, &mut out);
        }
        annotate_violations(&s.constraints, &mut out[start..]);
    }
    out
}

fn shape_focuses(g: &Graph, s: &Shape) -> Vec<Term> {
    let mut focuses = g.subjects(RDF_TYPE, &Term::Iri(s.target_class.clone()));
    for c in &s.constraints {
        if let Constraint::AlsoTargetClass(cls) = c {
            focuses.extend(g.subjects(RDF_TYPE, &Term::Iri(cls.clone())));
        }
    }
    dedup(focuses)
}

fn annotate_violations(cs: &[Constraint], vs: &mut [Violation]) {
    let meta = cs.iter().find_map(|c| match c {
        Constraint::ShapeMeta { iri, message } => Some((iri.as_str(), message.as_str())),
        _ => None,
    });
    if let Some((iri, msg)) = meta {
        for v in vs {
            v.message = format!("[{iri}] {msg}: {}", v.message);
        }
    }
}

struct CheckCtx<'a> {
    g: &'a Graph,
    shape: &'a Shape,
    focus: &'a Term,
    path: &'a str,
    out: &'a mut Vec<Violation>,
}

impl CheckCtx<'_> {
    fn fail(&mut self, component: &'static str, detail: String) {
        let message = if self.shape.message.is_empty() {
            detail
        } else {
            format!("{}: {detail}", self.shape.message)
        };
        self.out.push(Violation {
            shape: self.shape.iri.clone(),
            focus: self.focus.text().to_string(),
            path: self.path.to_string(),
            component,
            message,
        });
    }
}

fn check_node(g: &Graph, s: &Shape, focus: &Term, cs: &[Constraint], out: &mut Vec<Violation>) {
    for c in cs {
        match c {
            Constraint::Property(path, inner) => {
                let (vals, label) = (path.eval(g, focus), path.label());
                let mut ctx = CheckCtx {
                    g,
                    shape: s,
                    focus,
                    path: &label,
                    out,
                };
                inner.iter().for_each(|i| check_set(&mut ctx, &vals, i));
            }
            Constraint::Or(branches) => {
                let ok = branches.iter().any(|b| {
                    let mut tmp = Vec::new();
                    check_node(g, s, focus, b, &mut tmp);
                    tmp.is_empty()
                });
                if !ok {
                    let mut ctx = CheckCtx {
                        g,
                        shape: s,
                        focus,
                        path: "",
                        out,
                    };
                    ctx.fail("sh:or", "no branch satisfied".into());
                }
            }
            _ => {}
        }
    }
}

fn check_set(ctx: &mut CheckCtx<'_>, vals: &[Term], c: &Constraint) {
    match c {
        Constraint::MinCount(n) if vals.len() < *n => {
            ctx.fail("sh:minCount", format!("{} values, need {n}", vals.len()));
        }
        Constraint::MaxCount(n) if vals.len() > *n => {
            ctx.fail("sh:maxCount", format!("{} values, max {n}", vals.len()));
        }
        Constraint::HasValue(t) if !vals.contains(t) => {
            ctx.fail("sh:hasValue", format!("missing {}", t.text()));
        }
        Constraint::In(list) => vals
            .iter()
            .filter(|v| !list.contains(v))
            .for_each(|v| ctx.fail("sh:in", format!("{} not allowed", v.text()))),
        _ => check_value_constraints(ctx, vals, c),
    }
}

fn check_value_constraints(ctx: &mut CheckCtx<'_>, vals: &[Term], c: &Constraint) {
    match c {
        Constraint::Pattern(re) => {
            let re = Regex::new(re).ok();
            vals.iter()
                .filter(|v| re.as_ref().is_none_or(|r| !r.is_match(v.text())))
                .for_each(|v| ctx.fail("sh:pattern", format!("{} does not match", v.text())));
        }
        Constraint::Datatype(dt) => vals
            .iter()
            .filter(|v| !matches!(v, Term::Lit { datatype, .. } if datatype == dt))
            .for_each(|v| ctx.fail("sh:datatype", format!("{} is not {dt}", v.text()))),
        Constraint::Class(cls) => {
            let expected = Term::Iri(cls.clone());
            vals.iter()
                .filter(|v| !matches!(v, Term::Iri(iri) if ctx.g.objects(iri, RDF_TYPE).contains(&expected)))
                .for_each(|v| ctx.fail("sh:class", format!("{} is not {cls}", v.text())));
        }
        _ => check_numeric_constraints(ctx, vals, c),
    }
}

fn parse_int(t: &Term) -> Option<i64> {
    match t {
        Term::Lit { value, .. } => value.parse().ok(),
        Term::Iri(_) => None,
    }
}

fn check_numeric_constraints(ctx: &mut CheckCtx<'_>, vals: &[Term], c: &Constraint) {
    match c {
        Constraint::MinInclusive(min) => vals
            .iter()
            .filter(|v| parse_int(v).is_none_or(|n| n < *min))
            .for_each(|v| ctx.fail("sh:minInclusive", format!("{} < {min}", v.text()))),
        Constraint::MaxInclusive(max) => vals
            .iter()
            .filter(|v| parse_int(v).is_none_or(|n| n > *max))
            .for_each(|v| ctx.fail("sh:maxInclusive", format!("{} > {max}", v.text()))),
        Constraint::LessThanOrEquals(other) => {
            let others = ctx.g.objects(ctx.focus.text(), other);
            for (v, o) in vals.iter().flat_map(|v| others.iter().map(move |o| (v, o))) {
                if parse_int(v).zip(parse_int(o)).is_none_or(|(a, b)| a > b) {
                    ctx.fail(
                        "sh:lessThanOrEquals",
                        format!("{} > {} ({other})", v.text(), o.text()),
                    );
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "tests_n01_n06.rs"]
mod tests_n01_n06;
#[cfg(test)]
#[path = "tests_n07_n12.rs"]
mod tests_n07_n12;
#[cfg(test)]
#[path = "tests_shacl.rs"]
mod tests_shacl;
