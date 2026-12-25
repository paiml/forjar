//! The state of each repository's main: green or red, since when, and the failing job. A newer
//! run does not hide a red one. What is in doubt is not measured, never green. The words say what
//! the checks of the newest judged commit say, not that everything was tested.

use super::{ask, duration, failing, judge, query, spoiled, Commit, Repo, DEADLINE_S};
use crate::arbiter::unix_time;
use crate::server::unix_now;
use provable_contracts_macros::contract;
use serde_json::Value;
use std::path::Path;

/// Of the newest 10 commits in the history of the default branch, their name and first parent,
/// their time, their checks and their workflow runs.
const FIELDS: &str = "{ defaultBranchRef { target { ... on Commit { history(first: 10) { \
    nodes { oid parents(first: 1) { nodes { oid } } committedDate statusCheckRollup { state \
    contexts(first: 100) { pageInfo { hasNextPage } nodes { ... on CheckRun { name status \
    conclusion startedAt completedAt checkSuite { databaseId } } ... on StatusContext { context \
    state } } } } checkSuites(first: 100) { pageInfo { hasNextPage } nodes { databaseId createdAt status \
    conclusion workflowRun { event } } } } } } } } }";

/// What the board says of one main.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Main {
    /// Whether main is red or green; `None` when it is unclear.
    pub red: Option<bool>,
    /// The word, what is newer, since when and, if red, the failing job.
    pub said: String,
}

/// The time of the oldest of the unbroken commits that are `red` or not, and whether no other
/// colour was seen behind it; `None` when a time cannot be read.
fn since(commits: &[(Commit, Option<u64>)], red: bool) -> Option<(u64, bool)> {
    let mut oldest = None;
    for (commit, time) in commits {
        match commit.red() {
            None => {}
            Some(r) if r == red => oldest = Some((*time)?),
            Some(_) => return oldest.map(|at| (at, false)),
        }
    }
    oldest.map(|at| (at, true))
}

/// The commits of main itself, newest first: from the first of `nodes` along the first parents.
/// The history also holds the commits of merged branches, which were never main. Where the next
/// first parent is not among the nodes, or cannot be read, main ends.
fn main_line(nodes: &[Value]) -> Vec<&Value> {
    let mut line = Vec::new();
    let mut next = nodes.first();
    while let Some(node) = next.filter(|_| line.len() < nodes.len()) {
        line.push(node);
        let parent = node["parents"]["nodes"][0]["oid"].as_str();
        next = parent.and_then(|oid| nodes.iter().find(|n| n["oid"] == oid));
    }
    line
}

/// What follows the word: since when, and what failed. Of an unclear main only the age of the
/// older commits is known.
fn behind(unclear: bool, age: String, jobs: &[String]) -> String {
    if unclear {
        format!(": newest not judged, older green since {age}")
    } else {
        format!(", {age}{}", failing(jobs))
    }
}

/// What is said of one repository, its history newest first; `None` when no commit of main is
/// red or green.
fn main_of(nodes: &[Value], sent: u64) -> Option<Main> {
    let time = |node: &Value| node["committedDate"].as_str().and_then(unix_time);
    let judged = |node: &Value| (judge(node), time(node));
    let commits: Vec<(Commit, Option<u64>)> = main_line(nodes).into_iter().map(judged).collect();
    let (mut running, mut unchecked) = (false, false);
    let first = commits.iter().position(|(commit, _)| {
        running |= matches!(commit, Commit::Running);
        unchecked |= matches!(commit, Commit::Unknown);
        commit.red().is_some()
    })?;
    let newest = &commits[first].0;
    let red = newest.red()?;
    let (at, over) = since(&commits[first..], red)?;
    let (jobs, open): (&[String], bool) = match newest {
        Commit::Red { jobs, running } => (jobs, *running),
        _ => (&[], false),
    };
    // A green below a commit that nobody judged is no green main: that one may have broken it.
    let unclear = unchecked && !red;
    let word = if unclear { "unclear" } else { "green" };
    let mut said = if red { "red" } else { word }.to_string();
    let newer = unchecked && red;
    for (is, word) in [(running || open, "running"), (newer, "newer unchecked")] {
        if is {
            said = format!("{said}, {word}");
        }
    }
    let over = if over { "over " } else { "" };
    let age = format!("{over}{}", duration(sent.saturating_sub(at)));
    let said = said + &behind(unclear, age, jobs);
    let red = (!unclear).then_some(red);
    Some(Main { red, said })
}

/// The main of each of `n` repositories; `None` for one that an error names, or that has no
/// finished commit to show.
#[contract("live-board-v1", equation = "github_mains")]
pub fn mains(answer: &str, n: usize, sent: u64) -> Vec<Option<Main>> {
    let answer: Value = serde_json::from_str(answer).unwrap_or_default();
    let Some(spoiled) = spoiled(&answer["errors"], n) else {
        return vec![None; n];
    };
    let main = |i: usize| {
        let repo = &answer["data"][format!("r{i}")];
        let nodes = repo["defaultBranchRef"]["target"]["history"]["nodes"].as_array()?;
        main_of(nodes, sent).filter(|_| !spoiled.contains(&i))
    };
    (0..n).map(main).collect()
}

/// The arguments of the one query for the mains.
pub fn mains_args(repos: &[Repo]) -> Vec<String> {
    query(repos, FIELDS)
}

/// Asks `gh` once and prints what is said of the main; the exit code is 0 when it is
/// measured, else 1.
pub fn report_main(repo: &Repo) -> i32 {
    let sent = unix_now().unwrap_or_default();
    let args = mains_args(std::slice::from_ref(repo));
    let answer = ask(Path::new("gh"), &args, DEADLINE_S);
    let main = answer.and_then(|a| mains(&a, 1, sent).remove(0));
    let said = main.as_ref().map_or("not measured", |m| m.said.as_str());
    println!("{}/{} {said}", repo.owner, repo.name);
    i32::from(main.is_none())
}
