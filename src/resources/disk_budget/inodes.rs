//! `budget_inode_target_used_pct`: the pass frees what was over its limit at the start.

use crate::core::error::ForjarError;
use crate::core::shell_escape::sh_squote;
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

/// Reaper text for an inode target: functions, start of a triggered pass, reach guard, exit.
pub(super) fn shell(budget: &DiskBudget) -> [String; 4] {
    let limits = budget
        .inode_high_watermark_pct
        .zip(budget.inode_target_used_pct);
    let Some((high, target)) = limits else {
        return [
            BYTES_ONLY.into(),
            String::new(),
            String::new(),
            String::new(),
        ];
    };
    let path = sh_squote(&budget.path);
    [BOTH, START, GUARD, EXIT].map(|text| {
        text.replace("@HIGH@", &high.to_string())
            .replace("@TARGET@", &target.to_string())
            .replace("@PATH@", &path)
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
// Can the candidates of the bytes guard (FB_REACH) free enough inodes? A file hard-linked into two of them is
// counted twice. A candidate on another filesystem
// frees none here. FAIL CLOSED, stricter than the bytes guard on purpose: no measured count and total,
// no delete for inodes.
const GUARD: &str = r#"  if [ "$FB_FOR_INODES" = "1" ] && [ "$FB_UNREACH" != "1" ]; then
    FB_IWHY=""; FB_IFAIL=""; fb_tab=$(printf '\t'); : >"$FB_CANDS"
    if [ "$FB_OPEN_OK" != "1" ] || [ -s "$FB_UNMLOG" ] || [ "$FB_IDLE_TO" = "1" ]; then FB_IWHY="walk not finished"; fi
    case "$FB_ITOTAL" in ''|0|*[!0-9]*|????????????????*) FB_IWHY="df -i gave no inode total" ;; esac
    FB_DEV=$(fb_bounded stat -L -c %d @PATH@ 2>/dev/null) || FB_IWHY="no device number for the budget path"
    while [ -z "$FB_IWHY" ] && IFS="$fb_tab" read -r fb_sz cand; do
      fb_dev=$(fb_bounded stat -c %d "$cand" 2>/dev/null) || { FB_IWHY="no device number for $cand"; break; }
      [ "$fb_dev" = "$FB_DEV" ] || continue
      fb_n=$(fb_bounded du --inodes -sx "$cand" 2>/dev/null) || { FB_IWHY="du --inodes failed or timed out on $cand"; break; }
      fb_n=${fb_n%%[!0-9]*}
      if [ -z "$fb_n" ]; then FB_IWHY="du --inodes gave no count for $cand"; break; fi
      printf '%s\t%s\n' "$fb_n" "$cand" >>"$FB_CANDS"
    done < "$FB_REACH"
    fb_have=$(fb_sum_reach "$FB_CANDS")
    fb_need=$(awk -v t="$FB_ITOTAL" -v u="$IUSED" -v g=@TARGET@ 'BEGIN{n=t*(u-g)/100; if(n<0)n=0; printf "%.0f", n==int(n)?n:int(n)+1}')
    if [ -n "$FB_IWHY" ]; then FB_IFAIL="inode reach NOT MEASURED ($FB_IWHY)"
    elif [ "$fb_have" -lt "$fb_need" ]; then
      FB_IFAIL="UNREACHABLE: inode target @TARGET@% needs $fb_need inodes freed, all eligible candidates hold $fb_have; shortfall $((fb_need - fb_have))"
    fi
    if [ -n "$FB_IFAIL" ]; then
      FB_INODES_LOST=1
      if [ "$FB_FOR_BYTES" = "1" ]; then FB_FOR_INODES=0; fb_next="going on for bytes only"; else FB_UNREACH=1; fb_next="deleting nothing"; fi
      fb_log "$FB_IFAIL - $fb_next"
    fi
  fi
"#;
const EXIT: &str = r#"fb_inodes_failed() { fb_log "FAILED: $1"
  if [ "$FB_TRIGGERED" = "1" ] && [ "$FB_FOR_BYTES" = "1" ] && ! fb_bytes_unm && [ "$FB_USED_PCT" -gt "$FB_TARGET_USED" ]; then fb_log "FAILED: still ${FB_USED_PCT}% used after reclaim; budget target ${FB_TARGET_USED}% not met"; fi
  exit 1; }
if [ "$FB_DRY" != "1" ] && [ "$FB_INODES_LOST" = "1" ]; then fb_inodes_failed "${FB_IFAIL:-${FB_REASON:-inode use NOT MEASURED in this pass (df -i)}}"; fi
if [ "$FB_DRY" != "1" ] && [ "$FB_UNMEASURED" != "1" ] && ! fb_bytes_unm && [ "$FB_FOR_INODES" = "1" ] && [ "$IUSED" -gt @TARGET@ ]; then fb_inodes_failed "inodes ${IUSED}% used after reclaim (target @TARGET@%)"; fi
"#;
