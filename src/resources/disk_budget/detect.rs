//! FJ-036: candidate-detection shell for the disk-budget reaper.
//!
//! Each `ReclaimKind` contributes one shell function that prints candidate
//! paths on stdout, **oldest first**, one per line. The reaper consumes that
//! stream and deletes until the target watermark is met.
//!
//! Everything here is written to be safe against the two ways a reaper of this
//! shape historically goes wrong:
//!
//!   * **Deleting the wrong thing.** Detection never keys on a directory's
//!     name. Cargo build dirs are found by the markers cargo writes, git
//!     worktrees by asking git, scratchpads by their structural position.
//!   * **Deleting live work.** Every kind has an explicit protection predicate,
//!     and a candidate that cannot be proven disposable is skipped, not swept.

use crate::core::types::ReclaimKind;

/// Shared helpers: idle test, size accounting, and the /proc liveness scan.
pub(super) fn prelude() -> String {
    // `fb_` prefix = forjar budget, to avoid colliding with anything the host's
    // shell profile defines.
    r#"
# --- shared helpers -------------------------------------------------------
# COST BOUND (forjar#727). This script runs from a timer on a loaded build box,
# so every walk is bounded and deprioritised, and a walk that did not finish is
# NOT MEASURED: it proves nothing dead and deletes nothing.
FB_FIND_TIMEOUT="${FORJAR_BUDGET_FIND_TIMEOUT:-120}"
# Only 1-9 digits without a leading zero are a timeout. 0 would reach timeout(1) as
# "no limit", and 10+ digits would overflow $(( )); both fall back to the default.
case "$FB_FIND_TIMEOUT" in
  ''|0*|*[!0-9]*|??????????*) FB_FIND_TIMEOUT=120 ;;
esac
FB_UNMEASURED=0
FB_OPEN_OK=0
fb_live_slugs=""

# Monotonic seconds. `date` is not used: forjar's I8 purifier rejects it (DET002).
# /proc/uptime does not step with NTP, so the pass deadline cannot be stretched.
fb_now() { awk '{ print int($1) }' /proc/uptime; }
# One clock for the whole pass. Once FB_DEADLINE is reached every remaining walk is
# NOT MEASURED instead of running on into the unit's start timeout.
# A clock read that is not 1-9 plain digits is treated as over: the deadline cannot be
# shown to be in the future, so no further walk or delete may start.
fb_pass_over() {
  fb_now_v=$(fb_now)
  case "$fb_now_v" in ''|*[!0-9]*|??????????*) return 0 ;; esac
  [ "$fb_now_v" -ge "$FB_DEADLINE" ]
}

# Run a command under timeout(1), nice and (when present) ionice. rc 124/137 =
# timed out: the caller must treat that as not measured, never as "found none".
fb_bounded() { fb_bounded_opt "" "$@"; }
# FS-1882ER: a walk (find) runs under `timeout --foreground`. Without it timeout(1) moves
# its child into a process group of its own, so a TERM sent to the pass's group (systemd,
# a terminal, `kill -- -pgid`) never reaches the walk: the pass waits for the walk and
# the trap runs only after it. find has no children to leave behind, so foreground is safe.
fb_bounded_walk() { fb_bounded_opt "--foreground" "$@"; }
fb_bounded_opt() {
  fb_to_fg=$1
  shift
  # Every walk is clamped to what is left of the pass deadline. Past the deadline,
  # or with no readable clock, a walk is not started and answers 124, which every
  # caller already treats as NOT MEASURED.
  fb_now_v=$(fb_now)
  case "$fb_now_v" in ''|*[!0-9]*|??????????*) return 124 ;; esac
  fb_left=$(( FB_DEADLINE - fb_now_v ))
  if [ "$fb_left" -le 0 ]; then return 124; fi
  fb_limit=$FB_FIND_TIMEOUT
  if [ "$fb_left" -lt "$fb_limit" ]; then fb_limit=$fb_left; fi
  if command -v ionice >/dev/null 2>&1; then
    set -- ionice -c3 nice -n 19 "$@"
  else
    set -- nice -n 19 "$@"
  fi
  # No timeout(1) means no bound, so the walk is NOT RUN (124, not measured), never
  # run unbounded. The note goes to stderr: callers capture stdout.
  if command -v timeout >/dev/null 2>&1; then
    timeout -k 5 $fb_to_fg "$fb_limit" "$@"
  else
    echo "fb_bounded: no timeout(1) on PATH, walk not run: NOT MEASURED" >&2
    return 124
  fi
}

