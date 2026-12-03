//! ORDER 146: pull_request jobs run on the general pool; release, tag, publish and sign jobs
//! keep clean-room. Decided on parsed YAML (serde-saphyr's event parser), never on lines.
//!
//! Rules
//! - a job of a pull_request workflow (skipped only when its `if:` excludes pull_request) cannot
//!   reach clean-room on a pull_request event; `runs-on` expressions are evaluated for each event,
//!   every `vars.*` test both ways;
//! - a job that a pull_request run sends to a pool keeps clean-room on push (gate-light seats
//!   excepted), so the move is for pull_request events only;
//! - a pull_request call to sovereign-ci.yml passes its runner input without clean-room, except
//!   `SIGNING_CALLERS`: its provenance job signs on that input, so it stays on clean-room;
//! - the release, tag, publish and sign jobs in `RELEASE_JOBS` keep clean-room on push;
//! - a local reusable callee is followed; a remote one must be in `REMOTE_REUSABLE_ALLOWLIST`;
//! - duplicate keys (exact everywhere; case-insensitive at a schema position only), every `<<`
//!   merge key, a schema key in another case at a schema position (root, `on`, each trigger, each
//!   job, a job's `strategy`, each step), a routing key (`runs-on`, `runs_on`, `uses`) in another
//!   case anywhere, two workflow files whose names differ only by case, anchors, aliases and tags
//!   on `runs-on` or `with`, a null `runs-on` in any spelling, a scalar `runs-on` (one label, never
//!   split), an expression the checker cannot evaluate, a missing release job, a parse error and an
//!   unreadable entry all FAIL. User data (job IDs, matrix dimensions, secrets, inputs, env) may
//!   spell any key in any case.
//!
//! mutation: change `tier2` to `clean-room` in lint.yml's clippy `runs-on` -> the lint test is RED.

use serde_saphyr::granit_parser::{Event, Parser};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const CLEAN_ROOM: &str = "clean-room";
const GATE_SEAT: &str = "gate-light";
const GENERIC: &[&str] = &["self-hosted", "x64", "arm64", "linux"];
/// The one sovereign-ci reusable workflow the tree calls (ci.yml), with its `@ref` removed.
const SOVEREIGN_CI: &str = "paiml/.github/.github/workflows/sovereign-ci.yml";
/// Reusable calls whose provenance job signs on the runner input they pass, on same-repo PRs too.
const SIGNING_CALLERS: &[(&str, &str)] = &[("ci.yml", "ci")];
/// Release, tag, publish and sign jobs: clean-room on push.
const RELEASE_JOBS: &[(&str, &str)] = &[
    ("release.yml", "verify"),
    ("release.yml", "create-release"),
    ("release.yml", "build-binaries"),
    ("release.yml", "checksums"),
    ("release.yml", "dist-artifacts"),
    ("release.yml", "publish-release"),
    ("binary-release.yml", "ensure-release"),
    ("binary-release.yml", "build"),
    ("binary-release.yml", "checksums"),
    ("binary-release.yml", "summary"),
    ("nightly.yml", "release"),
];
const RELEASE_FILES: &[&str] = &["release.yml", "binary-release.yml", "nightly.yml"];
/// Remote reusable workflows a pull_request job may call. sovereign-ci has its own rule.
/// pr-gate.yml: its one job (`authorize`) runs on the gate seat, `[self-hosted, gate-light, gate-light-org]`,
/// checked by reading paiml/.github at HEAD on 2026-12-03. Add a remote only with that check.
const REMOTE_REUSABLE_ALLOWLIST: &[&str] = &["paiml/.github/.github/workflows/pr-gate.yml"];
/// Release legs on the macOS build host. Darwin has no clean-room pool; ORDER 146 leaves them.
const MACOS_LABEL: &str = "macos";
/// Keys the checker reads. GitHub's schema matches these case-insensitively, so at a schema
/// position (`Pos::strict`) a spelling that differs only in case is refused, never looked up.
const SCHEMA_KEYS: &[&str] = &[
    "on",
    "jobs",
    "runs-on",
    "uses",
    "with",
    "if",
    "strategy",
    "matrix",
    "include",
    "runner",
    "runs_on",
    "pull_request",
    "pull_request_target",
    "push",
    "workflow_call",
    "workflow_dispatch",
    "schedule",
];
/// Routing keys: a case variant of one of these is refused at every position, user data included.
const ROUTING_KEYS: &[&str] = &["runs-on", "runs_on", "uses"];

// ---------------------------------------------------------------------------------------------
// Parsed tree (aliases and merge keys resolved; duplicate keys recorded)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Node {
    Scalar {
        text: String,
        line: usize,
        props: bool,
    },
    Seq {
        items: Vec<Node>,
        props: bool,
    },
    Map {
        entries: Vec<Entry>,
        props: bool,
    },
}

#[derive(Clone, Debug)]
struct Entry {
    key: String,
    line: usize,
    value: Node,
}

enum Frame {
    Seq {
        items: Vec<Node>,
        props: bool,
        anchor: usize,
    },
    Map {
        entries: Vec<Entry>,
        pending: Option<(String, usize)>,
        props: bool,
        anchor: usize,
    },
}

struct Builder<'a> {
    file: &'a str,
    stack: Vec<Frame>,
    anchors: HashMap<usize, Node>,
    root: Option<Node>,
    defects: Vec<String>,
}

fn with_props(mut n: Node) -> Node {
    match &mut n {
        Node::Scalar { props, .. } | Node::Seq { props, .. } | Node::Map { props, .. } => {
            *props = true
        }
    }
    n
}

