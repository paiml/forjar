//! Unit tests of which files count: `contracts/shell-growth-v1.yaml`.

use super::*;

#[test]
fn a_shell_shebang_is_read_from_the_first_line() {
    for yes in [
        "#!/bin/sh",
        "#! /bin/bash -eu\r\nx",
        "#!/usr/bin/env zsh",
        "#!/usr/bin/env -S dash -e",
        "#!/usr/bin/env -i -u HOME LANG=C bash",
        "#!/usr/bin/env -Sbash -e",
        "#!/usr/bin/env -vS bash",
        "#!/usr/bin/env -S-i bash",
        "#!/usr/bin/env -S --unset FOO bash",
        "#!/usr/bin/env -iu FOO bash",
        "#!/usr/bin/env --split-string=bash",
        "#!/usr/bin/env --split \"bash\" -e",
        "#!/usr/bin/env -Sbash\\_-e",
        "#!/usr/bin/env -S FOO=\"a b\" bash",
        "#!/usr/bin/env -S 'ba'sh",
        "#!/usr/bin/env -S bash${X}",
        "#!/usr/bin/env -S b${X}ash",
        "#!/usr/bin/env -S s${X}h",
        "#!/usr/bin/env -S d${X}ash",
        "#!/usr/bin/env -S zs${X}h",
        "#!/usr/bin/env --split-string=b${X}ash",
        "#!/usr/bin/env -S \"b${X}ash\"",
        "#!/usr/bin/env -S -Sb\\\"ash\\\"",
        "#!/usr/bin/env -S -Sb\\'ash\\'",
        "#!/usr/bin/env -S -Sb\\${X}ash",
        "#!/usr/bin/env -S --split-string=b\\\"ash\\\"",
        "#!/usr/bin/env -S env -S b\\\"ash\\\"",
        "#!/usr/bin/env -S A=b B=ash env -S \\${A}\\${B}",
        "#!/usr/bin/env -S ${SHELL}",
        "#!/bin/rbash",
        "#!/bin/busybox sh",
        "#!/bin/busybox ash",
        "#!/bin/BASH",
        "#!/usr/bin/ENV BASH",
        "#!/usr/bin/env -S -- /bin/bash",
        "#!/usr/bin/env -S\\_bash",
        "#!/usr/bin/env -S\\tbash",
        "#!/usr/bin/env -S\\vbash -e",
        "#!/usr/bin/env --split-string=\\_bash",
        "#!/usr/bin/env -S bash\\c",
        "#!/usr/bin/env -S sh\\cfoo",
        "#!/usr/bin/env --split-string=bash\\c",
        "#!/usr/bin/env -SBASH",
        "#!/usr/bin/env -SSH",
        "#!/usr/bin/env -SDASH",
        "#!/usr/bin/env -SZSH",
        "#!/usr/bin/env -SRBASH",
        "#!/usr/bin/env -SASH",
        "#!/usr/bin/env -vSBASH",
        "#!/usr/bin/env -S busybox ash",
        "#!/usr/bin/nice bash",
        "#!/usr/bin/nohup sh",
        "#!/usr/bin/setsid dash",
        "#!/usr/bin/linux64 bash",
        "#!/usr/bin/unshare bash",
        "#!/usr/bin/ionice bash",
        "#!/usr/bin/time bash",
        "#!/bin/toybox sh",
        "#!/bin/busybox hush",
        "#!/usr/bin/nice -- bash",
        "#!/usr/bin/nice -n 0 bash",
        "#!/usr/bin/nohup -- sh",
        "#!/usr/bin/setsid -w bash",
        "#!/usr/bin/nice /usr/bin/env bash",
        "#!/bin/busybox env sh",
        "#!/usr/bin/nice nohup bash",
        "#!/lib64/ld-linux-x86-64.so.2 /bin/bash",
        "#!/usr/bin/x86_64 /bin/bash",
        "#!/bin/sh.distrib",
        "#!/bin/bash-static",
        "#!/bin/bash\0x",
        "#!/usr/bin/env bash\0x",
    ] {
        assert!(shell_shebang(yes.as_bytes()), "{yes:?}");
    }
    for no in [
        "",
        "#!",
        "#!/usr/bin/env python3",
        "#!/usr/bin/python3 -u script.py",
        "#!/usr/bin/env -uSHELL -S python3 run.sh",
        "#!/usr/bin/env -u MySsh python3",
        "#!/usr/bin/env -uMySsh python3",
        "#!/usr/bin/nice python3",
        "#!/usr/bin/nohup python3",
        "#!/usr/bin/setsid python3",
        "#!/bin/busybox awk",
        "#!/usr/bin/env nix-shell",
        "#!/usr/bin/fish",
        "#!/usr/bin/env python3\0 bash",
        "echo\n#!/bin/sh",
    ] {
        assert!(!shell_shebang(no.as_bytes()), "{no:?}");
    }
}

#[test]
fn a_shell_name_counts_and_other_names_need_a_shebang() {
    for named in [
        "a/b.sh", "x y.bash", "a.SH", "b.Bash", "c.zsh", "d.dash", "e.rbash", "f.ash", "g.ksh",
    ] {
        assert_eq!(candidate(named.as_bytes(), false), Some(Kind::Named));
    }
    for (path, executable) in [
        ("a.d/run", false),
        (".profile", false),
        ("foo.", false),
        ("a.v2", true),
    ] {
        let kind = candidate(path.as_bytes(), executable);
        assert_eq!(kind, Some(Kind::NeedsShebang), "{path}");
    }
    assert_eq!(candidate(b"a.py", false), None);
}
