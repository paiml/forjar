//! `budget_remove_dirs`: named git trees that `forjar apply` removes (#2330).
//!
//! The reaper runs unattended, so it only ever deletes what it can prove is
//! rebuildable. A named directory is different: an operator chose it. So only
//! `apply` removes it, each time it finds it. The timer's script never names one, and
//! `drift --auto-remediate`, `agent --auto-apply` and `watch --apply` keep it.
//!
//! Each check is made again for each directory, right before its removal. What
//! cannot be measured keeps the directory, and `apply` then fails and says why.

use crate::core::error::ForjarError;
use crate::core::shell_escape::sh_squote;
use crate::core::types::DiskBudgetSpec;

/// Refuse a directory that is not one plain, deep path below the budget's own.
///
/// # Errors
///
/// Returns `Err` naming the entry and what is wrong with it.
pub(super) fn validate(spec: &DiskBudgetSpec, budget_path: &str) -> Result<(), ForjarError> {
    for dir in &spec.remove_dirs {
        if let Some(why) = problem(dir, budget_path) {
            return Err(ForjarError::from_untyped(format!(
                "disk_budget budget_remove_dirs: '{dir}' {why}"
            )));
        }
    }
    Ok(())
}

fn problem(dir: &str, budget_path: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+@".contains(c);
    if !dir.starts_with('/') || !dir.chars().all(plain) {
        return Some("must be an absolute path of letters, digits and / . _ - + @".into());
    }
    let parts: Vec<&str> = dir[1..].split('/').collect();
    if parts.iter().any(|p| matches!(*p, "" | "." | "..")) {
        return Some("must not hold '.', '..', '//' or a trailing '/'".into());
    }
    if parts.len() < 3 && !(parts.len() == 2 && parts[0] == "tmp") {
        return Some("is too close to the root: at least 3 levels, or 2 under /tmp".into());
    }
    let base = budget_path.trim_end_matches('/');
    if !dir.starts_with(&format!("{base}/")) {
        return Some(format!("is not below the budget's path '{budget_path}'"));
    }
    None
}

/// Shell that `check` runs first: a declared directory that is still there is not converged.
pub(super) fn check_shell(spec: &DiskBudgetSpec) -> String {
    let test = |dir: &String| {
        let d = sh_squote(dir);
        format!(
            "if [ -e {d} ] || [ -L {d} ]; then echo 'unremoved'; echo {} >&2; exit 1; fi\n",
            sh_squote(&format!(
                "{dir} is declared in budget_remove_dirs and still exists"
            ))
        )
    };
    spec.remove_dirs.iter().map(test).collect()
}

/// State-query line: how many declared directories exist, so that `drift` sees one come back.
pub(super) fn state_shell(spec: &DiskBudgetSpec) -> String {
    if spec.remove_dirs.is_empty() {
        return String::new();
    }
    let count = |dir: &String| {
        let d = sh_squote(dir);
        format!("if [ -e {d} ] || [ -L {d} ]; then FD_LEFT=$((FD_LEFT + 1)); fi\n")
    };
    let counts: String = spec.remove_dirs.iter().map(count).collect();
    format!("FD_LEFT=0\n{counts}echo \"disk_budget_unremoved_dirs=$FD_LEFT\"\n")
}

/// The two halves of the apply step: the removals, and the verdict after everything else.
///
/// The removals go first, before the installer writes a file: a filesystem without a
/// free inode cannot take the reaper. The verdict goes last, so that one directory that
/// has to stay does not stop the reclaim pass.
pub(super) fn apply_shell(spec: &DiskBudgetSpec, budget_path: &str) -> [String; 2] {
    if spec.remove_dirs.is_empty() {
        return Default::default();
    }
    let calls: String = spec
        .remove_dirs
        .iter()
        .map(|d| {
            let remove = if spec.keep_dirs {
                "fd_unattended"
            } else {
                "fd_remove"
            };
            format!("{remove} {} || FD_KEPT=$((FD_KEPT + 1))\n", sh_squote(d))
        })
        .collect();
    let path = sh_squote(budget_path);
    [
        format!("{REMOVE}FD_KEPT=0\nfd_inodes {path} before\n{calls}fd_inodes {path} after\n"),
        "if [ \"$FD_KEPT\" -ne 0 ]; then echo \"ERROR: $FD_KEPT declared directories were kept, see KEEP above\" >&2; exit 1; fi\n".into(),
    ]
}