impl Builder<'_> {
    fn add(&mut self, node: Node) {
        match self.stack.last_mut() {
            None => {
                if self.root.is_some() {
                    self.defects
                        .push(format!("{}: more than one YAML document", self.file));
                } else {
                    self.root = Some(node);
                }
            }
            Some(Frame::Seq { items, .. }) => items.push(node),
            Some(Frame::Map {
                entries, pending, ..
            }) => match pending.take() {
                None => match node {
                    Node::Scalar { text, line, .. } => *pending = Some((text, line)),
                    _ => self
                        .defects
                        .push(format!("{}: non-scalar mapping key", self.file)),
                },
                Some((key, line)) => entries.push(Entry {
                    key,
                    line,
                    value: node,
                }),
            },
        }
    }

    fn finish(&mut self, node: Node, anchor: usize) {
        if anchor != 0 {
            self.anchors.insert(anchor, node.clone());
        }
        self.add(node);
    }

    fn event(&mut self, ev: Event<'_>, line: usize) {
        match ev {
            Event::Scalar(value, _style, anchor, tag) => {
                let props = anchor != 0 || tag.is_some();
                self.finish(
                    Node::Scalar {
                        text: value.into_owned(),
                        line,
                        props,
                    },
                    anchor,
                );
            }
            Event::SequenceStart(_, anchor, tag) => self.stack.push(Frame::Seq {
                items: Vec::new(),
                props: anchor != 0 || tag.is_some(),
                anchor,
            }),
            Event::SequenceEnd => {
                if let Some(Frame::Seq {
                    items,
                    props,
                    anchor,
                }) = self.stack.pop()
                {
                    self.finish(Node::Seq { items, props }, anchor);
                }
            }
            Event::MappingStart(_, anchor, tag) => self.stack.push(Frame::Map {
                entries: Vec::new(),
                pending: None,
                props: anchor != 0 || tag.is_some(),
                anchor,
            }),
            Event::MappingEnd => {
                if let Some(Frame::Map {
                    entries,
                    props,
                    anchor,
                    ..
                }) = self.stack.pop()
                {
                    self.finish(Node::Map { entries, props }, anchor);
                }
            }
            Event::Alias(id) => match self.anchors.get(&id).cloned() {
                Some(n) => self.add(with_props(n)),
                None => self.defects.push(format!(
                    "{}: alias to an unknown anchor (line {line})",
                    self.file
                )),
            },
            _ => {}
        }
    }
}

/// Where a mapping sits in a workflow. Schema-key case is enforced only at the strict positions;
/// everywhere else a key is user data (job IDs, matrix dimensions, secrets, inputs, env).
#[derive(Clone, Copy, PartialEq)]
enum Pos {
    Root,
    On,
    Trigger,
    Jobs,
    Job,
    Strategy,
    Steps,
    Step,
    Other,
}

impl Pos {
    fn strict(self) -> bool {
        matches!(
            self,
            Pos::Root | Pos::On | Pos::Trigger | Pos::Job | Pos::Strategy | Pos::Step
        )
    }

    /// The position of the value under `key` in a mapping at this position.
    fn child(self, key: &str) -> Pos {
        match (self, key) {
            (Pos::Root, "on") => Pos::On,
            (Pos::Root, "jobs") => Pos::Jobs,
            (Pos::On, _) => Pos::Trigger,
            (Pos::Jobs, _) => Pos::Job,
            (Pos::Job, "strategy") => Pos::Strategy,
            (Pos::Job, "steps") => Pos::Steps,
            _ => Pos::Other,
        }
    }
}

/// Key checks for one mapping. A repeated key FAILS naming both lines: exact everywhere,
/// case-insensitive only at a strict position. A `<<` key is refused. A case variant of a schema
/// key is refused at a strict position; a case variant of a routing key is refused anywhere.
fn check_entries(file: &str, entries: &[Entry], strict: bool, d: &mut Vec<String>) {
    for (i, e) in entries.iter().enumerate() {
        let same = |p: &Entry| {
            if strict {
                p.key.eq_ignore_ascii_case(&e.key)
            } else {
                p.key == e.key
            }
        };
        if let Some(first) = entries[..i].iter().find(|p| same(p)) {
            d.push(format!(
                "{file} lines {} and {}: duplicate key {}",
                first.line, e.line, e.key
            ));
        }
        if e.key == "<<" {
            d.push(format!("{file} line {}: merge key (refused)", e.line));
        }
        let pool = if strict { SCHEMA_KEYS } else { ROUTING_KEYS };
        if let Some(canon) = pool
            .iter()
            .find(|k| **k != e.key && k.eq_ignore_ascii_case(&e.key))
        {
            d.push(format!(
                "{file} line {}: non-canonical key case (refused): {} for {canon}",
                e.line, e.key
            ));
        }
    }
}

/// Walks the parsed tree, applying `check_entries` at every mapping with its position.
fn audit(file: &str, node: &Node, pos: Pos, d: &mut Vec<String>) {
    match node {
        Node::Scalar { .. } => {}
        Node::Seq { items, .. } => {
            let item = if pos == Pos::Steps {
                Pos::Step
            } else {
                Pos::Other
            };
            for i in items {
                audit(file, i, item, d);
            }
        }
        Node::Map { entries, .. } => {
            check_entries(file, entries, pos.strict(), d);
            for e in entries {
                audit(file, &e.value, pos.child(&e.key), d);
            }
        }
    }
}

/// Parses one file. A parse error FAILS closed.
fn parse(file: &str, text: &str, defects: &mut Vec<String>) -> Option<Node> {
    let mut b = Builder {
        file,
        stack: Vec::new(),
        anchors: HashMap::new(),
        root: None,
        defects: Vec::new(),
    };
    for item in Parser::new_from_str(text) {
        match item {
            Ok((ev, span)) => b.event(ev, span.start.line()),
            Err(e) => {
                defects.push(format!("{file}: YAML parse error: {e}"));
                return None;
            }
        }
    }
    defects.append(&mut b.defects);
    if b.root.is_none() {
        defects.push(format!("{file}: no YAML document (empty or comment-only)"));
    }
    b.root
}

