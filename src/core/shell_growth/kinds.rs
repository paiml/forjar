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
    let mut words = line.split_ascii_whitespace();
    let mut program = words.next().map(base_name);
    if program == Some("env") {
        program = after_env(words).map(base_name);
    }
    matches!(program, Some("sh" | "bash" | "dash" | "zsh"))
}

fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The program `env` runs: past its flags and `NAME=value` words.
fn after_env<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    while let Some(word) = words.next() {
        match word {
            "-u" | "-C" => {
                words.next();
            }
            w if w.starts_with('-') || w.contains('=') => {}
            w => return Some(w),
        }
    }
    None
}

#[cfg(test)]
#[path = "kinds_tests.rs"]
mod tests;
