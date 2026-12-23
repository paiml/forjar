//! What the board holds of GitHub: asked by one thread of its own, so that a request for the
//! feed never waits, and no second query starts before the first has ended.

use super::{args, ask, merged_count, Repo, DEADLINE_S};
use crate::feed::{reading_of, Fact};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(30);
const MAX_AGE_S: u64 = 120;

/// The last good count, with the time its query was sent.
#[derive(Debug, Clone, Default)]
pub struct Held(Option<(u64, u64)>);

impl Held {
    /// Takes what one query counted; without a count the old one stays, and grows old.
    pub fn renew(&mut self, count: Option<u64>, sent: u64) {
        self.0 = count.map(|n| (n, sent)).or(self.0);
    }

    /// The fact of `repo` at `now`.
    pub fn facts(&self, repo: &Repo, now: u64) -> BTreeMap<String, Fact> {
        let fact = Fact {
            value: reading_of(self.0.map(|h| Value::from(h.0))),
            measured_at: self.0.map_or(now, |h| h.1),
            source: "github".to_string(),
            max_age_s: MAX_AGE_S,
        };
        BTreeMap::from([(format!("flow.{}.merged_60m", repo.name), fact)])
    }
}

/// The repository asked for and what is held of it.
#[derive(Debug, Clone)]
pub struct Watch {
    repo: Repo,
    held: Arc<Mutex<Held>>,
}

impl Watch {
    /// Starts asking for `repo` every 30 s.
    pub fn start(repo: Repo, clock: fn() -> Option<u64>) -> Self {
        let held = Arc::default();
        let watch = Self { repo, held };
        let asking = watch.clone();
        thread::spawn(move || asking.run(clock));
        watch
    }

    fn run(&self, clock: fn() -> Option<u64>) {
        let args = args(&self.repo);
        loop {
            let next = Instant::now() + EVERY;
            if let Some(sent) = clock() {
                let answer = ask(Path::new("gh"), &args, DEADLINE_S);
                let count = answer.and_then(|a| merged_count(&a, sent));
                self.lock().renew(count, sent);
            }
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The facts held now. Never waits for GitHub.
    pub fn facts(&self, now: u64) -> BTreeMap<String, Fact> {
        self.lock().facts(&self.repo, now)
    }
}
