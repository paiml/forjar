//! Unit tests of which files count: `contracts/shell-growth-v1.yaml`.

use super::*;

#[test]
fn a_last_line_without_a_newline_counts() {
    assert_eq!(line_count(b""), 0);
    assert_eq!(line_count(b"a"), 1);
    assert_eq!(line_count(b"a\n"), 1);
    assert_eq!(line_count(b"a\r\nb"), 2);
    assert_eq!(line_count(b"\0\n\xff\n\0"), 3);
}

#[test]
fn a_shell_shebang_is_read_from_the_first_line() {
    for yes in [
        "#!/bin/sh",
        "#! /bin/bash -eu\r\nx",
        "#!/usr/bin/env zsh",
        "#!/usr/bin/env -S dash -e",
        "#!/usr/bin/env -i -u HOME LANG=C bash",
    ] {
        assert!(shell_shebang(yes.as_bytes()), "{yes:?}");
    }
    for no in [
        "",
        "#!",
        "#!/usr/bin/env python3",
        "#!/usr/bin/fish",
        "echo\n#!/bin/sh",
    ] {
        assert!(!shell_shebang(no.as_bytes()), "{no:?}");
    }
}

#[test]
fn only_sh_bash_and_extensionless_names_are_candidates() {
    assert_eq!(candidate(b"a/b.sh"), Some(Kind::Named));
    assert_eq!(candidate(b"x y.bash"), Some(Kind::Named));
    assert_eq!(candidate(b"a.d/run"), Some(Kind::NeedsShebang));
    assert_eq!(candidate(b".profile"), Some(Kind::NeedsShebang));
    assert_eq!(candidate(b"a.py"), None);
}
