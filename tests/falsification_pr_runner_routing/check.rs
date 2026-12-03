//! The routing check, judged on parsed YAML. Rules are listed in main.rs.
use crate::expr;
use serde_yaml_ng::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const PR_RULE: &str = "pr-clean-room";
pub const CALLER_RULE: &str = "caller-runs-on";
pub const RELEASE_RULE: &str = "release-keeps-clean-room";
pub const JUDGE_RULE: &str = "cannot-judge";

/// The pinned clean-room literal the sovereign-ci caller passes as `runs_on` for every event.
pub const CALLER_LITERAL: &str = r#"["self-hosted","clean-room","X64"]"#;

/// Minimum clean-room runner lines per release job (matrix include entries count).
pub const RELEASE_MINIMA: [(&str, usize); 6] = [
    ("verify", 1),
    ("create-release", 1),
    ("build-binaries", 4),
    ("checksums", 1),
    ("dist-artifacts", 1),
    ("publish-release", 1),
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub rule: &'static str,
    pub file: String,
    pub detail: String,
}

fn hit(rule: &'static str, file: &str, detail: impl Into<String>) -> Finding {
    Finding {
        rule,
        file: file.to_string(),
        detail: detail.into(),
    }
}

pub fn render(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(|f| format!("FAIL {} {}: {}", f.rule, f.file, f.detail))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every workflow document in `dir`: `*.yml` and `*.yaml`, sorted.
fn workflow_names(dir: &Path) -> Result<Vec<String>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("read dir {}: {e}", dir.display()))?;
    let mut names = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_workflow = name.ends_with(".yml") || name.ends_with(".yaml");
        if is_workflow && entry.file_type().map_err(|e| e.to_string())?.is_file() {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Parse one document. Tags and merge keys cannot be judged, so they are refused anywhere.
fn load(path: &Path) -> Result<Mapping, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;
    let v: Value = serde_yaml_ng::from_str(&text).map_err(|e| format!("parse: {e}"))?;
    judgeable(&v)?;
    match v {
        Value::Mapping(m) => Ok(m),
        _ => Err("document is not a mapping".into()),
    }
}

fn judgeable(v: &Value) -> Result<(), String> {
    match v {
        Value::Tagged(_) => Err("a YAML tag is not modeled".into()),
        Value::Mapping(m) => {
            for (k, x) in m.iter() {
                if k.as_str() == Some("<<") {
                    return Err("merge key `<<` is not modeled".into());
                }
                judgeable(k)?;
                judgeable(x)?;
            }
            Ok(())
        }
        Value::Sequence(s) => s.iter().try_for_each(judgeable),
        _ => Ok(()),
    }
}

/// A string-keyed entry of a mapping.
fn entry<'a>(m: &'a Mapping, key: &str) -> Option<&'a Value> {
    m.iter()
        .find(|(k, _)| k.as_str() == Some(key))
        .map(|(_, v)| v)
}

fn jobs(root: &Mapping) -> Result<&Mapping, String> {
    match entry(root, "jobs") {
        Some(Value::Mapping(j)) => Ok(j),
        _ => Err("jobs section is not a mapping".into()),
    }
}

/// Every value under a key that `want` accepts, at any depth.
fn collect_map<'a>(m: &'a Mapping, want: &dyn Fn(&str) -> bool, acc: &mut Vec<&'a Value>) {
    for (k, x) in m.iter() {
        if k.as_str().is_some_and(|ks| want(ks)) {
            acc.push(x);
        }
        collect_value(x, want, acc);
    }
}

fn collect_value<'a>(v: &'a Value, want: &dyn Fn(&str) -> bool, acc: &mut Vec<&'a Value>) {
    match v {
        Value::Mapping(m) => collect_map(m, want, acc),
        Value::Sequence(s) => s.iter().for_each(|x| collect_value(x, want, acc)),
        _ => {}
    }
}

