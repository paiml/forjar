//! Merges of the last hour, asked of GitHub. A count is never too low: what cannot be read
//! whole is not measured.

use crate::arbiter::{count, unix_time};
use crate::server::unix_now;
use provable_contracts_macros::contract;
use serde_json::Value;
use std::path::Path;

mod ask;
mod watch;
pub use ask::{ask, MAX_ANSWER};
pub use watch::{Held, Watch};

const PAGE: usize = 50;
const DEADLINE_S: u64 = 10;
const QUERY: &str = "query=query($o: String!, $n: String!) { repository(owner: $o, name: $n) \
    { pullRequests(states: MERGED, orderBy: {field: UPDATED_AT, direction: DESC}, first: 50) \
    { nodes { mergedAt updatedAt } } } }";

/// One repository of the command line.
#[derive(Debug, Clone)]
pub struct Repo {
    owner: String,
    name: String,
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
    let (owner, name) = (owner.to_string(), name.to_string());
    Ok(Repo { owner, name })
}

/// The arguments of the query: the names go as variables, never into its text.
pub fn args(repo: &Repo) -> Vec<String> {
    let (owner, name) = (format!("o={}", repo.owner), format!("n={}", repo.name));
    ["api", "graphql", "-f", QUERY, "-f", &owner, "-f", &name]
        .map(str::to_string)
        .to_vec()
}

/// The merges in the hour before `sent`; `None` for an answer with an error or a list that is
/// not whole. A full page is whole only when it reaches back past the hour, as it is ordered by
/// the time of the last change.
#[contract("live-board-v1", equation = "github_merges")]
pub fn merged_count(answer: &str, sent: u64) -> Option<u64> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let nodes = &answer["data"]["repository"]["pullRequests"]["nodes"];
    let nodes = nodes.as_array().filter(|_| answer["errors"].is_null())?;
    let since = sent.checked_sub(3600)?;
    let time = |node: &Value, key: &str| node[key].as_str().and_then(unix_time);
    let before = count(nodes, |n| Some(time(n, "updatedAt")? < since))?;
    let merged = count(nodes, |n| Some(time(n, "mergedAt")? >= since))?;
    (nodes.len() < PAGE || before > 0).then_some(merged)
}

/// Asks `gh` once and prints the count; the exit code is 0 when it is measured, else 1.
pub fn report(repo: &Repo) -> i32 {
    let sent = unix_now().unwrap_or_default();
    let answer = ask(Path::new("gh"), &args(repo), DEADLINE_S);
    let count = answer.and_then(|a| merged_count(&a, sent));
    let said = count.map_or_else(|| "not measured".to_string(), |n| n.to_string());
    println!("{}/{} {said}", repo.owner, repo.name);
    i32::from(count.is_none())
}