// `fd_` = forjar directory. No temporary file: the disk may have no inode left.
//
// git runs as the owner of the tree, never as root: `git status` runs the filters and
// monitors that the tree's own config names. A linked worktree is refused, and so is a
// tree that has linked worktrees, because its .git holds their history.
const REMOVE: &str = r#"
fd_say() { echo "forjar: remove_dirs: $*"; }
fd_keep() { fd_say "KEEP $1: $2"; return 1; }
fd_unattended() { [ ! -e "$1" ] && [ ! -L "$1" ] || fd_keep "$1" "nobody started this run by hand; run forjar apply to remove it"; }
fd_inodes() { fd_say "inodes $2: $(df -P -i "$1" 2>/dev/null | awk 'NR==2{print $3 " used, " $4 " free, " $5}')"; }
# A stale fsmonitor hook or untracked cache can hide a change from status.
fd_git() {
  set -- timeout 900 git -c core.fsmonitor=false -c core.untrackedCache=false -C "$FD_DIR" "$@"
  if [ "$(id -u)" = "$FD_UID" ]; then "$@"; else runuser -u "$FD_USER" -- "$@"; fi
}
# Every mount table on the machine, one "file:line" each, held against the tree. Prints "mount FILE:LINE"
# for a mount on, in or of the tree (rm would empty the source of a bind mount inside it), and
# "view PATH" where a process has a parent folder mounted, so that it sees the tree under PATH.
fd_mounts() {
  FD_TOP=$(stat -c %m "$FD_DIR") && FD_SELF=$(awk -v t="$FD_TOP" '$5 == t { r = $3 " " $4 } END { print r }' /proc/self/mountinfo) || return 1
  [ -n "$FD_SELF" ] || return 1
  FD_TABLES=$(timeout 300 grep -s '^' /proc/[0-9]*/mountinfo)
  [ "$?" -le 2 ] && [ -n "$FD_TABLES" ] || return 1
  printf '%s\n' "$FD_TABLES" | awk -v d="$FD_DIR" -v top="${FD_TOP%/}" -v self="$FD_SELF" '
    BEGIN { split(self, own, " "); if (own[2] == "/") own[2] = ""; s = own[2] substr(d, length(top) + 1) }
    $5 == d || index($5, d "/") == 1 { print "mount", $1; exit }
    $3 != own[1] { next }
    $4 == s || index($4, s "/") == 1 { print "mount", $1; exit }
    { r = ($4 == "/") ? "" : $4; m = ($5 == "/") ? "" : $5
      if (index(s, r "/") != 1) next
      v = m substr(s, length(r) + 1)
      if (v != d && !(v in seen)) { seen[v] = 1; print "view", v } }'
}
# 0 only when a full look at /proc found no process with its cwd, root, program, an open
# file, a mapped file or an argument in $1. grep: 0 found, 1 not found.
fd_unused_as() {
  FD_HIT=$(timeout 300 find /proc/[0-9]*/cwd /proc/[0-9]*/root /proc/[0-9]*/exe /proc/[0-9]*/fd -maxdepth 1 -type l \( -lname "$1" -o -lname "$1/*" \) -print -quit 2>/dev/null)
  FD_RC=$?
  [ -z "$FD_HIT" ] || { fd_keep "$FD_DIR" "in use: $FD_HIT"; return 1; }
  # 1 is normal here: processes end during the scan.
  [ "$FD_RC" -le 1 ] || { fd_keep "$FD_DIR" "the look at /proc did not finish"; return 1; }
  FD_HIT=$(printf '%s\n' "$1" | timeout 300 grep -lsF -f - /proc/[0-9]*/maps /proc/[0-9]*/cmdline)
  FD_RC=$?
  [ -z "$FD_HIT" ] || { fd_keep "$FD_DIR" "in use: $(printf '%s' "$FD_HIT" | tr '\n' ' ')"; return 1; }
  # 2 is normal here: a process that ended cannot be read.
  [ "$FD_RC" -le 2 ] || { fd_keep "$FD_DIR" "the look at /proc did not finish"; return 1; }
}
fd_unused() {
  # This shell must find itself, or /proc is empty or belongs to another set of processes.
  readlink "/proc/$$/cwd" >/dev/null || { fd_keep "$FD_DIR" "/proc cannot be read"; return 1; }
  FD_MOUNTS=$(fd_mounts) || { fd_keep "$FD_DIR" "the mount tables cannot be read"; return 1; }
  case "$FD_MOUNTS" in
    *"mount "*) fd_keep "$FD_DIR" "it is mounted elsewhere, or a mount is on it or inside: see ${FD_MOUNTS##*mount }"; return 1 ;;
    *[\\*?[]*) fd_keep "$FD_DIR" "a mount table names a path that cannot be checked"; return 1 ;;
  esac
  for fd_view in "$FD_DIR" $(printf '%s\n' "$FD_MOUNTS" | sed -n 's/^view //p'); do
    fd_unused_as "$fd_view" || return 1
  done
}
fd_pushed_and_clean() {
  FD_OUT=$(fd_git rev-parse --show-toplevel 2>&1) || { fd_keep "$FD_DIR" "git cannot read it: $FD_OUT"; return 1; }
  [ "$FD_OUT" = "$FD_DIR" ] || { fd_keep "$FD_DIR" "it is not the top of its git tree ($FD_OUT)"; return 1; }
  # A paused operation can hold changes that status and the stash list do not show.
  for fd_op in rebase-merge rebase-apply MERGE_HEAD CHERRY_PICK_HEAD REVERT_HEAD BISECT_LOG sequencer; do
    [ ! -e "$FD_DIR/.git/$fd_op" ] || { fd_keep "$FD_DIR" "a git operation is not finished: $fd_op"; return 1; }
  done
  FD_OUT=$(fd_git worktree list --porcelain 2>&1) || { fd_keep "$FD_DIR" "git worktree list failed"; return 1; }
  [ "$(printf '%s\n' "$FD_OUT" | grep -c '^worktree ')" = "1" ] || { fd_keep "$FD_DIR" "it has linked worktrees"; return 1; }
  FD_OUT=$(fd_git --no-optional-locks status --porcelain --untracked-files=all --ignore-submodules=none 2>&1) || { fd_keep "$FD_DIR" "git status failed"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "it has changes that are not committed"; return 1; }
  # What status is silent on: files that git was told not to look at, and the folder of a submodule.
  FD_OUT=$(fd_git ls-files -v -s 2>&1) || { fd_keep "$FD_DIR" "git ls-files failed"; return 1; }
  if printf '%s\n' "$FD_OUT" | grep -q '^[a-zS] '; then fd_keep "$FD_DIR" "it has files that git was told not to check"; return 1; fi
  if printf '%s\n' "$FD_OUT" | grep -q '^. 160000 '; then fd_keep "$FD_DIR" "it has submodules, which are not checked"; return 1; fi
  # A clone in an ignored folder, bare or not: status is silent on that too.
  FD_OUT=$(timeout 900 find "$FD_DIR" -xdev -mindepth 1 -path "$FD_DIR/.git" -prune -o -name '*.git' -print -quit 2>/dev/null) || { fd_keep "$FD_DIR" "the look for clones inside it did not finish"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "another clone is inside it: $FD_OUT"; return 1; }
  FD_OUT=$(fd_git for-each-ref refs/stash 2>&1) || { fd_keep "$FD_DIR" "git cannot list its stash"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "it has a stash"; return 1; }
  FD_OUT=$(fd_git rev-list -n 1 HEAD --all --not --remotes 2>&1) || { fd_keep "$FD_DIR" "git cannot compare it with its remote"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "commit $FD_OUT is on no remote branch"; return 1; }
  FD_OUT=$(fd_git rev-list -n 1 HEAD --reflog --not --remotes 2>&1) || { fd_keep "$FD_DIR" "git cannot compare its reflog with its remote"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "only the reflog holds commit $FD_OUT; if it can go, run git reflog expire --expire=now --all in the clone"; return 1; }
}
fd_remove() {
  FD_DIR="$1"
  if [ ! -e "$FD_DIR" ] && [ ! -L "$FD_DIR" ]; then fd_say "already gone: $FD_DIR"; return 0; fi
  for fd_tool in git timeout find grep awk sed realpath readlink stat; do
    command -v "$fd_tool" >/dev/null 2>&1 || { fd_keep "$FD_DIR" "$fd_tool is not installed"; return 1; }
  done
  [ "$(id -u)" = "0" ] || { fd_keep "$FD_DIR" "only root can see every process: set sudo: true"; return 1; }
  [ "$(realpath -- "$FD_DIR")" = "$FD_DIR" ] || { fd_keep "$FD_DIR" "a part of its path is a symbolic link"; return 1; }
  [ -d "$FD_DIR/.git" ] || { fd_keep "$FD_DIR" "it is not a git clone of its own, so nothing shows that its content exists elsewhere"; return 1; }
  [ ! -d "$FD_DIR/.git/modules" ] || { fd_keep "$FD_DIR" "it has submodules, which are not checked"; return 1; }
  FD_UID=$(stat -c %u "$FD_DIR") && FD_USER=$(stat -c %U "$FD_DIR") || { fd_keep "$FD_DIR" "its owner cannot be read"; return 1; }
  [ "$FD_USER" != "UNKNOWN" ] || { fd_keep "$FD_DIR" "its owner $FD_UID has no name"; return 1; }
  # A GIT_DIR from the caller would send every check below to another repository.
  FD_OUT=$(git rev-parse --local-env-vars) || { fd_keep "$FD_DIR" "git does not name its environment variables"; return 1; }
  for fd_var in $FD_OUT; do unset "$fd_var"; done
  fd_pushed_and_clean || return 1
  # Last: the git checks can take minutes, and a process may have come in.
  fd_unused || return 1
  if [ -z "$FD_DIR" ] || [ "$FD_DIR" = "/" ]; then return 1; fi
  rm -rf --one-file-system -- "$FD_DIR" || { fd_keep "$FD_DIR" "rm did not finish, a part may be gone"; return 1; }
  fd_say "removed: $FD_DIR"
}
"#;

#[cfg(test)]
#[path = "named_tests.rs"]
mod tests;
