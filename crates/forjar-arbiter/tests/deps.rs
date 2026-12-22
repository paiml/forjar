//! Dependency allowlist: every direct dependency of every `forjar-arbiter*` crate
//! must be on the list. Read line by line, with no TOML crate, so the check adds
//! no dependency of its own.

use std::fs;
use std::path::Path;

const ALLOWED: &[&str] = &[
    "aprender-contracts-macros",
    "serde",
    "serde_json",
    "serde_yaml_ng",
];

fn unquote(s: &str) -> String {
    s.trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// The package named by an inline `package = "..."` rename, if any.
fn inline_package(value: &str) -> Option<String> {
    let rest = value.split("package").nth(1)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    Some(unquote(rest.split(['"', '\'']).nth(1)?))
}

/// Direct dependency package names declared in a manifest, across every
/// `*dependencies` table, `target.<cfg>.*` tables and `[dependencies.NAME]` tables.
fn direct_deps(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // Some(true): inside a plain dependency table. Some(false): inside `[dependencies.NAME]`.
    let mut table: Option<bool> = None;
    for line in text.lines().map(str::trim) {
        if let Some(inner) = line.strip_prefix('[') {
            table = None;
            let segs: Vec<&str> = inner.trim_end_matches(']').split('.').collect();
            if let Some(i) = segs.iter().position(|s| s.ends_with("dependencies")) {
                if i + 1 == segs.len() {
                    table = Some(true);
                } else {
                    out.push(unquote(segs[i + 1]));
                    table = Some(false);
                }
            }
        } else if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            match table {
                Some(true) => {
                    let name = unquote(key.split('.').next().unwrap_or(key));
                    out.push(inline_package(value).unwrap_or(name));
                }
                Some(false) if key == "package" => {
                    if let Some(last) = out.last_mut() {
                        *last = unquote(value);
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn disallowed(text: &str) -> Vec<String> {
    direct_deps(text)
        .into_iter()
        .filter(|d| !ALLOWED.contains(&d.as_str()))
        .collect()
}

#[test]
fn dependency_allowlist_holds() {
    // Read at run time: a shared target folder must check this checkout, not another.
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let crates = Path::new(&manifest).join("..");
    let mut checked = 0;
    let mut bad = Vec::new();
    for entry in fs::read_dir(&crates).expect("crates dir") {
        let dir = entry.expect("entry").path();
        let named = dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("forjar-arbiter"));
        let manifest = dir.join("Cargo.toml");
        if !named || !manifest.is_file() {
            continue;
        }
        checked += 1;
        let text = fs::read_to_string(&manifest).expect("manifest");
        for dep in disallowed(&text) {
            bad.push(format!("{}: {dep}", dir.display()));
        }
    }
    assert!(checked >= 1, "no forjar-arbiter manifest was read");
    assert!(bad.is_empty(), "unlisted direct dependencies: {bad:?}");
}

#[test]
fn planted_manifest_names_every_unlisted_form() {
    let planted = r#"
[package]
name = "x"

[dependencies]
sneaky-plain = "1"
serde.workspace = true

[dev-dependencies]
renamed = { package = "reqwest", version = "1" }

[build-dependencies.tabled]
version = "2"

[target.'cfg(unix)'.dependencies]
unix-only = "1"

[target.'cfg(unix)'.dependencies.hidden]
package = "hiddenpkg"
version = "1"

[lints]
workspace = true
"#;
    let bad = disallowed(planted);
    for name in [
        "sneaky-plain",
        "reqwest",
        "tabled",
        "unix-only",
        "hiddenpkg",
    ] {
        assert!(bad.iter().any(|b| b == name), "{name} not flagged: {bad:?}");
    }
    assert!(!bad.iter().any(|b| b == "serde"), "listed crate flagged");
    assert!(
        !bad.iter().any(|b| b == "hidden"),
        "rename not seen through"
    );
}
