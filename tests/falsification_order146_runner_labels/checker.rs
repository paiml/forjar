use super::*;

// ---------------------------------------------------------------------------------------------
// Checker
// ---------------------------------------------------------------------------------------------

pub(crate) fn triggers(on: Option<&Node>) -> Vec<String> {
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

pub(crate) fn check_sovereign(file: &str, key: &str, job: &Node, d: &mut Vec<String>) {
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
            check_r326b_outcomes(&ctx, std::slice::from_ref(&labels), d);
            if labels.iter().any(|x| x == CLEAN_ROOM) && !SIGNING_CALLERS.contains(&(file, key)) {
                d.push(format!(
                    "{ctx} passes clean-room (only signing callers may)"
                ));
            }
        }
    }
}

/// The PR-class triggers. Each one is its own event: a job is checked for every event its workflow
/// runs on. An `if:` skips a job only when `if_excludes_pr` proves it false on a pull_request event.
pub(crate) const PR_EVENTS: &[&str] = &["pull_request", "pull_request_target"];

/// The job a PR-class check is running on: its workflow file, job key, the event it runs for, and
/// whether the calling workflow has a pull_request_target trigger (which disables the `if:` skip).
pub(crate) struct JobRef<'a> {
    pub(crate) file: &'a str,
    pub(crate) key: &'a str,
    pub(crate) event: &'a str,
    pub(crate) target: bool,
}

impl JobRef<'_> {
    /// The message prefix naming this job and event.
    pub(crate) fn ctx(&self) -> String {
        format!("{} job {} {}", self.event, self.file, self.key)
    }
}

/// A job of a PR-class workflow, run for `at.event`. Its `runs-on` must never reach clean-room
/// (`check_pr_labels`), unless its `if:` provably excludes PR events (`if_excludes_pr`) on a workflow
/// without pull_request_target. A `uses:` job is followed as described in `check_pr_uses`.
pub(crate) fn check_pr_job(
    at: &JobRef,
    job: &Node,
    all: &[(String, Node)],
    visited: &mut Vec<String>,
    d: &mut Vec<String>,
) {
    let ctx = at.ctx();
    if let Some(uses) = job.get("uses") {
        check_pr_uses(at, job, uses, all, visited, d);
        return;
    }
    // Structural runs-on refusals apply to every job; `if_excludes_pr` skips only the PR label check.
    let pr = job_outcomes(&ctx, job, at.event, d);
    check_r326b_outcomes(&ctx, &pr, d);
    if !at.target && if_excludes_pr(job) {
        return;
    }
    check_pr_labels(&ctx, &pr, d);
}

/// The comparison that excludes pull_request events, spelled exactly as GitHub writes it.
pub(crate) const PR_EXCLUDE: &str = "github.event_name != 'pull_request'";

/// True when the job's `if:` provably excludes pull_request events: the whole `if:` is either one
/// bare expression with no `${{` or `}}` anywhere, or exactly one `${{ ... }}` around the whole
/// value with no further `${{` or `}}` inside; and its first top-level `&&` conjunct is
/// `PR_EXCLUDE`. A mixed or multi-block `if:` is string interpolation on GitHub (a non-empty string
/// is truthy), so it always runs on pull_request and is checked.
pub(crate) fn if_excludes_pr(job: &Node) -> bool {
    let Some(text) = job.get("if").and_then(Node::text) else {
        return false;
    };
    let whole = text.trim();
    let expr = if whole.starts_with("${{") {
        match whole.strip_prefix("${{").and_then(|r| r.strip_suffix("}}")) {
            Some(inner) => inner.trim(),
            None => return false,
        }
    } else {
        whole
    };
    if expr.contains("${{") || expr.contains("}}") {
        return false;
    }
    top_level_conjuncts(expr).is_some_and(|c| c.first() == Some(&PR_EXCLUDE))
}

/// Splits `expr` on top-level `&&`. None when a top-level `||` appears, parentheses do not balance
/// or a quote stays open: the caller then checks the job.
pub(crate) fn top_level_conjuncts(expr: &str) -> Option<Vec<&str>> {
    let b = expr.as_bytes();
    let (mut depth, mut quoted, mut start, mut i) = (0i32, false, 0usize, 0usize);
    let mut out = Vec::new();
    while i < b.len() {
        if scan_byte(b, i, &mut depth, &mut quoted)? == Scan::And {
            out.push(expr[start..i].trim());
            start = i + 2;
            i += 1;
        }
        i += 1;
    }
    if depth != 0 || quoted {
        return None;
    }
    out.push(expr[start..].trim());
    Some(out)
}

