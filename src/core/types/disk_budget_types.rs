//! FJ-036: Disk budget types — watermarks and reclaim rules.
//!
//! A `disk_budget` resource declares, per filesystem, how much free space the
//! machine is required to keep and what forjar is allowed to delete to get it
//! back. The design follows the kubelet's image/container GC: a **high
//! watermark** triggers a reclaim pass, and the pass runs until a **low
//! watermark** (expressed here as `target_free_pct`) is restored — not until a
//! fixed age rule has been applied once.
//!
//! That distinction is the whole point. The predecessor of this resource was a
//! shell reaper with a fixed 7-day idle TTL and no notion of free space. It ran
//! daily on lambda-labs, on schedule, exiting 0, through two separate
//! 100%-full events — reclaiming 1.6G in a month while `/` slid from 370G free
//! to 1.2G. Every candidate it saw was younger than its TTL, so "keep (recent
//! build)" was the correct answer to the wrong question. A budget that cannot
//! observe the resource it is budgeting cannot defend it.

use serde::{Deserialize, Serialize};

/// Default used-% at or above which a reclaim pass is triggered.
pub const DEFAULT_HIGH_WATERMARK_PCT: u8 = 85;
/// Default free-% a reclaim pass must restore before it stops.
pub const DEFAULT_TARGET_FREE_PCT: u8 = 20;
/// Default free-GiB below which the budget is CRITICAL (hard drift failure).
pub const DEFAULT_CRITICAL_FREE_GB: u64 = 50;
/// Default used-% of INODES at or above which a reclaim pass is triggered.
/// Inodes are a second, independent budget: a filesystem can be 90% by bytes
/// and 100% by inodes, and an inode-blind reaper then reclaims nothing.
pub const DEFAULT_INODE_HIGH_WATERMARK_PCT: u8 = 85;
/// Default used-% of inodes a reclaim pass must get at or below before it stops.
pub const DEFAULT_INODE_TARGET_USED_PCT: u8 = 80;
/// Default reaper cadence. Hourly, not daily: a box that can burn 250G/day
/// cannot be defended by a once-a-day pass.
/// Hourly is the default; a faster cadence (e.g. `*:0/15`) is an explicit
/// `budget_schedule` declaration. Each pass is bounded (timeout, -xdev, one
/// /proc pass; forjar#727), so the cadence is a choice, not a cost trap.
pub const DEFAULT_SCHEDULE: &str = "hourly";

/// What a reclaim rule looks for under its roots.
///
/// Detection is deliberately **behavioural, never name-based**. The shell
/// predecessor matched `target|target-local|target-private` by name and so was
/// blind to `.target`, which is where 189G of abandoned agent-worktree build
/// output was sitting. Name lists also cut the other way: the `cc` crate ships
/// a real *source* directory at `src/target/`, and a by-name sweep of the cargo
/// registry deletes it, leaving `.cargo-ok` in place so cargo never notices
/// until a much later build fails with an inscrutable `could not compile cc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReclaimKind {
    /// A cargo build directory, identified by the markers cargo itself writes
    /// (`CACHEDIR.TAG` + `.rustc_info.json`). Name-independent by construction.
    #[default]
    CargoTarget,
    /// A Claude Code agent scratchpad (`<root>/<project>/<session>/scratchpad`).
    /// Never reclaimed while its session is live.
    ClaudeScratchpad,
    /// An abandoned git worktree: fully merged/pushed, clean tree, no live
    /// process inside it. Removed whole, then `git worktree prune`d.
    AbandonedWorktree,
    /// Literal paths matched by glob — leaked test fixtures and similar.
    Glob,
    /// Top-level entries under a root whose newest content is older than the
    /// rule's `max_age` (RAID-REAP R1 tmp TTL). An entry holding a deliverable
    /// (`*.mp4`, `receipts/`, ...) is kept, never offered as a candidate.
    TtlTree,
}

impl std::fmt::Display for ReclaimKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CargoTarget => write!(f, "cargo_target"),
            Self::ClaudeScratchpad => write!(f, "claude_scratchpad"),
            Self::AbandonedWorktree => write!(f, "abandoned_worktree"),
            Self::Glob => write!(f, "glob"),
            Self::TtlTree => write!(f, "ttl_tree"),
        }
    }
}

