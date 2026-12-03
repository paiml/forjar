#!/bin/sh
# test-gate-verdict.sh -- GATE-TRUTH-001 A (ORDER 143): one planted fixture per verdict state.
# The gate verdict must print exactly PASS, DEFECT or INFRA. Red on any wrong verdict or exit code.
# usage: sh scripts/guards/test-gate-verdict.sh [VERDICT_SCRIPT]
SCRIPT=${1:-$(dirname "$0")/gate-verdict.sh}
W=$(mktemp -d "${TMPDIR:-/tmp}/gate-verdict.XXXXXX") || exit 2
trap 'rm -rf "$W"' EXIT
n=0; red=0
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WF="$ROOT/.github/workflows/gate-verdict.yml"
ESC=$(printf '\033')
# RUNS rows: name<TAB>run conclusion<TAB>counted check runs in that suite (both green, both counted)
DEFAULT_RUNS=$(printf 'CI\tsuccess\t1\nPR Gate\tsuccess\t1')

# verdict_row NAME WANT_VERDICT WANT_EXIT: runs SCRIPT on the four files already in $W
verdict_row() {
  n=$((n + 1))
  got=$(sh "$SCRIPT" "$W/results" "$W/log" "$W/changed" "$W/runs" 2>/dev/null); rc=$?
  if [ "$got" = "$2" ] && [ "$rc" -eq "$3" ]; then
    printf 'PASS  %s (%s, exit %s)\n' "$1" "$got" "$rc"
  else
    red=$((red + 1))
    printf 'FAIL  %s: want %s exit %s, got "%s" exit %s\n' "$1" "$2" "$3" "$got" "$rc"
  fi
}

# check NAME WANT_VERDICT WANT_EXIT RESULTS_TEXT LOG_TEXT CHANGED_TEXT [RUNS_TEXT]
check() {
  printf '%s\n' "$4" > "$W/results"
  printf '%s\n' "$5" > "$W/log"
  printf '%s\n' "$6" > "$W/changed"
  printf '%s\n' "${7:-$DEFAULT_RUNS}" > "$W/runs"
  verdict_row "$1" "$2" "$3"
}

# check_nonl: as check, but RESULTS_TEXT has NO trailing newline (the last line must still count)
check_nonl() {
  printf '%s' "$4" > "$W/results"
  printf '%s\n' "$5" > "$W/log"
  printf '%s\n' "$6" > "$W/changed"
  printf '%s\n' "${7:-$DEFAULT_RUNS}" > "$W/runs"
  verdict_row "$1" "$2" "$3"
}

# wf_row NAME PATTERN: the workflow file must contain PATTERN (fixed string), else red
wf_row() {
  n=$((n + 1))
  if grep -qF -- "$2" "$WF" 2>/dev/null; then
    printf 'PASS  %s (workflow has: %s)\n' "$1" "$2"
  else
    red=$((red + 1))
    printf 'FAIL  %s: workflow lacks: %s\n' "$1" "$2"
  fi
}

check pass-all-success PASS 0 \
  "authorize=success
no-pull-request-target=success" "" "src/lib.rs"

check defect-failure-names-diff-file DEFECT 1 \
  "authorize=success
no-pull-request-target=failure" "error[E0308]: mismatched types
  --> src/lib.rs:12:5" "src/lib.rs
docs/readme.md"

check infra-failure-without-located-cause INFRA 2 \
  "authorize=success
no-pull-request-target=failure" "runner lost: connection reset" "src/lib.rs"

check infra-failure-names-file-outside-diff INFRA 2 \
  "authorize=success
no-pull-request-target=failure" "error at other/mod.rs:3" "src/lib.rs"

check infra-cancelled-job INFRA 2 \
  "authorize=success
no-pull-request-target=cancelled" "" "src/lib.rs"

check pass-skipped-gated-job PASS 0 \
  "authorize=skipped
no-pull-request-target=success" "" "src/lib.rs"

check pass-neutral-job PASS 0 \
  "authorize=success
no-pull-request-target=neutral" "" "src/lib.rs"

check infra-all-jobs-skipped INFRA 2 \
  "authorize=skipped
no-pull-request-target=skipped" "" "src/lib.rs"

check infra-no-results INFRA 2 "" "" "src/lib.rs"

check defect-beats-cancelled-sibling DEFECT 1 \
  "authorize=cancelled
no-pull-request-target=failure" "src/lib.rs:7: assertion failed" "src/lib.rs"

check defect-needs-a-digit-after-colon INFRA 2 \
  "authorize=success
no-pull-request-target=failure" "src/lib.rs: panicked" "src/lib.rs"

# a later occurrence of the path on the same line is the located cause (the first is in another dir)
check defect-second-occurrence-on-line DEFECT 1 \
  "authorize=success
no-pull-request-target=failure" "error at other/src/lib.rs:10 -> src/lib.rs:42" "src/lib.rs"

# job names may contain '=': the result is what follows the last '='
check pass-job-name-with-equals PASS 0 \
  "matrix (os=linux)=success
authorize=success" "" "src/lib.rs"

check defect-job-name-with-equals DEFECT 1 \
  "matrix (os=linux)=failure
authorize=success" "src/lib.rs:3: assertion failed" "src/lib.rs"

# the last result line has no trailing newline and must still be read
check_nonl defect-last-line-without-newline DEFECT 1 \
  "authorize=success
no-pull-request-target=failure" "src/lib.rs:12: boom" "src/lib.rs"

