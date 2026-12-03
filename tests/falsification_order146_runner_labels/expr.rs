use super::*;

// ---------------------------------------------------------------------------------------------
// `${{ ... }}` evaluation: lexer, parser, three-valued-free evaluator with enumerated `vars.*`
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Val {
    Str(String),
    Arr(Vec<String>),
    Bool(bool),
    Null,
}

impl Val {
    pub(crate) fn truthy(&self) -> bool {
        match self {
            Val::Str(s) => !s.is_empty(),
            Val::Arr(a) => !a.is_empty(),
            Val::Bool(b) => *b,
            Val::Null => false,
        }
    }
}

pub(crate) enum Ex {
    Lit(Val),
    Ident(String),
    Eq(Box<Ex>, Box<Ex>),
    Ne(Box<Ex>, Box<Ex>),
    And(Box<Ex>, Box<Ex>),
    Or(Box<Ex>, Box<Ex>),
}

pub(crate) fn lex(s: &str) -> Result<Vec<String>, String> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let (tok, next) = lex_one(&cs, i)?;
        out.extend(tok);
        i = next;
    }
    Ok(out)
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || "_.-".contains(c)
}

/// One token starting at `i`: the token (none for whitespace) and the index after it.
pub(crate) fn lex_one(cs: &[char], i: usize) -> Result<(Option<String>, usize), String> {
    let c = cs[i];
    let next_is_same = cs.get(i + 1) == Some(&c);
    if c.is_whitespace() {
        Ok((None, i + 1))
    } else if c == '\'' {
        let end = (i + 1..cs.len())
            .find(|&j| cs[j] == '\'')
            .ok_or("unterminated string")?;
        Ok((Some(cs[i..=end].iter().collect()), end + 1))
    } else if c == '(' || c == ')' {
        Ok((Some(c.to_string()), i + 1))
    } else if c == '!' && cs.get(i + 1) == Some(&'=') {
        Ok((Some("!=".to_string()), i + 2))
    } else if matches!(c, '&' | '|' | '=') && next_is_same {
        Ok((Some(format!("{c}{c}")), i + 2))
    } else if is_word(c) {
        let end = (i..cs.len()).find(|&j| !is_word(cs[j])).unwrap_or(cs.len());
        Ok((Some(cs[i..end].iter().collect()), end))
    } else {
        Err(format!("unsupported character {c:?}"))
    }
}

pub(crate) struct Px {
    t: Vec<String>,
    i: usize,
}

impl Px {
    pub(crate) fn peek(&self) -> Option<&str> {
        self.t.get(self.i).map(String::as_str)
    }

    pub(crate) fn next(&mut self) -> Result<String, String> {
        let t = self
            .t
            .get(self.i)
            .cloned()
            .ok_or("unexpected end of expression")?;
        self.i += 1;
        Ok(t)
    }

    pub(crate) fn expect(&mut self, want: &str) -> Result<(), String> {
        match self.next()? {
            t if t == want => Ok(()),
            t => Err(format!("expected {want}, found {t}")),
        }
    }

    pub(crate) fn or(&mut self) -> Result<Ex, String> {
        let mut l = self.and()?;
        while self.peek() == Some("||") {
            self.i += 1;
            l = Ex::Or(Box::new(l), Box::new(self.and()?));
        }
        Ok(l)
    }

    pub(crate) fn and(&mut self) -> Result<Ex, String> {
        let mut l = self.eq()?;
        while self.peek() == Some("&&") {
            self.i += 1;
            l = Ex::And(Box::new(l), Box::new(self.eq()?));
        }
        Ok(l)
    }

    pub(crate) fn eq(&mut self) -> Result<Ex, String> {
        let l = self.atom()?;
        let op = match self.peek() {
            Some("==") => Ex::Eq,
            Some("!=") => Ex::Ne,
            _ => return Ok(l),
        };
        self.i += 1;
        Ok(op(Box::new(l), Box::new(self.atom()?)))
    }

    pub(crate) fn atom(&mut self) -> Result<Ex, String> {
        let t = self.next()?;
        if t == "(" {
            let e = self.or()?;
            self.expect(")")?;
            return Ok(e);
        }
        if let Some(inner) = unquote(&t) {
            return Ok(Ex::Lit(Val::Str(inner.to_string())));
        }
        match t.as_str() {
            "fromJSON" => {
                self.expect("(")?;
                let arg = self.next()?;
                let inner = unquote(&arg).ok_or("fromJSON takes a quoted literal")?;
                let v: Vec<String> =
                    serde_json::from_str(inner).map_err(|e| format!("fromJSON: {e}"))?;
                self.expect(")")?;
                Ok(Ex::Lit(Val::Arr(v)))
            }
            "true" => Ok(Ex::Lit(Val::Bool(true))),
            "false" => Ok(Ex::Lit(Val::Bool(false))),
            "null" => Ok(Ex::Lit(Val::Null)),
            _ => Ok(Ex::Ident(t)),
        }
    }
}

