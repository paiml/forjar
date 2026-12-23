//! What the board holds of GitHub: asked by one thread of its own, so that a request for the
//! feed never waits, and no second query starts before the first has ended.

use super::{args, ask, counts, Repo, DEADLINE_S};
use crate::feed::{reading_of, Fact};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(30);
const MAX_AGE_S: u64 = 120;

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
        let fact = |name: String, held: Option<(u64, u64)>| {
            let fact = Fact {
                value: reading_of(held.map(|h| Value::from(h.0))),
                measured_at: held.map_or(now, |h| h.1),
                source: "github".to_string(),
                max_age_s: MAX_AGE_S,
            };
            (name, fact)
        };
        let each = repos.iter().zip(&self.each);
        let each = each.map(|(r, held)| fact(format!("flow.{}.merged_60m", r.name), *held));
        let all = fact("flow.merged_60m".to_string(), self.all);
        each.chain([all]).collect()
    }
}

/// The repositories and what is held of them.
#[derive(Debug, Clone)]
pub struct Watch {
    repos: Arc<Vec<Repo>>,
    held: Arc<Mutex<Held>>,
}

impl Watch {
    /// Starts asking every 30 s; without a repository nothing is run.
    pub fn start(repos: Vec<Repo>, clock: fn() -> Option<u64>) -> Self {
        let held = Arc::new(Mutex::new(Held::new(repos.len())));
        let repos = Arc::new(repos);
        let watch = Self { repos, held };
        if !watch.repos.is_empty() {
            let asking = watch.clone();
            thread::spawn(move || asking.run(clock));
        }
        watch
    }

    fn run(&self, clock: fn() -> Option<u64>) {
        let args = args(&self.repos);
        loop {
            let next = Instant::now() + EVERY;
            let sent = clock();
            let answer = ask(Path::new("gh"), &args, DEADLINE_S);
            if let (Some(sent), Some(answer)) = (sent, answer) {
                let counts = counts(&answer, self.repos.len(), sent);
                self.lock().renew(&counts, sent);
            }
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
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
