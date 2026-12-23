//! What the board shows as time passes, from the last good answer and why the last fetch
//! failed. No drawing, no I/O and no clock of its own.

use crate::model::{age_text, rows, Row, NOT_MEASURED, UNKNOWN_AGE};
use forjar_arbiter::feed::{parse, Feed, FEED_STALE_S};

/// Every row is grey when the last good answer is older than this: three missed fetches.
pub const ANSWER_STALE_S: u64 = 15;
/// A fetch starts this long after the one before it, and never while one is open.
pub const FETCH_EVERY_S: u64 = 5;

/// Why a fetch gave no feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Nothing came back: no connection, or no answer in time.
    NoAnswer,
    /// An HTTP status other than 200.
    Status(u16),
    /// The body is not a `board/feed-v1` document.
    NotParsed,
}

impl Failure {
    fn words(self) -> String {
        match self {
            Self::NoAnswer => "no answer".to_string(),
            Self::Status(code) => format!("answered {code}"),
            Self::NotParsed => "answer not parsed".to_string(),
        }
    }
}

/// What an ended request brought, from its status and body; status 0 is no answer at all.
pub fn fetched(status: u16, body: Option<String>) -> Result<String, Failure> {
    match (status, body) {
        (200, Some(body)) => Ok(body),
        (200, None) => Err(Failure::NotParsed),
        (0, _) => Err(Failure::NoAnswer),
        (code, _) => Err(Failure::Status(code)),
    }
}

/// What is held between two fetches.
#[derive(Debug, Default)]
pub struct Board {
    /// The last good feed and when it was asked for.
    last: Option<(Feed, u64)>,
    /// Why the latest fetch failed, if it did.
    failed: Option<Failure>,
    /// When the latest fetch started.
    sent: Option<u64>,
    /// Whether that fetch is still open.
    open: bool,
    /// The latest clock seen.
    seen: u64,
    /// Whether the clock was seen going back since the last good answer.
    set_back: bool,
    /// The same since the open fetch was sent: its answer is dated on the old clock.
    set_back_open: bool,
}

/// What to draw at one clock.
#[derive(Debug)]
pub struct View {
    /// What the title line says is wrong; `None` when nothing is.
    pub status: Option<String>,
    /// One row per fact; none before the first good answer.
    pub rows: Vec<Row>,
}

impl Board {
    /// Whether a fetch should start at `now`. A clock that went back does not hold it off.
    /// Every tick asks, so a step back is seen while nothing is drawn.
    pub fn due(&mut self, now: u64) -> bool {
        self.see(now);
        let waited = |at| now.checked_sub(at).is_none_or(|s| s >= FETCH_EVERY_S);
        !self.open && self.sent.is_none_or(waited)
    }

    /// Notes that a fetch started at `now`.
    pub fn sent(&mut self, now: u64) {
        self.see(now);
        self.set_back_open = false;
        self.sent = Some(now);
        self.open = true;
    }

    /// Takes what one fetch brought, seen at `now`: the body of a 200 answer, or why there is
    /// none. An answer is dated to when its fetch was sent: a frozen page may see it much later.
    pub fn answer(&mut self, now: u64, fetched: Result<&str, Failure>) {
        // Seen while the fetch is still open: a step back shown by its arrival counts.
        self.see(now);
        self.open = false;
        match fetched.and_then(|body| parse(body).map_err(|_| Failure::NotParsed)) {
            Ok(feed) => {
                self.last = Some((feed, self.sent.unwrap_or(now)));
                self.failed = None;
                self.set_back = self.set_back_open;
            }
            Err(why) => self.failed = Some(why),
        }
    }

    /// Notes the clock. A step back cannot be measured, so no age is trusted after one.
    fn see(&mut self, now: u64) {
        let back = now < self.seen;
        self.set_back |= back;
        self.set_back_open |= back && self.open;
        self.seen = now;
    }

    /// The rows and the status at `now`. One failed fetch alone greys nothing.
    pub fn view(&mut self, now: u64) -> View {
        self.see(now);
        let why = self.failed.map(Failure::words);
        let Some((feed, answered)) = &self.last else {
            let status = why.unwrap_or_else(|| "waiting for the feed".to_string());
            return View {
                status: Some(status),
                rows: Vec::new(),
            };
        };
        // `None` when the clock is behind the answer or was set back: nothing is trusted then.
        let since = now.checked_sub(*answered).filter(|_| !self.set_back);
        let lost = !matches!(since, Some(s) if s <= ANSWER_STALE_S);
        let mut rows = rows(feed, now);
        if lost {
            rows.iter_mut().for_each(grey);
        }
        if self.set_back {
            let measured = rows.iter_mut().filter(|row| row.word != NOT_MEASURED);
            measured.for_each(|row| row.age = UNKNOWN_AGE.to_string());
        }
        let ago = || match since {
            Some(s) => format!("last answer {} ago", age_text(s)),
            None => format!("last answer: {UNKNOWN_AGE}"),
        };
        let status = match why {
            Some(why) => Some(format!("{why}, {}", ago())),
            None if lost => Some(ago()),
            None => old_feed(feed, now),
        };
        View { status, rows }
    }
}

/// Turns a row grey. A value that was never measured keeps its word.
fn grey(row: &mut Row) {
    row.grey = true;
    if row.word != NOT_MEASURED {
        row.word = "stale";
    }
}

/// What to say of a feed too old to trust; the age rule has already greyed its rows.
fn old_feed(feed: &Feed, now: u64) -> Option<String> {
    match now.checked_sub(feed.generated_at) {
        Some(age) if age <= FEED_STALE_S => None,
        Some(age) => Some(format!("feed is {} old", age_text(age))),
        None => Some(format!("feed: {UNKNOWN_AGE}")),
    }
}
