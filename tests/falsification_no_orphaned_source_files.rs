//! GH-292: a `.rs` file checked into `src/` that rustc never compiles.
//!
//! Nothing in the build or the test suite asserted that a source file is
//! reachable from the crate root. rustc compiles only what a `mod`, a
//! `#[path]` or an `include!` names, so a file that loses — or never gains —
//! its declaration goes silently dark: it stops being type-checked, it stops
//! being linted, and if it holds tests they stop running. It still counts as
//! source to every reader and to every external tool.
//!
//! Three files were in that state on main:
//!
//! * `src/cli/commands/status_args_ext.rs` — a bare struct-body fragment left
//!   by a mechanical file split. It does not parse as Rust at all
//!   (`visibility 'pub' is not followed by an item`), which is how the sweep
//!   in GH-292 found it. Every one of its 101 fields already existed in
//!   `status_args.rs`.
//! * `src/core/planner/tests_proof_obligation.rs` — 12 tests superseded by the
//!   28 in `tests_proof_cov.rs`, which IS declared.
//! * `src/core/planner/tests_sat_deps_b.rs` — 10 tests on the SAT solver added
//!   by a commit whose message claimed SAT-solver coverage. The `mod` line was
//!   never written, so that coverage was never delivered.
//!
//! And two more were the same file compiled twice: `tests_container_b.rs` and
//! `tests_container_c.rs` under `src/transport/` were byte-identical, both
//! declared, so eleven container tests built and ran twice per `cargo test`
//! while looking like twenty-two.
//!
//! The reachability rule below is deliberately exact rather than convenient.
//! A naive "grep the whole tree for the stem" is too loose and a naive
//! "only look at the sibling mod.rs" reports nine false positives, because
//! this crate legitimately uses all three declaration forms: `mod x;` in a
//! sibling `mod.rs`, `#[path = "x.rs"]` from an arbitrary sibling, and an
//! `include!` chain (`src/cli/mod.rs` hides roughly 250 `mod` lines behind
//! three `mod_test_decl*.rs` fragments). All three are honoured here.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// File stems that are declaration sites themselves, not declared items.
const ROOT_STEMS: &[&str] = &["mod", "lib", "main"];

fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Every `.rs` file under `root`, recursively.
///
/// `.pmat` is skipped: pmat leaves an analysis cache on disk under `src/`
/// which is not source and is not git-tracked.
fn rs_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.filter_map(Result::ok) {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n == ".pmat") {
                    continue;
                }
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// The `x.rs` targets of every `include!("x.rs")` in `text`.
fn include_targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for chunk in text.split("include!(").skip(1) {
        let Some(rest) = chunk.trim_start().strip_prefix('"') else {
            continue;
        };
        let Some(end) = rest.find('"') else { continue };
        out.push(rest[..end].to_string());
    }
    out
}

/// `path`'s text with every `include!` expanded, transitively.
///
/// Load-bearing: without it `src/cli/` reports ~250 false orphans, because the
/// `mod` lines that declare them live in files reached only by `include!`.
fn read_expanded(path: &Path) -> String {
    let mut text = String::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        if seen.contains(&p) {
            continue;
        }
        let Ok(body) = std::fs::read_to_string(&p) else {
            continue;
        };
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        for target in include_targets(&body) {
            stack.push(dir.join(target));
        }
        seen.push(p);
        text.push_str(&body);
        text.push('\n');
    }
    text
}

/// Collect every `mod <stem>;` or `mod <stem> {` stem in `text`.
fn collect_mod_stems(text: &str, stems: &mut HashSet<String>) {
    for chunk in text.split("mod ").skip(1) {
        let ident: String = chunk
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let rest = &chunk[ident.len()..];
        if !ident.is_empty() && (rest.starts_with(';') || rest.starts_with(" {")) {
            stems.insert(ident);
        }
    }
}

/// Collect every `"<stem>.rs"` stem (`#[path = "..."]` / `include!("...")`) in `text`.
fn collect_quoted_rs_stems(text: &str, stems: &mut HashSet<String>) {
    let mut i = 0;
    while let Some(rel) = text[i..].find(".rs\"") {
        let end = i + rel;
        if let Some(q) = text[..end].rfind('"') {
            let candidate = &text[q + 1..end];
            // A bare `"<stem>.rs"` only: a path such as `"other/x.rs"` names a
            // file elsewhere and must not vouch for a sibling `x.rs`.
            if !candidate.is_empty() && !candidate.contains(['\n', '/']) {
                stems.insert(candidate.to_string());
            }
        }
        i = end + 4;
    }
}

/// Extract every module stem declared in `text` via `mod <stem>;`,
/// `mod <stem> {`, or `"<stem>.rs"` (`#[path = "..."]` / `include!("...")`).
fn extract_declared_stems(text: &str) -> HashSet<String> {
    let mut stems = HashSet::new();
    collect_mod_stems(text, &mut stems);
    collect_quoted_rs_stems(text, &mut stems);
    stems
}

