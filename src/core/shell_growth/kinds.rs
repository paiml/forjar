//! Which tracked files are bash files, and how many lines each has.

/// How a path can be a bash file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The name says so: `.sh` or `.bash`
    Named,
    /// No extension, so the first line decides
    NeedsShebang,
}

/// What a path can be; `None` is never a bash file.
pub fn candidate(path: &[u8]) -> Option<Kind> {
    let name = path.rsplit(|b| *b == b'/').next().unwrap_or(path);
    if name.ends_with(b".sh") || name.ends_with(b".bash") {
        return Some(Kind::Named);
    }
    let dotted = name.iter().skip(1).any(|b| *b == b'.');
    (!dotted).then_some(Kind::NeedsShebang)
}

/// Lines of a file; a last line without a newline counts.
pub fn line_count(content: &[u8]) -> usize {
    let ends = content.iter().filter(|b| **b == b'\n').count();
    ends + usize::from(content.last().is_some_and(|b| *b != b'\n'))
}

/// Whether the first line is a shebang that runs sh, bash, dash or zsh.
pub fn shell_shebang(content: &[u8]) -> bool {
    let first = content.split(|b| *b == b'\n').next().unwrap_or_default();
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
/// options: `env -S python3 bash` counts too.
fn env_names_a_shell(args: &str) -> bool {
    args.replace(['"', '\''], "")
        .split(|c: char| !c.is_alphanumeric() && !"_-.".contains(c))
        .any(|word| is_shell(word) || word.rsplit_once('S').is_some_and(|(_, w)| is_shell(w)))
}

#[cfg(test)]
#[path = "kinds_tests.rs"]
mod tests;