/// Declaration fields for a `disk_budget` resource.
///
/// Grouped into their own struct and `#[serde(flatten)]`-ed into `Resource`,
/// as `BackupSpec` is: the YAML shape is unchanged (`budget_reclaim:` stays top
/// level), and `src/core/types/resource.rs` stays under the 500-line limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskBudgetSpec {
    /// Used-% at or above which a reclaim pass is triggered (default 85).
    #[serde(rename = "budget_high_watermark_pct", default)]
    pub high_watermark_pct: Option<u8>,

    /// Free-% a reclaim pass must restore before it stops (default 20).
    /// Must satisfy `100 - target_free_pct < high_watermark_pct` (hysteresis).
    #[serde(rename = "budget_target_free_pct", default)]
    pub target_free_pct: Option<u8>,

    /// Inode used-% at or above which a reclaim pass is triggered (default 85).
    #[serde(rename = "budget_inode_high_watermark_pct", default)]
    pub inode_high_watermark_pct: Option<u8>,

    /// Inode used-% a reclaim pass must get at or below (default 80).
    /// Must sit strictly below `inode_high_watermark_pct` (hysteresis).
    #[serde(rename = "budget_inode_target_used_pct", default)]
    pub inode_target_used_pct: Option<u8>,

    /// Free-GiB below which the budget is CRITICAL — hard drift failure.
    #[serde(rename = "budget_critical_free_gb", default)]
    pub critical_free_gb: Option<u64>,

    /// systemd `OnCalendar` cadence for the reaper (default "hourly").
    #[serde(rename = "budget_schedule", default)]
    pub schedule: Option<String>,

    /// Ordered reclaim rules, most-disposable first.
    #[serde(rename = "budget_reclaim", default)]
    pub reclaim: Vec<ReclaimRule>,
}

/// One reclaim rule. Rules are applied in declaration order, most-disposable
/// first, and each stops early once the target watermark is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ReclaimRule {
    /// Rule name, surfaced in the reaper log and the reclaim ledger.
    pub name: String,
    /// Absolute roots to scan.
    #[serde(default)]
    pub roots: Vec<String>,
    /// What to detect under `roots`.
    #[serde(default)]
    pub kind: ReclaimKind,
    /// Minimum minutes since last modification before a candidate is eligible.
    ///
    /// This is a floor that protects in-flight work, NOT the reclaim policy —
    /// the policy is the watermark. Keep it small (an hour, not a week): its
    /// only job is to avoid deleting a build that is running right now.
    #[serde(default = "default_min_idle_minutes")]
    pub min_idle_minutes: u64,
    /// TTL for `ttl_tree` (`7d`, `12h`, `30m`, `2w`): an entry none of whose
    /// content changed within this window is a candidate. Required for
    /// `ttl_tree`, rejected for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_age: Option<String>,
    /// Whole days an `abandoned_worktree` must sit idle before it is eligible.
    /// Replaces `min_idle_minutes` for that kind (7 = RAID-REAP R3). Rejected
    /// for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_days: Option<u64>,
}

const fn default_min_idle_minutes() -> u64 {
    60
}

impl ReclaimRule {
    /// The literal (pre-glob) directory a root's candidates must descend from.
    ///
    /// The reaper's SEC011 guard refuses any candidate that is not a strict
    /// descendant of one of these, so a glob that ever resolves a level too
    /// high is refused rather than deleted (forjar#627).
    ///
    /// ```
    /// use forjar::core::types::ReclaimRule;
    /// assert_eq!(ReclaimRule::root_prefix("/tmp/*-target"), "/tmp");
    /// assert_eq!(ReclaimRule::root_prefix("/a/b/c*/d"), "/a/b");
    /// assert_eq!(ReclaimRule::root_prefix("/mnt/targets/"), "/mnt/targets");
    /// assert_eq!(ReclaimRule::root_prefix("/*"), "/");
    /// ```
    pub fn root_prefix(root: &str) -> String {
        let prefix = match root.find(['*', '?', '[']) {
            Some(i) => root[..i].rfind('/').map_or("", |j| &root[..j]),
            None => root.trim_end_matches('/'),
        };
        if prefix.is_empty() {
            "/".to_string()
        } else {
            prefix.to_string()
        }
    }

    /// Refuse a root whose shape can only yield candidates the guard refuses.
    ///
    /// A prefix of `/` would let the rule reach anything, and a glob directly
    /// under a top-level directory other than `/tmp` matches only depth-2
    /// paths, which the guard never deletes — a rule that validates, runs, and
    /// reclaims nothing by construction.
    ///
    /// # Errors
    ///
    /// Returns `Err` naming the rule and root.
    pub fn validate_roots(&self) -> Result<(), String> {
        for root in &self.roots {
            if let Some(why) = self.root_problem(root) {
                return Err(format!(
                    "disk_budget rule '{}': root '{root}' {why}",
                    self.name
                ));
            }
        }
        Ok(())
    }

