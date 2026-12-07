//! `${{ ... }}` enumeration and the label sets of runs-on and matrix legs. Parsing and
//! evaluation live in expr.rs; this module decides what a job can resolve to.

use super::*;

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

/// R326b (paiml/infra#6542): gx10 dropped `clean-room` and is strictly opt-in.
/// Refuses any label set combining `clean-room` + `arm64`, or Linux self-hosted `arm64` without `gx10`.
pub(crate) fn check_r326b_outcomes(ctx: &str, sets: &[Vec<String>], d: &mut Vec<String>) {
    for labels in sets {
        let has = |k: &str| labels.iter().any(|l| l == k);
        if has("arm64") && has(CLEAN_ROOM) {
            d.push(format!(
                "{ctx} combines clean-room with ARM64 (stranded under R326b; use opt-in gx10)"
            ));
        } else if has("self-hosted") && has("arm64") && !has(MACOS_LABEL) && !has("gx10") {
            d.push(format!(
                "{ctx} targets Linux ARM64 without gx10 opt-in (R326b)"
            ));
        }
    }
}
