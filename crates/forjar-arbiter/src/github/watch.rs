//! What the board holds of GitHub: asked by one thread of its own, so that a request for the
//! feed never waits, and no second query starts before the first has ended.

use super::DEADLINE_S;
use super::{args, ask, counts, fact_name, full_runs, mains, mains_args, HeldAll, Main, Repo};
use crate::feed::{reading_of, Fact};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(30);
const MAX_AGE_S: u64 = 120;
/// The full runs are asked about less often: they change a few times a day.
const FULL_EVERY: Duration = Duration::from_secs(300);

/// A fact read from GitHub.
pub(super) fn fact(name: String, value: Option<Value>, measured_at: u64) -> (String, Fact) {
    let fact = Fact {
        value: reading_of(value),
        measured_at,
        source: "github".to_string(),
        max_age_s: MAX_AGE_S,
    };
    (name, fact)
}

/// The last good count of each repository and of all together, each with the time its query
/// was sent.
#[derive(Debug, Clone)]
pub struct Held {
    each: Vec<Option<(u64, u64)>>,
    all: Option<(u64, u64)>,
}

impl Held {
    /// Nothing read yet, for `n` repositories.
    pub fn new(n: usize) -> Self {
        Self {
            each: vec![None; n],
            all: None,
        }
    }

    /// Takes one query's counts; what it does not give stays as it was, and grows old. The sum
    /// is renewed only when every repository is.
    pub fn renew(&mut self, counts: &[Option<u64>], sent: u64) {
        for (held, count) in self.each.iter_mut().zip(counts) {
            *held = count.map(|n| (n, sent)).or(*held);
        }
        let sum: Option<u64> = counts.iter().copied().sum();
        self.all = sum.map(|n| (n, sent)).or(self.all);
    }

    /// One fact per repository and one for all, at `now`.
    pub fn facts(&self, repos: &[Repo], now: u64) -> BTreeMap<String, Fact> {
        let count = |name: String, held: Option<(u64, u64)>| {
            let value = held.map(|h| Value::from(h.0));
            fact(name, value, held.map_or(now, |h| h.1))
        };
        let each = repos.iter().zip(&self.each);
        let each = each.map(|(r, held)| count(fact_name(&r.name), *held));
        let all = count("flow.merged_60m".to_string(), self.all);
        each.chain([all]).collect()
    }
}

/// A count of red ones: the number, the time of its round, and whether every one was read.
pub(super) type Reds = Option<(u64, u64, bool)>;

/// The value of a count: the number, or `at least N` when a part of its round was unknown.
pub(super) fn red_value(held: Reds) -> Option<Value> {
    held.map(|(n, _, exact)| match exact {
        true => Value::from(n),
        false => Value::from(format!("at least {n}")),
    })
}

/// The red ones after a round. All known: their sum. Some unknown: at least as many are red as
/// were read red, so that number can only raise the held one, and renews none as high.
pub(super) fn red_count(held: Reds, reds: &[Option<u64>], sent: u64) -> Reds {
    if let Some(sum) = reds.iter().copied().sum::<Option<u64>>() {
        return Some((sum, sent, true));
    }
    let read: u64 = reds.iter().flatten().sum();
    match read > held.map_or(0, |h| h.0) {
        true => Some((read, sent, false)),
        false => held,
    }
}

/// The last words for each main and the number of red ones, each with the time its query was
/// sent.
#[derive(Debug, Clone)]
pub struct HeldMains {
    each: Vec<Option<(Main, u64)>>,
    red: Reds,
}

impl HeldMains {
    /// Nothing read yet, for `n` repositories.
    pub fn new(n: usize) -> Self {
        Self {
            each: vec![None; n],
            red: None,
        }
    }

    /// Takes one query's answer; what it does not give stays as it was, and grows old.
    pub fn renew(&mut self, mains: &[Option<Main>], sent: u64) {
        for (held, main) in self.each.iter_mut().zip(mains) {
            if let Some(main) = main {
                *held = Some((main.clone(), sent));
            }
        }
        let red = |main: &Option<Main>| main.as_ref().and_then(|m| m.red).map(u64::from);
        let reds: Vec<Option<u64>> = mains.iter().map(red).collect();
        self.red = red_count(self.red, &reds, sent);
    }

    /// One fact per main and the number of red ones, at `now`.
    pub fn facts(&self, repos: &[Repo], now: u64) -> BTreeMap<String, Fact> {
        let each = repos.iter().zip(&self.each).map(|(repo, held)| {
            let said = held.as_ref().map(|h| Value::from(h.0.said.as_str()));
            let name = format!("main.{}.state", repo.name);
            fact(name, said, held.as_ref().map_or(now, |h| h.1))
        });
        let red = red_value(self.red);
        let red = fact("main.red".to_string(), red, self.red.map_or(now, |h| h.1));
        each.chain([red]).collect()
    }
}

/// The repositories and what is held of them.
#[derive(Debug, Clone)]
pub struct Watch {
    repos: Arc<Vec<Repo>>,
    held: Arc<Mutex<HeldAll>>,
}

impl Watch {
    /// Starts asking every 30 s, and every 300 s about full runs on a thread of its own;
    /// without a repository nothing is run.
    pub fn start(repos: Vec<Repo>, clock: fn() -> Option<u64>) -> Self {
        let held = Arc::new(Mutex::new(HeldAll::new(repos.len())));
        let repos = Arc::new(repos);
        let watch = Self { repos, held };
        if !watch.repos.is_empty() {
            let asking = watch.clone();
            thread::spawn(move || asking.run(clock));
        }
        if watch.repos.iter().any(|repo| repo.workflow().is_some()) {
            let asking = watch.clone();
            thread::spawn(move || asking.run_full(clock));
        }
        watch
    }

    fn run(&self, clock: fn() -> Option<u64>) {
        let (merges, states) = (args(&self.repos), mains_args(&self.repos));
        let n = self.repos.len();
        // The time the query was sent and its answer.
        let asked = |args: &[String]| {
            let sent = clock();
            let answer = ask(Path::new("gh"), args, DEADLINE_S);
            sent.zip(answer)
        };
        loop {
            let next = Instant::now() + EVERY;
            // Two queries, one after the other: a failed one does not take the other.
            if let Some((sent, answer)) = asked(&merges) {
                let counts = counts(&answer, n, sent);
                self.lock().merges.renew(&counts, sent);
            }
            if let Some((sent, answer)) = asked(&states) {
                let mains = mains(&answer, n, sent);
                self.lock().mains.renew(&mains, sent);
            }
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }

    fn run_full(&self, clock: fn() -> Option<u64>) {
        let asked = |args: &[String]| ask(Path::new("gh"), args, DEADLINE_S);
        loop {
            let next = Instant::now() + FULL_EVERY;
            if let Some(sent) = clock() {
                let reads = full_runs(&self.repos, sent, &asked);
                self.lock().full.renew(&self.repos, &reads, sent);
            }
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HeldAll> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The facts held now. Never waits for GitHub.
    pub fn facts(&self, now: u64) -> BTreeMap<String, Fact> {
        if self.repos.is_empty() {
            return BTreeMap::new();
        }
        self.lock().facts(&self.repos, now)
    }
}