fb_timed_out() { [ "$1" = "124" ] || [ "$1" = "137" ]; }

# FS-1882ER: every NOT MEASURED sets the pass unmeasured and keeps the FIRST reason, so
# the FAILED line names what stopped the pass instead of a generic df message.
fb_unmeasure() {
  FB_UNMEASURED=1
  [ -n "${FB_REASON:-}" ] || FB_REASON="$*"
}

# A path is idle if no regular file under it was modified within N minutes.
# This is a floor that protects in-flight builds, not the reclaim policy.
# A walk that times out has not shown the path idle, so it is NOT idle.
fb_is_idle() {
  [ -e "$1" ] || return 1
  fb_hit=$(fb_bounded find "$1" -xdev -type f -mmin "-$2" -print -quit 2>/dev/null)
  fb_rc=$?
  if fb_timed_out "$fb_rc"; then
    fb_unmeasure "NOT MEASURED: idle check timed out"
    FB_IDLE_TO=1
    fb_log "  idle check timed out after ${FB_FIND_TIMEOUT}s, NOT MEASURED, keeping: $1"
    return 1
  fi
  # A find that failed for any other reason (unreadable dir) proves nothing
  # about idleness, so the path is kept, never removed. It is NOT MEASURED, the
  # same as a timeout: the flags stop the pass reporting it as UNREACHABLE.
  if [ "$fb_rc" -ne 0 ]; then
    fb_unmeasure "NOT MEASURED: idle check failed"
    FB_IDLE_TO=1
    fb_log "  idle check failed (rc $fb_rc), NOT MEASURED, keeping: $1"
    return 1
  fi
  [ -z "$fb_hit" ]
}

# Sum "<bytes><TAB><path>" lines, counting each path once and never a path that
# sits under another counted path (overlapping rules: a cargo target inside an
# abandoned worktree). printf %.0f, not print: mawk prints sums >= 2^31 in
# exponent form, which `[ -lt ]` rejects.
fb_sum_reach() {
  awk '{ i = index($0, "\t"); if (i > 0) b[substr($0, i + 1)] = substr($0, 1, i - 1) + 0 }
    END { for (p in b) { q = p; skip = 0
            while (q != "") { n = match(q, /\/[^\/]*$/); if (n == 0) break; q = substr(q, 1, n - 1); if (q in b) { skip = 1; break } }
            if (!skip) s += b[p] }
          printf "%.0f", s }' "$1" 2>/dev/null || echo 0
}

# Size is accounting only; a timed-out du reports nothing (0 bytes).
fb_bytes() { fb_bounded du -sx --block-size=1 "$1" 2>/dev/null | cut -f1; }

