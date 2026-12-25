//! The last full runs of all repositories, in one round: the default branch of each, its runs,
//! and how far behind the judged commits are.

use super::runs::{json, last_run, Ask, Found};
use super::{query, spoiled, worded, Full, Repo};
use provable_contracts_macros::contract;
use serde_json::Value;

const BRANCH: &str = "{ defaultBranchRef { name } }";

/// What one round read of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FullRead {
    /// A call failed, or there is no workflow to ask about.
    Unread,
    /// The runs were read and none of them says anything.
    Nothing,
    /// The words for the row.
    Said(Full),
}

/// A repository to ask about: its place in the list and itself.
type Wanted<'a> = (usize, &'a Repo);

/// What an answer of the query for `n` repositories holds of each, under `field` of its
/// default branch; `Null` for one that an error names.
fn branches(answer: Option<Value>, n: usize, field: &str) -> Vec<Value> {
    let answer = answer.unwrap_or_default();
    let spoiled = spoiled(&answer["errors"], n).unwrap_or_else(|| (0..n).collect());
    let of = |i: usize| {
        let node = &answer["data"][format!("r{i}")]["defaultBranchRef"][field];
        match spoiled.contains(&i) {
            true => Value::Null,
            false => node.clone(),
        }
    };
    (0..n).map(of).collect()
}

/// The one query that asks how far behind the head of its default branch each commit is.
fn compare(of: &[(&Repo, &str)]) -> Vec<String> {
    let mut args = vec!["api".to_string(), "graphql".to_string()];
    let (mut head, mut body) = (Vec::new(), String::new());
    for (i, (repo, sha)) in of.iter().enumerate() {
        head.push(format!("$o{i}: String!, $n{i}: String!, $h{i}: String!"));
        body += &format!(
            " r{i}: repository(owner: $o{i}, name: $n{i}) \
             {{ defaultBranchRef {{ compare(headRef: $h{i}) {{ behindBy }} }} }}"
        );
        let (owner, name) = (&repo.owner, &repo.name);
        for variable in [
            format!("o{i}={owner}"),
            format!("n{i}={name}"),
            format!("h{i}={sha}"),
        ] {
            args.extend(["-f".to_string(), variable]);
        }
    }
    let head = head.join(", ");
    args.extend(["-f".to_string(), format!("query=query({head}) {{{body} }}")]);
    args
}

/// The words for each repository that was read, at `sent`.
fn told(read: &[(Wanted, Found)], sent: u64, ask: Ask) -> Vec<(usize, FullRead)> {
    let judged: Vec<(&Repo, &str)> = read
        .iter()
        .filter_map(|((_, repo), found)| match found {
            Found::Judged(run) => Some((*repo, run.sha.as_str())),
            _ => None,
        })
        .collect();
    let answer = (!judged.is_empty()).then(|| json(ask, &compare(&judged)));
    let mut behind = branches(answer.flatten(), judged.len(), "compare").into_iter();
    let mut words = |found: &Found| match found {
        Found::Judged(run) => {
            let commits = behind.next().and_then(|c| c["behindBy"].as_u64());
            FullRead::Said(worded(run, commits, sent))
        }
        Found::Nothing => FullRead::Nothing,
        Found::NoJob(runs) => FullRead::Said(Full {
            red: None,
            said: format!("not measured: no job of that name in {runs} runs"),
        }),
        Found::Missing(runs) => FullRead::Said(Full {
            red: None,
            said: format!("not measured: job missing in {runs} runs"),
        }),
    };
    read.iter().map(|((i, ..), f)| (*i, words(f))).collect()
}

/// Reads the last full run of every repository that names a workflow, at `sent`.
#[contract("live-board-v1", equation = "full_read")]
pub fn full_runs(repos: &[Repo], sent: u64, ask: Ask) -> Vec<FullRead> {
    let mut out = vec![FullRead::Unread; repos.len()];
    let wanted: Vec<Wanted> = repos
        .iter()
        .enumerate()
        .filter(|(_, repo)| repo.workflow().is_some())
        .collect();
    if wanted.is_empty() {
        return out;
    }
    let asked: Vec<Repo> = wanted.iter().map(|w| w.1.clone()).collect();
    let names = branches(json(ask, &query(&asked, BRANCH)), asked.len(), "name");
    let read: Vec<(Wanted, Found)> = wanted
        .into_iter()
        .zip(names)
        .filter_map(|(one, name)| Some((one, last_run(one.1, name.as_str()?, ask)?)))
        .collect();
    for (i, words) in told(&read, sent, ask) {
        out[i] = words;
    }
    out
}
