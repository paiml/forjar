use super::*;
use std::path::{Path, PathBuf};

fn entry(path: &str, kind: EntryKind) -> WalkEntry {
    let path = PathBuf::from(path);
    WalkEntry {
        parent: path.parent().map(Path::to_path_buf).unwrap_or_default(),
        path,
        dev: 1,
        ino: 2,
        allocated_bytes: 0,
        logical_bytes: 0,
        nlink: 1,
        mtime: 0,
        uid: 1000,
        kind,
    }
}

fn matches(query: &str, e: &WalkEntry) -> bool {
    Query::parse(query).unwrap().matches(e)
}

#[test]
fn terms_that_are_not_understood_are_refused_by_name() {
    for bad in [
        "size>1G",
        "age<7d",
        "owner:root",
        "name:",
        "name>x",
        "kind>file",
    ] {
        let err = Query::parse(&format!("notes {bad}")).unwrap_err();
        assert!(err.message().contains(bad), "{bad}: {err}");
    }
    let kind = Query::parse("kind:weird").unwrap_err();
    assert!(kind.message().contains("kind must be"), "{kind}");
}

#[test]
fn a_name_value_may_hold_the_separator_characters() {
    let e = entry("/d/a:b<c", EntryKind::File);
    assert!(matches("name:a:b<c", &e));
    assert!(!matches("name:a:b<d", &e));
}

#[test]
fn kind_terms_match_only_their_kind_and_print_the_same_word() {
    let kinds = [
        ("file", EntryKind::File),
        ("dir", EntryKind::Dir),
        ("symlink", EntryKind::Symlink),
        ("store", EntryKind::OpaqueStore),
    ];
    for (word, kind) in kinds {
        assert_eq!(kind_name(kind), word);
        for (_, other) in kinds {
            let hit = matches(&format!("kind:{word}"), &entry("/d/x", other));
            assert_eq!(hit, kind == other, "kind:{word} against {other:?}");
        }
    }
    assert_eq!(kind_name(EntryKind::Other), "other");
}

#[test]
fn name_and_bare_word_match_the_file_name_in_any_letter_case() {
    let e = entry("/home/u/Docs/Notes.txt", EntryKind::File);
    assert!(matches("name:NOTES", &e) && matches("NoTeS.TXT", &e));
    assert!(!matches("name:docs", &e), "a folder above is not the name");
    assert!(!matches("zebra", &e));
}

#[test]
fn every_term_must_hold_and_an_empty_query_is_refused() {
    let e = entry("/d/notes.txt", EntryKind::File);
    assert!(matches("kind:file name:notes txt", &e));
    assert!(!matches("kind:dir name:notes", &e));
    assert!(!matches("kind:file zebra", &e));
    assert!(Query::parse("  ")
        .unwrap_err()
        .message()
        .contains("empty query"));
}