/// Every string a runs-on value can take. A shape that is not a string, sequence or mapping is refused.
fn runner_strings(v: &Value, acc: &mut Vec<String>) -> Result<(), String> {
    match v {
        Value::String(s) => {
            acc.push(s.clone());
            Ok(())
        }
        Value::Sequence(items) => items.iter().try_for_each(|x| runner_strings(x, acc)),
        Value::Mapping(m) => m.iter().try_for_each(|(_, x)| runner_strings(x, acc)),
        _ => Err("runs-on shape is not modeled".into()),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Ctx {
    pr: bool,
    prt: bool,
}

/// The string events of an `on:` value, in whatever shape it takes.
fn on_events(on: &Value) -> Result<Vec<&str>, String> {
    match on {
        Value::String(s) => Ok(vec![s.as_str()]),
        Value::Sequence(v) => v
            .iter()
            .map(|x| {
                x.as_str()
                    .ok_or_else(|| "on: list item is not a string".to_string())
            })
            .collect(),
        Value::Mapping(m) => m
            .iter()
            .map(|(k, _)| {
                k.as_str()
                    .ok_or_else(|| "on: key is not a string".to_string())
            })
            .collect(),
        _ => Err("on: shape is not modeled".into()),
    }
}

/// The workflow's own trigger: PR-triggered, and pull_request_target.
fn own_ctx(root: &Mapping) -> Result<Ctx, String> {
    let on = entry(root, "on").ok_or("no on: trigger")?;
    let events = on_events(on)?;
    if events.is_empty() {
        return Err("on: names no event".into());
    }
    Ok(Ctx {
        pr: events
            .iter()
            .any(|e| *e == "pull_request" || *e == "pull_request_target"),
        prt: events.contains(&"pull_request_target"),
    })
}

pub fn check_dir(dir: &Path) -> Vec<Finding> {
    let mut out = Vec::new();
    let names = match workflow_names(dir) {
        Ok(n) if !n.is_empty() => n,
        Ok(_) => {
            return vec![hit(
                JUDGE_RULE,
                &dir.display().to_string(),
                "no workflow files",
            )]
        }
        Err(e) => return vec![hit(JUDGE_RULE, &dir.display().to_string(), e)],
    };
    let mut docs: BTreeMap<String, Mapping> = BTreeMap::new();
    let mut ctx: BTreeMap<String, Ctx> = BTreeMap::new();
    let mut unreadable: BTreeSet<String> = BTreeSet::new();
    for name in &names {
        let parsed = load(&dir.join(name)).and_then(|root| {
            let c = own_ctx(&root)?;
            Ok((root, c))
        });
        match parsed {
            Ok((root, c)) => {
                docs.insert(name.clone(), root);
                ctx.insert(name.clone(), c);
            }
            Err(e) => {
                out.push(hit(JUDGE_RULE, name, e));
                unreadable.insert(name.clone());
            }
        }
    }
    propagate(&docs, &mut ctx, &mut out);
    for (name, c) in &ctx {
        if let (true, Some(root)) = (c.pr, docs.get(name)) {
            check_pr_file(name, root, c.prt, &mut out);
        }
    }
    check_caller(&docs, &unreadable, &mut out);
    check_release(&docs, &unreadable, &mut out);
    let set: BTreeSet<Finding> = out.into_iter().collect();
    set.into_iter().collect()
}

/// A file a PR-context file calls locally (`uses: ./.github/workflows/x.yml`) runs in that PR context.
fn propagate(
    docs: &BTreeMap<String, Mapping>,
    ctx: &mut BTreeMap<String, Ctx>,
    out: &mut Vec<Finding>,
) {
    while spread_once(docs, ctx, out) {}
}

/// One pass over the PR-context files. True when any file's context widened.
fn spread_once(
    docs: &BTreeMap<String, Mapping>,
    ctx: &mut BTreeMap<String, Ctx>,
    out: &mut Vec<Finding>,
) -> bool {
    let callers: Vec<(String, Ctx)> = ctx
        .iter()
        .filter(|(_, c)| c.pr)
        .map(|(n, c)| (n.clone(), *c))
        .collect();
    let mut changed = false;
    for (caller, cc) in callers {
        let Some(root) = docs.get(&caller) else {
            continue;
        };
        for u in local_uses(root) {
            match local_target(&u, docs) {
                Some(target) => {
                    let e = ctx.entry(target).or_default();
                    let before = *e;
                    e.pr = true;
                    e.prt |= cc.prt;
                    changed |= *e != before;
                }
                None => out.push(hit(
                    JUDGE_RULE,
                    &caller,
                    format!("local call `{u}` is not judged"),
                )),
            }
        }
    }
    changed
}

/// Every `uses:` value that starts with `./` in a file's jobs.
fn local_uses(root: &Mapping) -> Vec<String> {
    let Ok(js) = jobs(root) else {
        return Vec::new();
    };
    js.iter()
        .filter_map(|(_, jv)| match jv {
            Value::Mapping(j) => match entry(j, "uses") {
                Some(Value::String(u)) if u.starts_with("./") => Some(u.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The workflow file name a local `./.github/workflows/<name>` call resolves to, when it is one we hold.
fn local_target(u: &str, docs: &BTreeMap<String, Mapping>) -> Option<String> {
    let t = u.strip_prefix("./.github/workflows/")?;
    (!t.contains('/') && docs.contains_key(t)).then(|| t.to_string())
}

fn job_is_exempt(j: &Mapping) -> bool {
    match entry(j, "if") {
        Some(Value::String(s)) => expr::normal(s) == "github.event_name != 'pull_request'",
        _ => false,
    }
}

fn check_pr_file(name: &str, root: &Mapping, prt: bool, out: &mut Vec<Finding>) {
    let js = match jobs(root) {
        Ok(j) => j,
        Err(e) => return out.push(hit(JUDGE_RULE, name, e)),
    };
    for (jk, jv) in js.iter() {
        check_job(name, jk, jv, prt, out);
    }
}

fn check_job(name: &str, jk: &Value, jv: &Value, prt: bool, out: &mut Vec<Finding>) {
    let Some(job) = jk.as_str() else {
        return out.push(hit(JUDGE_RULE, name, "job id is not a string"));
    };
    let Value::Mapping(j) = jv else {
        return out.push(hit(JUDGE_RULE, name, format!("job {job} is not a mapping")));
    };
    // a job whose own if: is exactly the non-PR guard never runs on a PR (never under pull_request_target);
    // a reusable call names no runner here, its called file is judged in this PR context
    if (!prt && job_is_exempt(j)) || entry(j, "uses").is_some() {
        return;
    }
    let Some(ro) = entry(j, "runs-on") else {
        return;
    };
    let mut leaves = Vec::new();
    if let Err(e) = runner_strings(ro, &mut leaves) {
        return out.push(hit(JUDGE_RULE, name, format!("job {job}: {e}")));
    }
    for leaf in leaves {
        judge_leaf(name, job, &leaf, prt, out);
    }
}

fn judge_leaf(name: &str, job: &str, leaf: &str, prt: bool, out: &mut Vec<Finding>) {
    if leaf.contains("${{") {
        if let Err(why) = expr::judge(leaf, prt) {
            out.push(hit(PR_RULE, name, format!("job {job}: {why}: {leaf}")));
        }
    } else if leaf.to_lowercase().contains("clean-room") {
        out.push(hit(
            PR_RULE,
            name,
            format!("job {job}: runs-on names clean-room: {leaf}"),
        ));
    }
}

fn check_caller(
    docs: &BTreeMap<String, Mapping>,
    unreadable: &BTreeSet<String>,
    out: &mut Vec<Finding>,
) {
    let name = "ci.yml";
    let Some(root) = docs.get(name) else {
        if !unreadable.contains(name) {
            out.push(hit(
                CALLER_RULE,
                name,
                "ci.yml is missing: the sovereign-ci caller cannot be judged",
            ));
        }
        return;
    };
    let mut pins = Vec::new();
    collect_map(root, &|k| k == "runs_on", &mut pins);
    if pins.is_empty() {
        out.push(hit(
            CALLER_RULE,
            name,
            "no pinned runs_on: the caller must pass the clean-room literal",
        ));
    }
    for v in pins {
        if v.as_str() != Some(CALLER_LITERAL) {
            out.push(hit(
                CALLER_RULE,
                name,
                format!("want the pinned clean-room literal {CALLER_LITERAL}; got {v:?}"),
            ));
        }
    }
}

fn clean_runner_lines(j: &Mapping) -> usize {
    let mut found = Vec::new();
    collect_map(j, &|k| k == "runs-on" || k == "runner", &mut found);
    found
        .into_iter()
        .filter(|v| {
            let mut leaves = Vec::new();
            // a shape that is not modeled cannot add a clean-room line; the count only needs the strings it has
            let _ = runner_strings(v, &mut leaves);
            leaves
                .iter()
                .any(|l| l.to_lowercase().contains("clean-room"))
        })
        .count()
}

fn check_release(
    docs: &BTreeMap<String, Mapping>,
    unreadable: &BTreeSet<String>,
    out: &mut Vec<Finding>,
) {
    let name = "release.yml";
    let Some(root) = docs.get(name) else {
        if !unreadable.contains(name) {
            out.push(hit(RELEASE_RULE, name, "release.yml is missing"));
        }
        return;
    };
    let js = match jobs(root) {
        Ok(j) => j,
        Err(e) => return out.push(hit(JUDGE_RULE, name, e)),
    };
    for (job, min) in RELEASE_MINIMA {
        let n = match entry(js, job) {
            Some(Value::Mapping(j)) => clean_runner_lines(j),
            _ => 0,
        };
        if n < min {
            out.push(hit(
                RELEASE_RULE,
                name,
                format!("job {job} has {n} clean-room runner lines, need {min}"),
            ));
        }
    }
}
