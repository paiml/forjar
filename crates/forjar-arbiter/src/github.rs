//! Merges of the last hour, asked of GitHub. A count is never too low: what cannot be read
//! whole is not measured.

use crate::arbiter::{count, unix_time};
use crate::feed::secret_text;
use crate::server::unix_now;
use provable_contracts_macros::contract;
use serde_json::Value;
use std::path::Path;

mod ask;
mod checks;
mod full;
mod jobs;
mod mains;
mod reading;
mod runs;
mod text;
mod verdict;
mod watch;
pub use ask::{ask, MAX_ANSWER};
pub use checks::{judge, Commit};
pub use full::{HeldAll, HeldFull};
pub use jobs::{one_run, Named, Workflow};
pub use mains::{mains, mains_args, report_main, Main};
pub use reading::{full_runs, FullRead};
pub use runs::{last_run, Found};
pub use text::{duration, failing};
pub use verdict::{judged, outcome, worded, Full, Judged, Outcome, Run, OLD_S};
pub use watch::{Held, HeldMains, Watch};

/// The most repositories of a board.
pub const MAX_REPOS: usize = 16;
const PAGE: usize = 50;
const DEADLINE_S: u64 = 10;
const FIELDS: &str = "{ pullRequests(states: MERGED, orderBy: {field: UPDATED_AT, \
    direction: DESC}, first: 50) { nodes { mergedAt updatedAt } } }";

/// One repository of the command line.
#[derive(Debug, Clone)]
pub struct Repo {
    owner: String,
    name: String,
    full: Option<Workflow>,
}

impl Repo {
    /// The full-run workflow, if one was named.
    pub fn workflow(&self) -> Option<&Workflow> {
        self.full.as_ref()
    }
}

/// `OWNER/NAME` of ASCII letters, digits, `-`, `_` and `.`, at most 100 characters.
pub fn repo(spec: &str) -> Result<Repo, String> {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    let split = spec.split_once('/').filter(|_| spec.len() <= 100);
    let Some((owner, name)) = split.filter(|(o, n)| word(o) && word(n)) else {
        return Err(format!("bad repository: {spec:?}; use OWNER/NAME"));
    };
    // The feed refuses a whole document for one such name, and the page then shows no row.
    if secret_text(&fact_name(name)) {
        let start: String = name.chars().take(6).collect();
        return Err(format!(
            "bad repository: {owner}/{start}...: the name looks like a key, \
             so the board's feed would refuse it"
        ));
    }
    let (owner, name) = (owner.to_string(), name.to_string());
    let full = None;
    Ok(Repo { owner, name, full })
}

/// The name of the fact that holds the count of the repository `name`.
fn fact_name(name: &str) -> String {
    format!("flow.{name}.merged_60m")
}

/// The repositories of a board: at most 16, each name once, each as `OWNER/NAME` or
/// `OWNER/NAME=FILE[@clock]#JOB[#JOB...]`.
pub fn repos(specs: &[String]) -> Result<Vec<Repo>, String> {
    if specs.len() > MAX_REPOS {
        return Err(format!("more than {MAX_REPOS} repositories"));
    }
    let mut out: Vec<Repo> = Vec::new();
    for spec in specs {
        let new = match spec.split_once('=') {
            None => repo(spec)?,
            Some((spec, text)) => Repo {
                full: Some(jobs::workflow(text)?),
                ..repo(spec)?
            },
        };
        // Facts are named by the name alone, and GitHub does not tell its cases apart.
        if out.iter().any(|r| r.name.eq_ignore_ascii_case(&new.name)) {
            return Err(format!("repository name given twice: {}", new.name));
        }
        out.push(new);
    }
    Ok(out)
}

/// The arguments of the one query: the names go as variables, never into its text.
pub fn args(repos: &[Repo]) -> Vec<String> {
    query(repos, FIELDS)
}

/// One query that asks `fields` of each repository, the i-th as `r<i>`.
fn query(repos: &[Repo], fields: &str) -> Vec<String> {
    let mut args = vec!["api".to_string(), "graphql".to_string()];
    let (mut head, mut body) = (Vec::new(), String::new());
    for (i, repo) in repos.iter().enumerate() {
        head.push(format!("$o{i}: String!, $n{i}: String!"));
        body += &format!(" r{i}: repository(owner: $o{i}, name: $n{i}) {fields}");
        for variable in [
            format!("o{i}={}", repo.owner),
            format!("n{i}={}", repo.name),
        ] {
            args.extend(["-f".to_string(), variable]);
        }
    }
    let head = head.join(", ");
    args.extend(["-f".to_string(), format!("query=query({head}) {{{body} }}")]);
    args
}

/// The merges of each of `n` repositories in the hour before `sent`; `None` for one that the
/// answer does not give whole, or that an error names.
#[contract("live-board-v1", equation = "github_merges")]
pub fn counts(answer: &str, n: usize, sent: u64) -> Vec<Option<u64>> {
    let answer: Value = serde_json::from_str(answer).unwrap_or_default();
    let Some(spoiled) = spoiled(&answer["errors"], n) else {
        return vec![None; n];
    };
    let count = |i: usize| {
        let nodes = &answer["data"][format!("r{i}")]["pullRequests"]["nodes"];
        merged(nodes, sent).filter(|_| !spoiled.contains(&i))
    };
    (0..n).map(count).collect()
}

/// The repositories the errors name; `None` when one error names none of the `n`.
fn spoiled(errors: &Value, n: usize) -> Option<Vec<usize>> {
    if errors.is_null() {
        return Some(Vec::new());
    }
    let named = |error: &Value| {
        let alias = error["path"][0].as_str()?;
        (0..n).find(|i| alias == format!("r{i}"))
    };
    errors.as_array()?.iter().map(named).collect()
}

/// The merges in the hour before `sent`, of a whole list. A full page is whole only when it
/// reaches back past the hour, as it is ordered by the time of the last change.
fn merged(nodes: &Value, sent: u64) -> Option<u64> {
    let nodes = nodes.as_array()?;
    let since = sent.checked_sub(3600)?;
    let time = |node: &Value, key: &str| node[key].as_str().and_then(unix_time);
    let before = count(nodes, |n| Some(time(n, "updatedAt")? < since))?;
    let merged = count(nodes, |n| Some(time(n, "mergedAt")? >= since))?;
    (nodes.len() < PAGE || before > 0).then_some(merged)
}

/// Asks `gh` once and prints the count; the exit code is 0 when it is measured, else 1.
pub fn report(repo: &Repo) -> i32 {
    let sent = unix_now().unwrap_or_default();
    let answer = ask(
        Path::new("gh"),
        &args(std::slice::from_ref(repo)),
        DEADLINE_S,
    );
    let count = answer.and_then(|a| counts(&a, 1, sent)[0]);
    let said = count.map_or_else(|| "not measured".to_string(), |n| n.to_string());
    println!("{}/{} {said}", repo.owner, repo.name);
    i32::from(count.is_none())
}
