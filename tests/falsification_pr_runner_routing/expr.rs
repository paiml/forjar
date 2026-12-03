//! Runs-on expressions. clean-room may appear in an expression only inside the exact guard arm
//! `(github.event_name != 'pull_request' && fromJSON('[...]'))`, and never in a pull_request_target
//! context. Every other arm must end in a literal `fromJSON('...')` that does not name clean-room.

const GUARD_HEAD: &str = "github.event_name != 'pull_request' && fromJSON('";

/// The `${{ }}` wrapper removed when the whole value is one expression, whitespace collapsed.
pub fn normal(raw: &str) -> String {
    let t = raw.trim();
    let inner = t
        .strip_prefix("${{")
        .and_then(|r| r.strip_suffix("}}"))
        .unwrap_or(t);
    inner.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ok when this expression cannot name clean-room on a PR run; Err(why) otherwise.
pub fn judge(raw: &str, prt: bool) -> Result<(), String> {
    let inner = expr_inner(raw)?;
    if inner.contains("${{") || inner.contains("}}") {
        return Err("more than one expression in one runs-on value".into());
    }
    for arm in split_or(&normal(inner))? {
        check_arm(&arm, prt)?;
    }
    Ok(())
}

/// The text between one `${{` and one `}}`.
fn expr_inner(raw: &str) -> Result<&str, String> {
    raw.trim()
        .strip_prefix("${{")
        .and_then(|r| r.strip_suffix("}}"))
        .ok_or_else(|| "the value is not a single ${{ }} expression".to_string())
}

/// One `||` arm: exempt only as the exact guard off-PR; otherwise a single literal fromJSON, clean-room free.
fn check_arm(arm: &str, prt: bool) -> Result<(), String> {
    let arm = strip_parens(arm);
    if !prt && guard_literal(&arm).is_some() {
        return Ok(());
    }
    let lit = single_literal(&arm)?;
    if lit.to_lowercase().contains("clean-room") || arm.to_lowercase().contains("clean-room") {
        return Err("expression arm names clean-room outside the exact guard".into());
    }
    Ok(())
}

/// The literal of an arm with exactly one fromJSON('...') that is the arm's last call.
fn single_literal(arm: &str) -> Result<&str, String> {
    if arm.matches("fromJSON(").count() != 1 {
        return Err("expression arm is not modeled (want one fromJSON)".into());
    }
    let lit = arm
        .rsplit_once("fromJSON('")
        .and_then(|(_, r)| r.strip_suffix("')"))
        .ok_or("expression value is not a literal fromJSON")?;
    if lit.contains('\'') {
        return Err("fromJSON argument is not a plain literal".into());
    }
    Ok(lit)
}

/// The literal of the exact guard arm (its JSON array), or None for any other arm.
fn guard_literal(arm: &str) -> Option<&str> {
    let lit = arm.strip_prefix(GUARD_HEAD)?.strip_suffix("')")?;
    (lit.starts_with('[') && lit.ends_with(']') && !lit.contains('\'')).then_some(lit)
}

/// Quote and parenthesis depth, scanned one character at a time.
#[derive(Default)]
struct Scan {
    depth: i32,
    quoted: bool,
}

impl Scan {
    fn at_top(&self) -> bool {
        !self.quoted && self.depth == 0
    }

    fn feed(&mut self, c: char) -> Result<(), String> {
        if c == '\'' {
            self.quoted = !self.quoted;
        } else if !self.quoted {
            match c {
                '(' => self.depth += 1,
                ')' => {
                    self.depth -= 1;
                    if self.depth < 0 {
                        return Err("unbalanced parentheses in a runs-on expression".into());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), String> {
        if self.depth != 0 || self.quoted {
            Err("unbalanced runs-on expression".into())
        } else {
            Ok(())
        }
    }
}

/// Split on `||` outside quotes and parentheses. Unbalanced input is refused.
fn split_or(s: &str) -> Result<Vec<String>, String> {
    let mut scan = Scan::default();
    let mut arms = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if scan.at_top() && c == '|' && chars.peek() == Some(&'|') {
            chars.next();
            arms.push(std::mem::take(&mut cur).trim().to_string());
            continue;
        }
        scan.feed(c)?;
        cur.push(c);
    }
    scan.finish()?;
    arms.push(cur.trim().to_string());
    Ok(arms)
}

/// Remove outer parentheses while the first `(` closes at the last character.
fn strip_parens(arm: &str) -> String {
    let mut a = arm.trim();
    while wraps(a) {
        a = a[1..a.len() - 1].trim();
    }
    a.to_string()
}

/// True when `a` is one parenthesised group spanning the whole string.
fn wraps(a: &str) -> bool {
    a.starts_with('(') && a.ends_with(')') && matching_close(a) == Some(a.len() - 1)
}

/// Byte index of the `)` that closes the leading `(`, outside quotes.
fn matching_close(a: &str) -> Option<usize> {
    let mut scan = Scan::default();
    for (i, c) in a.char_indices() {
        scan.feed(c).ok()?;
        if c == ')' && scan.depth == 0 && !scan.quoted {
            return Some(i);
        }
    }
    None
}
