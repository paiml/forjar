//! Proving that a text edit changed exactly what it meant to change.
//!
//! The scanner in the parent module edits bytes. Bytes have no semantics, so
//! "the splice landed where I intended" is not something the splice can assert
//! about itself. This module answers it from the outside: parse the document
//! BEFORE and AFTER as `serde_yaml_ng::Value`, collect every path whose value
//! differs, and hand the set back. A caller compares it against the set of
//! paths it intended to change and discards the whole edit on any mismatch.
//!
//! That is why a wrong anchor cannot ship a corrupted config: an anchor that
//! landed on the wrong node adds a path the caller did not intend, and an
//! anchor that landed nowhere leaves one missing.

use serde_yaml_ng::Value;
use std::collections::BTreeSet;

/// Every path at which `a` and `b` differ.
///
/// A path is a `Vec<String>` rather than a dotted string so a key containing a
/// `.` cannot alias a nested path.
pub fn changed_paths(a: &Value, b: &Value) -> BTreeSet<Vec<String>> {
    let mut out = BTreeSet::new();
    walk(&mut Vec::new(), a, b, &mut out);
    out
}

fn walk(prefix: &mut Vec<String>, a: &Value, b: &Value, out: &mut BTreeSet<Vec<String>>) {
    match (a, b) {
        (Value::Mapping(x), Value::Mapping(y)) => walk_map(prefix, x, y, out),
        (Value::Sequence(x), Value::Sequence(y)) if x.len() == y.len() => {
            for (i, (ea, eb)) in x.iter().zip(y.iter()).enumerate() {
                prefix.push(i.to_string());
                walk(prefix, ea, eb, out);
                prefix.pop();
            }
        }
        _ => {
            if a != b {
                out.insert(prefix.clone());
            }
        }
    }
}

fn walk_map(
    prefix: &mut Vec<String>,
    x: &serde_yaml_ng::Mapping,
    y: &serde_yaml_ng::Mapping,
    out: &mut BTreeSet<Vec<String>>,
) {
    let mut keys: Vec<&Value> = Vec::new();
    for k in x.keys().chain(y.keys()) {
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    for k in keys {
        prefix.push(key_label(k));
        match (x.get(k), y.get(k)) {
            (Some(va), Some(vb)) => walk(prefix, va, vb, out),
            _ => {
                out.insert(prefix.clone());
            }
        }
        prefix.pop();
    }
}

/// A stable label for a mapping key of any YAML shape.
fn key_label(key: &Value) -> String {
    match key {
        Value::String(s) => s.clone(),
        other => serde_yaml_ng::to_string(other)
            .unwrap_or_default()
            .trim_end()
            .to_string(),
    }
}

/// Parse both documents and report the paths that differ.
///
/// A document that no longer parses is itself a failure: an edit that produced
/// invalid YAML must never be written back.
pub fn changed_paths_of_text(before: &str, after: &str) -> Result<BTreeSet<Vec<String>>, String> {
    let a: Value = serde_yaml_ng::from_str(before)
        .map_err(|e| format!("the document did not parse before the edit: {e}"))?;
    let b: Value = serde_yaml_ng::from_str(after)
        .map_err(|e| format!("the edit produced YAML that does not parse: {e}"))?;
    Ok(changed_paths(&a, &b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_label_string_key_is_returned_verbatim_even_with_a_dot() {
        assert_eq!(key_label(&Value::String("a.b".to_string())), "a.b");
    }

    #[test]
    fn key_label_non_string_keys_use_their_yaml_spelling() {
        assert_eq!(key_label(&Value::Bool(true)), "true");
        assert_eq!(key_label(&Value::Number(1.into())), "1");
    }

    #[test]
    fn key_label_null_key_is_spelled_null() {
        assert_eq!(key_label(&Value::Null), "null");
    }

    #[test]
    fn changed_paths_keeps_a_dotted_key_as_one_path_segment() {
        let changed = changed_paths_of_text("a.b: 1\n", "a.b: 2\n").expect("both parse");
        let expected: BTreeSet<Vec<String>> = BTreeSet::from([vec!["a.b".to_string()]]);
        assert_eq!(changed, expected);
    }

    fn doc(text: &str) -> Value {
        serde_yaml_ng::from_str(text).expect("fixture parses")
    }

    fn path(segments: &[&str]) -> Vec<String> {
        segments.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn changed_paths_of_identical_documents_is_empty() {
        let v = doc("a:\n  b: 1\nlist: [1, 2]\n");
        assert!(changed_paths(&v, &v.clone()).is_empty());
    }

    #[test]
    fn changed_paths_reports_the_full_path_of_a_nested_scalar() {
        let before = doc("a:\n  b:\n    c: 1\n    d: 2\n");
        let c_changed = doc("a:\n  b:\n    c: 9\n    d: 2\n");
        let d_changed = doc("a:\n  b:\n    c: 1\n    d: 7\n");
        assert_eq!(
            changed_paths(&before, &c_changed),
            BTreeSet::from([path(&["a", "b", "c"])])
        );
        assert_eq!(
            changed_paths(&before, &d_changed),
            BTreeSet::from([path(&["a", "b", "d"])])
        );
    }

    #[test]
    fn changed_paths_reports_the_position_of_a_changed_sequence_element() {
        let before = doc("list: [10, 20, 30]\n");
        let second = doc("list: [10, 25, 30]\n");
        let third = doc("list: [10, 20, 31]\n");
        assert_eq!(
            changed_paths(&before, &second),
            BTreeSet::from([path(&["list", "1"])])
        );
        assert_eq!(
            changed_paths(&before, &third),
            BTreeSet::from([path(&["list", "2"])])
        );
    }

    #[test]
    fn changed_paths_names_the_whole_sequence_when_its_length_changes() {
        let short = doc("list: [1, 2]\n");
        let long = doc("list: [1, 2, 3]\n");
        let longer = doc("list: [1, 2, 3, 4]\n");
        assert_eq!(
            changed_paths(&short, &long),
            BTreeSet::from([path(&["list"])])
        );
        assert_eq!(
            changed_paths(&longer, &short),
            BTreeSet::from([path(&["list"])])
        );
    }

    #[test]
    fn changed_paths_reports_an_added_or_removed_key_by_its_name() {
        let base = doc("a: 1\n");
        let added_b = doc("a: 1\nb: 2\n");
        let added_z = doc("a: 1\nz: 2\n");
        assert_eq!(
            changed_paths(&base, &added_b),
            BTreeSet::from([path(&["b"])])
        );
        assert_eq!(
            changed_paths(&base, &added_z),
            BTreeSet::from([path(&["z"])])
        );
        assert_eq!(
            changed_paths(&added_z, &base),
            BTreeSet::from([path(&["z"])])
        );
    }

    #[test]
    fn changed_paths_reports_a_scalar_replaced_by_a_mapping_at_its_own_path() {
        let before = doc("a: 1\n");
        let after = doc("a:\n  x: 1\n");
        assert_eq!(
            changed_paths(&before, &after),
            BTreeSet::from([path(&["a"])])
        );
    }
}
