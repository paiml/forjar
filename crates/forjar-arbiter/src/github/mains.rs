//! The state of each repository's main: green or red, since when, and the failing job. A newer
//! run does not hide a red one. What is in doubt is not measured, never green.

use super::{ask, judge, query, spoiled, Commit, Repo, DEADLINE_S};
use crate::arbiter::unix_time;
use crate::feed::secret_text;
use crate::server::unix_now;
use provable_contracts_macros::contract;
use serde_json::Value;
use std::path::Path;

/// Of the newest 10 commits of the default branch, their time and their checks.
const FIELDS: &str = "{ defaultBranchRef { target { ... on Commit { history(first: 10) { \
    nodes { committedDate statusCheckRollup { state contexts(first: 100) { \
    pageInfo { hasNextPage } nodes { ... on CheckRun { name status conclusion } \
    ... on StatusContext { context state } } } } } } } } }";
/// The most characters of a job's name that are told.
const JOB: usize = 60;

/// What the board says of one main.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Main {
    /// Whether the newest finished commit failed.
    pub red: bool,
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

fn duration(secs: u64) -> String {
    let minutes = secs / 60;
    match minutes {
        0..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h {}m", minutes / 60, minutes % 60),
        _ => format!("{}d {}h", minutes / 1440, minutes % 1440 / 60),
    }
}

/// The first failed job and the count of the others. A name that the feed would refuse is
/// withheld, so that the feed still parses.
fn failing(jobs: &[String]) -> String {
    let Some((first, rest)) = jobs.split_first() else {
        return String::new();
    };
    let printed = |c: char| if c.is_control() { '\u{fffd}' } else { c };
    let clean: String = first.chars().map(printed).take(JOB).collect();
    // Replacing a character can complete an address, so both forms are looked at.
    let name = if secret_text(first) || secret_text(&clean) {
        "(name withheld)".to_string()
    } else {
        clean
    };
    match rest.len() {
        0 => format!(": {name}"),
        n => format!(": {name} +{n}"),
    }
}

/// What is said of one repository, its commits newest first; `None` when none of them is red
/// or green.
fn main_of(nodes: &[Value], sent: u64) -> Option<Main> {
    let time = |node: &Value| node["committedDate"].as_str().and_then(unix_time);
    let commits: Vec<(Commit, Option<u64>)> = nodes.iter().map(|n| (judge(n), time(n))).collect();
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
    let mut said = if red { "red" } else { "green" }.to_string();
    for (is, word) in [(running || open, "running"), (unchecked, "newer unchecked")] {
        if is {
            said = format!("{said}, {word}");
        }
    }
    let over = if over { "over " } else { "" };
    let age = duration(sent.saturating_sub(at));
    let said = format!("{said}, {over}{age}{}", failing(jobs));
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
