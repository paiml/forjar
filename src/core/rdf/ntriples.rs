//! W3C N-Triples 1.1 validation, escaping, canonical serialization, and BLAKE3 sealing.
use crate::core::error::ForjarError;
use crate::core::shacl::{Graph, Term, XSD_STRING};
use std::collections::BTreeSet;
use std::fmt::Write;

/// Emitted RDF graph paired with its canonical sorted N-Triples and BLAKE3 digest.
#[derive(Debug, Clone)]
pub struct SealedRdf {
    pub graph: Graph,
    pub ntriples: String,
    pub blake3: String,
}
/// Validate an IRI per W3C N-Triples 1.1 (`IRIREF`).
pub fn validate_iri(iri: &str) -> Result<(), ForjarError> {
    if iri.is_empty() {
        return Err(ForjarError::validation("empty IRI"));
    }
    let bad = |c: char| c <= '\u{20}' || "<>\"{}|^`\\".contains(c);
    if let Some(ch) = iri.chars().find(|&c| bad(c)) {
        return Err(ForjarError::validation(format!(
            "bad IRI U+{:04X}",
            ch as u32
        )));
    }
    Ok(())
}
/// Escape a string literal per W3C N-Triples 1.1 (`STRING_LITERAL_QUOTE`).
pub fn escape_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' || c == '\u{7f}' => _ = write!(out, "\\u{:04X}", c as u32),
            c => out.push(c),
        }
    }
    out
}
/// Format a [`Graph`] into canonical, deduplicated, sorted N-Triples.
pub fn format_ntriples(graph: &Graph) -> Result<String, ForjarError> {
    let mut lines = BTreeSet::new();
    for (s, p, o) in graph.triples() {
        validate_iri(s)?;
        validate_iri(p)?;
        let obj = match o {
            Term::Iri(iri) => {
                validate_iri(iri)?;
                format!("<{iri}>")
            }
            Term::Lit { value, datatype } => {
                validate_iri(datatype)?;
                let e = escape_literal(value);
                if datatype == XSD_STRING {
                    format!("\"{e}\"")
                } else {
                    format!("\"{e}\"^^<{datatype}>")
                }
            }
        };
        lines.insert(format!("<{s}> <{p}> {obj} .\n"));
    }
    Ok(lines.into_iter().collect())
}
/// Compute the deterministic BLAKE3 hex digest of canonical N-Triples text.
pub fn ntriples_hash(ntriples: &str) -> String {
    blake3::hash(ntriples.as_bytes()).to_hex().to_string()
}
/// Serialize and BLAKE3-seal a [`Graph`].
pub fn seal_graph(graph: Graph) -> Result<SealedRdf, ForjarError> {
    let ntriples = format_ntriples(&graph)?;
    let blake3 = ntriples_hash(&ntriples);
    Ok(SealedRdf {
        graph,
        ntriples,
        blake3,
    })
}
