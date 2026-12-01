//! Contract `reference:` / `references:` entries that name a repo path under
//! `src/` or `docs/` must point at a file that exists.
//!
//! Companion to falsification_contract_citations_resolve.rs, which resolves the
//! citation keys (`falsification_tests[].test`, `proof_obligations[]...`) and
//! deliberately leaves free prose alone. These `reference` entries are the
//! human-facing pointers; a rename of the handler leaves them dangling without
//! any other test noticing (overlay_interface.rs became a directory).
//!
//! Usage: cargo test --test contract_citations_resolve

#[path = "common/contract_citations.rs"]
mod citations;
use citations::{contract_files, repo_root};

use serde_yaml_ng::Value;

/// The repo-relative path a reference entry names, if it names one under
/// `src/` or `docs/`. Takes the first whitespace-separated token (entries carry
/// trailing prose after " — "), then drops any `::symbol` or `:line` suffix.
fn leading_path(entry: &str) -> Option<&str> {
    let token = entry.split_whitespace().next()?;
    let path = token.split("::").next()?.split(':').next()?;
    (path.starts_with("src/") || path.starts_with("docs/")).then_some(path)
}

/// Walk the YAML tree and collect (yaml trail, entry) for every `reference`
/// string and every `references` sequence item.
fn collect(node: &Value, trail: &str, out: &mut Vec<(String, String)>) {
    match node {
        Value::Mapping(map) => {
            for (k, v) in map {
                let key = k.as_str().unwrap_or("");
                let here = format!("{trail}.{key}");
                match (key, v) {
                    ("reference", Value::String(s)) => out.push((here.clone(), s.clone())),
                    ("references", Value::Sequence(items)) => {
                        for item in items {
                            if let Some(s) = item.as_str() {
                                out.push((here.clone(), s.to_string()));
                            }
                        }
                    }
                    _ => {}
                }
                collect(v, &here, out);
            }
        }
        Value::Sequence(items) => {
            for (i, item) in items.iter().enumerate() {
                collect(item, &format!("{trail}[{i}]"), out);
            }
        }
        _ => {}
    }
}

#[test]
fn leading_path_strips_prose_and_symbol() {
    assert_eq!(
        leading_path("src/resources/overlay_interface.rs — handler"),
        Some("src/resources/overlay_interface.rs")
    );
    assert_eq!(
        leading_path("src/core/parser/x.rs::validate_ip"),
        Some("src/core/parser/x.rs")
    );
    assert_eq!(
        leading_path("src/cli/fleet_ops.rs:136 — slice::chunks"),
        Some("src/cli/fleet_ops.rs")
    );
    assert_eq!(leading_path("docs/audits/a.md"), Some("docs/audits/a.md"));
    assert_eq!(leading_path("issue: https://github.com/x"), None);
    assert_eq!(
        leading_path("paiml/infra docs/audits/a.md — external"),
        None
    );
    assert_eq!(leading_path("tests/falsification_x.rs"), None);
}

#[test]
fn reference_paths_resolve() {
    let root = repo_root();
    let mut checked = 0usize;
    let mut dangling = Vec::new();
    for file in contract_files() {
        let text = std::fs::read_to_string(&file).expect("readable contract");
        let doc: Value = serde_yaml_ng::from_str(&text).expect("contract parses as YAML");
        let mut refs = Vec::new();
        collect(&doc, "", &mut refs);
        for (trail, entry) in refs {
            if let Some(path) = leading_path(&entry) {
                checked += 1;
                if !root.join(path).exists() {
                    dangling.push(format!("{}:{trail} -> {path}", file.display()));
                }
            }
        }
    }
    assert!(
        checked > 0,
        "no src/ or docs/ reference found: the walker is blind"
    );
    assert!(
        dangling.is_empty(),
        "dangling contract references:\n{}",
        dangling.join("\n")
    );
}
