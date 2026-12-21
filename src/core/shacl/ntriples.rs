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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::shacl::XSD_INTEGER;

    fn object_of(line: &str) -> Term {
        let g = Graph::parse_ntriples(line).expect("line should parse");
        g.triples()[0].2.clone()
    }

    fn refusal(line: &str) -> String {
        Graph::parse_ntriples(line)
            .expect_err("line should be refused")
            .to_string()
    }

    #[test]
    fn iri_object_is_read_from_a_line_ending_in_one_dot() {
        assert_eq!(object_of("<e:a> <e:p> <e:b> ."), Term::Iri("e:b".into()));
        assert_eq!(object_of("<e:c> <e:q> <e:d>."), Term::Iri("e:d".into()));
    }

    #[test]
    fn plain_literal_gets_the_xsd_string_datatype() {
        assert_eq!(object_of("<e:a> <e:p> \"v\" ."), Term::lit("v", XSD_STRING));
        assert_eq!(
            object_of("<e:a> <e:p> \"w x\" ."),
            Term::lit("w x", XSD_STRING)
        );
    }

    #[test]
    fn typed_literal_keeps_its_value_and_datatype() {
        let int = format!("<{XSD_INTEGER}>");
        let five = format!("<e:a> <e:p> \"5\"^^{int} .");
        let twelve = format!("<e:a> <e:p> \"12\"^^{int} .");
        assert_eq!(object_of(&five), Term::lit("5", XSD_INTEGER));
        assert_eq!(object_of(&twelve), Term::lit("12", XSD_INTEGER));
    }

    #[test]
    fn line_must_end_in_exactly_one_dot() {
        assert!(refusal("<e:a> <e:p> <e:b>").contains("missing terminating '.'"));
        assert!(refusal("<e:a> <e:p> <e:b> ..").contains("missing terminating '.'"));
        assert!(Graph::parse_ntriples("<e:a> <e:p> <e:b> .").is_ok());
    }

    #[test]
    fn literal_with_a_backslash_is_refused_and_one_without_is_read() {
        assert!(refusal(r#"<e:a> <e:p> "a\tb" ."#).contains("escapes are not supported"));
        assert!(refusal(r#"<e:a> <e:p> "a\"b" ."#).contains("escapes are not supported"));
        assert_eq!(
            object_of(r#"<e:a> <e:p> "a b" ."#),
            Term::lit("a b", XSD_STRING)
        );
    }

    #[test]
    fn literal_needs_its_closing_quote() {
        assert!(refusal("<e:a> <e:p> \"abc .").contains("unclosed literal"));
        assert!(refusal("<e:a> <e:p> \"ab .").contains("unclosed literal"));
        assert_eq!(object_of("<e:a> <e:p> \"\" ."), Term::lit("", XSD_STRING));
    }
}
