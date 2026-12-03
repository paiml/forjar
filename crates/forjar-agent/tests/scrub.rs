//! Scrub test: fails if src/ or Cargo.toml holds private names or secrets.

use std::fs;
use std::path::Path;

// Patterns that must never appear in a public crate. Token shapes, home paths, fleet host names.
const DENY: &[&str] = &[
    "ghp_",
    "github_pat_",
    "/home/noah",
    "/mnt/nvme-raid0",
    "gh-app-token",
    "pmat-cop",
    "aprender-cd",
    "infra-6a",
    "forjar-cop",
    "arbiter-cop",
];

fn scan(dir: &Path, hits: &mut Vec<String>) {
    for entry in fs::read_dir(dir).expect("read_dir") {
        let p = entry.expect("entry").path();
        if p.is_dir() {
            scan(&p, hits);
        } else if p.extension().map_or(false, |e| e == "rs" || e == "toml") {
            let text = fs::read_to_string(&p).unwrap_or_default();
            for pat in DENY {
                if text.contains(pat) {
                    hits.push(format!("{}: {}", p.display(), pat));
                }
            }
        }
    }
}

#[test]
fn no_private_names_in_crate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut hits = Vec::new();
    scan(&root.join("src"), &mut hits);
    let manifest = root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap_or_default();
    for pat in DENY {
        if text.contains(pat) {
            hits.push(format!("Cargo.toml: {pat}"));
        }
    }
    assert!(hits.is_empty(), "private names found: {hits:?}");
}
