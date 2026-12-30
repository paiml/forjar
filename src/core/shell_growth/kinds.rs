//! Which tracked files are bash files, and how many lines each has.

/// How a path can be a bash file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The name says so: `.sh`, `.bash`, `.dash` or `.zsh`, in any case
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

/// Whether the first line is a shebang that runs sh, bash, dash, zsh or rbash.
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
    match base_name(program.trim()) {
        "env" => env_names_a_shell(args),
        "busybox" => args
            .split_ascii_whitespace()
            .next()
            .is_some_and(|arg| is_shell(base_name(arg))),
        name => is_shell(name),
    }
}

fn is_shell(name: &str) -> bool {
    matches!(name, "sh" | "bash" | "dash" | "zsh" | "rbash")
}

fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn strip_env_var_expansions(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(end) = braced_var_end(bytes, i) {
            i = end;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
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
/// `\_`, `\t` and the like as a space, and expands unset `${VAR}` to empty.
fn env_names_a_shell(args: &str) -> bool {
    let expanded = strip_env_var_expansions(&args.replace(['"', '\''], ""));
    [r"\_", r"\t", r"\n", r"\r", r"\f", r"\v"]
        .iter()
        .fold(expanded, |line, escape| line.replace(escape, " "))
        .split(|c: char| !c.is_alphanumeric() && !"_-.".contains(c))
        .any(|word| {
            is_shell(word)
                || (word.starts_with('-')
                    && word.rsplit_once('S').is_some_and(|(_, w)| is_shell(w)))
        })
}

#[cfg(test)]
#[path = "kinds_tests.rs"]
mod tests;
