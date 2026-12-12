//! FJ-036: the reclaim pass — a watermark-driven loop, not a TTL sweep.
//!
//! The loop deletes oldest-first through the declared rules and stops the
//! instant the target watermark is met. Two properties matter more than the
//! deletion itself:
//!
//!   1. **It is driven by observed free space.** It reads `df` before it starts
//!      and again after every delete. A pass that never looks at the resource
//!      it is defending cannot know whether it worked.
//!   2. **A triggered pass that misses its target exits non-zero.** That is the
//!      anti-inertness clause. The predecessor exited 0 whether it reclaimed
//!      250G or nothing, so a reaper that had stopped working looked exactly
//!      like a machine that had nothing to reclaim — for a month, across two
//!      100%-full events. Absence of reclaim under pressure is now a failure.

use super::{detect, ttl};
use crate::core::shell_escape::sh_squote;
use crate::core::types::{DiskBudget, ReclaimRule};

/// Wall-clock budget for one reaper pass, in seconds. It must stay below the
/// unit's `TimeoutStartSec` (units.rs), so the pass ends itself with a NOT
/// MEASURED line before systemd kills it mid-walk. Emitted as the default for
/// `FORJAR_BUDGET_PASS_SECS`.
pub(super) const PASS_DEADLINE_SECS: u64 = 1500;

/// Emit the `df`-reading preamble: current used-%, free bytes, free GiB, and the
/// same for inodes (`df -P -i`). `df` rounds Use% UP, so a 94.05% array reads 95;
/// the stop rule uses df's own figure on both budgets.
fn read_df(path: &str) -> String {
    let p = sh_squote(path);
    format!(
        r#"
fb_read_df() {{
  # POSIX `df -P` keeps the record on one line even for long device names.
  set -- $(df -P -k {p} 2>/dev/null | awk 'NR==2{{gsub(/%/,"",$5); print $5, $4, $2}}')
  # FAIL CLOSED, as for inodes below: an unreadable byte figure (empty df output, or
  # `-`) is NOT MEASURED, never a `:-0` default that reads as "met".
  FB_USED_PCT="${{1-}}"
  FB_FREE_KB="${{2-}}"
  FB_TOTAL_KB="${{3-}}"
  # Use% is 1-3 digits and at most 100; anything else is NOT MEASURED.
  case "$FB_USED_PCT" in [0-9]|[0-9][0-9]|[0-9][0-9][0-9]) ;; *) FB_USED_PCT="" ;; esac
  if [ -n "$FB_USED_PCT" ] && [ "$FB_USED_PCT" -gt 100 ]; then FB_USED_PCT=""; fi
  case "$FB_FREE_KB" in ''|*[!0-9]*) FB_FREE_KB="" ;; esac
  case "$FB_TOTAL_KB" in ''|*[!0-9]*) FB_TOTAL_KB="" ;; esac
  if [ -n "$FB_FREE_KB" ]; then FB_FREE_GB=$((FB_FREE_KB / 1024 / 1024)); else FB_FREE_GB=""; fi
  # Inodes are a second budget. `df -P -i` columns: Inodes IUsed IFree IUse%.
  set -- $(df -P -i {p} 2>/dev/null | awk 'NR==2{{gsub(/%/,"",$5); print $5, $3, $4, $2}}')
  # FAIL CLOSED: a value that is not a plain integer is NOT MEASURED, and NOT MEASURED
  # is the empty string. Never a `:-0` default: an unreadable inode count (btrfs
  # prints `-`) must not read as "met".
  FB_IUSED_PCT="${{1-}}"
  FB_IUSED="${{2-}}"
  FB_IFREE="${{3-}}"
  FB_ITOTAL="${{4-}}"
  case "$FB_IUSED_PCT" in [0-9]|[0-9][0-9]|[0-9][0-9][0-9]) ;; *) FB_IUSED_PCT="" ;; esac
  case "$FB_IUSED" in ''|*[!0-9]*) FB_IUSED="" ;; esac
  case "$FB_IFREE" in ''|*[!0-9]*) FB_IFREE="" ;; esac
  case "$FB_ITOTAL" in ''|*[!0-9]*) FB_ITOTAL="" ;; esac
  if [ -n "$FB_IUSED_PCT" ] && [ "$FB_IUSED_PCT" -gt 100 ]; then FB_IUSED_PCT=""; fi
}}
# One candidate's inode count, bounded. A failed, timed-out or
# non-numeric du is NOT MEASURED (rc 1), never a yield of zero.
fb_inodes_of() {{
  fb_ino_out=$(fb_bounded du -sx --inodes "$1" 2>/dev/null); fb_ino_rc=$?
  [ "$fb_ino_rc" -eq 0 ] || return 1
  set -- $fb_ino_out
  case "${{1:-}}" in ''|*[!0-9]*) return 1 ;; esac
  echo "$1"
}}
"#
    )
}