# Absolute paths currently held open by ANY process (cwd or fd), in ONE pass:
# a single find lists every /proc/<pid>/cwd and /proc/<pid>/fd/* link target
# (no per-pid or per-fd process launch). The caller greps FB_OPEN rather than
# re-scanning per candidate. The raw "<link><TAB><target>" list is kept in
# FB_PROCRAW so the claude-session scan below needs no second pass.
# FAIL SAFE: if the scan timed out or saw nothing (find always sees its own
# parent shell, so an empty list means the scan did not work), FB_OPEN_OK stays
# 0, fb_in_use answers "in use" for everything, and the reaper deletes nothing.
fb_scan_open_paths() {
  : >"$FB_OPEN"
  : >"$FB_PROCRAW"
  FB_OPEN_OK=0
  fb_live_slugs=""
  fb_bounded find /proc/*/cwd /proc/*/exe /proc/*/fd -maxdepth 1 -type l -printf '%p\t%l\n' >"$FB_PROCRAW" 2>/dev/null
  fb_rc=$?
  if fb_timed_out "$fb_rc"; then
    fb_unmeasure "NOT MEASURED: /proc scan timed out"
    fb_log "  /proc scan timed out after ${FB_FIND_TIMEOUT}s: NOT MEASURED, nothing proven dead"
    return 0
  fi
  if [ ! -s "$FB_PROCRAW" ]; then
    fb_unmeasure "NOT MEASURED: /proc scan produced nothing"
    fb_log "  /proc scan saw no processes: NOT MEASURED, nothing proven dead"
    return 0
  fi
  # forjar#667: a mapped shared object or the running binary also pins its dir.
  # cat, not awk: awk aborts at the first unreadable maps file (other users' pids).
  # The dump is reduced to unique paths as it streams (never tens of MB on the
  # disk under pressure); the path is everything from the first "/" so a mapped
  # file under a directory with spaces is kept whole.
  fb_mapawk='{ i = index($0, "/"); if (i > 0 && !seen[substr($0, i)]++) print substr($0, i) }'
  fb_bounded sh -c 'cat /proc/[0-9]*/maps 2>/dev/null | awk "$1"' sh "$fb_mapawk" >"$FB_MAPS" 2>/dev/null
  fb_rc=$?
  if fb_timed_out "$fb_rc"; then
    fb_unmeasure "NOT MEASURED: /proc maps scan timed out"
    fb_log "  /proc maps scan timed out after ${FB_FIND_TIMEOUT}s: NOT MEASURED, nothing proven dead"
    return 0
  fi
  # Every live process maps at least its own binary: an empty result is a failed scan.
  if [ ! -s "$FB_MAPS" ]; then
    fb_unmeasure "NOT MEASURED: /proc scan produced nothing"
    fb_log "  /proc maps scan produced nothing: NOT MEASURED, nothing proven dead"
    return 0
  fi
  { awk -F '\t' '$2 ~ /^\// {print $2}' "$FB_PROCRAW"; cat "$FB_MAPS"; } | sort -u >"$FB_OPEN"
  if [ ! -s "$FB_OPEN" ]; then
    fb_unmeasure "NOT MEASURED: open-path list could not be written"
    fb_log "  open-path list could not be written: NOT MEASURED, nothing proven dead"
    return 0
  fi
  FB_OPEN_OK=1
  # Sessions whose project has a live `claude` process (slug = cwd with / -> -).
  # comm is read with the `read` builtin; only a matching pid costs a launch.
  fb_tab=$(printf '\t')
  while IFS="$fb_tab" read -r fb_src fb_tgt; do
    case "$fb_src" in */cwd) ;; *) continue ;; esac
    fb_comm=""
    read -r fb_comm 2>/dev/null <"${fb_src%/cwd}/comm" || continue
    case "$fb_comm" in *claude*) ;; *) continue ;; esac
    fb_live_slugs="$fb_live_slugs $(printf '%s' "$fb_tgt" | tr '/' '-')"
  done <"$FB_PROCRAW"
}

# True when some live process sits inside $1. Unmeasured => in use (fail safe).
fb_in_use() {
  [ "$FB_OPEN_OK" = "1" ] || return 0
  [ -s "$FB_OPEN" ] || return 1
  grep -qF -e "$1" "$FB_OPEN"
}

# Emit "<mtime_epoch>\t<path>" so the caller can sort oldest-first.
fb_stamp() { printf '%s\t%s\n' "$(stat -c %Y "$1" 2>/dev/null || echo 0)" "$1"; }

