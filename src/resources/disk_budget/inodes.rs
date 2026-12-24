//! `budget_inode_target_used_pct`: the pass frees what was over its limit at the start.

use crate::core::error::ForjarError;
use crate::core::types::{DiskBudget, DiskBudgetSpec};

/// The declared target. It is at least 1 and below the limit it belongs to.
pub(super) fn target_of(spec: &DiskBudgetSpec) -> Result<Option<u8>, ForjarError> {
    match (spec.inode_target_used_pct, spec.inode_high_watermark_pct) {
        (None, _) => Ok(None),
        (Some(target), Some(high)) if target > 0 && target < high => Ok(Some(target)),
        _ => Err(ForjarError::from_untyped(
            "disk_budget inode_target_used_pct must be at least 1 and below inode_high_watermark_pct",
        )),
    }
}

/// Reaper text for an inode target: functions, start of a triggered pass, exit.
pub(super) fn shell(budget: &DiskBudget) -> [String; 3] {
    let limits = budget
        .inode_high_watermark_pct
        .zip(budget.inode_target_used_pct);
    let Some((high, target)) = limits else {
        return [BYTES_ONLY.into(), String::new(), String::new()];
    };
    [BOTH, START, EXIT].map(|text| {
        text.replace("@HIGH@", &high.to_string())
            .replace("@TARGET@", &target.to_string())
    })
}

const BYTES_ONLY: &str = r#"fb_unreadable() { fb_bytes_unm; }
fb_inodes_high() { false; }
fb_met() { ! fb_bytes_unm && [ "$FB_USED_PCT" -le "$FB_TARGET_USED" ]; }
"#;
// A lost inode figure ends a pass for inodes alone. A pass for bytes goes on to its target.
const BOTH: &str = r#"fb_unreadable() { fb_bytes_unm || { [ "$FB_FOR_BYTES" != "1" ] && [ -z "$IUSED" ]; }; }
fb_inodes_high() { [ -n "$IUSED" ] && [ "$IUSED" -ge @HIGH@ ]; }
fb_met() {
  if fb_unreadable; then return 1; fi
  if [ "$FB_FOR_BYTES" = "1" ] && [ "$FB_USED_PCT" -gt "$FB_TARGET_USED" ]; then return 1; fi
  [ "$FB_FOR_INODES" != "1" ] || [ -z "$IUSED" ] || [ "$IUSED" -le @TARGET@ ]
}
"#;
const START: &str = r#"  if fb_inodes_high; then
    FB_FOR_INODES=1
    if [ "$FB_USED_PCT" -lt "$FB_HIGH" ]; then FB_FOR_BYTES=0; fi
    fb_log "inodes at ${IUSED}% used: reclaiming down to @TARGET@%"
  fi
"#;
const EXIT: &str = r#"fb_inodes_failed() { fb_log "FAILED: $1"
  if [ "$FB_TRIGGERED" = "1" ] && [ "$FB_FOR_BYTES" = "1" ] && ! fb_bytes_unm && [ "$FB_USED_PCT" -gt "$FB_TARGET_USED" ]; then fb_log "FAILED: still ${FB_USED_PCT}% used after reclaim; budget target ${FB_TARGET_USED}% not met"; fi
  exit 1; }
if [ "$FB_DRY" != "1" ] && [ "$FB_INODES_LOST" = "1" ]; then fb_inodes_failed "${FB_REASON:-inode use NOT MEASURED in this pass (df -i)}"; fi
if [ "$FB_DRY" != "1" ] && [ "$FB_UNMEASURED" != "1" ] && ! fb_bytes_unm && [ "$FB_FOR_INODES" = "1" ] && [ "$IUSED" -gt @TARGET@ ]; then fb_inodes_failed "inodes ${IUSED}% used after reclaim (target @TARGET@%)"; fi
"#;
