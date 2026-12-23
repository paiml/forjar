//! Spec test 15: no file of this crate may name the browser's popup, sound or permission calls.
//! The search words are built from parts, so this file passes its own search.
//! Not caught: a call whose name is assembled at run time or from parts, as here.

use std::fs;
use std::path::Path;

/// Compared after lower-casing and dropping `_` and `-`.
const WORDS: [&str; 15] = [
    concat!("notifi", "cation"),
    concat!("request", "permission"),
    concat!("push", "manager"),
    concat!("ale", "rt("),
    concat!("ale", "rtwith"),
    concat!("conf", "irm("),
    concat!("conf", "irmwith"),
    concat!("prom", "pt("),
    concat!("prom", "ptwith"),
    concat!("window.", "open"),
    concat!("openwith", "url"),
    concat!("show", "modal"),
    concat!("audio", "context"),
    concat!("html", "audio"),
    concat!(".pl", "ay("),
];

fn flagged(text: &str) -> bool {
    let plain = text.to_lowercase().replace(['_', '-'], "");
    WORDS.iter().any(|w| plain.contains(w))
}

/// Files under `dir` that are flagged, and how many files were read. The build folder
/// directly under `dir` is not the crate's source and is not read.
fn scan(dir: &Path, bad: &mut Vec<String>) -> usize {
    walk(dir, Some(&dir.join("target")), bad)
}

fn walk(dir: &Path, skip: Option<&Path>, bad: &mut Vec<String>) -> usize {
    let mut read = 0;
    for entry in fs::read_dir(dir).expect("readable folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            if Some(path.as_path()) != skip {
                read += walk(&path, skip, bad);
            }
            continue;
        }
        read += 1;
        if flagged(&String::from_utf8_lossy(
            &fs::read(&path).expect("readable file"),
        )) {
            bad.push(path.display().to_string());
        }
    }
    read
}

#[test]
fn the_crate_never_asks_to_interrupt() {
    let mut bad = Vec::new();
    let read = scan(Path::new(env!("CARGO_MANIFEST_DIR")), &mut bad);
    assert!(read >= 5, "only {read} files read");
    assert!(bad.is_empty(), "popup or permission call named in {bad:?}");
}

#[test]
fn planted_faults_are_found() {
    let planted = [
        concat!("web_sys::Notifi", "cation::new(\"red\")"),
        concat!("Notifi", "cation::request_", "permission()"),
        concat!("new Notifi", "cation('red')"),
        concat!("Notifi", "cation.request", "Permission()"),
        concat!("features = [\"Notifi", "cation\"]"),
        concat!("registration.show_notifi", "cation(title)"),
        concat!("registration.push_", "manager()"),
        concat!("ale", "rt('red')"),
        concat!("window.ale", "rt_with_message(\"red\")"),
        concat!("conf", "irm('go?')"),
        concat!("window.conf", "irm_with_message(\"go?\")"),
        concat!("prom", "pt('name?')"),
        concat!("window.prom", "pt_with_message(\"name?\")"),
        concat!("window.op", "en('https://example.com')"),
        concat!("window.op", "en_with_url(\"https://example.com\")"),
        concat!("dialog.show", "Modal()"),
        concat!("dialog.show_", "modal()"),
        concat!("new Audio", "Context()"),
        concat!("web_sys::HtmlAu", "dioElement::new()"),
        concat!("sound.pl", "ay()"),
    ];
    for text in planted {
        assert!(flagged(text), "{text}");
    }
    assert!(!flagged("notify the reader in the row; request the feed"));
    assert!(!flagged("the display opens and confirms nothing"));
}

#[test]
fn a_planted_file_in_a_subfolder_is_found() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("planted-popup");
    fs::create_dir_all(dir.join("src")).expect("planted folder");
    fs::write(dir.join("src/a.rs"), concat!("Notifi", "cation")).expect("planted file");
    let mut bad = Vec::new();
    assert_eq!(scan(&dir, &mut bad), 1);
    assert_eq!(bad.len(), 1);
}

#[test]
fn only_the_build_folder_at_the_top_is_skipped() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("planted-target");
    fs::create_dir_all(dir.join("target")).expect("build folder");
    fs::create_dir_all(dir.join("src/target")).expect("source folder");
    for file in ["target/built", "src/target/a.rs"] {
        fs::write(dir.join(file), concat!("Notifi", "cation")).expect("planted file");
    }
    let mut bad = Vec::new();
    assert_eq!(scan(&dir, &mut bad), 1, "{bad:?}");
    assert!(bad[0].ends_with("a.rs"), "{bad:?}");
}
