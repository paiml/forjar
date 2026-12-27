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
# Runs a scan of /proc and prints the lines it found. $1 is the exit code of the tool for "nothing
# found". Fails unless all it could not read are processes that ended: a zombie has no mount table.
fd_scan() {
  FD_NONE="$1"; shift
  FD_RAW=$(LC_ALL=C timeout 300 "$@" 2>&1)
  FD_RC=$?
  [ "$FD_RC" -le 2 ] || return 1
  printf '%s\n' "$FD_RAW" | awk -v over="$((FD_RC - FD_NONE))" '
    index($0, "/proc/") == 1 { print; next }
    /: (No such file or directory|No such process|Invalid argument)$/ { ended = 1; next }
    NF && !bad { bad = 1; print "forjar: remove_dirs: cannot look at everything: " $0 | "cat >&2" }
    END { exit (bad || (over > 0 && !ended)) }'
}
# 0 when no line of $1 matches $2. Only exit code 1 of grep means "not found".
fd_none() {
  printf '%s\n' "$1" | grep -c "$2" >/dev/null
  case $? in 1) return 0 ;; 0) fd_keep "$FD_DIR" "$3" ;; *) fd_keep "$FD_DIR" "grep failed" ;; esac
  return 1
}
# Every mount table on the machine, one "file:line" each, held against the tree. Prints "mount ID in FILE"
# for a mount on, in or of the tree (rm would empty the source of a bind mount inside it), and
# "view PATH" where a process has a parent folder mounted, so that it sees the tree under PATH.
fd_mounts() {
  # The mount that holds the tree: the last one with the longest path. stat %m walks past a bind
  # mount from the same filesystem. Through ENVIRON, because awk -v would decode the \040 of a space.
  FD_SELF=$(FD_D="$FD_DIR" awk '
    { m = ($5 == "/") ? "" : $5 }
    index(ENVIRON["FD_D"], m "/") == 1 && length(m) >= n { n = length(m); r = $3 " " n " " $4 }
    END { print r }' /proc/self/mountinfo) || return 1
  [ -n "$FD_SELF" ] || return 1
  FD_TABLES=$(fd_scan 1 grep -H '^' /proc/[0-9]*/mountinfo) || return 1
  [ -n "$FD_TABLES" ] || return 1
  printf '%s\n' "$FD_TABLES" | FD_D="$FD_DIR" FD_S="$FD_SELF" awk '
    function hit(  w) { split($1, w, ":"); print "mount", w[2], "in", w[1] }
    BEGIN { d = ENVIRON["FD_D"]; split(ENVIRON["FD_S"], own, " "); if (own[3] == "/") own[3] = ""; s = own[3] substr(d, own[2] + 1) }
    $5 == d || index($5, d "/") == 1 { hit(); exit }
    $3 != own[1] { next }
    $4 == s || index($4, s "/") == 1 { hit(); exit }
    { r = ($4 == "/") ? "" : $4; m = ($5 == "/") ? "" : $5
      if (index(s, r "/") != 1) next
      v = m substr(s, length(r) + 1)
      if (v != d && !(v in seen)) { seen[v] = 1; print "view", v } }'
}
# 0 only when a full look at /proc found no process with its cwd, root, program, an open
# file, a mapped file or an argument in $1.
fd_unused_as() {
  FD_HIT=$(fd_scan 0 find /proc/[0-9]*/cwd /proc/[0-9]*/root /proc/[0-9]*/exe /proc/[0-9]*/fd -maxdepth 1 -type l \( -lname "$1" -o -lname "$1/*" \) -print -quit)
  FD_RC=$?
  [ -z "$FD_HIT" ] || { fd_keep "$FD_DIR" "in use: $FD_HIT"; return 1; }
  [ "$FD_RC" -eq 0 ] || { fd_keep "$FD_DIR" "the look at /proc did not finish"; return 1; }
  FD_HIT=$(printf '%s\n' "$1" | fd_scan 1 grep -lF -f - /proc/[0-9]*/maps /proc/[0-9]*/cmdline)
  FD_RC=$?
  [ -z "$FD_HIT" ] || { fd_keep "$FD_DIR" "in use: $(printf '%s' "$FD_HIT" | tr '\n' ' ')"; return 1; }
  [ "$FD_RC" -eq 0 ] || { fd_keep "$FD_DIR" "the look at /proc did not finish"; return 1; }
}
fd_unused() {
  # This shell must find itself, or /proc is empty or belongs to another set of processes.
  readlink "/proc/$$/cwd" >/dev/null || { fd_keep "$FD_DIR" "/proc cannot be read"; return 1; }
  FD_MOUNTS=$(fd_mounts) || { fd_keep "$FD_DIR" "the mount tables cannot be read"; return 1; }
  case "$FD_MOUNTS" in
    *"mount "*) fd_keep "$FD_DIR" "it is mounted elsewhere, or a mount is on it or inside: see mount ${FD_MOUNTS##*mount }"; return 1 ;;
    *[\\*?[]*) fd_keep "$FD_DIR" "a mount table names a path that cannot be checked"; return 1 ;;
  esac
  FD_VIEWS=$(printf '%s\n' "$FD_MOUNTS" | sed 's/^view //') || { fd_keep "$FD_DIR" "the mount tables cannot be read"; return 1; }
  for fd_view in "$FD_DIR" $FD_VIEWS; do
    fd_unused_as "$fd_view" || return 1
  done
}
fd_pushed_and_clean() {
  FD_OUT=$(fd_git rev-parse --show-toplevel 2>&1) || { fd_keep "$FD_DIR" "git cannot read it: $FD_OUT"; return 1; }
  [ "$FD_OUT" = "$FD_DIR" ] || { fd_keep "$FD_DIR" "it is not the top of its git tree ($FD_OUT)"; return 1; }
  # A paused operation can hold changes that status and the stash list do not show.
  for fd_op in MERGE_AUTOSTASH rebase-merge rebase-apply MERGE_HEAD CHERRY_PICK_HEAD REVERT_HEAD BISECT_LOG sequencer; do
    [ ! -e "$FD_DIR/.git/$fd_op" ] || { fd_keep "$FD_DIR" "a git operation is not finished: $fd_op"; return 1; }
  done
  FD_OUT=$(fd_git worktree list --porcelain 2>&1) || { fd_keep "$FD_DIR" "git worktree list failed"; return 1; }
  [ "$(printf '%s\n' "$FD_OUT" | grep -c '^worktree ')" = "1" ] || { fd_keep "$FD_DIR" "it has linked worktrees"; return 1; }
  FD_OUT=$(fd_git --no-optional-locks status --porcelain --untracked-files=all --ignore-submodules=none 2>&1) || { fd_keep "$FD_DIR" "git status failed"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "it has changes that are not committed"; return 1; }
  # What status is silent on: files that git was told not to look at, and the folder of a submodule.
  FD_OUT=$(fd_git ls-files -v -s 2>&1) || { fd_keep "$FD_DIR" "git ls-files failed"; return 1; }
  fd_none "$FD_OUT" '^[a-zS] ' "it has files that git was told not to check" || return 1
  fd_none "$FD_OUT" '^. 160000 ' "it has submodules, which are not checked: push their work, then remove the directory by hand" || return 1
  # A clone in an ignored folder or in .git, bare or not: status is silent on that too. A branch
  # may be called x.git, so there only the name .git counts.
  FD_OUT=$(timeout 900 find "$FD_DIR" -xdev ! -path "$FD_DIR/.git" ! -path "$FD_DIR" -name '*.git' \( -name .git -o ! -path "$FD_DIR/.git/refs/*" ! -path "$FD_DIR/.git/logs/*" \) -print -quit 2>/dev/null) || { fd_keep "$FD_DIR" "the look for clones inside it did not finish"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "another clone is inside it: $FD_OUT"; return 1; }
  # A bare one under any other name: a folder with HEAD, objects and refs.
  FD_OUT=$(timeout 900 find "$FD_DIR" -xdev ! -path "$FD_DIR/.git/objects" -type d -name objects 2>/dev/null) || { fd_keep "$FD_DIR" "the look for clones inside it did not finish"; return 1; }
  FD_OUT=$(printf '%s\n' "$FD_OUT" | while IFS= read -r fd_o; do
    fd_o="${fd_o%objects}"
    if [ -d "${fd_o}refs" ] && { [ -e "${fd_o}HEAD" ] || [ -L "${fd_o}HEAD" ]; }; then echo "$fd_o"; fi
  done)
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "another clone is inside it: $FD_OUT"; return 1; }
  FD_OUT=$(fd_git for-each-ref refs/stash 2>&1) || { fd_keep "$FD_DIR" "git cannot list its stash"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "it has a stash"; return 1; }
  FD_OUT=$(fd_git rev-list -n 1 HEAD --all --not --remotes 2>&1) || { fd_keep "$FD_DIR" "git cannot compare it with its remote"; return 1; }
  [ -z "$FD_OUT" ] || { fd_keep "$FD_DIR" "commit $FD_OUT is on no remote branch: push it to one, or delete the branch, tag or note that holds it"; return 1; }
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
  [ ! -d "$FD_DIR/.git/modules" ] || { fd_keep "$FD_DIR" "it has submodules, which are not checked: push their work, then remove the directory by hand"; return 1; }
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
