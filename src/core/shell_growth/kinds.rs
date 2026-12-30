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
    let dotted = dot.is_some_and(|at| at > 0);
    (executable || !dotted).then_some(Kind::NeedsShebang)
}

/// Whether the first line is a shebang that runs sh, bash, dash or zsh. Linux
/// ends the line at a NUL byte as well.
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
        name => is_shell(name),
    }
}

fn is_shell(name: &str) -> bool {
    matches!(name, "sh" | "bash" | "dash" | "zsh")
}

fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Whether a shell is named anywhere after `env`. `env` has many ways to write
/// a word (`-Sbash`, `'ba'sh`, `--split-string=bash`), so this reads names, not
/// options: `env -S python3 bash` counts too. `env -S` reads `\_`, `\t` and
/// the like as a space.
fn env_names_a_shell(args: &str) -> bool {
    [r"\_", r"\t", r"\n", r"\r", r"\f", r"\v"]
        .iter()
        .fold(args.replace(['"', '\''], ""), |line, escape| {
            line.replace(escape, " ")
        })
        .split(|c: char| !c.is_alphanumeric() && !"_-.".contains(c))
        .any(|word| is_shell(word) || word.rsplit_once('S').is_some_and(|(_, w)| is_shell(w)))
}

#[cfg(test)]
#[path = "kinds_tests.rs"]
mod tests;
