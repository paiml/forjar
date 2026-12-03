use super::*;

// ---------------------------------------------------------------------------------------------
// `${{ ... }}` evaluation: lexer, parser, evaluator. The model knows ONE context,
// `github.event_name`, bound to the event being checked. Every other context (`vars.*`,
// `secrets.*`, `inputs.*`, `env.*`, `matrix.*`, ...) is UNKNOWN. A comparison on one is an unknown
// boolean: `eval_outcomes` explores both outcomes. An unknown value used as a label, or in any
// way that cannot be split into true/false, is refused. Nothing is assumed.
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Val {
    Str(String),
    Arr(Vec<String>),
    Bool(bool),
    Null,
}

impl Val {
    /// GitHub's boolean conversion. Modelled exactly for the values this checker produces;
    /// a numeric string or an empty array has a conversion the model does not carry, so it is refused.
    pub(crate) fn truthy(&self) -> Result<bool, String> {
        match self {
            Val::Str(s) if s.is_empty() => Ok(false),
            Val::Str(s) if s.trim().parse::<f64>().is_ok() => {
                Err("a numeric string as a boolean (refused)".into())
            }
            Val::Str(_) => Ok(true),
            Val::Arr(a) if a.is_empty() => Err("an empty array as a boolean (refused)".into()),
            Val::Arr(_) => Ok(true),
            Val::Bool(b) => Ok(*b),
            Val::Null => Ok(false),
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

/// GitHub's `==`. Two strings compare case-insensitively. A mixed pair coerces to numbers
/// (null 0, false 0, true 1, '' 0): modelled for null, booleans and the empty string. Refused:
/// a non-empty string against a boolean or null (its numeric coercion is not modelled), a
/// non-ASCII string (case folding is not modelled), and any array.
pub(crate) fn gh_eq(a: &Val, b: &Val) -> Result<bool, String> {
    Ok(match (a, b) {
        (Val::Str(x), Val::Str(y)) => {
            if !x.is_ascii() || !y.is_ascii() {
                return Err("a non-ASCII string comparison (refused)".into());
            }
            x.eq_ignore_ascii_case(y)
        }
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Null, Val::Null) => true,
        (Val::Null, Val::Bool(x)) | (Val::Bool(x), Val::Null) => !x,
        (Val::Str(s), Val::Null) | (Val::Null, Val::Str(s)) if s.is_empty() => true,
        (Val::Str(s), Val::Bool(x)) | (Val::Bool(x), Val::Str(s)) if s.is_empty() => !x,
        (Val::Str(_), Val::Null | Val::Bool(_)) | (Val::Null | Val::Bool(_), Val::Str(_)) => {
            return Err("a non-empty string against a boolean or null (refused)".into())
        }
        _ => return Err("an array in a comparison (refused)".into()),
    })
}

/// Choices an evaluation may take at its unknown booleans, replayed from a prefix.
pub(crate) struct Replay {
    choices: Vec<bool>,
    used: usize,
    exhausted: bool,
}

/// At most this many unknown booleans in one expression: 2^8 paths is the explored bound.
pub(crate) const MAX_UNKNOWN: usize = 8;

/// The value of an operand of `==`/`!=`: `None` when it is an unknown context (the comparison
/// is then an unknown boolean); otherwise the operand's value.
fn operand(e: &Ex, env: &HashMap<String, Val>, r: &mut Replay) -> Result<Option<Val>, String> {
    match e {
        Ex::Ident(n) if !env.contains_key(n) => Ok(None),
        _ => eval(e, env, r).map(Some),
    }
}

/// The next unknown boolean. Past the replayed prefix it is marked exhausted and placeholder-false;
/// the driver then extends the prefix both ways.
fn choose(r: &mut Replay) -> bool {
    let b = if r.used < r.choices.len() {
        r.choices[r.used]
    } else {
        r.exhausted = true;
        false
    };
    r.used += 1;
    b
}

pub(crate) fn eval(e: &Ex, env: &HashMap<String, Val>, r: &mut Replay) -> Result<Val, String> {
    Ok(match e {
        Ex::Lit(v) => v.clone(),
        Ex::Ident(n) => env
            .get(n)
            .cloned()
            .ok_or_else(|| format!("unknown context {n} (refused)"))?,
        Ex::Eq(a, b) | Ex::Ne(a, b) => {
            let x = operand(a, env, r)?;
            let y = operand(b, env, r)?;
            let eq = match (x, y) {
                (Some(x), Some(y)) => gh_eq(&x, &y)?,
                // Rule 3: a comparison that reads an unknown context is an unknown boolean.
                _ => choose(r),
            };
            Val::Bool(if matches!(e, Ex::Eq(..)) { eq } else { !eq })
        }
        Ex::And(a, b) => {
            let l = eval(a, env, r)?;
            if l.truthy()? {
                eval(b, env, r)?
            } else {
                l
            }
        }
        Ex::Or(a, b) => {
            let l = eval(a, env, r)?;
            if l.truthy()? {
                l
            } else {
                eval(b, env, r)?
            }
        }
    })
}

/// Every value `e` can take on `event`: one per path through its unknown booleans. An unknown
/// value that is not a comparison (a bare `vars.*`) is still refused by `eval`.
pub(crate) fn eval_outcomes(e: &Ex, env: &HashMap<String, Val>) -> Result<Vec<Val>, String> {
    let mut stack: Vec<Vec<bool>> = vec![Vec::new()];
    let mut out = Vec::new();
    while let Some(prefix) = stack.pop() {
        let mut r = Replay {
            choices: prefix.clone(),
            used: 0,
            exhausted: false,
        };
        let res = eval(e, env, &mut r);
        if r.exhausted {
            if prefix.len() >= MAX_UNKNOWN {
                return Err(format!(
                    "more than {MAX_UNKNOWN} unknown comparisons (refused)"
                ));
            }
            for b in [false, true] {
                let mut p = prefix.clone();
                p.push(b);
                stack.push(p);
            }
        } else {
            out.push(res?);
        }
    }
    Ok(out)
}

/// The only context the model binds: `github.event_name`, for one event.
pub(crate) fn event_env(event: &str) -> HashMap<String, Val> {
    HashMap::from([("github.event_name".to_string(), Val::Str(event.to_string()))])
}

/// Parses an expression, with or without its `${{ }}` wrapper. Nested or trailing text is refused.
pub(crate) fn parse_expr(text: &str) -> Result<Ex, String> {
    let t = text.trim();
    let expr = t
        .strip_prefix("${{")
        .and_then(|x| x.strip_suffix("}}"))
        .unwrap_or(t)
        .trim();
    if expr.contains("${{") || expr.contains("}}") {
        return Err("more than one expression (refused)".into());
    }
    let mut p = Px {
        t: lex(expr)?,
        i: 0,
    };
    let e = p.or()?;
    if p.i != p.t.len() {
        return Err("trailing tokens".into());
    }
    Ok(e)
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

/// The label set one matrix runner value names. Refused: an anchor, alias or tag, a null, an
/// expression, a mapping, and a list with an item that is not a plain label.
pub(crate) fn runner_label_set(n: &Node) -> Result<Vec<String>, String> {
    if n.props() {
        return Err("carries an anchor, alias or tag (refused)".into());
    }
    match n {
        Node::Seq { items, .. } if items.iter().any(Node::props) => {
            Err("carries an anchor, alias or tag (refused)".into())
        }
        Node::Seq { items, .. } if has_null_item(items) => Err("has a null label (refused)".into()),
        Node::Seq { items, .. } => {
            plain_labels(items).ok_or_else(|| "has a label that cannot be checked".to_string())
        }
        Node::Scalar { text, .. } if text.contains("${{") => {
            Err("is an expression (cannot be checked)".into())
        }
        Node::Scalar { text, .. } => scalar_label(text),
        Node::Map { .. } => Err("is a mapping (cannot be checked)".into()),
    }
}

/// Every label set a `runs-on` text can resolve to on `event`. The whole text must be one
/// expression or one plain label; an expression embedded in a longer scalar is refused.
pub(crate) fn outcomes(text: &str, event: &str) -> Result<Vec<Vec<String>>, String> {
    let t = text.trim();
    if !t.starts_with("${{") {
        if t.contains("${{") {
            return Err("an expression embedded in a scalar (refused)".into());
        }
        return Ok(vec![scalar_label(text)?]);
    }
    let e = parse_expr(t)?;
    eval_outcomes(&e, &event_env(event))?
        .into_iter()
        .map(|v| match v {
            Val::Str(s) => scalar_label(&s),
            Val::Arr(a) => {
                if a.iter().any(|l| is_null_spelling(l)) {
                    return Err("null label (refused)".into());
                }
                Ok(a.iter().map(|l| l.to_lowercase()).collect())
            }
            // A boolean or null is not a label set: refuse it rather than check nothing.
            Val::Bool(_) | Val::Null => Err("not a label list".into()),
        })
        .collect()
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
    match job_labels(job, ro, event) {
        Ok(o) => o,
        Err(e) => {
            d.push(format!("{ctx} {e}"));
            Vec::new()
        }
    }
}

fn job_labels(job: &Node, ro: &Node, event: &str) -> Result<Vec<Vec<String>>, String> {
    match ro {
        Node::Seq { items, .. } if items.iter().any(Node::props) => {
            Err("runs-on item carries an anchor, alias or tag (refused)".into())
        }
        Node::Seq { items, .. } if has_null_item(items) => {
            Err("runs-on has a null label (refused)".into())
        }
        Node::Seq { items, .. } => plain_labels(items)
            .map(|l| vec![l])
            .ok_or_else(|| "runs-on has a label that cannot be checked".to_string()),
        Node::Scalar { text, .. } if text.trim() == "${{ matrix.runner }}" => {
            matrix_runners(job).map_err(|e| format!("matrix runner {e}"))
        }
        Node::Scalar { text, .. } => {
            outcomes(text, event).map_err(|e| format!("runs-on cannot be evaluated ({e})"))
        }
        Node::Map { .. } => Err("runs-on is a mapping (cannot be checked)".into()),
    }
}

/// True only when the job's `if:` evaluates to a falsy value for `event`. Any `if:` the evaluator
/// cannot decide (an unknown context, `contains()`, `needs.*`, a parse error) means the job may run
/// on that event, so it is checked.
pub(crate) fn never_on_pr(job: &Node, event: &str) -> bool {
    let Some(text) = job.get("if").and_then(Node::text) else {
        return false;
    };
    let Ok(e) = parse_expr(text) else {
        return false;
    };
    matches!(
        eval_outcomes(&e, &event_env(event)),
        Ok(vs) if !vs.is_empty() && vs.iter().all(|v| matches!(v.truthy(), Ok(false)))
    )
}
