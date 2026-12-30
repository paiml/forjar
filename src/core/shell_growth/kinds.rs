//! Which tracked files are bash files, and how many lines each has.

/// How a path can be a bash file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The name says so: `.sh`, `.bash`, `.dash`, `.zsh`, `.rbash`, `.ash`, `.hush`, `.ksh`, `.mksh`, `.yash` or `.posh`, in any case
    Named,
    /// No such name, so the first line decides
    NeedsShebang,
}

/// What a path can be; `None` is never a bash file. A name with another
/// extension is read only when the file is executable.
pub fn candidate(path: &[u8], executable: bool) -> Option<Kind> {
    let name = path.rsplit(|b| *b == b'/').next().unwrap_or(path);
    let dot = name.iter().rposition(|b| *b == b'.');
    let extension = dot.map(|at| name[at + 1..].to_ascii_lowercase());
    if extension.is_some_and(|e| is_shell(&String::from_utf8_lossy(&e))) {
        return Some(Kind::Named);
    }
    let dotted = dot.is_some_and(|at| at > 0 && at + 1 < name.len());
    (executable || !dotted).then_some(Kind::NeedsShebang)
}

/// Whether the first line is a shebang that runs a POSIX/Bourne shell.
/// Linux ends the line at a NUL byte as well.
pub fn shell_shebang(content: &[u8]) -> bool {
    let first = content
        .split(|b| matches!(b, b'\n' | 0))
        .next()
        .unwrap_or_default();
    let Some(rest) = first.strip_prefix(b"#!") else {
        return false;
    };
    let line = String::from_utf8_lossy(rest);
    let (program, args) = line
        .trim_start()
        .split_once(|c: char| c.is_ascii_whitespace())
        .unwrap_or((&line, ""));
    let prog = base_name(program.trim()).to_ascii_lowercase();
    if is_shell(&prog) {
        return true;
    }
    if prog == "env" {
        return env_names_a_shell(args);
    }
    args.split_ascii_whitespace().any(|w| {
        let b = base_name(w.trim_matches(|c| c == '"' || c == '\''));
        is_shell(b) || (b.eq_ignore_ascii_case("env") && env_names_a_shell(args))
    })
}

fn is_shell(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let base = lower
        .strip_suffix(".distrib")
        .or_else(|| lower.strip_suffix("-static"))
        .unwrap_or(&lower);
    matches!(
        base,
        "sh" | "bash"
            | "dash"
            | "zsh"
            | "rbash"
            | "ash"
            | "hush"
            | "ksh"
            | "ksh93"
            | "mksh"
            | "yash"
            | "posh"
    )
}

fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn has_env_var_expansion(input: &str) -> bool {
    let bytes = input.as_bytes();
    (0..bytes.len()).any(|i| braced_var_end(bytes, i).is_some())
}

fn braced_var_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'$') || bytes.get(start + 1) != Some(&b'{') {
        return None;
    }
    let first = *bytes.get(start + 2)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    let mut j = start + 3;
    while bytes
        .get(j)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        j += 1;
    }
    (bytes.get(j) == Some(&b'}')).then_some(j + 1)
}

/// Whether a shell is named anywhere after `env`. `env` has many ways to write
/// a word (`-Sbash`, `'ba'sh`, `b${X}ash`, `--split-string=bash`), so this
/// reads names, not options: `env -S python3 bash` counts too. `env -S` reads
/// `\_`, `\t` and the like as a space, unescapes `\"`/`\'`/`\$`, and expands
/// `${VAR}` at runtime, so any `${VAR}` expansion is treated conservatively.
fn env_names_a_shell(args: &str) -> bool {
    let spaced = [r"\_", r"\t", r"\n", r"\r", r"\f", r"\v", r"\c"]
        .iter()
        .fold(args.to_string(), |line, escape| line.replace(escape, " "));
    let unescaped = spaced.replace(['"', '\'', '\\'], "");
    if has_env_var_expansion(&unescaped) {
        return true;
    }
    unescaped
        .split(|c: char| !c.is_alphanumeric() && !"_-.".contains(c))
        .any(|word| {
            is_shell(word)
                || (word.starts_with('-')
                    && !word.starts_with("--")
                    && word
                        .match_indices('S')
                        .any(|(i, _)| !word[..i].contains('u') && is_shell(&word[i + 1..])))
        })
}

#[cfg(test)]
#[path = "kinds_tests.rs"]
mod tests;