    /// Why `root` can only yield candidates the guard refuses, if it can.
    fn root_problem(&self, root: &str) -> Option<&'static str> {
        let prefix = Self::root_prefix(root);
        if prefix == "/" {
            return Some(
                "has literal prefix '/', so it could reach anything — declare a deeper root",
            );
        }
        let is_glob = root.contains(['*', '?', '[']);
        if self.kind == ReclaimKind::Glob && !is_glob {
            return Some("(kind glob) has no glob character, so its only candidate is the root itself, which the reaper refuses (not a strict descendant of its own prefix) — add a glob or use a scanning kind");
        }
        // Only a root whose glob is the LAST segment directly under the prefix
        // yields depth-2 candidates; `/home/*/src/*/target` reaches deeper.
        let single_segment = !root[prefix.len()..].trim_matches('/').contains('/');
        let top_level = prefix.starts_with('/') && prefix.matches('/').count() == 1;
        if is_glob && top_level && prefix != "/tmp" && single_segment {
            return Some("matches only depth-2 paths outside /tmp, which the reaper always refuses — the rule would reclaim nothing");
        }
        None
    }
}

/// Resolved, validated budget for one filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskBudget {
    /// Filesystem mount path being budgeted.
    pub path: String,
    /// Used-% at or above which a reclaim pass runs.
    pub high_watermark_pct: u8,
    /// Free-% a reclaim pass must restore before stopping.
    pub target_free_pct: u8,
    /// Free-GiB below which the budget is CRITICAL.
    pub critical_free_gb: u64,
    /// systemd `OnCalendar` cadence for the reaper.
    pub schedule: String,
    /// Ordered reclaim rules.
    pub reclaim: Vec<ReclaimRule>,
    /// Inode used-% at or above which a reclaim pass runs.
    pub inode_high_watermark_pct: u8,
    /// Inode used-% a reclaim pass must get at or below before stopping.
    pub inode_target_used_pct: u8,
}

impl DiskBudget {
    /// Apply the inode watermark pair, rejecting an incoherent one.
    ///
    /// `new` sets the shipped inode defaults (85 / 80); a resource that declares
    /// its own pair replaces them here, so the byte constructor keeps its shape.
    ///
    /// # Errors
    ///
    /// Returns `Err` when either percentage is out of `1..=99`, or when the
    /// target is not strictly below the trigger.
    pub fn with_inode_watermarks(mut self, high: u8, target_used: u8) -> Result<Self, String> {
        validate_pct("inode_high_watermark_pct", high)?;
        validate_pct("inode_target_used_pct", target_used)?;
        if target_used >= high {
            return Err(format!(
                "disk_budget inode hysteresis violated: target {target_used}% used must be \
                 strictly below the {high}% high watermark"
            ));
        }
        self.inode_high_watermark_pct = high;
        self.inode_target_used_pct = target_used;
        Ok(self)
    }

    /// Used-% the reclaim pass must get at or below to satisfy the target.
    ///
    /// ```
    /// use forjar::core::types::DiskBudget;
    /// let b = DiskBudget::new("/", 85, 20, 50, "hourly", vec![]).unwrap();
    /// assert_eq!(b.target_used_pct(), 80);
    /// ```
    pub const fn target_used_pct(&self) -> u8 {
        100 - self.target_free_pct
    }

    /// Build a budget, rejecting incoherent watermark pairs.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a percentage is out of range, or when the pair lacks
    /// hysteresis — see [`Self::validate_hysteresis`] — or when a rule root is
    /// unusable — see [`ReclaimRule::validate_roots`].
    pub fn new(
        path: &str,
        high_watermark_pct: u8,
        target_free_pct: u8,
        critical_free_gb: u64,
        schedule: &str,
        reclaim: Vec<ReclaimRule>,
    ) -> Result<Self, String> {
        validate_pct("high_watermark_pct", high_watermark_pct)?;
        validate_pct("target_free_pct", target_free_pct)?;
        Self::validate_hysteresis(high_watermark_pct, target_free_pct)?;
        for rule in &reclaim {
            rule.validate_roots()?;
        }
        Ok(Self {
            path: path.to_string(),
            high_watermark_pct,
            target_free_pct,
            critical_free_gb,
            schedule: schedule.to_string(),
            reclaim,
            inode_high_watermark_pct: DEFAULT_INODE_HIGH_WATERMARK_PCT,
            inode_target_used_pct: DEFAULT_INODE_TARGET_USED_PCT,
        })
    }

    /// The reclaim target must sit strictly BELOW the trigger.
    ///
    /// If a pass stops while still at or above the high watermark, the next run
    /// re-triggers immediately and the reaper thrashes — deleting on every tick
    /// while never clearing the alarm. This is the kubelet's
    /// `imageGCLowThreshold < imageGCHighThreshold` rule, and it is the reason
    /// the two numbers cannot be collapsed into one.
    ///
    /// # Errors
    ///
    /// Returns `Err` when `100 - target_free_pct >= high_watermark_pct`.
    pub fn validate_hysteresis(high_watermark_pct: u8, target_free_pct: u8) -> Result<(), String> {
        if Self::hysteresis_holds(high_watermark_pct, target_free_pct) {
            return Ok(());
        }
        let target_used = 100u8.saturating_sub(target_free_pct);
        Err(format!(
            "disk_budget hysteresis violated: reclaiming to {target_free_pct}% free leaves \
             used at {target_used}%, which is still at or above the {high_watermark_pct}% \
             trigger — every pass would immediately re-trigger. Require \
             100 - target_free_pct < high_watermark_pct."
        ))
    }

