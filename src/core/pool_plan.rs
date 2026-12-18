//! Pool dry-run plan (#894, slice 4): a pure function from a snapshot (queue per
//! label set, seats, caps) to the actions the pool would take. No I/O, no clock
//! read, nothing is executed; the caller decides what to do with the plan.

use super::pool_reconcile::{HARD_TTL_SECS, SCALE_UP_AGE_SECS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatState {
    Idle,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seat {
    pub id: String,
    pub labels: String,
    pub state: SeatState,
    pub age_secs: u64,
    /// Seconds since the seat last ran a job (meaningful when idle).
    pub idle_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueEntry {
    pub labels: String,
    pub queued: u32,
    pub oldest_age_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub max_seats: u32,
    pub max_seats_per_labels: u32,
    pub max_launch_per_tick: u32,
    pub max_age_secs: u64,
    pub idle_retire_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub queue: Vec<QueueEntry>,
    pub seats: Vec<Seat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Launch {
        labels: String,
        count: u32,
        reason: String,
    },
    Retire {
        seat: String,
        reason: String,
    },
    /// Past max age but busy: stop accepting, retire when the job ends.
    Drain {
        seat: String,
        reason: String,
    },
    Nothing {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    DuplicateSeat(String),
    EmptyLabels,
    DuplicateQueueEntry(String),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateSeat(id) => write!(f, "duplicate seat id: {id}"),
            Self::EmptyLabels => write!(f, "empty label set"),
            Self::DuplicateQueueEntry(l) => write!(f, "duplicate queue entry for labels: {l}"),
        }
    }
}

impl std::error::Error for PlanError {}

/// Canonicalize a comma-joined label set: split on `,`, trim whitespace,
/// ASCII-lowercase, drop empty tokens, sort and deduplicate, then rejoin with `,`.
/// Returns an empty string iff no non-empty label token is present.
fn normalize_labels(raw: &str) -> String {
    let set: BTreeSet<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    set.into_iter().collect::<Vec<_>>().join(",")
}

fn validate(s: &Snapshot) -> Result<(), PlanError> {
    let mut ids = BTreeSet::new();
    for seat in &s.seats {
        if normalize_labels(&seat.labels).is_empty() {
            return Err(PlanError::EmptyLabels);
        }
        if !ids.insert(seat.id.as_str()) {
            return Err(PlanError::DuplicateSeat(seat.id.clone()));
        }
    }
    let mut labels = BTreeSet::new();
    for q in &s.queue {
        let key = normalize_labels(&q.labels);
        if key.is_empty() {
            return Err(PlanError::EmptyLabels);
        }
        if !labels.insert(key.clone()) {
            return Err(PlanError::DuplicateQueueEntry(key));
        }
    }
    Ok(())
}

/// `max_age_secs` clamped to the hard TTL: no caps value keeps a seat past 12 h.
fn effective_max_age(c: &Caps) -> u64 {
    c.max_age_secs.min(HARD_TTL_SECS)
}

/// Decide what to do with one seat: retire, drain, or leave it.
fn seat_action(seat: &Seat, queued: u32, c: &Caps) -> Option<Action> {
    let id = seat.id.clone();
    let max_age = effective_max_age(c);
    if seat.age_secs >= max_age {
        let reason = format!("age {}s >= max {}s", seat.age_secs, max_age);
        return Some(match seat.state {
            SeatState::Idle => Action::Retire { seat: id, reason },
            SeatState::Busy => Action::Drain { seat: id, reason },
        });
    }
    let idle_out =
        seat.state == SeatState::Idle && queued == 0 && seat.idle_secs >= c.idle_retire_secs;
    idle_out.then(|| Action::Retire {
        seat: id,
        reason: format!("idle {}s with empty queue", seat.idle_secs),
    })
}

/// `decide()` scales the whole pool to zero, not up, when it has hosts, none busy and the oldest
/// is at the hard TTL (`max_age_secs`): a tick that retires every seat must not also launch.
fn pool_at_ttl(s: &Snapshot, c: &Caps) -> bool {
    s.seats.iter().all(|x| x.state == SeatState::Idle)
        && s.seats.iter().any(|x| x.age_secs >= effective_max_age(c))
}

/// Count idle seats of one canonical label set that are not being retired this tick.
fn count_idle_kept(s: &Snapshot, retired: &BTreeSet<&str>, labels: &str) -> u32 {
    s.seats
        .iter()
        .filter(|x| !retired.contains(x.id.as_str()))
        .filter(|x| normalize_labels(&x.labels) == labels && x.state == SeatState::Idle)
        .count() as u32
}

/// Count seats that exist now (retirements do not free room until a later tick).
fn count_existing(s: &Snapshot, labels: Option<&str>) -> u32 {
    s.seats
        .iter()
        .filter(|x| labels.is_none_or(|l| normalize_labels(&x.labels) == l))
        .count() as u32
}

/// Reason a due label set got no launch: the first of per-label room, pool
/// room, then the per-tick budget that is zero.
fn blocked_by(labels: &str, queued: u32, room_label: u32, room_total: u32) -> String {
    let cap = match (room_label, room_total) {
        (0, _) => "max_seats_per_labels",
        (_, 0) => "max_seats",
        _ => "max_launch_per_tick",
    };
    format!("{queued} queued for {labels}, launch blocked by {cap}")
}

/// Compute the plan. Order: retirements first, then launches by label set
/// (sorted), so the result is deterministic. Launches are clamped against the
/// seats that exist now: a retirement may fail, so it frees no room until a
/// later tick. Scale-up follows `pool_reconcile::decide()`: a label set scales
/// up when queued jobs exceed its idle seats or its oldest job waited over
/// `SCALE_UP_AGE_SECS`; idle seats retiring this tick still count as idle, and
/// no label set launches in a tick where `decide()` scales to zero (`pool_at_ttl`).
pub fn plan(s: &Snapshot, c: &Caps) -> Result<Vec<Action>, PlanError> {
    validate(s)?;
    let queue: BTreeMap<String, &QueueEntry> = s
        .queue
        .iter()
        .map(|q| (normalize_labels(&q.labels), q))
        .collect();
    let mut actions = Vec::new();
    let mut retired = BTreeSet::new();
    for seat in &s.seats {
        let seat_key = normalize_labels(&seat.labels);
        let queued = queue.get(&seat_key).map_or(0, |q| q.queued);
        if let Some(a) = seat_action(seat, queued, c) {
            if matches!(a, Action::Retire { .. }) {
                retired.insert(seat.id.as_str());
            }
            actions.push(a);
        }
    }
    let mut total_live = count_existing(s, None);
    let mut blocked: Option<String> = None;
    let mut budget = if pool_at_ttl(s, c) {
        0
    } else {
        c.max_launch_per_tick
    };
    for (labels, q) in &queue {
        let idle = count_idle_kept(s, &retired, labels);
        // `decide()` counts every idle seat, a retiring one included: replace it next tick.
        let idle_all = count_idle_kept(s, &BTreeSet::new(), labels);
        let due = q.queued > idle_all || q.oldest_age_secs > SCALE_UP_AGE_SECS;
        if q.queued == 0 || !due {
            continue;
        }
        let want = q.queued.saturating_sub(idle).max(1);
        let room_label = c
            .max_seats_per_labels
            .saturating_sub(count_existing(s, Some(labels)));
        let room_total = c.max_seats.saturating_sub(total_live);
        let count = want.min(room_label).min(room_total).min(budget);
        if count == 0 {
            blocked.get_or_insert_with(|| blocked_by(labels, q.queued, room_label, room_total));
        }
        if count > 0 {
            total_live += count;
            budget -= count;
            actions.push(Action::Launch {
                labels: labels.clone(),
                count,
                reason: format!(
                    "{} queued, {idle} idle, oldest {}s",
                    q.queued, q.oldest_age_secs
                ),
            });
        }
    }
    if actions.is_empty() {
        actions.push(Action::Nothing {
            reason: blocked.unwrap_or_else(|| "queue served, no seat due for retirement".into()),
        });
    }
    Ok(actions)
}

#[cfg(test)]
#[path = "pool_plan_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pool_plan_tests_review.rs"]
mod tests_review;

#[cfg(test)]
#[path = "pool_plan_tests_serde.rs"]
mod tests_serde;

#[cfg(test)]
mod normalize_labels_pins {
    use super::normalize_labels;

    #[test]
    fn trims_whitespace_and_lowercases_tokens() {
        assert_eq!(normalize_labels(" GPU , ,cuda "), "cuda,gpu");
    }

    #[test]
    fn sorts_tokens_into_ascending_order() {
        assert_eq!(normalize_labels("zeta,alpha"), "alpha,zeta");
    }

    #[test]
    fn deduplicates_tokens_that_match_after_lowercasing() {
        assert_eq!(normalize_labels("gpu,GPU,gpu"), "gpu");
    }

    #[test]
    fn returns_empty_when_no_nonempty_token_is_present() {
        assert_eq!(normalize_labels(""), "");
        assert_eq!(normalize_labels(" , ,"), "");
    }
}