# SEC011 guard: refuse anything that is not a plausible reclaim target.
# Deletion candidates all come from globs and finds; a glob that matches one
# level too high, or a variable that came back empty, must abort rather than
# delete. `fb_sweepable <cand> <prefix>...`: the candidate must be a STRICT
# descendant of the literal (pre-glob) prefix of one of its rule's declared
# roots, never `/` or a top-level directory, and never `$HOME` itself. Depth 2
# is allowed only under `/tmp` (forjar#627: a floor of 3 refused every
# `/tmp/*-target`, so such a rule validated, ran, and reclaimed nothing).
fb_sweepable() {
  fb_p="$1"
  shift
  if [ -z "$fb_p" ]; then fb_log "  REFUSE empty path"; return 1; fi
  case "$fb_p" in
    /*) ;;
    *) fb_log "  REFUSE non-absolute: $fb_p"; return 1 ;;
  esac
  case "$fb_p" in
    *..*) fb_log "  REFUSE traversal: $fb_p"; return 1 ;;
    */) fb_log "  REFUSE trailing slash: $fb_p"; return 1 ;;
  esac
  fb_depth=$(printf '%s' "$fb_p" | tr -cd '/' | wc -c)
  if [ "$fb_depth" -lt 2 ]; then
    fb_log "  REFUSE too shallow (depth $fb_depth): $fb_p"
    return 1
  fi
  if [ "$fb_depth" -eq 2 ]; then
    case "$fb_p" in
      /tmp/*) ;;
      *) fb_log "  REFUSE too shallow (depth 2, not /tmp): $fb_p"; return 1 ;;
    esac
  fi
  if [ -n "${HOME:-}" ] && [ "$fb_p" = "${HOME:-}" ]; then
    fb_log "  REFUSE \$HOME itself: $fb_p"
    return 1
  fi
  fb_under=0
  for fb_r in "$@"; do
    case "$fb_r" in
      "" | /) continue ;;
    esac
    case "$fb_p" in
      "$fb_r"/*) fb_under=1; break ;;
    esac
  done
  if [ "$fb_under" != "1" ]; then
    fb_log "  REFUSE outside declared roots: $fb_p"
    return 1
  fi
  [ -e "$fb_p" ] || return 1
  return 0
}
"#
    .to_string()
}

/// Shell function name that enumerates candidates for `kind`.
pub(super) const fn fn_name(kind: ReclaimKind) -> &'static str {
    match kind {
        ReclaimKind::CargoTarget => "fb_find_cargo_target",
        ReclaimKind::ClaudeScratchpad => "fb_find_claude_scratchpad",
        ReclaimKind::AbandonedWorktree => "fb_find_abandoned_worktree",
        ReclaimKind::Glob => "fb_find_glob",
        ReclaimKind::TtlTree => "fb_find_ttl_tree",
    }
}

/// Cargo build directories, identified by cargo's own markers.
///
/// A directory is a cargo target dir when EITHER:
///   * it holds `.rustc_info.json` — definitive, cargo writes it at the target
///     root; or
///   * it holds `CACHEDIR.TAG` **and** a `debug/` or `release/` subdirectory.
///
/// `CACHEDIR.TAG` alone is not sufficient: `~/.cargo/registry` carries one, and
/// sweeping the registry corrupts it in a way cargo does not notice until a
/// much later build fails on `could not compile cc`. The build-output subdir is
/// what separates the two — the registry's children are `src/`, `cache/`,
/// `index/`.
///
/// Requiring BOTH markers (the original rule) looked safer and was catastrophic:
/// measured on lambda-labs 2026-08-16, **zero** of the 16 marker-bearing
/// directories under a 4.6 TB `targets/` tree carried the pair. Repo roots have
/// `.rustc_info.json` without the tag; per-arch subdirectories have the tag
/// without the info file. The reaper matched nothing at all and reported
/// `health=inert` while the array sat at 94%.
fn cargo_target() -> String {
    r#"
fb_cargo_marker_dirs() {
  fb_cm_root="$1"
  while IFS= read -r fb_cm_m; do
    case "$fb_cm_m" in
      FB_FIND_RC=*)
        if fb_timed_out "${fb_cm_m#FB_FIND_RC=}"; then
          echo "find over $fb_cm_root timed out after ${FB_FIND_TIMEOUT}s" >>"$FB_UNMLOG"
        fi ;;
      /*)
        fb_cm_d="${fb_cm_m%/*}"
        fb_cm_f="${fb_cm_m##*/}"
        if [ -f "$fb_cm_d/.rustc_info.json" ]; then
          # One line per directory: the .rustc_info.json marker names it.
          [ "$fb_cm_f" = ".rustc_info.json" ] && printf '%s\n' "$fb_cm_d"
        elif [ "$fb_cm_f" = "CACHEDIR.TAG" ] && { [ -d "$fb_cm_d/debug" ] || [ -d "$fb_cm_d/release" ]; }; then
          # CACHEDIR.TAG alone also matches ~/.cargo/registry, whose children are
          # src/ cache/ index/ — a build-output subdir is what tells them apart.
          printf '%s\n' "$fb_cm_d"
        fi ;;
    esac
  done
}
# FS-1882ER: streamed, not barriered. Each root is walked under its own timeout and
# every marker is turned into a candidate as it is read; there is no sort over the
# whole walk, so nothing waits for the walk to finish. The `FB_FIND_RC=` line is the
# walk's exit status, which a pipeline otherwise hides. Build output is pruned: the
# walk descends into the marker-bearing target root, never into debug/ or release/.
# A walk that times out keeps the candidates it already printed: each is re-checked
# (in use, idle, sweepable) before any rm, so a partial list can reclaim less, never
# something live, and the timeout is recorded as NOT MEASURED.
fb_find_cargo_target() {
  for pat in "$@"; do
    # Unquoted on purpose: a glob root (w-*, apex-*) expands to its directories.
    for root in $pat; do
      [ -d "$root" ] || continue
      {
        fb_bounded_walk find "$root" -xdev -mindepth 1 -maxdepth 7 \
          \( -type d \( -name .git -o -name debug -o -name release \) -prune \) -o \
          \( -type f \( -name .rustc_info.json -o -name CACHEDIR.TAG \) -print \) 2>/dev/null
        echo "FB_FIND_RC=$?"
      } | fb_cargo_marker_dirs "$root"
    done
  done
}
"#
    .to_string()
}