    /// The hysteresis rule itself: allocation-free, so a proof can reach it.
    ///
    /// GH-242. `proof_disk_budget_hysteresis_total` had already been retargeted
    /// away from `DiskBudget::new` at this predicate and STILL cost **48 GB of
    /// RSS at 48 minutes** — to prove integer algebra over 65,536 points. The
    /// remaining cost was `format!` on the error path of `validate_hysteresis`:
    /// CBMC models every path, not merely the one the property asserts on, so
    /// `core::fmt` and a `String` allocation entered the model regardless.
    ///
    /// Splitting the decision from the message is the same fix
    /// `classify_remote` got in `backup_sync_types`, and it is now the rule for
    /// any validator a harness drives: return the verdict, render the text in
    /// the caller.
    #[must_use]
    pub fn hysteresis_holds(high_watermark_pct: u8, target_free_pct: u8) -> bool {
        100u8.saturating_sub(target_free_pct) < high_watermark_pct
    }
}

fn validate_pct(field: &str, v: u8) -> Result<(), String> {
    if v == 0 || v >= 100 {
        return Err(format!("disk_budget {field} must be in 1..=99, got {v}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_coherent() {
        // The shipped defaults must themselves satisfy hysteresis.
        assert!(DiskBudget::validate_hysteresis(
            DEFAULT_HIGH_WATERMARK_PCT,
            DEFAULT_TARGET_FREE_PCT
        )
        .is_ok());
    }

    #[test]
    fn rejects_missing_hysteresis() {
        // 10% free => 90% used, which is above the 85% trigger: thrash.
        let err = DiskBudget::validate_hysteresis(85, 10).unwrap_err();
        assert!(err.contains("hysteresis violated"), "{err}");
    }

    #[test]
    fn rejects_exact_equality() {
        // 15% free => 85% used == trigger. Still thrash: must be strict.
        assert!(DiskBudget::validate_hysteresis(85, 15).is_err());
    }

    #[test]
    fn accepts_one_point_of_margin() {
        assert!(DiskBudget::validate_hysteresis(85, 16).is_ok());
    }

    #[test]
    fn rejects_out_of_range_pct() {
        assert!(DiskBudget::new("/", 0, 20, 50, "hourly", vec![]).is_err());
        assert!(DiskBudget::new("/", 100, 20, 50, "hourly", vec![]).is_err());
        assert!(DiskBudget::new("/", 85, 0, 50, "hourly", vec![]).is_err());
        assert!(DiskBudget::new("/", 85, 100, 50, "hourly", vec![]).is_err());
    }

    #[test]
    fn target_used_pct_is_complement() {
        let b = DiskBudget::new("/", 90, 25, 50, "hourly", vec![]).unwrap();
        assert_eq!(b.target_used_pct(), 75);
    }

    #[test]
    fn reclaim_kind_display_is_snake_case() {
        assert_eq!(ReclaimKind::CargoTarget.to_string(), "cargo_target");
        assert_eq!(
            ReclaimKind::ClaudeScratchpad.to_string(),
            "claude_scratchpad"
        );
        assert_eq!(
            ReclaimKind::AbandonedWorktree.to_string(),
            "abandoned_worktree"
        );
        assert_eq!(ReclaimKind::Glob.to_string(), "glob");
        assert_eq!(ReclaimKind::TtlTree.to_string(), "ttl_tree");
    }

    #[test]
    fn reclaim_kind_default_is_cargo_target() {
        assert_eq!(ReclaimKind::default(), ReclaimKind::CargoTarget);
    }

    #[test]
    fn rule_deserializes_with_default_idle_floor() {
        let r: ReclaimRule =
            serde_yaml_ng::from_str("name: agent-targets\nroots: ['/home/x/src']\n").unwrap();
        assert_eq!(r.min_idle_minutes, 60);
        assert_eq!(r.kind, ReclaimKind::CargoTarget);
    }

    #[test]
    fn rule_roundtrips_through_yaml() {
        let r = ReclaimRule {
            name: "scratch".into(),
            roots: vec!["/tmp/claude-1000".into()],
            kind: ReclaimKind::ClaudeScratchpad,
            min_idle_minutes: 120,
            max_age: None,
            idle_days: None,
        };
        let s = serde_yaml_ng::to_string(&r).unwrap();
        let back: ReclaimRule = serde_yaml_ng::from_str(&s).unwrap();
        assert_eq!(r, back);
    }
}
