//! Merges of the last hour, asked of GitHub. A count is never too low: what cannot be read
//! whole is not measured.

use crate::arbiter::unix_time;
use provable_contracts_macros::contract;
use serde_json::Value;
use std::path::Path;

mod ask;
pub use ask::{ask, MAX_ANSWER};

const PAGE: usize = 50;
const DEADLINE_S: u64 = 10;

/// One repository of the command line.
#[derive(Debug, Clone)]
pub struct Repo {
    owner: String,
    name: String,
}

/// `OWNER/NAME` of ASCII letters, digits, `-`, `_` and `.`, at most 100 characters.
pub fn repos(specs: &[String]) -> Result<Vec<Repo>, String> {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    let repo = |spec: &String| {
        let split = spec.split_once('/').filter(|_| spec.len() <= 100);
        let Some((owner, name)) = split.filter(|(o, n)| word(o) && word(n)) else {
            return Err(format!("bad repository: {spec:?}; use OWNER/NAME"));
        };
        let (owner, name) = (owner.to_string(), name.to_string());
        Ok(Repo { owner, name })
    };
    specs.iter().map(repo).collect()
}

/// The arguments of the one query: names go as variables, never into its text.
pub fn args(repos: &[Repo]) -> Vec<String> {
    let mut args = vec!["api".to_string(), "graphql".to_string()];
    let (mut head, mut body) = (Vec::new(), String::new());
    for (i, repo) in repos.iter().enumerate() {
        head.push(format!("$o{i}: String!, $n{i}: String!"));
        body += &format!(
            " r{i}: repository(owner: $o{i}, name: $n{i}) {{ pullRequests(states: MERGED, \
             orderBy: {{field: UPDATED_AT, direction: DESC}}, first: {PAGE}) \
             {{ nodes {{ mergedAt updatedAt }} }} }}"
        );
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

/// The merges of each of `n` repositories in the hour before `sent`. An answer with an error or
/// without one of the repositories gives none; a list that is not whole gives none for its own.
#[contract("live-board-v1", equation = "github_merges")]
pub fn counts(answer: &str, n: usize, sent: u64) -> Vec<Option<u64>> {
    let answer: Value = serde_json::from_str(answer).unwrap_or_default();
    let repo = |i: usize| &answer["data"][format!("r{i}")];
    if !answer["errors"].is_null() || (0..n).any(|i| !repo(i).is_object()) {
        return vec![None; n];
    }
    let count = |i: usize| merged(&repo(i)["pullRequests"]["nodes"], sent);
    (0..n).map(count).collect()
}

/// The merges in the hour before `sent`. A full page counts only when it reaches back past the
/// hour, as it is ordered by the time of the last change.
fn merged(nodes: &Value, sent: u64) -> Option<u64> {
    let nodes = nodes.as_array()?;
    let since = sent.checked_sub(3600)?;
    let (mut count, mut oldest) = (0, u64::MAX);
    for node in nodes {
        let time = |key: &str| node[key].as_str().and_then(unix_time);
        count += u64::from(time("mergedAt")? >= since);
        oldest = oldest.min(time("updatedAt")?);
    }
    (nodes.len() < PAGE || oldest < since).then_some(count)
}

/// Asks `program` once at `now`: one line per repository, and whether every one is measured.
pub fn report(program: &Path, repos: &[Repo], now: u64) -> (String, bool) {
    let answer = ask(program, &args(repos), DEADLINE_S).unwrap_or_default();
    let counts = counts(&answer, repos.len(), now);
    let line = |(repo, count): (&Repo, &Option<u64>)| {
        let count = count.map_or_else(|| "not measured".to_string(), |n| n.to_string());
        format!("{}/{} {count}\n", repo.owner, repo.name)
    };
    let lines = repos.iter().zip(&counts).map(line).collect();
    (lines, counts.iter().all(Option::is_some))
}