pub(crate) fn unquote(t: &str) -> Option<&str> {
    t.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
}

/// `==` and `!=` as GitHub Actions evaluates them: two strings compare with ASCII case folded;
/// numbers and booleans compare as they are.
pub(crate) fn val_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Str(x), Val::Str(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    }
}

pub(crate) fn eval(e: &Ex, env: &HashMap<String, Val>) -> Result<Val, String> {
    Ok(match e {
        Ex::Lit(v) => v.clone(),
        Ex::Ident(n) => env
            .get(n)
            .cloned()
            .ok_or_else(|| format!("unknown value {n}"))?,
        Ex::Eq(a, b) => Val::Bool(val_eq(&eval(a, env)?, &eval(b, env)?)),
        Ex::Ne(a, b) => Val::Bool(!val_eq(&eval(a, env)?, &eval(b, env)?)),
        Ex::And(a, b) => {
            let l = eval(a, env)?;
            if l.truthy() {
                eval(b, env)?
            } else {
                l
            }
        }
        Ex::Or(a, b) => {
            let l = eval(a, env)?;
            if l.truthy() {
                l
            } else {
                eval(b, env)?
            }
        }
    })
}

pub(crate) fn idents(e: &Ex, out: &mut Vec<String>) {
    match e {
        Ex::Ident(n) => out.push(n.clone()),
        Ex::Lit(_) => {}
        Ex::Eq(a, b) | Ex::Ne(a, b) | Ex::And(a, b) | Ex::Or(a, b) => {
            idents(a, out);
            idents(b, out);
        }
    }
}

/// YAML null in any spelling, and the empty scalar. Null names no runner, so it is refused.
pub(crate) fn is_null_spelling(s: &str) -> bool {
    let t = s.trim();
    t.is_empty() || t == "~" || t.eq_ignore_ascii_case("null")
}

/// A scalar `runs-on` (or an expression's string result) is ONE label: never split on whitespace
/// or commas. A null spelling is refused.
pub(crate) fn scalar_label(s: &str) -> Result<Vec<String>, String> {
    if is_null_spelling(s) {
        return Err("null runs-on (refused)".into());
    }
    Ok(vec![s.trim().to_lowercase()])
}

/// The labels of a JSON list of strings (the sovereign-ci `runs_on` input, passed as a string).
pub(crate) fn json_labels(s: &str) -> Result<Vec<String>, String> {
    let t = s.trim();
    if !t.starts_with('[') {
        return Err("is not a JSON list (refused)".into());
    }
    let v: Vec<String> =
        serde_json::from_str(t).map_err(|e| format!("is an invalid JSON list (refused): {e}"))?;
    if v.iter().any(|l| is_null_spelling(l)) {
        return Err("has a null label (refused)".into());
    }
    Ok(v.iter().map(|l| l.to_lowercase()).collect())
}

/// True when a sequence holds a null item in any spelling.
pub(crate) fn has_null_item(items: &[Node]) -> bool {
    items.iter().any(|i| i.text().is_some_and(is_null_spelling))
}

/// The labels of a sequence of plain scalars, lowercased. `None` if any item is not a plain
/// scalar (a nested node, an expression, or a node carrying an anchor, alias or tag).
pub(crate) fn plain_labels(items: &[Node]) -> Option<Vec<String>> {
    items
        .iter()
        .map(|i| match i {
            Node::Scalar { text, .. } if !i.props() && !text.contains("${{") => {
                Some(text.to_lowercase())
            }
            _ => None,
        })
        .collect()
}

/// Every label set a `runs-on` text can resolve to on `event`. `vars.*` tests are enumerated both
/// ways (a repository variable may be set or not), so a fallback reachable on a PR is seen.
pub(crate) fn outcomes(text: &str, event: &str) -> Result<Vec<Vec<String>>, String> {
    let inner = text
        .trim()
        .strip_prefix("${{")
        .and_then(|x| x.strip_suffix("}}"));
    let Some(expr) = inner else {
        return Ok(vec![scalar_label(text)?]);
    };
    let mut p = Px {
        t: lex(expr.trim())?,
        i: 0,
    };
    let e = p.or()?;
    if p.i != p.t.len() {
        return Err("trailing tokens".into());
    }
    let mut vars = Vec::new();
    idents(&e, &mut vars);
    vars.retain(|v| v.starts_with("vars."));
    vars.sort();
    vars.dedup();
    if vars.len() > 8 {
        return Err("too many vars.* tests to enumerate".into());
    }
    let mut outs = Vec::new();
    for mask in 0..(1u32 << vars.len()) {
        let mut env = HashMap::new();
        env.insert("github.event_name".to_string(), Val::Str(event.to_string()));
        for (bit, name) in vars.iter().enumerate() {
            let set = mask & (1 << bit) != 0;
            env.insert(
                name.clone(),
                Val::Str(if set { "1" } else { "" }.to_string()),
            );
        }
        let labels = match eval(&e, &env)? {
            Val::Str(s) => scalar_label(&s)?,
            Val::Arr(a) => {
                if a.iter().any(|l| is_null_spelling(l)) {
                    return Err("null label (refused)".into());
                }
                a.iter().map(|l| l.to_lowercase()).collect()
            }
            // A boolean or null is not a label set: refuse it rather than check nothing.
            Val::Bool(_) | Val::Null => return Err("not a label list".into()),
        };
        outs.push(labels);
    }
    outs.sort();
    outs.dedup();
    Ok(outs)
}