#[derive(PartialEq)]
enum Scan {
    Plain,
    And,
}

/// Classifies byte `i` of `b`, updating the quote and parenthesis state. None on a top-level `||`
/// or a closing parenthesis with nothing open.
fn scan_byte(b: &[u8], i: usize, depth: &mut i32, quoted: &mut bool) -> Option<Scan> {
    let top = *depth == 0 && !*quoted;
    let next = b.get(i + 1);
    match b[i] {
        b'\'' => {
            *quoted = !*quoted;
            Some(Scan::Plain)
        }
        _ if *quoted => Some(Scan::Plain),
        b'(' => {
            *depth += 1;
            Some(Scan::Plain)
        }
        b')' => {
            *depth -= 1;
            (*depth >= 0).then_some(Scan::Plain)
        }
        b'|' if top && next == Some(&b'|') => None,
        b'&' if top && next == Some(&b'&') => Some(Scan::And),
        _ => Some(Scan::Plain),
    }
}

/// The pull_request labels of a job: each leg must name a pool, never clean-room or only generic labels.
pub(crate) fn check_pr_labels(ctx: &str, pr: &[Vec<String>], d: &mut Vec<String>) {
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

/// A `uses:` job on a PR-class run: local callees are followed, sovereign-ci is its own rule, any
/// other remote must be allowlisted.
pub(crate) fn check_pr_uses(
    at: &JobRef,
    job: &Node,
    uses: &Node,
    all: &[(String, Node)],
    visited: &mut Vec<String>,
    d: &mut Vec<String>,
) {
    let ctx = at.ctx();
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
        check_local_callee(&ctx, u, all, at, visited, d);
    } else {
        let path = u.split('@').next().unwrap_or_default();
        if path == SOVEREIGN_CI {
            check_sovereign(at.file, at.key, job, d);
        } else if !REMOTE_REUSABLE_ALLOWLIST.contains(&path) {
            d.push(format!(
                "{ctx} calls an unlisted remote reusable workflow: {path}"
            ));
        }
    }
}

/// Follows a local reusable workflow and checks each of its jobs as a pull_request job. The callee
/// is matched by its exact file name; case-colliding names are refused in `check_files`.
pub(crate) fn check_local_callee(
    ctx: &str,
    u: &str,
    all: &[(String, Node)],
    caller: &JobRef,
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
            let at = JobRef {
                file: cfile,
                key: &e.key,
                event: caller.event,
                target: caller.target,
            };
            check_pr_job(&at, &e.value, all, visited, d);
        }
    }
}

pub(crate) fn check_release(file: &str, key: &str, job: &Node, d: &mut Vec<String>) {
    let ctx = format!("release job {file} {key}");
    for labels in job_outcomes(&ctx, job, "push", d) {
        // The macOS exemption is for a BUILD leg only (BUILD_LEGS, matched by file and job name).
        let build_leg = BUILD_LEGS.contains(&(file, key));
        let darwin = build_leg && labels.iter().any(|l| l == MACOS_LABEL);
        if !darwin && !labels.iter().any(|l| l == CLEAN_ROOM) {
            d.push(format!("release job lost clean-room: {file} {key}"));
        }
    }
}

pub(crate) fn check_workflow(file: &str, root: &Node, all: &[(String, Node)], d: &mut Vec<String>) {
    let Node::Map { .. } = root else {
        d.push(format!("{file}: top level is not a mapping"));
        return;
    };
    let all_triggers = triggers(root.get("on"));
    let target = all_triggers.iter().any(|t| t == "pull_request_target");
    let prs: Vec<String> = all_triggers
        .into_iter()
        .filter(|t| PR_EVENTS.contains(&t.as_str()))
        .collect();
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
        for ev in &prs {
            let at = JobRef {
                file,
                key: &e.key,
                event: ev,
                target,
            };
            check_pr_job(&at, &e.value, all, &mut Vec::new(), d);
        }
        if RELEASE_JOBS.iter().any(|(f, j)| *f == file && *j == e.key) {
            check_release(file, &e.key, &e.value, d);
        } else if e.value.get("runs-on").is_some() {
            let ctx = format!("job {file} {}", e.key);
            let out = job_outcomes(&ctx, &e.value, "push", d);
            check_r326b_outcomes(&ctx, &out, d);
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
pub(crate) fn collect_paths<I>(entries: I, dir: &Path, d: &mut Vec<String>) -> Vec<PathBuf>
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
