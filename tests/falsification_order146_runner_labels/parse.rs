use super::*;

pub(crate) const CLEAN_ROOM: &str = "clean-room";
pub(crate) const GATE_SEAT: &str = "gate-light";
pub(crate) const GENERIC: &[&str] = &["self-hosted", "x64", "arm64", "linux"];
/// The one sovereign-ci reusable workflow the tree calls (ci.yml), with its `@ref` removed.
pub(crate) const SOVEREIGN_CI: &str = "paiml/.github/.github/workflows/sovereign-ci.yml";
/// Reusable calls whose provenance job signs on the runner input they pass, on same-repo PRs too.
pub(crate) const SIGNING_CALLERS: &[(&str, &str)] = &[("ci.yml", "ci")];
/// Release, tag, publish and sign jobs: clean-room on push.
pub(crate) const RELEASE_JOBS: &[(&str, &str)] = &[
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
pub(crate) const RELEASE_FILES: &[&str] = &["release.yml", "binary-release.yml", "nightly.yml"];
/// Remote reusable workflows a pull_request job may call. sovereign-ci has its own rule.
/// pr-gate.yml: its one job (`authorize`) runs on the gate seat, `[self-hosted, gate-light, gate-light-org]`,
/// checked by reading paiml/.github at HEAD on 2026-12-03. Add a remote only with that check.
pub(crate) const REMOTE_REUSABLE_ALLOWLIST: &[&str] =
    &["paiml/.github/.github/workflows/pr-gate.yml"];
/// Release legs on the macOS build host. Darwin has no clean-room pool; ORDER 146 leaves them.
pub(crate) const MACOS_LABEL: &str = "macos";
/// Keys the checker reads. GitHub's schema matches these case-insensitively, so at a schema
/// position (`Pos::strict`) a spelling that differs only in case is refused, never looked up.
pub(crate) const SCHEMA_KEYS: &[&str] = &[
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
pub(crate) const ROUTING_KEYS: &[&str] = &["runs-on", "runs_on", "uses"];
/// Keywords of `strategy.matrix` itself. Its other keys are dimension names: user data.
pub(crate) const MATRIX_KEYS: &[&str] = &["include", "exclude"];
/// Keys the checker reads inside one `strategy.matrix.include` entry. Other keys are user data.
pub(crate) const INCLUDE_KEYS: &[&str] = &["runner"];

// ---------------------------------------------------------------------------------------------
// Parsed tree (aliases and merge keys resolved; duplicate keys recorded)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(crate) enum Node {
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
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) line: usize,
    pub(crate) value: Node,
}

pub(crate) enum Frame {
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

pub(crate) struct Builder<'a> {
    file: &'a str,
    stack: Vec<Frame>,
    anchors: HashMap<usize, Node>,
    root: Option<Node>,
    defects: Vec<String>,
}

pub(crate) fn with_props(mut n: Node) -> Node {
    match &mut n {
        Node::Scalar { props, .. } | Node::Seq { props, .. } | Node::Map { props, .. } => {
            *props = true
        }
    }
    n
}

impl Builder<'_> {
    pub(crate) fn add(&mut self, node: Node) {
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

    pub(crate) fn finish(&mut self, node: Node, anchor: usize) {
        if anchor != 0 {
            self.anchors.insert(anchor, node.clone());
        }
        self.add(node);
    }

    pub(crate) fn event(&mut self, ev: Event<'_>, line: usize) {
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
pub(crate) enum Pos {
    Root,
    On,
    Trigger,
    Jobs,
    Job,
    Strategy,
    Matrix,
    IncludeList,
    Include,
    Steps,
    Step,
    Other,
}

impl Pos {
    /// The keys a strict position must spell canonically (any case variant is refused).
    pub(crate) fn pool(self) -> &'static [&'static str] {
        match self {
            Pos::Root | Pos::On | Pos::Trigger | Pos::Job | Pos::Strategy | Pos::Step => {
                SCHEMA_KEYS
            }
            Pos::Matrix => MATRIX_KEYS,
            Pos::Include => INCLUDE_KEYS,
            _ => &[],
        }
    }

    pub(crate) fn strict(self) -> bool {
        !self.pool().is_empty()
    }

    /// The position of the value under `key` in a mapping at this position.
    pub(crate) fn child(self, key: &str) -> Pos {
        match (self, key) {
            (Pos::Root, "on") => Pos::On,
            (Pos::Root, "jobs") => Pos::Jobs,
            (Pos::On, _) => Pos::Trigger,
            (Pos::Jobs, _) => Pos::Job,
            (Pos::Job, "strategy") => Pos::Strategy,
            (Pos::Job, "steps") => Pos::Steps,
            (Pos::Strategy, "matrix") => Pos::Matrix,
            (Pos::Matrix, "include") => Pos::IncludeList,
            _ => Pos::Other,
        }
    }
}

/// Key checks for one mapping. A repeated key FAILS naming both lines: exact everywhere,
/// case-insensitive only at a strict position. A `<<` key is refused. A case variant of a key in
/// the position's pool is refused there; a case variant of a routing key is refused anywhere.
pub(crate) fn check_entries(file: &str, entries: &[Entry], pos: Pos, d: &mut Vec<String>) {
    let strict = pos.strict();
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
        let canon = pos
            .pool()
            .iter()
            .chain(ROUTING_KEYS.iter())
            .find(|k| **k != e.key && k.eq_ignore_ascii_case(&e.key));
        if let Some(canon) = canon {
            d.push(format!(
                "{file} line {}: non-canonical key case (refused): {} for {canon}",
                e.line, e.key
            ));
        }
    }
}

/// Walks the parsed tree, applying `check_entries` at every mapping with its position.
pub(crate) fn audit(file: &str, node: &Node, pos: Pos, d: &mut Vec<String>) {
    match node {
        Node::Scalar { .. } => {}
        Node::Seq { items, .. } => {
            let item = match pos {
                Pos::Steps => Pos::Step,
                Pos::IncludeList => Pos::Include,
                _ => Pos::Other,
            };
            for i in items {
                audit(file, i, item, d);
            }
        }
        Node::Map { entries, .. } => {
            check_entries(file, entries, pos, d);
            for e in entries {
                audit(file, &e.value, pos.child(&e.key), d);
            }
        }
    }
}

/// Parses one file. A parse error FAILS closed.
pub(crate) fn parse(file: &str, text: &str, defects: &mut Vec<String>) -> Option<Node> {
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
    pub(crate) fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map { entries, .. } => entries.iter().find(|e| e.key == key).map(|e| &e.value),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Node::Scalar { text, .. } => Some(text),
            _ => None,
        }
    }

    pub(crate) fn props(&self) -> bool {
        match self {
            Node::Scalar { props, .. } | Node::Seq { props, .. } | Node::Map { props, .. } => {
                *props
            }
        }
    }
}
