//! No file of this crate may name the browser's popup, sound or permission calls.
//! The search words are built from parts, so this file passes its own search.
//! Not caught: a name put together at run time, or a call made inside a library.

use std::fs;
use std::path::Path;

// Two rules, and a text is flagged when either finds it. Both compare after lower-casing
// and dropping `_` and `-`.

/// Banned anywhere, also inside a longer word.
const PARTS: [&str; 15] = [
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

// The rest are identifiers, taken as whole words.

/// Banned wherever they stand: with a dot, with `::` or bare.
const NAMES: [&str; 9] = [
    concat!("ale", "rt"),
    concat!("conf", "irm"),
    concat!("prom", "pt"),
    concat!("htmlmedia", "element"),
    concat!("geolo", "cation"),
    concat!("getcurrent", "position"),
    concat!("watch", "position"),
    concat!("media", "devices"),
    concat!("getuser", "media"),
];

/// Banned only when called, so that prose may use the words. The last one hides any call.
const CALLS: [&str; 3] = [
    concat!("op", "en"),
    concat!("pl", "ay"),
    concat!("ev", "al"),
];

/// `word` is one identifier and `after` the text behind it.
fn banned(word: &str, after: &str) -> bool {
    NAMES.contains(&word)
        || (CALLS.contains(&word) && after.trim_start().starts_with('('))
        // A function built from text hides any call too.
        || (word == "function" && after.starts_with("::new"))
}

fn flagged(text: &str) -> bool {
    let plain = text.to_lowercase().replace(['_', '-'], "");
    if PARTS.iter().any(|p| plain.contains(p)) {
        return true;
    }
    let mut rest = plain.as_str();
    while let Some(start) = rest.find(char::is_alphanumeric) {
        rest = &rest[start..];
        let end = rest.find(|c: char| !c.is_alphanumeric());
        let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
        if banned(word, after) {
            return true;
        }
        rest = after;
    }
    false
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
        concat!("web_sys::OfflineAudio", "Context::new(1, 2, 3.0)"),
        concat!("new webkitAudio", "Context()"),
        concat!("web_sys::Notifi", "cationOptions::new()"),
        concat!("Notifi", "cationPermission::Granted"),
        concat!("window.show", "ModalDialog(\"a.html\")"),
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
        concat!("let ask = web_sys::Window::ale", "rt;"),
        concat!("window.op", "en('https://example.com')"),
        concat!("window.op", "en_with_url(\"https://example.com\")"),
        concat!("web_sys::window().unwrap().op", "en()"),
        concat!("web_sys::Window::op", "en(&w)"),
        concat!("dialog.show", "Modal()"),
        concat!("dialog.show_", "modal()"),
        concat!("new Audio", "Context()"),
        concat!("web_sys::HtmlAu", "dioElement::new()"),
        concat!("sound.pl", "ay()"),
        concat!("web_sys::HtmlMedia", "Element::pl", "ay(&el)"),
        concat!(
            "navigator().geolo",
            "cation()?.get_current_",
            "position(&cb)"
        ),
        concat!("geo.watch_", "position(&cb)"),
        concat!("navigator.media_", "devices().get_user_", "media()"),
        concat!("js_sys::ev", "al(\"1\")"),
        concat!("js_sys::Func", "tion::n", "ew_with_args(\"a\", \"1\")"),
    ];
    let missed: Vec<&str> = planted.into_iter().filter(|t| !flagged(t)).collect();
    assert!(missed.is_empty(), "not found: {missed:?}");
}

#[test]
fn ordinary_text_is_not_found() {
    let free = [
        "notify the reader in the row; request the feed",
        "the display opens and confirms nothing",
        "an open row, and nothing to play in it (see the note)",
        "replay(); reopen(); display(); is_open(x)",
        "File::create(path); my_function::new(); evaluate(x)",
        "the position of a row on the page; a media type",
    ];
    for text in free {
        assert!(!flagged(text), "{text}");
    }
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