/// Claude Code agent scratchpads: `<root>/<project>/<session>/scratchpad`.
///
/// Skipped whenever the session is live. Liveness is the union of two signals,
/// because either alone under-detects: a process holding a cwd/fd inside the
/// session dir (catches a session mid-tool-call), and a live `claude` process
/// whose cwd maps to the project slug (catches an idle session waiting on the
/// user, which holds nothing open and would otherwise look abandoned).
fn claude_scratchpad() -> String {
    r#"
fb_find_claude_scratchpad() {
  for root in "$@"; do
    [ -d "$root" ] || continue
    for s in "$root"/*/*/scratchpad; do
      [ -d "$s" ] || continue
      sess=$(dirname "$s"); proj=$(basename "$(dirname "$sess")")
      fb_in_use "$sess" && continue
      case " $fb_live_slugs " in *" $proj "*) continue ;; esac
      fb_stamp "$s"
    done
  done | sort -n | cut -f2-
}
"#
    .to_string()
}

/// Abandoned git worktrees — removed whole, then pruned from the registry.
///
/// A worktree is abandoned only when git itself says it holds nothing: clean
/// status, an upstream, and zero commits ahead of that upstream. A worktree
/// with no upstream is NOT abandoned — it is unpushed work, and this is the one
/// rule in the reaper that can destroy something a rebuild cannot recreate, so
/// it fails closed on every uncertainty (git errors included).
fn abandoned_worktree() -> String {
    r#"
fb_find_abandoned_worktree() {
  for root in "$@"; do
    [ -d "$root" ] || continue
    for d in "$root"/*; do
      [ -e "$d/.git" ] || continue
      # A linked worktree has a .git FILE ("gitdir: ..."), not a directory;
      # never offer the primary checkout as a candidate.
      [ -f "$d/.git" ] || continue
      # Stop at the pass deadline; what is not walked is NOT MEASURED.
      if fb_pass_over; then echo "worktree walk of $root not finished (pass deadline)" >>"$FB_UNMLOG"; break; fi
      fb_in_use "$d" && continue
      # Every git call is bounded. A call that timed out is NOT MEASURED
      # (its partial answer is never read as "clean"); any other git error keeps
      # the worktree (fail closed).
      fb_bounded git -C "$d" rev-parse --git-dir >/dev/null 2>&1; fb_rc=$?
      if fb_timed_out "$fb_rc"; then echo "git over $d not finished (walk limit or pass deadline)" >>"$FB_UNMLOG"; break; fi
      [ "$fb_rc" -eq 0 ] || continue
      # Dirty tree (tracked or untracked) => keep. Hoisted out of the `[ -n ... ]`
      # test: bashrs SEC002 cannot see the quoting on `$d` through the nested
      # quotes of a command substitution inside a test.
      dirty=$(fb_bounded git -C "$d" status --porcelain 2>/dev/null); fb_rc=$?
      if fb_timed_out "$fb_rc"; then echo "git status of $d not finished (walk limit or pass deadline)" >>"$FB_UNMLOG"; break; fi
      [ "$fb_rc" -eq 0 ] || continue
      [ -n "$dirty" ] && continue
      # No upstream => unpushed work => keep. Fails closed on git error.
      up=$(fb_bounded git -C "$d" rev-parse --abbrev-ref '@{upstream}' 2>/dev/null); fb_rc=$?
      if fb_timed_out "$fb_rc"; then echo "git upstream of $d not finished (walk limit or pass deadline)" >>"$FB_UNMLOG"; break; fi
      [ "$fb_rc" -eq 0 ] && [ -n "$up" ] || continue
      range="$up..HEAD"
      ahead=$(fb_bounded git -C "$d" rev-list --count "$range" 2>/dev/null); fb_rc=$?
      if fb_timed_out "$fb_rc"; then echo "git rev-list of $d not finished (walk limit or pass deadline)" >>"$FB_UNMLOG"; break; fi
      [ "$fb_rc" -eq 0 ] && [ "$ahead" = "0" ] || continue
      fb_stamp "$d"
    done
  done | sort -n | cut -f2-
}
"#
    .to_string()
}

/// Literal glob paths — leaked test fixtures and similar debris.
fn glob() -> String {
    r#"
fb_find_glob() {
  for pat in "$@"; do
    for d in $pat; do
      [ -e "$d" ] || continue
      fb_in_use "$d" && continue
      fb_stamp "$d"
    done
  done | sort -n | cut -f2-
}
"#
    .to_string()
}

/// All detector function definitions, emitted once into the reaper.
pub(super) fn all_detectors() -> String {
    format!(
        "{}{}{}{}{}",
        cargo_target(),
        claude_scratchpad(),
        abandoned_worktree(),
        glob(),
        super::ttl::detector()
    )
}

/// Pre-delete hook: capture state that only exists while the candidate does.
///
/// A linked worktree knows where its parent repository is; the directory it
/// sits in does not. `dirname "$cand"` is a worktree POOL (`.claude/worktrees`,
/// `aprender-worktrees/`), which is not a repo — for an in-repo pool git would
/// silently walk up and find the right repo anyway, but for a sibling pool
/// outside any repository the prune simply fails and git's registry keeps
/// growing stale entries (aprender had 223 registered worktrees on 08-15).
/// So resolve the repo from the worktree itself, before it is removed.
pub(super) const fn pre_delete(kind: ReclaimKind) -> &'static str {
    match kind {
        ReclaimKind::AbandonedWorktree => {
            "    FB_REPO_DIR=$(git -C \"$cand\" rev-parse --git-common-dir 2>/dev/null || echo '')\n"
        }
        _ => "",
    }
}

/// Post-delete hook for a kind (e.g. pruning git's worktree registry).
pub(super) const fn post_delete(kind: ReclaimKind) -> &'static str {
    match kind {
        ReclaimKind::AbandonedWorktree => {
            "      [ -n \"$FB_REPO_DIR\" ] && git --git-dir \"$FB_REPO_DIR\" worktree prune 2>/dev/null\n"
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests;