/// Rule name reduced to a shell-comment-safe label.
///
/// The name reaches the generated script in two places with different escaping
/// needs: a `#` comment marker (which must not be able to carry a newline out
/// of the comment) and a `fb_log` argument (which is quoted). Sanitising here
/// keeps the marker readable — `rule: agent-targets`, not `rule: 'agent-targets'`.
fn label(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The rule's roots and the literal prefixes of those roots, each shell-quoted and
/// space-joined: what the finder is handed and what `fb_sweepable` checks against.
fn quoted_roots_and_prefixes(rule: &ReclaimRule) -> (String, String) {
    let roots: Vec<String> = rule.roots.iter().map(|r| sh_squote(r)).collect();
    let mut prefixes: Vec<String> = rule
        .roots
        .iter()
        .map(|r| ReclaimRule::root_prefix(r))
        .collect();
    prefixes.dedup();
    let prefixes: Vec<String> = prefixes.iter().map(|p| sh_squote(p)).collect();
    (roots.join(" "), prefixes.join(" "))
}

// The reach scan's shell text, in four pieces around the three values that are
// spliced in (finder + roots, idle floor, sweepable prefixes). Constants, not one
// `format!` template, so the generated shell is not scored as Rust control flow
// and the pieces cannot be re-parsed after a root name is inserted.
const REACH_OPEN: &str = r#"
if [ "$FB_OPEN_OK" = "1" ]; then
  "#;
const REACH_SCAN: &str = r#" >"$FB_CANDS" 2>/dev/null || true
  while IFS= read -r cand; do
    [ -n "$cand" ] || continue
    fb_pass_over && { FB_REACH_UNM=1; FB_DEADLINE_HIT=1; break; }
    fb_in_use "$cand" && continue
    fb_is_idle "$cand" "#;
const REACH_SWEEPABLE: &str = r#" || continue
    fb_sweepable "$cand" "#;
const REACH_SUM: &str = r#" || continue
    sz=$(fb_bytes "$cand")
    [ -n "$sz" ] || FB_REACH_UNM=1
    printf '%s\t%s\n' "${sz:-0}" "$cand" >>"$FB_REACH"
    # When the inode budget is over, the same candidate's inode
    # yield is summed too. A failed or timed-out du is NOT MEASURED, never zero.
    if fb_inodes_over; then
      ino=$(fb_inodes_of "$cand") || FB_REACH_UNM=1
      printf '%s\t%s\n' "${ino:-0}" "$cand" >>"$FB_REACHI"
    fi
  done < "$FB_CANDS"
fi
"#;

/// The reach finder obeys the pass deadline like every other walk.
/// Past the deadline it is not started, and the reach scan says NOT MEASURED.
const REACH_DEADLINE: &str = r#"
  fb_pass_over && { FB_REACH_UNM=1; FB_DEADLINE_HIT=1; FB_UNMEASURED=1; : >"$FB_CANDS"; fb_log "reach scan: pass deadline reached before this rule was walked: NOT MEASURED"; }
  fb_pass_over || "#;

/// The per-rule reachability scan (forjar#669): sums the bytes this rule could free,
/// under the SAME idle and sweepable filters the delete loop applies, deleting nothing.
fn reach_block(rule: &ReclaimRule) -> String {
    let (roots, prefixes) = quoted_roots_and_prefixes(rule);
    let finder = detect::fn_name(rule.kind);
    let args = ttl::finder_args(rule);
    let idle = ttl::idle_minutes(rule);
    format!("{REACH_OPEN}{REACH_DEADLINE}{finder} {args}{roots}{REACH_SCAN}{idle}{REACH_SWEEPABLE}{prefixes}{REACH_SUM}")
}

/// The per-rule reclaim block.
fn rule_block(rule: &ReclaimRule) -> String {
    let name = label(&rule.name);
    let log_msg = sh_squote(&format!("rule {}: scanning", label(&rule.name)));
    let finder = detect::fn_name(rule.kind);
    let args = ttl::finder_args(rule);
    let idle = ttl::idle_minutes(rule);
    let (roots, prefixes) = quoted_roots_and_prefixes(rule);
    let pre = detect::pre_delete(rule.kind);
    let post = detect::post_delete(rule.kind);

    // Candidates go to a file and the loop reads from it, rather than
    // `finder | while read`. Two reasons: a piped `while` runs in a SUBSHELL, so
    // `FB_MET` set inside it is lost (which is why an earlier revision needed a
    // flag file); and bashrs cannot see the loop through the pipe, so every
    // `continue` in the body trips SC2242 and the whole script fails forjar's
    // I8 purification gate.
    format!(
        r#"
# -- rule: {name} ({kind}) --
# FAIL SAFE: without a completed /proc scan nothing is PROVEN dead, so the rule
# deletes nothing (forjar#727: a timed-out or empty scan is not "no one is
# using it").
if [ "$FB_MET" != "1" ] && [ "$FB_OPEN_OK" != "1" ]; then
  fb_log "rule {name}: open-path scan not measured - nothing proven dead, deleting nothing"
fi
if [ "$FB_MET" != "1" ] && [ "$FB_DEADLINE_HIT" != "1" ] && fb_pass_over; then
  FB_DEADLINE_HIT=1
  FB_UNMEASURED=1
  fb_log "rule {name}: pass deadline reached before this rule was scanned: NOT MEASURED"
fi
if [ "$FB_MET" != "1" ] && [ "$FB_STOP" != "1" ] && [ "$FB_UNREACH" != "1" ] && [ "$FB_OPEN_OK" = "1" ]; then
  fb_log {log_msg}
  : >"$FB_CANDS"
  fb_pass_over || {finder} {args}{roots} >"$FB_CANDS" 2>/dev/null || true
  if [ -s "$FB_UNMLOG" ]; then
    FB_UNMEASURED=1
    # A walk that did not finish offers NO candidates. Its partial
    # list is discarded, not deleted.
    : >"$FB_CANDS"
    fb_log "  NOT MEASURED, no candidates from the unfinished walk: $(tr '\n' ';' <"$FB_UNMLOG")"
    : >"$FB_UNMLOG"
  fi
  while IFS= read -r cand; do
    [ -n "$cand" ] || continue
    fb_read_df
    # A re-read that is NOT MEASURED stops the pass BEFORE any rm. Not
    # measured is never "met", so without this stop every remaining candidate is removed.
    if fb_bytes_unm || fb_inodes_unm; then
      FB_STOP=1
      FB_UNMEASURED=1
      fb_log "  re-read NOT MEASURED after the pass began: no further delete in {name}, no later rule runs"
      break
    fi
    if fb_met; then
      FB_MET=1
      break
    fi
    fb_pass_over && {{ FB_DEADLINE_HIT=1; FB_UNMEASURED=1; fb_log "  pass deadline reached: NOT MEASURED, no further candidates in {name}"; break; }}
    # forjar#667: ONE in-use check for every kind, before the idle check and the rm
    # (a finder that forgets its own copy used to delete a running build's dir).
    fb_in_use "$cand" && {{ fb_log "  keep (in use): $cand"; continue; }}
    fb_is_idle "$cand" {idle} || {{ fb_log "  keep (active <{idle}m): $cand"; continue; }}
    # SEC011: last line of defence for a script whose job is `rm -rf`. Every
    # candidate arrives from a glob or a find; if one ever resolves a level too
    # high, or to empty, abort on it rather than delete. `fb_sweepable` also
    # requires it to sit strictly under the literal prefix of a declared root.
    fb_sweepable "$cand" {prefixes} || continue
    sz=$(fb_bytes "$cand")
{pre}    if [ "$FB_DRY" = "1" ]; then
      fb_log "  DRY-RUN would reclaim ${{sz:-0}} bytes: $cand"
      echo "${{sz:-0}}" >>"$FB_WOULD"
    else
      # SEC011: re-assert immediately adjacent to the rm. `fb_sweepable` above
      # is the real check; this is the one a reader — and the linter — sees
      # without following a call.
      if [ -z "$cand" ] || [ "$cand" = "/" ]; then
        fb_log "  REFUSE to remove: $cand"
        continue
      fi
      rm -rf -- "$cand" || {{ fb_log "  FAILED to remove: $cand"; continue; }}
{post}      fb_log "  reclaimed ${{sz:-0}} bytes: $cand"
      # The ledger is FREED bytes, so the append lives inside the delete
      # branch. It used to sit after the `fi`, so a preview accumulated bytes
      # it had not freed: FB_RECLAIMED > 0, health=effective, and a
      # `reclaimed_bytes` figure in the status file for deletions that never
      # happened. A dry run was indistinguishable from a reclaim.
      echo "${{sz:-0}}" >>"$FB_LEDGER"
    fi
  done < "$FB_CANDS"
fi
"#,
        kind = rule.kind,
    )
}

/// Generate the complete reaper script for a budget.
pub(super) fn script(budget: &DiskBudget, status_json: &str, log_tag: &str) -> String {
    let path_q = sh_squote(&budget.path);
    // Shell-quoting is for the SHELL; inside the JSON body the path needs JSON
    // quoting, or the status file is not parseable ({{"path":'/'}} is not JSON).
    let path_json = budget.path.replace('\\', "\\\\").replace('"', "\\\"");
    let tag = sh_squote(log_tag);
    let high = budget.high_watermark_pct;
    let target_used = budget.target_used_pct();
    let crit = budget.critical_free_gb;
    let inode_target = budget
        .inode_target_pct
        .map(|p| p.to_string())
        .unwrap_or_default();
    let rules: String = budget.reclaim.iter().map(rule_block).collect();
    let reach: String = budget.reclaim.iter().map(reach_block).collect();

    format!(
        r#"#!/bin/sh
# forjar-managed disk-budget reaper for {path_q}. DO NOT EDIT — regenerate with
# `forjar apply`. Hand edits are reverted on the next apply and will not survive.
set -u

FB_TARGET_USED={target_used}
FB_HIGH={high}
FB_CRIT_GB={crit}
# The inode budget is opt-in. Empty = byte-only, as before.
FB_INODE_TARGET='{inode_target}'
# DELETING IS THE OPT-IN, NOT THE DEFAULT.
#
# This used to default FB_DRY from FORJAR_BUDGET_DRY_RUN, i.e. delete unless
# the operator's shell said otherwise. That variable is read HERE, at the far
# end of a chain that strips it: `sudo bash <<'FORJAR_SUDO'` resets the
# environment and `ssh host bash` never carries it, so the documented preview
# reached this line with nothing set and reclaimed 1.5 TB while reporting
# `1 converged` (#334). Nothing forjar can do makes an ambient variable survive
# that, so the default is inverted instead: a reaper run by hand INSPECTS.
# Deleting requires FORJAR_BUDGET_EXECUTE=1, which only the systemd unit and
# `forjar apply` grant. FORJAR_BUDGET_DRY_RUN still works and still wins, so
# the variable the fleet notes document stops being a lie.
FB_DRY=1
if [ "${{FORJAR_BUDGET_EXECUTE:-0}}" = "1" ]; then FB_DRY=0; fi
if [ "${{FORJAR_BUDGET_DRY_RUN:-0}}" = "1" ]; then FB_DRY=1; fi
if [ "$FB_DRY" = "1" ]; then FB_MODE=dry-run; else FB_MODE=execute; fi
FB_STATUS="${{FORJAR_BUDGET_STATUS:-{status_json}}}"
# Every temp file lives in ONE work dir, never /tmp (R517). Only the EXIT
# trap removes it.
FB_WORK=$(mktemp -d "${{TMPDIR:-/run}}/forjar-disk-budget.XXXXXX") || exit 1
FB_LEDGER="$FB_WORK/ledger"
FB_WOULD="$FB_WORK/would"
FB_CANDS="$FB_WORK/cands"
FB_OPEN="$FB_WORK/open"
FB_PROCRAW="$FB_WORK/procraw"
FB_MAPS="$FB_WORK/maps"
FB_MARKERS="$FB_WORK/markers"
FB_UNMLOG="$FB_WORK/unmlog"
FB_REACH="$FB_WORK/reach"
FB_REACHI="$FB_WORK/reachi"
: >"$FB_LEDGER"; : >"$FB_WOULD"; : >"$FB_CANDS"; : >"$FB_OPEN"; : >"$FB_PROCRAW"
: >"$FB_MAPS"; : >"$FB_MARKERS"; : >"$FB_UNMLOG"; : >"$FB_REACH"; : >"$FB_REACHI"
# TERM and INT END the pass. The old trap only cleaned up and returned, so the script
# ran on into the next rule after systemd had already asked it to stop.
fb_cleanup() {{ [ -n "$FB_WORK" ] || return 0; rm -f -- "${{FB_WORK:?}}"/* 2>/dev/null; rmdir -- "$FB_WORK" 2>/dev/null; }}
trap 'fb_cleanup' EXIT
trap 'fb_cleanup; exit 143' TERM
trap 'fb_cleanup; exit 130' INT
FB_MET=0
FB_UNREACH=0
FB_REACH_UNM=0
FB_IDLE_TO=0
FB_DEADLINE_HIT=0
FB_UNMEASURED=0
FB_STOP=0
# One wall-clock deadline for the whole pass, inside the unit's TimeoutStartSec.
FB_PASS_SECS="${{FORJAR_BUDGET_PASS_SECS:-{pass_secs}}}"
case "$FB_PASS_SECS" in
  '') FB_PASS_SECS={pass_secs} ;;
  # A leading zero is refused too: sh reads `08` as octal and aborts the arithmetic below.
  *[!0-9]*|0?*) echo "FORJAR_BUDGET_PASS_SECS refused: '$FB_PASS_SECS' is not a plain decimal number of seconds; using {pass_secs}" >&2; FB_PASS_SECS={pass_secs} ;;
esac
# Monotonic seconds for the pass deadline. `date` is not used: forjar's I8 purifier
# rejects it as non-deterministic (DET002). /proc/uptime is monotonic, so an NTP step
# cannot stretch or cut the pass.
fb_now() {{ awk '{{ print int($1) }}' /proc/uptime; }}

# Tag carries no square brackets: bashrs parses `[...]` inside the string
# as a test expression (SC1140) and rejects the script.
fb_log() {{ echo "{tag}: $*"; }}
# An unreadable clock is NOT MEASURED: the pass has no deadline, so no rule runs.
FB_CLOCK0=$(fb_now)
case "$FB_CLOCK0" in ''|*[!0-9]*) fb_log "clock NOT MEASURED: /proc/uptime unreadable, deleting nothing"; exit 1 ;; esac
FB_DEADLINE=$(( FB_CLOCK0 + FB_PASS_SECS ))
# Without timeout(1) no walk can be bounded, so the pass stops before any rule runs
# and deletes nothing. Logged here, not only on stderr inside fb_bounded.
if ! command -v timeout >/dev/null 2>&1; then
  fb_log "timeout(1) not on PATH: no bounded walk can run: NOT MEASURED, deleting nothing"
  exit 1
fi
{df_reader}{prelude}{detectors}
# The stop rule. Bytes AND (when declared) inodes must be at target.
fb_inodes_over() {{ [ -n "$FB_INODE_TARGET" ] && [ -n "$FB_IUSED_PCT" ] && [ "$FB_IUSED_PCT" -gt "$FB_INODE_TARGET" ]; }}
# A declared inode target whose read (or total) is not measured. It is
# never "met", and it is never "under watermark".
fb_inodes_unm() {{ [ -n "$FB_INODE_TARGET" ] && {{ [ -z "$FB_IUSED_PCT" ] || [ -z "$FB_ITOTAL" ]; }}; }}
fb_bytes_unm() {{ [ -z "$FB_USED_PCT" ] || [ -z "$FB_FREE_KB" ] || [ -z "$FB_TOTAL_KB" ]; }}
fb_met() {{ ! fb_bytes_unm && [ "$FB_USED_PCT" -le "$FB_TARGET_USED" ] && ! fb_inodes_over && ! fb_inodes_unm; }}
fb_read_df
FB_USED_BEFORE="$FB_USED_PCT"
FB_FREE_GB_BEFORE="$FB_FREE_GB"
FB_IUSED_BEFORE="$FB_IUSED_PCT"
fb_log "start: {path_q} at ${{FB_USED_PCT}}% used, ${{FB_FREE_GB}}G free, inodes ${{FB_IUSED_PCT}}% used (${{FB_IFREE}} free) (trigger ${{FB_HIGH}}%, target ${{FB_TARGET_USED}}%, inode target ${{FB_INODE_TARGET:-none}}) mode=$FB_MODE"

if ! fb_bytes_unm && [ "$FB_USED_PCT" -lt "$FB_HIGH" ] && ! fb_inodes_over && ! fb_inodes_unm; then
  fb_log "under watermark - no reclaim needed"
  FB_TRIGGERED=0
else
  FB_TRIGGERED=1
  if fb_bytes_unm; then
    # Round 3: an unmeasured byte budget runs NO rule either. The pass fails (exit 1).
    FB_UNMEASURED=1
    fb_log "byte budget NOT MEASURED: df -k gave Use%='${{FB_USED_PCT:-}}' free='${{FB_FREE_KB:-}}' total='${{FB_TOTAL_KB:-}}': no reclaim rule runs, nothing is deleted"
  elif fb_inodes_unm; then
    # An unmeasured inode budget runs NO rule. The pass fails (exit 1).
    FB_UNMEASURED=1
    fb_log "inode budget NOT MEASURED: df -i gave IUse%='${{FB_IUSED_PCT:-}}' total='${{FB_ITOTAL:-}}' for a declared target of ${{FB_INODE_TARGET}}%: no reclaim rule runs, nothing is deleted"
  else
  fb_scan_open_paths
  # forjar#669: can freeing EVERY eligible candidate reach the target at all? If not,
  # sweeping the idle trees is a TTL sweep that fixes nothing and destroys warm caches.
  # The reach test covers BOTH budgets. Bytes alone clamped the
  # inode need to 0 and never fired on an inode-only breach.
  : >"$FB_REACH"; : >"$FB_REACHI"
{reach}  FB_REACH_BYTES=$(fb_sum_reach "$FB_REACH")
  FB_REACH_INODES=$(fb_sum_reach "$FB_REACHI")
  FB_NEED_BYTES=$(awk -v t="$FB_TOTAL_KB" -v u="$FB_USED_PCT" -v g="$FB_TARGET_USED" 'BEGIN{{n=t*1024*(u-g)/100; if(n<0)n=0; printf "%.0f", n}}')
  FB_NEED_INODES=0
  if fb_inodes_over; then FB_NEED_INODES=$(awk -v t="$FB_ITOTAL" -v u="$FB_IUSED_PCT" -v g="$FB_INODE_TARGET" 'BEGIN{{n=t*(u-g)/100; if(n<0)n=0; printf "%.0f", n}}'); fi
  # NOT MEASURED is not "unreachable" (L23): a timed-out walk or du decides nothing.
  if [ "$FB_OPEN_OK" = "1" ] && [ ! -s "$FB_UNMLOG" ] && [ "$FB_REACH_UNM" != "1" ] && [ "$FB_IDLE_TO" != "1" ] && [ "$FB_DEADLINE_HIT" != "1" ] && {{ [ "$FB_REACH_BYTES" -lt "$FB_NEED_BYTES" ] || [ "$FB_REACH_INODES" -lt "$FB_NEED_INODES" ]; }}; then
    FB_UNREACH=1
    fb_log "UNREACHABLE: byte target ${{FB_TARGET_USED}}% needs ${{FB_NEED_BYTES}} bytes freed, candidates hold ${{FB_REACH_BYTES}}; inode target ${{FB_INODE_TARGET:-none}}% needs ${{FB_NEED_INODES}} inodes freed, candidates hold ${{FB_REACH_INODES}} - deleting nothing"
  fi
{rules}  fi
fi

fb_read_df
FB_RECLAIMED=$(awk '{{s+=$1}} END{{printf "%.0f", s}}' "$FB_LEDGER" 2>/dev/null || echo 0)
FB_WOULD_BYTES=$(awk '{{s+=$1}} END{{printf "%.0f", s}}' "$FB_WOULD" 2>/dev/null || echo 0)
FB_MET_FINAL=0
if fb_met; then FB_MET_FINAL=1; fi

if fb_bytes_unm; then FB_TIER=unmeasured
elif [ "$FB_FREE_GB" -lt "$FB_CRIT_GB" ]; then FB_TIER=critical
elif [ "$FB_USED_PCT" -ge "$FB_HIGH" ]; then FB_TIER=pressure
else FB_TIER=ok
fi

# A triggered pass that reclaimed nothing is the inertness signature.
if [ "$FB_TRIGGERED" = "1" ] && [ "$FB_RECLAIMED" -eq 0 ]; then
  FB_HEALTH=inert
elif [ "$FB_TRIGGERED" = "1" ]; then
  FB_HEALTH=effective
else
  FB_HEALTH=idle
fi

# A PREVIEW MUST NOT REWRITE THE HEARTBEAT. This file is both the freshness
# heartbeat (`disk_budget_heartbeat`) and the drift-hashed `disk_budget_health`
# that state_query reads. A dry pass that overwrote it would stamp a
# health/tier/reclaimed record for deletions that never happened onto the
# machine's own health record, which is the thing drift trusts.
if [ "$FB_DRY" != "1" ]; then
cat >"$FB_STATUS" <<EOF
{{"path":"{path_json}","used_pct_before":${{FB_USED_BEFORE:-null}},"used_pct_after":${{FB_USED_PCT:-null}},"free_gb_before":${{FB_FREE_GB_BEFORE:-null}},"free_gb_after":${{FB_FREE_GB:-null}},"inodes_used_pct_before":${{FB_IUSED_BEFORE:-null}},"inodes_used_pct":${{FB_IUSED_PCT:-null}},"inodes_free":${{FB_IFREE:-null}},"inode_target_pct":${{FB_INODE_TARGET:-null}},"unmeasured":$FB_UNMEASURED,"reclaimed_bytes":$FB_RECLAIMED,"triggered":$FB_TRIGGERED,"target_met":$FB_MET_FINAL,"tier":"$FB_TIER","health":"$FB_HEALTH","dry_run":0}}
EOF
else
  fb_log "preview: heartbeat not written; would reclaim ${{FB_WOULD_BYTES}} bytes"
fi

# "complete", not "done": bashrs reads a leading `done` inside the string
# as the loop keyword (SC1035) and rejects the script.
fb_log "complete: ${{FB_USED_PCT}}% used, ${{FB_FREE_GB}}G free, inodes ${{FB_IUSED_PCT}}% used (${{FB_IFREE}} free), unmeasured=$FB_UNMEASURED, reclaimed ${{FB_RECLAIMED}} bytes, would_reclaim ${{FB_WOULD_BYTES}} bytes, tier=$FB_TIER health=$FB_HEALTH mode=$FB_MODE"

# Exit non-zero when a triggered pass failed to reach target. systemd marks the
# unit failed, `forjar drift` sees it, and an inert reaper stops being invisible.
#
# A PREVIEW IS EXEMPT. The clause exists to catch a reclaim that achieved
# nothing; a preview achieving nothing is the correct outcome, and failing it
# would make `sh /usr/local/sbin/forjar-disk-budget-*.sh` exit 1 on every
# healthy-but-over-watermark machine an operator inspected.
if [ "$FB_DRY" != "1" ] && [ "$FB_TRIGGERED" = "1" ] && {{ [ "$FB_MET_FINAL" != "1" ] || [ "$FB_STOP" = "1" ]; }}; then
  # Name the budget that failed, so the two are never confused.
  if [ "$FB_STOP" = "1" ]; then
    fb_log "NOT MEASURED: a candidate re-read was unmeasured; the pass stopped before any further delete"
  fi
  if fb_bytes_unm; then
    fb_log "FAILED: byte budget NOT MEASURED (df -k gave no integer percentage), target ${{FB_TARGET_USED}}% not claimed met"
  elif [ "$FB_USED_PCT" -gt "$FB_TARGET_USED" ]; then
    fb_log "FAILED: still ${{FB_USED_PCT}}% used after reclaim; byte budget target ${{FB_TARGET_USED}}% not met"
  fi
  if fb_inodes_over; then
    fb_log "FAILED: inodes still ${{FB_IUSED_PCT}}% used after reclaim; inode budget target ${{FB_INODE_TARGET}}% not met"
  fi
  if fb_inodes_unm; then
    fb_log "FAILED: inode budget NOT MEASURED (df -i gave no integer percentage), target ${{FB_INODE_TARGET}}% not claimed met"
  fi
  if [ "$FB_DEADLINE_HIT" = "1" ]; then
    fb_log "NOT MEASURED: pass deadline ${{FB_PASS_SECS}}s reached before the target; the scan was cut short and nothing past the deadline was deleted"
  fi
  exit 1
fi
exit 0
"#,
        df_reader = read_df(&budget.path),
        prelude = detect::prelude(),
        detectors = detect::all_detectors(),
        inode_target = inode_target,
        pass_secs = PASS_DEADLINE_SECS,
    )
}

#[cfg(test)]
mod tests;
