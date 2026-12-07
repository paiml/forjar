//! In-house SHACL-core subset over an in-memory triple set (FJ-SERVERLESS-001 3.2).
//!
//! W11 scope: `targetClass`, property paths (predicate, sequence, inverse),
//! `minCount`, `maxCount`, `hasValue`, `in`, `pattern`, `datatype`.
//! Remaining 3.2 components are W11b. No SHACL-SPARQL. Shapes are Rust values.

use regex::Regex;

pub mod ntriples;
pub mod shapes_n07_n12;

pub const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
pub const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

/// An RDF node. Subjects are always IRIs; literals carry a datatype IRI.
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Iri(String),
    Lit { value: String, datatype: String },
}

impl Term {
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
    MinCount(usize),
    MaxCount(usize),
    HasValue(Term),
    In(Vec<Term>),
    Pattern(String),
    Datatype(String),
    MinInclusive(i64),
    MaxInclusive(i64),
    /// `sh:or`: at least one branch's constraint list must be satisfied.
    Or(Vec<Vec<Constraint>>),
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
    pub target_class: String,
    pub constraints: Vec<Constraint>,
}

/// One failed constraint.
#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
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
        let focuses = shape_focuses(g, s);
        for focus in &focuses {
            check_node(g, focus, &s.constraints, &mut out);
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

fn check_node(g: &Graph, focus: &Term, cs: &[Constraint], out: &mut Vec<Violation>) {
    for c in cs {
        match c {
            Constraint::Property(path, inner) => {
                let vals = path.eval(g, focus);
                for i in inner {
                    check_set(focus, &path.label(), &vals, i, out);
                }
            }
            Constraint::Or(branches) => check_or(g, focus, branches, out),
            _ => {}
        }
    }
}

fn check_or(g: &Graph, focus: &Term, branches: &[Vec<Constraint>], out: &mut Vec<Violation>) {
    let satisfied = branches.iter().any(|branch| {
        let mut tmp = Vec::new();
        check_node(g, focus, branch, &mut tmp);
        tmp.is_empty()
    });
    if !satisfied {
        out.push(Violation {
            focus: focus.text().to_string(),
            path: String::new(),
            component: "sh:or",
            message: "none of the sh:or branches were satisfied".into(),
        });
    }
}

fn parse_int(t: &Term) -> Option<i64> {
    match t {
        Term::Lit { value, .. } => value.parse::<i64>().ok(),
        Term::Iri(_) => None,
    }
}

fn check_set(focus: &Term, path: &str, vals: &[Term], c: &Constraint, out: &mut Vec<Violation>) {
    let mut fail = |component: &'static str, message: String| {
        out.push(Violation {
            focus: focus.text().to_string(),
            path: path.to_string(),
            component,
            message,
        })
    };
    match c {
        Constraint::MinCount(n) if vals.len() < *n => {
            fail("sh:minCount", format!("{} values, need {n}", vals.len()))
        }
        Constraint::MaxCount(n) if vals.len() > *n => {
            fail("sh:maxCount", format!("{} values, max {n}", vals.len()))
        }
        Constraint::HasValue(t) if !vals.contains(t) => {
            fail("sh:hasValue", format!("missing {}", t.text()))
        }
        Constraint::In(list) => vals
            .iter()
            .filter(|v| !list.contains(v))
            .for_each(|v| fail("sh:in", format!("{} not allowed", v.text()))),
        Constraint::Pattern(re) => {
            let re = Regex::new(re).ok();
            vals.iter()
                .filter(|v| !re.as_ref().is_some_and(|r| r.is_match(v.text())))
                .for_each(|v| fail("sh:pattern", format!("{} does not match", v.text())))
        }
        Constraint::Datatype(dt) => vals
            .iter()
            .filter(|v| !matches!(v, Term::Lit { datatype, .. } if datatype == dt))
            .for_each(|v| fail("sh:datatype", format!("{} is not {dt}", v.text()))),
        _ => check_bounds(vals, c, &mut fail),
    }
}

fn check_bounds(vals: &[Term], c: &Constraint, fail: &mut impl FnMut(&'static str, String)) {
    match c {
        Constraint::MinInclusive(min) => vals
            .iter()
            .filter(|v| !parse_int(v).is_some_and(|n| n >= *min))
            .for_each(|v| fail("sh:minInclusive", format!("{} < {min}", v.text()))),
        Constraint::MaxInclusive(max) => vals
            .iter()
            .filter(|v| !parse_int(v).is_some_and(|n| n <= *max))
            .for_each(|v| fail("sh:maxInclusive", format!("{} > {max}", v.text()))),
        _ => {}
    }
}

#[cfg(test)]
#[path = "tests_n07_n12.rs"]
mod tests_n07_n12;

#[cfg(test)]
#[path = "tests_shacl.rs"]
mod tests_shacl;
