//! GH-1338: a contract's `reference:` / `references:` entry names a repo path.
//!
//! `src/resources/overlay_interface.rs` became `src/resources/overlay_interface/mod.rs`,
//! and `contracts/overlay-interface-v1.yaml` kept pointing at the old file. Nothing
//! read those entries, so the contract cited a path that no longer existed and no
//! check noticed. This test resolves every `reference:` value and every
//! `references:` list item whose leading token is a repo path under `src/` or
//! `docs/`, at any depth in every `contracts/*.yaml`.
//!
//! Entries that start with anything else (`issue:`, `paiml/infra ...`, prose) are
//! out of scope by design: they do not name a file in this tree.

use std::path::{Path, PathBuf};

/// Collect every string under a `reference` key (scalar) or a `references` key
/// (sequence of strings), at any depth.
fn collect(node: &serde_yaml_ng::Value, out: &mut Vec<String>) {
    match node {
        serde_yaml_ng::Value::Mapping(map) => {
            for (key, value) in map {
                match (key.as_str(), value) {
                    (Some("reference"), serde_yaml_ng::Value::String(s)) => out.push(s.clone()),
                    (Some("references"), serde_yaml_ng::Value::Sequence(items)) => {
                        out.extend(items.iter().filter_map(|i| i.as_str().map(str::to_string)));
                    }
                    _ => {}
                }
                collect(value, out);
            }
        }
        serde_yaml_ng::Value::Sequence(items) => items.iter().for_each(|i| collect(i, out)),
        _ => {}
    }
}

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn contract_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(repo_root().join("contracts"))
        .expect("contracts/ must exist")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        .collect();
    files.sort();
    files
}

#[test]
fn reference_paths_resolve() {
    let mut checked = 0usize;
    let mut dangling = Vec::new();
    for path in contract_files() {
        let text = std::fs::read_to_string(&path).expect("readable contract");
        let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(&text).expect("contract parses");
        let mut refs = Vec::new();
        collect(&doc, &mut refs);
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        for entry in refs {
            let Some(token) = entry.split_whitespace().next() else {
                continue;
            };
            if !(token.starts_with("src/") || token.starts_with("docs/")) {
                continue;
            }
            checked += 1;
            if !repo_root().join(token).exists() {
                dangling.push(format!("{name}: {token}"));
            }
        }
    }
    // Vacuity guard: the corpus has repo-path references; finding none means the
    // walker is not reading them.
    assert!(
        checked > 0,
        "no src/ or docs/ reference entries found in contracts/"
    );
    assert!(
        dangling.is_empty(),
        "{} contract reference(s) name a path that does not exist:\n{}",
        dangling.len(),
        dangling.join("\n")
    );
}