impl Node {
    fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map { entries, .. } => entries.iter().find(|e| e.key == key).map(|e| &e.value),
            _ => None,
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Node::Scalar { text, .. } => Some(text),
            _ => None,
        }
    }

    fn props(&self) -> bool {
        match self {
            Node::Scalar { props, .. } | Node::Seq { props, .. } | Node::Map { props, .. } => {
                *props
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// `${{ ... }}` evaluation: lexer, parser, three-valued-free evaluator with enumerated `vars.*`
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Str(String),
    Arr(Vec<String>),
    Bool(bool),
    Null,
}

impl Val {
    fn truthy(&self) -> bool {
        match self {
            Val::Str(s) => !s.is_empty(),
            Val::Arr(a) => !a.is_empty(),
            Val::Bool(b) => *b,
            Val::Null => false,
        }
    }
}

enum Ex {
    Lit(Val),
    Ident(String),
    Eq(Box<Ex>, Box<Ex>),
    Ne(Box<Ex>, Box<Ex>),
    And(Box<Ex>, Box<Ex>),
    Or(Box<Ex>, Box<Ex>),
}

fn lex(s: &str) -> Result<Vec<String>, String> {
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

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || "_.-".contains(c)
}

/// One token starting at `i`: the token (none for whitespace) and the index after it.
fn lex_one(cs: &[char], i: usize) -> Result<(Option<String>, usize), String> {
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

struct Px {
    t: Vec<String>,
    i: usize,
}

impl Px {
    fn peek(&self) -> Option<&str> {
        self.t.get(self.i).map(String::as_str)
    }

    fn next(&mut self) -> Result<String, String> {
        let t = self
            .t
            .get(self.i)
            .cloned()
            .ok_or("unexpected end of expression")?;
        self.i += 1;
        Ok(t)
    }

    fn expect(&mut self, want: &str) -> Result<(), String> {
        match self.next()? {
            t if t == want => Ok(()),
            t => Err(format!("expected {want}, found {t}")),
        }
    }

    fn or(&mut self) -> Result<Ex, String> {
        let mut l = self.and()?;
        while self.peek() == Some("||") {
            self.i += 1;
            l = Ex::Or(Box::new(l), Box::new(self.and()?));
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<Ex, String> {
        let mut l = self.eq()?;
        while self.peek() == Some("&&") {
            self.i += 1;
            l = Ex::And(Box::new(l), Box::new(self.eq()?));
        }
        Ok(l)
    }

    fn eq(&mut self) -> Result<Ex, String> {
        let l = self.atom()?;
        let op = match self.peek() {
            Some("==") => Ex::Eq,
            Some("!=") => Ex::Ne,
            _ => return Ok(l),
        };
        self.i += 1;
        Ok(op(Box::new(l), Box::new(self.atom()?)))
    }

    fn atom(&mut self) -> Result<Ex, String> {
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

fn unquote(t: &str) -> Option<&str> {
    t.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
}

fn eval(e: &Ex, env: &HashMap<String, Val>) -> Result<Val, String> {
    Ok(match e {
        Ex::Lit(v) => v.clone(),
        Ex::Ident(n) => env
            .get(n)
            .cloned()
            .ok_or_else(|| format!("unknown value {n}"))?,
        Ex::Eq(a, b) => Val::Bool(eval(a, env)? == eval(b, env)?),
        Ex::Ne(a, b) => Val::Bool(eval(a, env)? != eval(b, env)?),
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

fn idents(e: &Ex, out: &mut Vec<String>) {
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
fn is_null_spelling(s: &str) -> bool {
    let t = s.trim();
    t.is_empty() || t == "~" || t.eq_ignore_ascii_case("null")
}

/// A scalar `runs-on` (or an expression's string result) is ONE label: never split on whitespace
/// or commas. A null spelling is refused.
fn scalar_label(s: &str) -> Result<Vec<String>, String> {
    if is_null_spelling(s) {
        return Err("null runs-on (refused)".into());
    }
    Ok(vec![s.trim().to_lowercase()])
}

/// The labels of a JSON list of strings (the sovereign-ci `runs_on` input, passed as a string).
fn json_labels(s: &str) -> Result<Vec<String>, String> {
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
fn has_null_item(items: &[Node]) -> bool {
    items.iter().any(|i| i.text().is_some_and(is_null_spelling))
}

/// The labels of a sequence of plain scalars, lowercased. `None` if any item is not a plain
/// scalar (a nested node, an expression, or a node carrying an anchor, alias or tag).
fn plain_labels(items: &[Node]) -> Option<Vec<String>> {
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
fn outcomes(text: &str, event: &str) -> Result<Vec<Vec<String>>, String> {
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
fn matrix_outcomes(job: &Node, event: &str, ctx: &str, d: &mut Vec<String>) -> Vec<Vec<String>> {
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
fn job_outcomes(ctx: &str, job: &Node, event: &str, d: &mut Vec<String>) -> Vec<Vec<String>> {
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
fn never_on_pr(job: &Node) -> bool {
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

// ---------------------------------------------------------------------------------------------
// Checker
// ---------------------------------------------------------------------------------------------

fn triggers(on: Option<&Node>) -> Vec<String> {
    match on {
        Some(Node::Scalar { text, .. }) => vec![text.to_lowercase()],
        Some(Node::Seq { items, .. }) => items
            .iter()
            .filter_map(|i| i.text())
            .map(str::to_lowercase)
            .collect(),
        Some(Node::Map { entries, .. }) => entries.iter().map(|e| e.key.to_lowercase()).collect(),
        None => Vec::new(),
    }
}

fn check_sovereign(file: &str, key: &str, job: &Node, d: &mut Vec<String>) {
    let ctx = format!("pull_request sovereign-ci call {file} {key}");
    let Some(with @ Node::Map { .. }) = job.get("with") else {
        d.push(format!("{ctx} has no with.runs_on"));
        return;
    };
    let Some(ro) = with.get("runs_on") else {
        d.push(format!("{ctx} has no with.runs_on"));
        return;
    };
    if with.props() || ro.props() {
        d.push(format!(
            "{ctx} runs_on carries an anchor, alias or tag (refused)"
        ));
        return;
    }
    let Some(text) = ro.text() else {
        d.push(format!("{ctx} runs_on is not a string"));
        return;
    };
    // An expression inside the value is evaluated by the caller, not by this checker: refuse it.
    if text.contains("${{") {
        d.push(format!(
            "{ctx} runs_on contains an expression (cannot be checked)"
        ));
        return;
    }
    match json_labels(text) {
        Err(e) => d.push(format!("{ctx} runs_on {e}")),
        Ok(labels) if labels.is_empty() => d.push(format!("{ctx} runs_on names no labels")),
        Ok(labels) => {
            if labels.iter().any(|x| x == CLEAN_ROOM) && !SIGNING_CALLERS.contains(&(file, key)) {
                d.push(format!(
                    "{ctx} passes clean-room (only signing callers may)"
                ));
            }
        }
    }
}

/// A pull_request job: no clean-room on a PR event; a job moved to a pool for PRs keeps clean-room on push.
fn check_pr_job(
    file: &str,
    key: &str,
    job: &Node,
    all: &[(String, Node)],
    visited: &mut Vec<String>,
    d: &mut Vec<String>,
) {
    if never_on_pr(job) {
        return;
    }
    let ctx = format!("pull_request job {file} {key}");
    if let Some(uses) = job.get("uses") {
        check_pr_uses(&ctx, file, key, job, uses, all, visited, d);
        return;
    }
    let pr = job_outcomes(&ctx, job, "pull_request", d);
    check_pr_labels(&ctx, &pr, d);
    let moved = pr
        .iter()
        .any(|l| !l.iter().any(|x| x == CLEAN_ROOM || x == GATE_SEAT));
    if moved {
        for labels in job_outcomes(&ctx, job, "push", d) {
            if !labels.iter().any(|x| x == CLEAN_ROOM) {
                d.push(format!(
                    "{ctx} moves on push: a push run must keep clean-room"
                ));
            }
        }
    }
}

/// A `uses:` job on a pull_request run: local callees are followed, sovereign-ci is its own rule,
/// any other remote must be allowlisted.
#[allow(clippy::too_many_arguments)]
fn check_pr_uses(
    ctx: &str,
    file: &str,
    key: &str,
    job: &Node,
    uses: &Node,
    all: &[(String, Node)],
    visited: &mut Vec<String>,
    d: &mut Vec<String>,
) {
    let Some(u) = uses.text() else {
        d.push(format!(
            "{ctx} uses is not a plain string (cannot be checked)"
        ));
        return;
    };
    if u.contains("${{") {
        d.push(format!(
            "{ctx} uses contains an expression (cannot be checked)"
        ));
        return;
    }
    if u.starts_with("./") {
        check_local_callee(ctx, u, all, visited, d);
    } else {
        let path = u.split('@').next().unwrap_or_default();
        if path == SOVEREIGN_CI {
            check_sovereign(file, key, job, d);
        } else if !REMOTE_REUSABLE_ALLOWLIST.contains(&path) {
            d.push(format!(
                "{ctx} calls an unlisted remote reusable workflow: {path}"
            ));
        }
    }
}

/// The pull_request labels of a job: each leg must name a pool, never clean-room or only generic labels.
fn check_pr_labels(ctx: &str, pr: &[Vec<String>], d: &mut Vec<String>) {
    for labels in pr {
        if labels.is_empty() {
            d.push(format!("{ctx} runs-on collects no labels"));
        } else if labels.iter().any(|l| l == CLEAN_ROOM) {
            d.push(format!(
                "{ctx} can reach clean-room on a pull_request event"
            ));
        } else if labels.iter().all(|l| GENERIC.contains(&l.as_str())) {
            d.push(format!("{ctx} runs on generic labels only"));
        }
    }
}

/// Follows a local reusable workflow and checks each of its jobs as a pull_request job. The callee
/// is matched by its exact file name; case-colliding names are refused in `check_files`.
fn check_local_callee(
    ctx: &str,
    u: &str,
    all: &[(String, Node)],
    visited: &mut Vec<String>,
    d: &mut Vec<String>,
) {
    let name = u.strip_prefix("./.github/workflows/").unwrap_or_default();
    let found = all.iter().find(|(f, _)| f == name);
    let Some((cfile, croot)) = found else {
        d.push(format!(
            "{ctx} calls a local reusable workflow that is missing: {u}"
        ));
        return;
    };
    if visited.iter().any(|v| v == cfile) {
        return;
    }
    visited.push(cfile.clone());
    if let Some(Node::Map { entries, .. }) = croot.get("jobs") {
        for e in entries {
            check_pr_job(cfile, &e.key, &e.value, all, visited, d);
        }
    }
}

fn check_release(file: &str, key: &str, job: &Node, d: &mut Vec<String>) {
    let ctx = format!("release job {file} {key}");
    for labels in job_outcomes(&ctx, job, "push", d) {
        let darwin = labels.iter().any(|l| l == MACOS_LABEL);
        if !darwin && !labels.iter().any(|l| l == CLEAN_ROOM) {
            d.push(format!("release job lost clean-room: {file} {key}"));
        }
    }
}

fn check_workflow(file: &str, root: &Node, all: &[(String, Node)], d: &mut Vec<String>) {
    let Node::Map { .. } = root else {
        d.push(format!("{file}: top level is not a mapping"));
        return;
    };
    let pr = triggers(root.get("on"))
        .iter()
        .any(|t| t == "pull_request" || t == "pull_request_target");
    // A missing or non-mapping `jobs` is a defect, and the release-job check still runs below
    // (with no jobs), so every missing release job is named.
    let entries: &[Entry] = match root.get("jobs") {
        Some(Node::Map { entries, .. }) => entries,
        _ => {
            d.push(format!("{file}: jobs is missing or not a mapping"));
            &[]
        }
    };
    for e in entries {
        if !matches!(e.value, Node::Map { .. }) {
            d.push(format!("{file} {}: job is not a mapping", e.key));
            continue;
        }
        if pr {
            check_pr_job(file, &e.key, &e.value, all, &mut Vec::new(), d);
        }
        if RELEASE_JOBS.iter().any(|(f, j)| *f == file && *j == e.key) {
            check_release(file, &e.key, &e.value, d);
        }
    }
    for (f, j) in RELEASE_JOBS {
        if *f == file && !entries.iter().any(|e| e.key == *j) {
            d.push(format!("release job missing: {file} {j}"));
        }
    }
}

/// Checks a set of workflow files given as (file name, YAML text). Empty result is a PASS.
pub fn check_files(files: &[(&str, &str)]) -> Vec<String> {
    let mut d = Vec::new();
    for (i, (a, _)) in files.iter().enumerate() {
        for (b, _) in &files[i + 1..] {
            if a != b && a.eq_ignore_ascii_case(b) {
                d.push(format!(
                    "case-colliding workflow filenames (refused): {a} and {b}"
                ));
            }
        }
    }
    let mut parsed: Vec<(String, Node)> = Vec::new();
    for (file, text) in files {
        if let Some(root) = parse(file, text, &mut d) {
            audit(file, &root, Pos::Root, &mut d);
            parsed.push((file.to_string(), root));
        }
    }
    for (file, root) in &parsed {
        check_workflow(file, root, &parsed, &mut d);
    }
    for f in RELEASE_FILES {
        if !parsed.iter().any(|(n, _)| n == f) {
            d.push(format!("release workflow missing: {f}"));
        }
    }
    d
}

/// Paths from a directory listing. An entry that cannot be read is a defect, never skipped.
fn collect_paths<I>(entries: I, dir: &Path, d: &mut Vec<String>) -> Vec<PathBuf>
where
    I: Iterator<Item = std::io::Result<PathBuf>>,
{
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            Ok(p) => out.push(p),
            Err(e) => d.push(format!("cannot read an entry of {}: {e}", dir.display())),
        }
    }
    out
}

/// Checks every *.yml and *.yaml file in `dir`.
pub fn check_dir(dir: &Path) -> Vec<String> {
    let mut d = Vec::new();
    let mut paths = match std::fs::read_dir(dir) {
        Ok(rd) => collect_paths(rd.map(|e| e.map(|e| e.path())), dir, &mut d),
        Err(e) => return vec![format!("cannot read {}: {e}", dir.display())],
    };
    paths.sort();
    let mut owned: Vec<(String, String)> = Vec::new();
    for p in paths {
        if !matches!(p.extension().and_then(|x| x.to_str()), Some("yml" | "yaml")) {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        match std::fs::read_to_string(&p) {
            Ok(t) => owned.push((name, t)),
            Err(e) => d.push(format!("cannot read {name}: {e}")),
        }
    }
    let refs: Vec<(&str, &str)> = owned
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    d.extend(check_files(&refs));
    d
}

// ---------------------------------------------------------------------------------------------
// Tests: the real tree, and fixtures that go both ways
// ---------------------------------------------------------------------------------------------

type Files = Vec<(&'static str, String)>;

fn workflow(trigger: &str, jobs: &[(&str, &str)]) -> String {
    let mut s = format!("on:\n{trigger}jobs:\n");
    for (name, runs_on) in jobs {
        s.push_str(&format!(
            "  {name}:\n    runs-on: {runs_on}\n    steps:\n      - run: echo ok\n"
        ));
    }
    s
}

const PR_TRIGGER: &str = "  push:\n    branches: [main]\n  pull_request:\n";
const TAG_TRIGGER: &str = "  push:\n    tags: ['v*']\n";
const DISPATCH: &str = "  workflow_dispatch:\n";
const SCHEDULE: &str = "  schedule:\n    - cron: '0 1 * * *'\n";
const CLEAN: &str = "[self-hosted, clean-room, X64]";
const TIER2_EXPR: &str = r#"${{ (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#;

fn ci_yml(lockfile_runs_on: &str) -> String {
    format!(
        r#"on:
{PR_TRIGGER}jobs:
  classify:
    runs-on: [self-hosted, gate-light]
    steps:
      - run: echo ok
  ci:
    needs: classify
    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d
    with:
      runs_on: '["self-hosted","clean-room","X64"]'
  lockfile:
    runs-on: {lockfile_runs_on}
    steps:
      - run: echo ok
"#
    )
}

fn release_yml(build_runs_on: &str, publish_runs_on: &str) -> String {
    let mut s = format!("on:\n{TAG_TRIGGER}jobs:\n");
    for (name, runs_on) in [
        ("verify", CLEAN),
        ("create-release", CLEAN),
        ("build-binaries", build_runs_on),
        ("checksums", CLEAN),
        ("dist-artifacts", CLEAN),
        ("publish-release", publish_runs_on),
    ] {
        s.push_str(&format!(
            "  {name}:\n    runs-on: {runs_on}\n    steps:\n      - run: echo ok\n"
        ));
    }
    s
}

fn good() -> Files {
    vec![
        ("ci.yml", ci_yml(TIER2_EXPR)),
        (
            "lint.yml",
            workflow(
                PR_TRIGGER,
                &[("clippy", TIER2_EXPR), ("file-health", TIER2_EXPR)],
            ),
        ),
        ("audit.yml", workflow(PR_TRIGGER, &[("audit", TIER2_EXPR)])),
        (
            "release.yml",
            release_yml(
                "${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, clean-room, X64]",
                CLEAN,
            ),
        ),
        ("binary-release.yml", workflow(DISPATCH, &[("ensure-release", CLEAN), ("build", CLEAN), ("checksums", CLEAN), ("summary", CLEAN)])),
        ("nightly.yml", workflow(SCHEDULE, &[("release", CLEAN)])),
    ]
}

fn run(f: &Files) -> Vec<String> {
    let refs: Vec<(&str, &str)> = f.iter().map(|(n, t)| (*n, t.as_str())).collect();
    check_files(&refs)
}

fn edit(f: &mut Files, name: &str, from: &str, to: &str) {
    let text = &mut f
        .iter_mut()
        .find(|(n, _)| *n == name)
        .expect("fixture file")
        .1;
    assert!(text.contains(from), "fixture drift in {name}: {from:?}");
    *text = text.replacen(from, to, 1);
}

fn assert_pass(f: &Files) {
    let d = run(f);
    assert!(d.is_empty(), "expected PASS, got: {d:#?}");
}

fn assert_fail(f: &Files, needle: &str) {
    let d = run(f);
    assert!(
        d.iter().any(|x| x.contains(needle)),
        "no defect naming {needle:?}; got: {d:#?}"
    );
}

#[test]
fn the_real_workflow_tree_passes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let d = check_dir(&dir);
    assert!(d.is_empty(), "ORDER 146 routing defects: {d:#?}");
}

#[test]
fn good_fixture_passes() {
    assert_pass(&good());
}

#[test]
fn pr_job_on_clean_room_fails() {
    let mut f = good();
    f[0].1 = ci_yml(CLEAN);
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

#[test]
fn pr_expression_with_clean_room_fallback_reachable_fails() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

#[test]
fn pr_spot_expression_with_definite_pool_branch_passes() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1' && fromJSON('["self-hosted","burst-x64","burst-public"]')) || (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_pass(&f);
}

#[test]
fn pool_for_pr_that_also_runs_on_push_fails() {
    let mut f = good();
    edit(&mut f, "lint.yml", TIER2_EXPR, "[self-hosted, tier2]");
    assert_fail(&f, "moves on push: a push run must keep clean-room");
}

#[test]
fn gate_seat_on_pr_and_push_is_not_a_move() {
    let mut f = good();
    edit(&mut f, "audit.yml", TIER2_EXPR, "[self-hosted, gate-light]");
    assert_pass(&f);
}

#[test]
fn unevaluable_runs_on_fails_closed() {
    let mut f = good();
    f[0].1 =
        ci_yml("${{ (github.event_name != 'pull_request') && fromJSON('[\"self-hosted\"]') }}");
    assert_fail(&f, "cannot be evaluated");
}

#[test]
fn release_job_moved_to_pool_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, clean-room, X64]", "[self-hosted, tier2, X64]");
    assert_fail(
        &f,
        "release job lost clean-room: release.yml publish-release",
    );
}

#[test]
fn release_matrix_leg_on_pool_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, tier2]", CLEAN);
    assert_fail(
        &f,
        "release job lost clean-room: release.yml build-binaries",
    );
}

#[test]
fn release_job_missing_fails() {
    let mut f = good();
    edit(
        &mut f,
        "release.yml",
        "  publish-release:",
        "  publish-renamed:",
    );
    assert_fail(&f, "release job missing: release.yml publish-release");
}

#[test]
fn sovereign_call_on_clean_room_outside_the_signing_caller_fails() {
    let mut f = good();
    f.push((
        "other.yml",
        format!(
            "on:\n{PR_TRIGGER}jobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: '[\"self-hosted\",\"clean-room\",\"X64\"]'\n"
        ),
    ));
    assert_fail(&f, "passes clean-room (only signing callers may)");
}

#[test]
fn sovereign_call_without_clean_room_on_pool_passes() {
    let mut f = good();
    f.push((
        "other.yml",
        format!(
            "on:\n{PR_TRIGGER}jobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n"
        ),
    ));
    assert_pass(&f);
}

#[test]
fn duplicate_key_is_refused_naming_both_lines() {
    let mut f = good();
    edit(
        &mut f,
        "ci.yml",
        "  lockfile:\n    runs-on: ",
        "  lockfile:\n    runs-on: [self-hosted, tier2]\n    runs-on: ",
    );
    assert_fail(&f, "duplicate key runs-on");
}

#[test]
fn anchor_on_runs_on_is_refused() {
    let mut f = good();
    edit(
        &mut f,
        "audit.yml",
        TIER2_EXPR,
        "&pool [self-hosted, tier2]",
    );
    assert_fail(&f, "anchor, alias or tag (refused)");
}

#[test]
fn alias_on_runs_on_is_refused() {
    let mut f = good();
    f[2].1 = "on:\n  pull_request:\njobs:\n  base:\n    runs-on: &clean [self-hosted, clean-room]\n    steps:\n      - run: echo ok\n  audit:\n    runs-on: *clean\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "anchor, alias or tag (refused)");
}

#[test]
fn unlisted_remote_reusable_on_pr_fails() {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        "  remote:\n    uses: someone/else/.github/workflows/w.yml@v1\n  clippy:",
    );
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

#[test]
fn local_callee_on_clean_room_is_followed_and_fails() {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        "  call:\n    uses: ./.github/workflows/inner.yml\n  clippy:",
    );
    f.push((
        "inner.yml",
        workflow("  workflow_call:\n", &[("inner", CLEAN)]),
    ));
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

#[test]
fn job_that_never_runs_on_pr_is_not_checked_for_pr_routing() {
    let mut f = good();
    edit(&mut f, "lint.yml", "  clippy:", "  guard:\n    if: github.event_name != 'pull_request'\n    runs-on: [self-hosted, clean-room, X64]\n    steps:\n      - run: echo ok\n  clippy:");
    assert_pass(&f);
}

/// lint.yml (pull_request trigger) with one extra clean-room job whose `if:` is `cond`.
fn guarded_clean_room_job(cond: &str) -> Files {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        &format!("  guard:\n    if: {cond}\n    runs-on: {CLEAN}\n    steps:\n      - run: echo ok\n  clippy:"),
    );
    f
}

#[test]
fn proofs_form_guard_on_clean_room_pr_job_fails() {
    // A label `contains()` cannot be decided, so the job may run on a labelled PR: it is checked.
    let f = guarded_clean_room_job(
        "github.event_name != 'pull_request' || contains(github.event.pull_request.labels.*.name, 'proofs')",
    );
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

#[test]
fn undecidable_needs_if_on_clean_room_pr_job_fails() {
    let f = guarded_clean_room_job("needs.classify.outputs.code == 'true'");
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

#[test]
fn plain_never_on_pr_guard_on_clean_room_passes() {
    assert_pass(&guarded_clean_room_job(
        "github.event_name != 'pull_request'",
    ));
}

#[test]
fn wrapped_never_on_pr_guard_on_clean_room_passes() {
    assert_pass(&guarded_clean_room_job(
        "${{ github.event_name != 'pull_request' }}",
    ));
}

#[test]
fn foreign_owner_sovereign_ci_is_an_unlisted_remote() {
    for uses in [
        "someone/repo/.github/workflows/sovereign-ci.yml@x",
        "paiml/.github/.github/workflows/sovereign-ci.yml-fork@x",
    ] {
        let mut f = good();
        edit(
            &mut f,
            "lint.yml",
            "  clippy:",
            &format!("  call:\n    uses: {uses}\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n  clippy:"),
        );
        assert_fail(&f, "calls an unlisted remote reusable workflow");
    }
}

#[test]
fn parse_error_fails_closed() {
    let mut f = good();
    f[1].1 = "on: [\njobs: {".into();
    assert_fail(&f, "YAML parse error");
}

#[test]
fn unreadable_directory_entry_is_a_defect() {
    let entries: Vec<std::io::Result<PathBuf>> = vec![Err(std::io::Error::other("boom"))];
    let mut d = Vec::new();
    let paths = collect_paths(entries.into_iter(), Path::new(".github/workflows"), &mut d);
    assert!(paths.is_empty());
    assert_eq!(d.len(), 1, "{d:#?}");
    assert!(d[0].contains("cannot read an entry"));
}

// Lane b842 (agy) findings, pinned one per case.

#[test]
fn empty_release_yml_fails() {
    let mut f = good();
    f[3].1 = String::new();
    assert_fail(&f, "no YAML document");
}

#[test]
fn comment_only_workflow_fails() {
    let mut f = good();
    f[1].1 = "# nothing to run here\n".into();
    assert_fail(&f, "no YAML document");
}

#[test]
fn release_yml_without_jobs_names_every_missing_release_job() {
    let mut f = good();
    f[3].1 = "on:\n  push:\n    tags: ['v*']\n".into();
    assert_fail(&f, "release job missing: release.yml verify");
}

#[test]
fn runs_on_item_with_tag_fails() {
    let mut f = good();
    edit(&mut f, "lint.yml", TIER2_EXPR, "[self-hosted, !!str tier2]");
    assert_fail(&f, "runs-on item carries an anchor, alias or tag (refused)");
}

#[test]
fn runs_on_item_alias_fails() {
    let mut f = good();
    f[2].1 = "on:\n  pull_request:\njobs:\n  base:\n    name: &t tier2\n    runs-on: [self-hosted, gate-light]\n    steps:\n      - run: echo ok\n  audit:\n    runs-on: [self-hosted, *t]\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "runs-on item carries an anchor, alias or tag (refused)");
}

#[test]
fn matrix_runner_item_with_tag_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, !!str clean-room, X64]", CLEAN);
    assert_fail(
        &f,
        "matrix runner carries an anchor, alias or tag (refused)",
    );
}

#[test]
fn matrix_runner_nested_item_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, [clean-room, X64]]", CLEAN);
    assert_fail(&f, "matrix runner has a label that cannot be checked");
}

#[test]
fn sovereign_runs_on_with_expression_fails() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"${{ inputs.pool }}\"]'\n".into()));
    assert_fail(&f, "runs_on contains an expression (cannot be checked)");
}

#[test]
fn uses_with_expression_fails() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: 'paiml/.github/.github/workflows/sovereign-ci.yml@${{ inputs.ref }}'\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n".into()));
    assert_fail(&f, "uses contains an expression (cannot be checked)");
}

#[test]
fn sovereign_name_in_a_ref_is_not_sovereign_ci() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: other-org/repo/.github/workflows/other.yml@sovereign-ci.yml\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n".into()));
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

// usf-cop r2 agy finding (paiml/bashrs#842, lane b842): AGY5 classes, each pinned RED -> GREEN.

// AGY5 class 1: a key that matches a schema key only case-insensitively is refused, never looked up.
#[test]
fn non_canonical_key_case_is_refused() {
    let variants = [
        "On:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\nJOBS:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    Runs-On: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    Uses: ./.github/workflows/audit.yml\n",
    ];
    for v in variants {
        let mut f = good();
        f[1].1 = v.into();
        assert_fail(&f, "non-canonical key case (refused)");
    }
}

// AGY5 class 1: duplicate detection compares keys case-insensitively.
#[test]
fn duplicate_key_compares_case_insensitively() {
    let mut f = good();
    f[1].1 = "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    Runs-On: [self-hosted, clean-room]\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "duplicate key");
}

// AGY5 class 2: a repeated `<<` is a duplicate key; it is never resolved first-wins.
#[test]
fn repeated_merge_key_is_refused_not_first_wins() {
    let mut f = good();
    f[1].1 = "a: &a\n  runs-on: [self-hosted, tier2]\nb: &b\n  runs-on: [self-hosted, clean-room]\non:\n  pull_request:\njobs:\n  test:\n    <<: *a\n    <<: *b\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "duplicate key <<");
}

// AGY5 class 2 guard: one merge that would reach clean-room on a PR is refused (AGY6: all `<<` are).
#[test]
fn single_merge_key_reaching_clean_room_on_pr_fails() {
    let mut f = good();
    f[1].1 = "a: &a\n  runs-on: [self-hosted, clean-room]\non:\n  pull_request:\njobs:\n  test:\n    <<: *a\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "merge key (refused)");
}

// AGY5 class 3: a scalar runs-on is ONE label. Whitespace and commas do not split it, so a release
// job without an exact clean-room label fails.
#[test]
fn scalar_runs_on_is_one_label_on_a_release_job() {
    for scalar in [
        "self-hosted clean-room X64",
        "self-hosted, clean-room",
        "not clean-room",
    ] {
        let mut f = good();
        f[3].1 = release_yml(scalar, CLEAN);
        assert_fail(
            &f,
            "release job lost clean-room: release.yml build-binaries",
        );
    }
}

// AGY5 class 3: a sovereign-ci runs_on is a JSON list passed as a string; any other scalar is refused.
#[test]
fn sovereign_runs_on_that_is_not_a_json_list_is_refused() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: 'self-hosted tier2 X64'\n".into()));
    assert_fail(&f, "runs_on is not a JSON list (refused)");
}

// AGY5 class 3: YAML null in every spelling, as a scalar runs-on, names no runner and is refused.
#[test]
fn null_runs_on_is_refused_in_every_spelling() {
    for spelling in ["~", "null", "Null", "NULL", "''", ""] {
        let mut f = good();
        f[1].1 = format!(
            "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: {spelling}\n    steps:\n      - run: echo ok\n"
        );
        assert_fail(&f, "null runs-on (refused)");
    }
}

// AGY5 class 3: a null list item is refused in every spelling, so it cannot satisfy a label check.
#[test]
fn null_list_item_is_refused_in_every_spelling() {
    for item in ["null", "Null", "NULL", "~", "''"] {
        let mut f = good();
        f[1].1 = format!(
            "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, {item}]\n    steps:\n      - run: echo ok\n"
        );
        assert_fail(&f, "null label (refused)");
    }
}

// usf-cop review of 7dacb364 (paiml/forjar#1652, agy b842 AGY6). Schema-key case is enforced by
// POSITION only. User data (job IDs, matrix dimensions, secrets, action inputs, env) may use any
// spelling. A routing key (runs-on, runs_on, uses) is refused in any case variant anywhere.

// AGY6 defect 1 (false positive): user data that spells a schema word in other case PASSES.
#[test]
fn user_data_with_schema_words_in_other_case_passes() {
    let mut f = good();
    f[1].1 = "on:\n  pull_request:\njobs:\n  Push:\n    runs-on: TIER2_PLACEHOLDER\n    strategy:\n      matrix:\n        Runner: [a, b]\n        Type: [x]\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          If: yes\n          Token: abc\n      - run: echo ok\n        env:\n          TOKEN: a\n          token: b\n  Schedule:\n    runs-on: TIER2_PLACEHOLDER\n    secrets:\n      TOKEN: a\n      token: b\n    steps:\n      - run: echo ok\n".replace("TIER2_PLACEHOLDER", TIER2_EXPR).into();
    assert_pass(&f);
}

// AGY6 defect 1 (refusal): a schema key in a schema position is still refused in any case variant.
#[test]
fn schema_key_case_is_refused_at_schema_positions() {
    let variants = [
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    Strategy:\n      matrix:\n        Runner: [a]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - Run: echo ok\n        With:\n          x: 1\n",
        "on:\n  Pull_Request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
    ];
    for v in variants {
        let mut f = good();
        f[1].1 = v.into();
        assert_fail(&f, "non-canonical key case (refused)");
    }
}

// AGY6 defect 1 (refusal): a routing key in any case variant is refused wherever it sits.
#[test]
fn routing_key_case_variant_is_refused_anywhere() {
    let variants = [
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          Runs-On: x\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    strategy:\n      matrix:\n        RUNS-ON: [a]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    secrets:\n      Uses: x\n    steps:\n      - run: echo ok\n",
    ];
    for v in variants {
        let mut f = good();
        f[1].1 = v.into();
        assert_fail(&f, "non-canonical key case (refused)");
    }
}

// AGY6 defect 2: every `<<` merge key is refused, wherever it sits.
#[test]
fn merge_key_anywhere_is_refused() {
    let mut f = good();
    f[1].1 = "a: &a\n  X: 1\non:\n  pull_request:\njobs:\n  test:\n    env:\n      <<: *a\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "merge key (refused)");
}

// AGY6 defect 3: two workflow files whose names differ only by case are refused, never resolved.
#[test]
fn case_colliding_workflow_filenames_are_refused() {
    let mut f = good();
    f.push(("Build.yml", workflow(PR_TRIGGER, &[("build", TIER2_EXPR)])));
    f.push(("build.yml", workflow(PR_TRIGGER, &[("build", CLEAN)])));
    assert_fail(&f, "case-colliding workflow filenames (refused)");
}

// AGY6 defect 3 guard: a local callee is matched by its exact path; a case variant is missing.
#[test]
fn local_callee_path_is_matched_exactly() {
    let mut f = good();
    f[1].1 =
        "on:\n  pull_request:\njobs:\n  call:\n    uses: ./.github/workflows/Audit.yml\n".into();
    assert_fail(
        &f,
        "local reusable workflow that is missing: ./.github/workflows/Audit.yml",
    );
}
