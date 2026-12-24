//! What the board holds of the full runs, and all it holds of GitHub put together.

use super::watch::fact;
use super::{Full, FullRead, Held, HeldMains, Repo};
use crate::feed::Fact;
use provable_contracts_macros::contract;
use serde_json::Value;
use std::collections::BTreeMap;

/// How old a row of a full run may be: three rounds.
const MAX_AGE_S: u64 = 900;

/// The last words for each full run and the number of red ones, each with the time its round
/// was sent.
#[derive(Debug, Clone)]
pub struct HeldFull {
    each: Vec<Option<(Full, u64)>>,
    red: Option<(u64, u64)>,
}

impl HeldFull {
    /// Nothing read yet, for `n` repositories.
    pub fn new(n: usize) -> Self {
        Self {
            each: vec![None; n],
            red: None,
        }
    }

    /// Takes one round: an unread repository keeps what it had, which grows old. The number of
    /// red ones is renewed only when every repository with a workflow reads red or green.
    #[contract("live-board-v1", equation = "full_rows")]
    pub fn renew(&mut self, repos: &[Repo], reads: &[FullRead], sent: u64) {
        for (held, read) in self.each.iter_mut().zip(reads) {
            match read {
                FullRead::Said(full) => *held = Some((full.clone(), sent)),
                FullRead::Nothing => *held = None,
                FullRead::Unread => {}
            }
        }
        let named = repos.iter().zip(reads);
        let named: Vec<Option<u64>> = named
            .filter(|(repo, _)| repo.workflow().is_some())
            .map(|(_, read)| match read {
                FullRead::Said(full) => full.red.map(u64::from),
                _ => None,
            })
            .collect();
        let sum: Option<u64> = named.iter().copied().sum();
        let sum = sum.filter(|_| !named.is_empty());
        self.red = sum.map(|n| (n, sent)).or(self.red);
    }

    /// One fact per repository and the number of red ones, at `now`.
    pub fn facts(&self, repos: &[Repo], now: u64) -> BTreeMap<String, Fact> {
        let row = |name: String, value: Option<Value>, at: u64| {
            let (name, mut fact) = fact(name, value, at);
            fact.max_age_s = MAX_AGE_S;
            (name, fact)
        };
        let each = repos.iter().zip(&self.each).map(|(repo, held)| {
            let said = held.as_ref().map(|h| Value::from(h.0.said.as_str()));
            let name = format!("main.{}.full", repo.name);
            row(name, said, held.as_ref().map_or(now, |h| h.1))
        });
        let red = self.red.map(|h| Value::from(h.0));
        let red = row(
            "main.full_red".to_string(),
            red,
            self.red.map_or(now, |h| h.1),
        );
        each.chain([red]).collect()
    }
}

/// All that is held of GitHub.
#[derive(Debug, Clone)]
pub struct HeldAll {
    /// The merges of the last hour.
    pub merges: Held,
    /// The state of each main.
    pub mains: HeldMains,
    /// The last full run of each.
    pub full: HeldFull,
}

impl HeldAll {
    /// Nothing read yet, for `n` repositories.
    pub fn new(n: usize) -> Self {
        Self {
            merges: Held::new(n),
            mains: HeldMains::new(n),
            full: HeldFull::new(n),
        }
    }

    /// Every fact of GitHub the board serves, at `now`.
    pub fn facts(&self, repos: &[Repo], now: u64) -> BTreeMap<String, Fact> {
        let mut facts = self.merges.facts(repos, now);
        facts.extend(self.mains.facts(repos, now));
        facts.extend(self.full.facts(repos, now));
        facts
    }
}
