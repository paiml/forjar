//! Scrub test: fails if the crate holds private names, paths or secrets.
//!
//! Scans `.rs`, `.toml`, `.md`, `.json` and `.yaml` files under the crate, skipping `tests/`.
//! The `tests/` directory is skipped on purpose: this file names shapes in its fixtures.
//! Patterns are SHAPES, not names: token prefixes, any `/home/<user>` or `/mnt/<x>` path,
//! a `<word>-cop` session name, and a `<word>-<2 hex>` session name.

use std::fs;
use std::path::{Path, PathBuf};

/// Token prefixes, built from parts so this file does not contain them.
fn token_prefixes() -> [String; 2] {
    [
        concat!("gh", "p_").to_string(),
        concat!("github", "_pat_").to_string(),
    ]
}

/// True when `prefix` is followed by a path segment (a user or a mount name).
fn prefixed_segment(text: &str, prefix: &str) -> bool {
    text.match_indices(prefix).any(|(i, _)| {
        text[i + prefix.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// True when a `<word>-cop` or `<word>-<2 hex digits>` session shape occurs.
fn session_shape(text: &str) -> bool {
    let b = text.as_bytes();
    let cop = text.match_indices("-cop").any(|(i, _)| {
        i > 0
            && b[i - 1].is_ascii_alphanumeric()
            && b.get(i + 4).is_none_or(|c| !c.is_ascii_alphanumeric())
    });
    let hex = (1..b.len().saturating_sub(2)).any(|i| {
        b[i] == b'-'
            && b[i - 1].is_ascii_alphabetic()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
            && b.get(i + 3).is_none_or(|c| !c.is_ascii_alphanumeric())
    });
    cop || hex
}

/// True when the word `ORDER` (on a word boundary) is followed by a space and a number.
fn order_shape(text: &str) -> bool {
    let word = concat!("ORD", "ER");
    text.match_indices(word).any(|(i, _)| {
        let boundary = i == 0 || !text.as_bytes()[i - 1].is_ascii_alphanumeric();
        let after = &text[i + word.len()..];
        boundary
            && after
                .strip_prefix(' ')
                .and_then(|r| r.chars().next())
                .is_some_and(|c| c.is_ascii_digit())
    })
}

/// The private shapes found in `text`, by kind.
fn shapes_in(text: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    if token_prefixes().iter().any(|t| text.contains(t.as_str())) {
        found.push("token");
    }
    if prefixed_segment(text, "/home/") {
        found.push("home path");
    }
    if prefixed_segment(text, "/mnt/") {
        found.push("mount path");
    }
    if session_shape(text) {
        found.push("session name");
    }
    if order_shape(text) {
        found.push("order id");
    }
    found
}

/// File extensions whose text is scanned for private shapes.
const SCANNED: [&str; 5] = ["rs", "toml", "md", "json", "yaml"];

/// Scans `dir` recursively, skipping `tests/` and `target/`, and records each shape hit.
fn scan(dir: &Path, hits: &mut Vec<String>) {
    for entry in fs::read_dir(dir).expect("read_dir") {
        let p = entry.expect("entry").path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            if name != "tests" && name != "target" {
                scan(&p, hits);
            }
            continue;
        }
        let scanned = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SCANNED.contains(&e));
        if scanned {
            let text = fs::read_to_string(&p).unwrap_or_default();
            for kind in shapes_in(&text) {
                hits.push(format!("{}: {kind}", p.display()));
            }
        }
    }
}

#[test]
fn no_private_names_in_crate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut hits = Vec::new();
    scan(root, &mut hits);
    assert!(hits.is_empty(), "private shapes found: {hits:?}");
}

#[test]
fn fixture_scan_flags_planted_shapes_in_md_and_rs() {
    let dir: PathBuf = std::env::temp_dir().join(format!("scrub-fixture-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("planted.md"), "work in /home/alice/src\n").expect("write");
    fs::write(dir.join("cop.rs"), "// owned by fixture-cop\n").expect("write");
    fs::write(
        dir.join("token.md"),
        "key ghp_abcdefghijklmnopqrstuvwxyz0123456789\n",
    )
    .expect("write");
    fs::write(
        dir.join("order.rs"),
        format!("// see {} 210\n", concat!("ORD", "ER")),
    )
    .expect("write");
    fs::write(dir.join("clean.md"), "# nothing private here\n").expect("write");
    let mut hits = Vec::new();
    scan(&dir, &mut hits);
    let _ = fs::remove_dir_all(&dir);
    assert!(
        hits.iter().any(|h| h.contains("planted.md")),
        "home path in .md not flagged: {hits:?}"
    );
    assert!(
        hits.iter().any(|h| h.contains("cop.rs")),
        "cop-shaped name in .rs not flagged: {hits:?}"
    );
    assert!(
        hits.iter().any(|h| h.contains("token.md")),
        "token in .md not flagged: {hits:?}"
    );
    assert!(
        hits.iter().any(|h| h.contains("order.rs")),
        "internal order id not flagged: {hits:?}"
    );
    assert!(
        !hits.iter().any(|h| h.contains("clean.md")),
        "clean file flagged: {hits:?}"
    );
}
