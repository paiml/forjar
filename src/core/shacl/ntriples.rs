//! N-Triples subset: IRI subjects and predicates, IRI or literal objects.
//! Blank nodes and string escapes are rejected, not silently accepted.

use super::{Graph, Term, XSD_STRING};
use crate::core::error::ForjarError;

/// Strip a leading `<...>` IRI; returns the IRI and the remainder.
fn take_iri(s: &str) -> Result<(&str, &str), ForjarError> {
    let body = s
        .strip_prefix('<')
        .ok_or_else(|| ForjarError::validation(format!("expected IRI: {s}")))?;
    let end = body
        .find('>')
        .ok_or_else(|| ForjarError::validation(format!("unclosed IRI: {s}")))?;
    Ok((&body[..end], &body[end + 1..]))
}

fn parse_line(line: &str) -> Result<(String, String, Term), ForjarError> {
    let (s, rest) = take_iri(line)?;
    let (p, rest) = take_iri(rest.trim_start())?;
    let rest = rest.trim_start();
    let (obj, tail) = match rest.strip_prefix('"') {
        Some(lit) => {
            let end = lit
                .find('"')
                .ok_or_else(|| ForjarError::validation(format!("unclosed literal: {line}")))?;
            let (value, after) = (&lit[..end], &lit[end + 1..]);
            if value.contains('\\') {
                return Err(ForjarError::validation(format!(
                    "escapes are not supported: {line}"
                )));
            }
            let (dt, tail) = match after.strip_prefix("^^") {
                Some(dt) => take_iri(dt)?,
                None => (XSD_STRING, after),
            };
            (
                Term::Lit {
                    value: value.into(),
                    datatype: dt.into(),
                },
                tail,
            )
        }
        None => {
            let (o, tail) = take_iri(rest)?;
            (Term::Iri(o.into()), tail)
        }
    };
    if tail.trim() != "." {
        return Err(ForjarError::validation(format!(
            "missing terminating '.': {line}"
        )));
    }
    Ok((s.into(), p.into(), obj))
}

impl Graph {
    /// Parse N-Triples text. Blank lines and `#` comments are skipped.
    pub fn parse_ntriples(text: &str) -> Result<Graph, ForjarError> {
        let mut g = Graph::default();
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let (s, p, o) = parse_line(line)?;
            g.add(&s, &p, o);
        }
        Ok(g)
    }
}