/// For `dir`, map each declared stem to the set of parent files (every `.rs`
/// file in `dir` plus `dir.rs` if present) whose transitive `include!`
/// expansion declares that stem.
fn dir_declarers(dir: &Path) -> HashMap<String, HashSet<PathBuf>> {
    let mut parents: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "rs"))
        .collect();
    let as_file = dir.with_extension("rs");
    if as_file.is_file() {
        parents.push(as_file);
    }
    parents.sort();
    let mut by_stem: HashMap<String, HashSet<PathBuf>> = HashMap::new();
    for parent in parents {
        let expanded = read_expanded(&parent);
        for stem in extract_declared_stems(&expanded) {
            by_stem.entry(stem).or_default().insert(parent.clone());
        }
    }
    by_stem
}

fn is_declared_by_other(
    declarers: &HashMap<String, HashSet<PathBuf>>,
    stem: &str,
    candidate: &Path,
) -> bool {
    declarers
        .get(stem)
        .is_some_and(|set| set.iter().any(|p| p != candidate))
}

#[test]
fn every_source_file_is_declared_by_its_parent_module() {
    let src = src_dir();
    let mut cache: HashMap<PathBuf, HashMap<String, HashSet<PathBuf>>> = HashMap::new();
    let mut orphans = Vec::new();

    for path in rs_files(&src) {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        if ROOT_STEMS.contains(&stem.as_ref()) {
            continue;
        }
        let dir = path.parent().expect("a file has a parent").to_path_buf();
        let declarers = cache
            .entry(dir.clone())
            .or_insert_with(|| dir_declarers(&dir));
        if is_declared_by_other(declarers, &stem, &path) {
            continue;
        }
        orphans.push(format!(
            "{} is compiled by nothing — no `mod {stem};`, `#[path]` or \
             `include!` in {}",
            path.display(),
            dir.display()
        ));
    }

    assert!(
        orphans.is_empty(),
        "source files in src/ that rustc never sees. They are not linted, not \
         type-checked, and any tests in them do not run — declare them or \
         delete them:\n  {}",
        orphans.join("\n  ")
    );
}

#[test]
fn self_mention_does_not_declare_an_orphan() {
    let tmp = tempfile::tempdir().unwrap();
    let orphan = tmp.path().join("ghost.rs");
    std::fs::write(&orphan, "// mod ghost; \"ghost.rs\"\n").unwrap();
    let sibling = tmp.path().join("mod.rs");
    std::fs::write(&sibling, "mod alive;\n").unwrap();
    let alive = tmp.path().join("alive.rs");
    std::fs::write(&alive, "pub fn ok() {}\n").unwrap();

    let declarers = dir_declarers(tmp.path());
    assert!(!is_declared_by_other(&declarers, "ghost", &orphan));
    assert!(is_declared_by_other(&declarers, "alive", &alive));
}

#[test]
fn there_are_source_files_to_check() {
    // Guards the guard. If the walk above ever matched nothing — a renamed
    // directory, a broken `read_dir` — every orphan would pass by not being
    // looked at, which is the exact vacuous-green shape GH-292 is about.
    let n = rs_files(&src_dir()).len();
    assert!(
        n > 1000,
        "expected the src/ walk to find over a thousand .rs files, found {n} \
         — the walk is broken, not the tree"
    );
}

#[test]
fn no_two_source_files_are_byte_identical() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut seen: HashMap<Vec<u8>, PathBuf> = HashMap::new();
    let mut twins = Vec::new();

    let mut all = rs_files(&root.join("src"));
    all.extend(rs_files(&root.join("tests")));
    for path in all {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Some(first) = seen.insert(bytes, path.clone()) {
            twins.push(format!("{} == {}", first.display(), path.display()));
        }
    }

    assert!(
        twins.is_empty(),
        "these files are byte-identical. If both are declared the same tests \
         build and run twice while the count reads as twice the coverage; if \
         one is not, it is dead weight. Keep one:\n  {}",
        twins.join("\n  ")
    );
}

#[test]
fn path_into_another_dir_does_not_declare_same_stem_sibling() {
    // `#[path = "other/x.rs"]` names a different file. It must not vouch for
    // a sibling `x.rs` in the declaring directory.
    let tmp = tempfile::tempdir().unwrap();
    let decl = tmp.path().join("mod.rs");
    std::fs::write(&decl, "#[path = \"other/x.rs\"]\nmod y;\n").unwrap();
    let sibling = tmp.path().join("x.rs");
    std::fs::write(&sibling, "pub fn orphan() {}\n").unwrap();

    let declarers = dir_declarers(tmp.path());
    assert!(!is_declared_by_other(&declarers, "x", &sibling));
}

#[test]
fn non_ascii_module_name_is_declared() {
    // Rust accepts non-ASCII identifiers, so `mod é;` declares `é.rs`.
    let tmp = tempfile::tempdir().unwrap();
    let decl = tmp.path().join("mod.rs");
    std::fs::write(&decl, "mod é;\n").unwrap();
    let file = tmp.path().join("é.rs");
    std::fs::write(&file, "pub fn ok() {}\n").unwrap();

    let declarers = dir_declarers(tmp.path());
    assert!(is_declared_by_other(&declarers, "é", &file));
}
