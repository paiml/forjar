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
    pub(crate) t: Vec<String>,
    pub(crate) i: usize,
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
