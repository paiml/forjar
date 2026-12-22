//! Query grammar for `forjar find`: whitespace-separated terms that must all hold.

use crate::core::error::ForjarError;
use crate::core::find_walker::{EntryKind, WalkEntry};

/// One parsed term of a query.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Term {
    Kind(EntryKind),
    /// Lower-case substring of the file name.
    Name(String),
}

/// A parsed query: an entry matches only when every term holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    terms: Vec<Term>,
}

impl Query {
    /// Parses a whitespace-separated query. A term that is not understood is an error.
    pub fn parse(text: &str) -> Result<Query, ForjarError> {
        let terms: Vec<Term> = text
            .split_whitespace()
            .map(parse_term)
            .collect::<Result<_, _>>()?;
        if terms.is_empty() {
            return Err(ForjarError::other(
                "empty query: give a term such as kind:file or name:notes",
            ));
        }
        Ok(Query { terms })
    }

    /// True when `e` satisfies every term.
    pub fn matches(&self, e: &WalkEntry) -> bool {
        self.terms.iter().all(|t| match t {
            Term::Kind(k) => e.kind == *k,
            Term::Name(needle) => e
                .path
                .file_name()
                .is_some_and(|f| f.to_string_lossy().to_lowercase().contains(needle.as_str())),
        })
    }
}

/// The word a kind prints as.
pub fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Dir => "dir",
        EntryKind::Symlink => "symlink",
        EntryKind::OpaqueStore => "store",
        EntryKind::Other => "other",
    }
}

fn parse_term(tok: &str) -> Result<Term, ForjarError> {
    match tok.split_once([':', '<', '>']) {
        None => Ok(Term::Name(tok.to_lowercase())),
        Some(("name", val)) if tok.starts_with("name:") && !val.is_empty() => {
            Ok(Term::Name(val.to_lowercase()))
        }
        Some(("kind", val)) if tok.starts_with("kind:") => match val {
            "file" => Ok(Term::Kind(EntryKind::File)),
            "dir" => Ok(Term::Kind(EntryKind::Dir)),
            "symlink" => Ok(Term::Kind(EntryKind::Symlink)),
            "store" => Ok(Term::Kind(EntryKind::OpaqueStore)),
            _ => Err(ForjarError::other(format!(
                "kind must be file, dir, symlink or store, not `{val}`"
            ))),
        },
        Some(_) => Err(ForjarError::other(format!(
            "unknown term `{tok}`: use kind:KIND, name:TEXT or a bare word"
        ))),
    }
}

#[cfg(test)]
#[path = "find_query_tests.rs"]
mod tests;