# fix 1: the two suites' run conclusions decide too. Every check run green is not enough.
check run-failed-no-located-cause-INFRA INFRA 2 \
  "authorize=success
no-pull-request-target=success" "runner lost: connection reset" "src/lib.rs" \
  "CI	failure	1
PR Gate	success	1"

check run-failed-with-located-cause DEFECT 1 \
  "authorize=success
no-pull-request-target=failure" "src/lib.rs:12: boom" "src/lib.rs" \
  "CI	success	1
PR Gate	failure	1"

check run-startup-failure-INFRA INFRA 2 \
  "authorize=success" "" "src/lib.rs" \
  "CI	success	1
PR Gate	startup_failure	0"

check run-cancelled-INFRA INFRA 2 \
  "authorize=success
no-pull-request-target=success" "" "src/lib.rs" \
  "CI	cancelled	1
PR Gate	success	1"

check suite-with-zero-checks-INFRA INFRA 2 \
  "authorize=success" "" "src/lib.rs" \
  "CI	success	1
PR Gate	success	0"

# fix 3: a colour-coded `path:line` (ANSI CSI codes around it) is still a located cause
check ansi-coloured-location-DEFECT DEFECT 1 \
  "authorize=success
no-pull-request-target=failure" "  ${ESC}[1m${ESC}[94m--> ${ESC}[0m${ESC}[0msrc/lib.rs:12:5" "src/lib.rs"

# fix 2 and fix 5: workflow-file rows. Concurrency per head commit, no cancel, rerun tolerates a running run
wf_row concurrency-group-per-head-sha 'group: gate-verdict-${{ github.event.workflow_run.head_sha }}'
wf_row concurrency-never-cancels 'cancel-in-progress: false'
wf_row rerun-already-running-is-not-red 'already re-running'
wf_row pull-requests-read-for-pulls-fallback 'pull-requests: read'

n=$((n + 1))
sh "$SCRIPT" >/dev/null 2>&1; rc=$?
if [ "$rc" -ne 3 ]; then red=$((red + 1)); printf 'FAIL  usage-missing-args: exit %s, want 3\n' "$rc"; else printf 'PASS  usage-missing-args (exit 3)\n'; fi

# C22: the base of the changed-paths diff. Event base, else the commit's PR base, else the default branch.
# A head commit with no PR (the train merge commit of job 144334172322) must not leave the base empty.
BASE_SH=$(cd "$(dirname "$SCRIPT")" && pwd)/gate-verdict-base.sh
# base_row NAME WANT_BASE EVENT_BASE PULLS_BASE DEFAULT_BRANCH
base_row() {
  n=$((n + 1))
  got=$(sh "$BASE_SH" "$3" "$4" "$5" 2>/dev/null); rc=$?
  if [ "$got" = "$2" ] && [ "$rc" -eq 0 ]; then
    printf 'PASS  %s (base %s)\n' "$1" "$got"
  else
    red=$((red + 1))
    printf 'FAIL  %s: want base %s, got "%s" exit %s\n' "$1" "$2" "$got" "$rc"
  fi
}
base_row base-from-event-wins release release "" main
base_row base-from-commit-pr-when-event-empty dev "" dev main
base_row base-default-when-no-pr-C22 main "" "" main

n=$((n + 1))
sh "$BASE_SH" "" "" "" > "$W/base.out" 2> "$W/base.err"; rc=$?
if [ "$rc" -eq 1 ] && [ ! -s "$W/base.out" ] && grep -q UNMEASURED "$W/base.err"; then
  printf 'PASS  base-unresolvable-UNMEASURED (exit 1, no base printed)\n'
else
  red=$((red + 1)); printf 'FAIL  base-unresolvable-UNMEASURED: exit %s, out "%s", err "%s"\n' "$rc" "$(cat "$W/base.out")" "$(cat "$W/base.err")"
fi

# git fixture: a head commit that no PR names, diffed against the default branch, has readable changed paths
n=$((n + 1))
G="$W/repo"
git init -q "$G" && (
  cd "$G" && git config user.email t@example.invalid && git config user.name t && git config commit.gpgsign false &&
  git checkout -q -b main && echo a > a && git add a && git commit -qm base &&
  git checkout -q -b train && echo b > b && git add b && git commit -qm head &&
  git update-ref refs/remotes/origin/main main
) >/dev/null 2>&1
HEAD_SHA=$(git -C "$G" rev-parse train 2>/dev/null)
GOT_PATHS=$(cd "$G" && b=$(sh "$BASE_SH" "" "" main 2>/dev/null) && git diff --name-only "origin/$b...$HEAD_SHA" 2>/dev/null)
if [ "$GOT_PATHS" = "b" ]; then
  printf 'PASS  git-fixture-headless-commit-changed-paths-readable (b)\n'
else
  red=$((red + 1)); printf 'FAIL  git-fixture-headless-commit-changed-paths-readable: got "%s"\n' "$GOT_PATHS"
fi

# workflow wiring: the base comes from the helper with the default-branch fallback; no read gap is INFRA
wf_row gate-verdict-base-helper 'scripts/guards/gate-verdict-base.sh'
wf_row default-branch-fallback 'default_branch'
wf_row unmeasured-state-not-infra 'GATE-VERDICT: UNMEASURED'

printf 'rows %s, red %s\n' "$n" "$red"
[ "$red" -eq 0 ] && exit 0
exit 1