/// `${{ matrix.runner }}`: the runner of every `strategy.matrix.include` entry.
pub(crate) fn matrix_outcomes(
    job: &Node,
    event: &str,
    ctx: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let include = job
        .get("strategy")
        .and_then(|s| s.get("matrix"))
        .and_then(|m| m.get("include"));
    let Some(Node::Seq { items, .. }) = include else {
        d.push(format!("{ctx} matrix.runner has no include list"));
        return Vec::new();
    };
    let mut out = Vec::new();
    for it in items {
        match it.get("runner") {
            Some(runner) if runner.props() => d.push(format!(
                "{ctx} matrix runner carries an anchor, alias or tag (refused)"
            )),
            Some(Node::Seq { items, .. }) if items.iter().any(Node::props) => d.push(format!(
                "{ctx} matrix runner carries an anchor, alias or tag (refused)"
            )),
            Some(Node::Seq { items, .. }) if has_null_item(items) => {
                d.push(format!("{ctx} matrix runner has a null label (refused)"))
            }
            Some(Node::Seq { items, .. }) => match plain_labels(items) {
                Some(labels) => out.push(labels),
                None => d.push(format!(
                    "{ctx} matrix runner has a label that cannot be checked"
                )),
            },
            Some(Node::Scalar { text, .. }) => match outcomes(text, event) {
                Ok(o) => out.extend(o),
                Err(e) => d.push(format!("{ctx} matrix runner cannot be evaluated ({e})")),
            },
            _ => d.push(format!("{ctx} matrix include entry has no runner")),
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The label sets a job's `runs-on` can resolve to on `event`. Empty means a defect was recorded.
pub(crate) fn job_outcomes(
    ctx: &str,
    job: &Node,
    event: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let Some(ro) = job.get("runs-on") else {
        d.push(format!("{ctx} runs-on missing"));
        return Vec::new();
    };
    if ro.props() {
        d.push(format!(
            "{ctx} runs-on carries an anchor, alias or tag (refused)"
        ));
        return Vec::new();
    }
    match ro {
        Node::Seq { items, .. } => {
            if items.iter().any(Node::props) {
                d.push(format!(
                    "{ctx} runs-on item carries an anchor, alias or tag (refused)"
                ));
                return Vec::new();
            }
            if has_null_item(items) {
                d.push(format!("{ctx} runs-on has a null label (refused)"));
                return Vec::new();
            }
            match plain_labels(items) {
                Some(labels) => vec![labels],
                None => {
                    d.push(format!("{ctx} runs-on has a label that cannot be checked"));
                    Vec::new()
                }
            }
        }
        Node::Scalar { text, .. } if text.trim() == "${{ matrix.runner }}" => {
            matrix_outcomes(job, event, ctx, d)
        }
        Node::Scalar { text, .. } => match outcomes(text, event) {
            Ok(o) => o,
            Err(e) => {
                d.push(format!("{ctx} runs-on cannot be evaluated ({e})"));
                Vec::new()
            }
        },
        Node::Map { .. } => {
            d.push(format!("{ctx} runs-on is a mapping (cannot be checked)"));
            Vec::new()
        }
    }
}

/// True only when the job's `if:` evaluates to a falsy value for a pull_request event. Any `if:` the
/// evaluator cannot decide (an unknown context, `contains()`, `needs.*`, `vars.*` unset, a parse
/// error) means the job may run on a PR, so it is checked.
pub(crate) fn never_on_pr(job: &Node) -> bool {
    let Some(text) = job.get("if").and_then(Node::text) else {
        return false;
    };
    let trimmed = text.trim();
    let expr = trimmed
        .strip_prefix("${{")
        .and_then(|x| x.strip_suffix("}}"))
        .unwrap_or(trimmed);
    let Ok(tokens) = lex(expr.trim()) else {
        return false;
    };
    let mut p = Px { t: tokens, i: 0 };
    let Ok(e) = p.or() else {
        return false;
    };
    if p.i != p.t.len() {
        return false;
    }
    let mut env = HashMap::new();
    env.insert(
        "github.event_name".to_string(),
        Val::Str("pull_request".to_string()),
    );
    matches!(eval(&e, &env), Ok(v) if !v.truthy())
}
