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
    /// GitHub: every array and object is truthy, `[]` and `{}` included.
    pub(crate) fn truthy(&self) -> bool {
        match self {
            Val::Str(s) => !s.is_empty(),
            Val::Arr(_) => true,
            Val::Bool(b) => *b,
            Val::Null => false,
        }
    }
}

/// GitHub's `==`: strings compare case-insensitively. A pairing of other types is not decided here,
/// so it is refused rather than guessed.
pub(crate) fn ci_eq(a: &Val, b: &Val) -> Result<bool, String> {
    match (a, b) {
        (Val::Str(x), Val::Str(y)) => Ok(x.to_lowercase() == y.to_lowercase()),
        (Val::Bool(x), Val::Bool(y)) => Ok(x == y),
        (Val::Null, Val::Null) => Ok(true),
        _ => Err("comparison of mixed or structured values (refused)".into()),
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

pub(crate) fn eval(e: &Ex, env: &HashMap<String, Val>) -> Result<Val, String> {
    Ok(match e {
        Ex::Lit(v) => v.clone(),
        Ex::Ident(n) => env
            .get(n)
            .cloned()
            .ok_or_else(|| format!("unknown value {n}"))?,
        Ex::Eq(a, b) => Val::Bool(ci_eq(&eval(a, env)?, &eval(b, env)?)?),
        Ex::Ne(a, b) => Val::Bool(!ci_eq(&eval(a, env)?, &eval(b, env)?)?),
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

/// Most combinations of unknown values `outcomes` explores before it refuses the expression.
pub(crate) const MAX_UNKNOWN_COMBOS: usize = 4096;

/// Every string literal in an expression, as written.
pub(crate) fn literals(e: &Ex, out: &mut Vec<String>) {
    match e {
        Ex::Lit(Val::Str(s)) => out.push(s.clone()),
        Ex::Lit(_) | Ex::Ident(_) => {}
        Ex::Eq(a, b) | Ex::Ne(a, b) | Ex::And(a, b) | Ex::Or(a, b) => {
            literals(a, out);
            literals(b, out);
        }
    }
}

/// A value that no literal matches under case-insensitive comparison.
pub(crate) fn fresh_value(lits: &[String]) -> String {
    let mut v = "\u{1}unknown".to_string();
    while lits.iter().any(|l| l.to_lowercase() == v.to_lowercase()) {
        v.push('\u{1}');
    }
    v
}

/// Parses the one `${{ ... }}` of `text`. `Ok(None)` is a plain scalar with no expression.
fn parse_expression(text: &str) -> Result<Option<Ex>, String> {
    let inner = text
        .trim()
        .strip_prefix("${{")
        .and_then(|x| x.strip_suffix("}}"));
    let Some(expr) = inner else {
        if text.contains("${{") {
            return Err("not one whole expression (refused)".into());
        }
        return Ok(None);
    };
    if expr.contains("${{") || expr.contains("}}") {
        return Err("more than one expression (refused)".into());
    }
    let mut p = Px {
        t: lex(expr.trim())?,
        i: 0,
    };
    let e = p.or()?;
    if p.i != p.t.len() {
        return Err("trailing tokens".into());
    }
    Ok(Some(e))
}

/// The unknown contexts of an expression: every name but `github.event_name`, sorted, once.
fn unknown_names(e: &Ex) -> Vec<String> {
    let mut unknown = Vec::new();
    idents(e, &mut unknown);
    unknown.retain(|v| v != "github.event_name");
    unknown.sort();
    unknown.dedup();
    unknown
}

/// The candidate values for each unknown: "", "1", a fresh value, and each literal.
fn candidates(e: &Ex) -> Vec<String> {
    let mut lits = Vec::new();
    literals(e, &mut lits);
    let mut cands = vec!["".to_string(), "1".to_string(), fresh_value(&lits)];
    cands.extend(lits);
    cands.sort();
    cands.dedup();
    cands
}

/// The environment for enumeration index `n`: one mixed-radix digit per unknown context.
fn assignment(
    event: &str,
    unknown: &[String],
    cands: &[String],
    mut n: usize,
) -> HashMap<String, Val> {
    let mut env = HashMap::new();
    env.insert("github.event_name".to_string(), Val::Str(event.to_string()));
    for name in unknown {
        env.insert(name.clone(), Val::Str(cands[n % cands.len()].clone()));
        n /= cands.len();
    }
    env
}

/// A label list: non-empty, with no null spelling, lowercased.
fn label_list(a: &[String]) -> Result<Vec<String>, String> {
    if a.is_empty() {
        return Err("names no runner (refused)".into());
    }
    if a.iter().any(|l| is_null_spelling(l)) {
        return Err("null label (refused)".into());
    }
    Ok(a.iter().map(|l| l.to_lowercase()).collect())
}

/// The label set one evaluated value names. A string is one label; an array is a label list.
fn value_labels(v: Val) -> Result<Vec<String>, String> {
    match v {
        Val::Str(s) => scalar_label(&s),
        Val::Arr(a) => label_list(&a),
        // A boolean or null is not a label set: refuse it rather than check nothing.
        Val::Bool(_) | Val::Null => Err("not a label list".into()),
    }
}

/// Every label set a `runs-on` text can resolve to on `event`. Every context other than
/// `github.event_name` is unknown, so each one is enumerated over the empty string, "1", a fresh
/// value and every literal: each equal and not-equal outcome a comparison can take is reached.
pub(crate) fn outcomes(text: &str, event: &str) -> Result<Vec<Vec<String>>, String> {
    let Some(e) = parse_expression(text)? else {
        return Ok(vec![scalar_label(text)?]);
    };
    let unknown = unknown_names(&e);
    let cands = candidates(&e);
    let combos = cands
        .len()
        .checked_pow(unknown.len() as u32)
        .filter(|n| *n <= MAX_UNKNOWN_COMBOS)
        .ok_or("too many unknown values to enumerate (refused)")?;
    let mut outs = Vec::new();
    for n in 0..combos {
        let env = assignment(event, &unknown, &cands, n);
        outs.push(value_labels(eval(&e, &env)?)?);
    }
    outs.sort();
    outs.dedup();
    Ok(outs)
}

/// One `runner` value: a label list (a Seq), or a scalar label or expression. A shape the checker
/// cannot decide is a defect, never an empty pass.
pub(crate) fn runner_outcomes(
    ctx: &str,
    runner: &Node,
    event: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    if runner.props() {
        d.push(format!(
            "{ctx} matrix runner carries an anchor, alias or tag (refused)"
        ));
        return Vec::new();
    }
    match runner {
        Node::Seq { items, .. } => label_shape_outcomes(ctx, items, d),
        Node::Scalar { text, .. } => match outcomes(text, event) {
            Ok(o) => o,
            Err(e) => {
                d.push(format!("{ctx} matrix runner cannot be evaluated ({e})"));
                Vec::new()
            }
        },
        Node::Map { .. } => {
            d.push(format!(
                "{ctx} matrix runner is a mapping (cannot be checked)"
            ));
            Vec::new()
        }
    }
}

/// A matrix runner that is a label list: one leg, or a defect when its shape is not plain.
fn label_shape_outcomes(ctx: &str, items: &[Node], d: &mut Vec<String>) -> Vec<Vec<String>> {
    if items.iter().any(Node::props) {
        d.push(format!(
            "{ctx} matrix runner carries an anchor, alias or tag (refused)"
        ));
        return Vec::new();
    }
    if has_null_item(items) {
        d.push(format!("{ctx} matrix runner has a null label (refused)"));
        return Vec::new();
    }
    match plain_labels(items) {
        Some(labels) => vec![labels],
        None => {
            d.push(format!(
                "{ctx} matrix runner has a label that cannot be checked"
            ));
            Vec::new()
        }
    }
}

/// One `strategy.matrix.include` entry: its `runner` (any case spelling; several are refused).
pub(crate) fn include_outcomes(
    ctx: &str,
    entry: &Node,
    event: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let Node::Map { entries, .. } = entry else {
        d.push(format!("{ctx} matrix include entry is not a mapping"));
        return Vec::new();
    };
    let runners: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.key.eq_ignore_ascii_case("runner"))
        .collect();
    match runners.as_slice() {
        [] => {
            d.push(format!("{ctx} matrix include entry has no runner"));
            Vec::new()
        }
        [one] => runner_outcomes(ctx, &one.value, event, d),
        _ => {
            d.push(format!(
                "{ctx} matrix include entry has more than one runner key (refused)"
            ));
            Vec::new()
        }
    }
}

/// The legs of a top-level `runner` dimension: each value is one leg.
fn runner_dimension(ctx: &str, value: &Node, event: &str, d: &mut Vec<String>) -> Vec<Vec<String>> {
    let Node::Seq { items, .. } = value else {
        d.push(format!("{ctx} matrix runner dimension is not a list"));
        return Vec::new();
    };
    items
        .iter()
        .flat_map(|it| runner_outcomes(ctx, it, event, d))
        .collect()
}

/// The legs of `include`: the runner of each entry.
fn include_dimension(
    ctx: &str,
    value: &Node,
    event: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let Node::Seq { items, .. } = value else {
        d.push(format!("{ctx} matrix include is not a list"));
        return Vec::new();
    };
    items
        .iter()
        .flat_map(|it| include_outcomes(ctx, it, event, d))
        .collect()
}

/// The legs one matrix key contributes. Keys are matched case-insensitively and then refused
/// unless they are in canonical case; any other key is user data and contributes no leg.
fn matrix_key_outcomes(
    ctx: &str,
    entry: &Entry,
    event: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let k = entry.key.as_str();
    if k.eq_ignore_ascii_case("runner") {
        return runner_dimension(ctx, &entry.value, event, d);
    }
    if k.eq_ignore_ascii_case("include") {
        if k != "include" {
            d.push(format!(
                "{ctx} matrix key {k} is not in canonical case (refused)"
            ));
        }
        return include_dimension(ctx, &entry.value, event, d);
    }
    Vec::new()
}

/// `${{ matrix.runner }}`: every leg. The legs are the values of every top-level `runner`
/// dimension plus the runner of every `include` entry, a superset of the runners any leg can take.
/// No legs is a defect.
pub(crate) fn matrix_outcomes(
    job: &Node,
    event: &str,
    ctx: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let Some(Node::Map { entries, .. }) = job.get("strategy").and_then(|s| s.get("matrix")) else {
        d.push(format!(
            "{ctx} matrix.runner has no strategy.matrix mapping"
        ));
        return Vec::new();
    };
    let mut out: Vec<Vec<String>> = entries
        .iter()
        .flat_map(|e| matrix_key_outcomes(ctx, e, event, d))
        .collect();
    if out.is_empty() {
        d.push(format!("{ctx} matrix.runner has no runner legs (refused)"));
    }
    out.sort();
    out.dedup();
    out
}

/// The label sets a job's `runs-on` can resolve to on `event`. Empty means a defect was recorded:
/// an empty result with no defect is itself recorded as one.
pub(crate) fn job_outcomes(
    ctx: &str,
    job: &Node,
    event: &str,
    d: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let before = d.len();
    let out = runs_on_outcomes(ctx, job, event, d);
    if out.is_empty() && d.len() == before {
        d.push(format!("{ctx} runs-on resolves to no runner (refused)"));
    }
    out
}

/// A `runs-on` label list: refused when it holds an anchor, a tag, a null, or nothing.
fn seq_runs_on(ctx: &str, items: &[Node], d: &mut Vec<String>) -> Vec<Vec<String>> {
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
    if items.is_empty() {
        d.push(format!("{ctx} runs-on names no runner (refused)"));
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

fn runs_on_outcomes(ctx: &str, job: &Node, event: &str, d: &mut Vec<String>) -> Vec<Vec<String>> {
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
        Node::Seq { items, .. } => seq_runs_on(ctx, items, d),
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
