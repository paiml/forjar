#!/bin/sh
# test-gate-verdict.sh -- GATE-TRUTH-001 A (ORDER 143): one planted fixture per verdict state.
# The gate verdict must print exactly PASS, DEFECT or INFRA. Red on any wrong verdict or exit code.
# usage: sh scripts/guards/test-gate-verdict.sh [VERDICT_SCRIPT]
SCRIPT=${1:-$(dirname "$0")/gate-verdict.sh}
W=$(mktemp -d "${TMPDIR:-/tmp}/gate-verdict.XXXXXX") || exit 2
trap 'rm -rf "${W:?}"' EXIT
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
wf_row pull-requests-read-for-pulls-fallback 'pull-requests: read'

n=$((n + 1))
sh "$SCRIPT" >/dev/null 2>&1; rc=$?
if [ "$rc" -ne 3 ]; then red=$((red + 1)); printf 'FAIL  usage-missing-args: exit %s, want 3\n' "$rc"; else printf 'PASS  usage-missing-args (exit 3)\n'; fi

# C22: the base of the changed-paths diff. Event base, else the commit's PR base, else the default branch.
# A head commit with no PR (the train merge commit of job 144334172322) must not leave the base empty.
# gate-verdict-base.sh reads the API through gh; a stub gh on PATH makes every read deterministic.
BASE_SH=$(cd "$(dirname "$SCRIPT")" && pwd)/gate-verdict-base.sh
POST_SH=$(cd "$(dirname "$SCRIPT")" && pwd)/gate-verdict-post.sh
mkdir -p "$W/bin"
cat > "$W/bin/gh" <<'STUB'
#!/bin/sh
# fake gh: logs every call; STUB_PULLS / STUB_DEFAULT are the API answers, *_FAIL=1 makes that read fail
echo "$*" >> "${GH_LOG:-/dev/null}"
case "$*" in
  *"--method POST"*statuses*)
    [ "${STUB_STATUS_FAIL:-0}" = 1 ] && exit 1
    for a in "$@"; do case $a in state=*) echo "${a#state=}" ;; esac; done ;;
  *"run rerun"*) [ "${STUB_RERUN_FAIL:-0}" = 1 ] && exit 1; exit 0 ;;
  *"run view"*) [ "${STUB_LOGVIEW_FAIL:-0}" = 1 ] && exit 1; exit 0 ;;
  *"actions/runs?"*) [ "${STUB_RUNS_FAIL:-0}" = 1 ] && exit 1; cat "${STUB_RUNS_TSV:-/dev/null}" ;;
  *"check-runs"*) [ "${STUB_CHECKS_FAIL:-0}" = 1 ] && exit 1; cat "${STUB_CHECKS_TSV:-/dev/null}" ;;
  *"actions/runs/"*) echo "${STUB_RUN_STATUS:-completed}" ;;
  *commits/*pulls*) [ "${STUB_PULLS_FAIL:-0}" = 1 ] && exit 1; printf '%s\n' "${STUB_PULLS-}" ;;
  *) [ "${STUB_DEFAULT_FAIL:-0}" = 1 ] && exit 1; printf '%s\n' "${STUB_DEFAULT-}" ;;
esac
exit 0
STUB
chmod +x "$W/bin/gh"
export PATH="$W/bin:$PATH"

# base_row NAME WANT_BASE EVENT_BASE PULLS DEFAULT: PULLS and DEFAULT are the stub's API answers
base_row() {
  n=$((n + 1))
  got=$(STUB_PULLS="$4" STUB_DEFAULT="$5" sh "$BASE_SH" "$3" deadbeef paiml/forjar 2>/dev/null); rc=$?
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
# defect 1: gh -q '.[0].base.ref' on an empty PR array prints the literal null; it is no PR, not a base named null
base_row base-null-pulls-is-no-pr-C22 main "" null main

# defect 2: a failed pulls read is a read gap: UNMEASURED, never a silent fall back to the default branch
n=$((n + 1))
got=$(STUB_PULLS_FAIL=1 STUB_DEFAULT=main sh "$BASE_SH" "" deadbeef paiml/forjar 2>"$W/base.err"); rc=$?
if [ "$rc" -eq 1 ] && [ -z "$got" ]; then
  printf 'PASS  base-pulls-read-failure-UNMEASURED (exit 1, no base printed)\n'
else
  red=$((red + 1)); printf 'FAIL  base-pulls-read-failure-UNMEASURED: want exit 1 and no base, got "%s" exit %s\n' "$got" "$rc"
fi

n=$((n + 1))
got=$(STUB_PULLS="" STUB_DEFAULT="" sh "$BASE_SH" "" deadbeef paiml/forjar 2>"$W/base.err"); rc=$?
if [ "$rc" -eq 1 ] && [ -z "$got" ] && grep -q UNMEASURED "$W/base.err"; then
  printf 'PASS  base-unresolvable-UNMEASURED (exit 1, no base printed)\n'
else
  red=$((red + 1)); printf 'FAIL  base-unresolvable-UNMEASURED: exit %s, out "%s", err "%s"\n' "$rc" "$got" "$(sed "" "$W/base.err")"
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
GOT_BASE=$(cd "$G" || exit 1
  STUB_PULLS="" STUB_DEFAULT=main sh "$BASE_SH" "" "$HEAD_SHA" paiml/forjar 2>/dev/null)
GOT_PATHS=$(git -C "$G" diff --name-only "origin/$GOT_BASE...$HEAD_SHA" 2>/dev/null)
if [ "$GOT_PATHS" = "b" ]; then
  printf 'PASS  git-fixture-headless-commit-changed-paths-readable (b)\n'
else
  red=$((red + 1)); printf 'FAIL  git-fixture-headless-commit-changed-paths-readable: got "%s"\n' "$GOT_PATHS"
fi

# post_case NAME STATE RESULTS LOG CHANGED RUNS_VERDICT RUNS WANT_RC WANT_POST [WANT_RERUNS]
# runs TSVs: RUNS_VERDICT = name, run conclusion, counted checks; RUNS = name, id, suite, status, conclusion, attempt
# WANT_POST is the status state posted on the head commit, or - for none; WANT_RERUNS defaults to 0
post_case() {
  n=$((n + 1))
  c="$W/case-$n"; mkdir -p "$c"
  printf '%s\n' "$2" > "$c/state"
  printf '%s\n' "$3" > "$c/results.txt"
  printf '%s\n' "$4" > "$c/failed.log"
  printf '%s\n' "$5" > "$c/changed.txt"
  printf '%s\n' "$6" > "$c/runs-verdict.txt"
  printf '%s\n' "$7" > "$c/runs.txt"
  : > "$c/gh.log"
  RUNNER_TEMP="$c" REPO=paiml/forjar SHA=deadbeef PR_NUMBER=1 GH_LOG="$c/gh.log" \
    GITHUB_STEP_SUMMARY="$c/summary" GITHUB_OUTPUT="$c/output" \
    sh "$POST_SH" > "$c/stdout" 2>&1; rc=$?
  posted=$(sed -n '/.*statuses.* -f state=\([a-z]*\) .*/{s//\1/p;q;}' "$c/gh.log")
  [ -n "$posted" ] || posted=-
  reruns=$(awk '/run rerun/{c++} END{print c+0}' "$c/gh.log")
  want_reruns=${10:-0}
  if [ "$rc" -eq "$8" ] && [ "$posted" = "$9" ] && [ "$reruns" -eq "$want_reruns" ]; then
    printf 'PASS  %s (exit %s, posted %s, reruns %s)\n' "$1" "$rc" "$posted" "$reruns"
  else
    red=$((red + 1))
    printf 'FAIL  %s: want exit %s posted %s reruns %s, got exit %s posted %s reruns %s\n' \
      "$1" "$8" "$9" "$want_reruns" "$rc" "$posted" "$reruns"
  fi
}
ALL_OK="authorize=success
no-pull-request-target=success"
DEF_FAIL="authorize=success
no-pull-request-target=failure"
# the answer to "which pull requests hold this commit": state and newest commit, one per line
export STUB_PULLS="open deadbeef"
post_case post-unmeasured-posts-error-exit-0 UNMEASURED "" "" "" "" "" 0 error
post_case post-pass-posts-success-exit-0 DECIDE "$ALL_OK" "" "src/lib.rs" "CI	success	1
PR Gate	success	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	success	1" 0 success
post_case post-defect-posts-failure-exit-0 DECIDE "$DEF_FAIL" "src/lib.rs:12: boom" "src/lib.rs" "CI	success	1
PR Gate	failure	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	failure	1" 0 failure
post_case post-wait-posts-nothing WAIT "" "" "" "" "" 0 -
post_case post-infra-rerun-once-posts-error-exit-0 DECIDE "$DEF_FAIL" "runner lost: connection reset" "src/lib.rs" "CI	success	1
PR Gate	failure	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	failure	1" 0 error 1
# mutation: $6 == 1 -> $6 >= 1 must fail this case (2nd-attempt INFRA posts error, 0 reruns, exit 0)
post_case post-infra-second-attempt-posts-error-exit-0 DECIDE "$DEF_FAIL" "runner lost: connection reset" "src/lib.rs" "CI	success	1
PR Gate	failure	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	failure	2" 0 error 0
# defect 3: a failure with an empty changed set (head already in the base) is UNMEASURED, not INFRA: 0 reruns, posted error, exit 0
post_case post-empty-diff-failure-is-UNMEASURED-exit-0 DECIDE "$DEF_FAIL" "runner lost: connection reset" "" "CI	success	1
PR Gate	failure	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	failure	1" 0 error 0
# an empty changed set with every check green is still PASS: the empty-diff rule never turns a pass into a block
post_case post-empty-diff-pass-stays-PASS DECIDE "$ALL_OK" "" "" "CI	success	1
PR Gate	success	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	success	1" 0 success 0

# a refused rerun of an INFRA run whose status is already queued is WAIT for that run, not a failure: exit 0, posted error
export STUB_RERUN_FAIL=1 STUB_RUN_STATUS=queued
post_case post-refused-rerun-queued-WAITs-exit-0 DECIDE "$DEF_FAIL" "runner lost: connection reset" "src/lib.rs" "CI	success	1
PR Gate	failure	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	failure	1" 0 error 1
# rerun API failure on a non-running run must still exit 1
export STUB_RUN_STATUS=completed
post_case post-infra-rerun-api-fails-exit-1 DECIDE "$DEF_FAIL" "runner lost: connection reset" "src/lib.rs" "CI	success	1
PR Gate	failure	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	failure	1" 1 error 1
unset STUB_RERUN_FAIL STUB_RUN_STATUS
# status-post confirmation failures must still exit 1 (fail closed on API error)
export STUB_STATUS_FAIL=1
post_case post-unmeasured-status-not-confirmed-exit-1 UNMEASURED "" "" "" "" "" 1 error 0
post_case post-decide-status-not-confirmed-exit-1 DECIDE "$ALL_OK" "" "src/lib.rs" "CI	success	1
PR Gate	success	1" "CI	1	1	completed	success	1
PR Gate	2	2	completed	success	1" 1 success 0
unset STUB_STATUS_FAIL

# a replaced commit is never re-run: its run would cancel the run of the new head in the same concurrency group
C_FAIL="CI	cancelled	1
PR Gate	success	1"
C_RUNS="CI	1	1	completed	cancelled	1
PR Gate	2	2	completed	success	1"
C_RES="authorize=cancelled
no-pull-request-target=success"
post_case post-cancelled-newest-commit-rerun-once DECIDE "$C_RES" "" "src/lib.rs" "$C_FAIL" "$C_RUNS" 0 error 1
export STUB_PULLS="open cafebabe"
post_case post-cancelled-replaced-commit-not-rerun DECIDE "$C_RES" "" "src/lib.rs" "$C_FAIL" "$C_RUNS" 0 error 0
# the stub answers any question, so the question itself is pinned: this commit, state and newest commit
n=$((n + 1))
if grep -Fq 'repos/paiml/forjar/commits/deadbeef/pulls -q .[] | .state + " " + .head.sha' "$c/gh.log"; then
  printf 'PASS  post-asks-for-the-newest-commit-of-the-requests\n'
else
  red=$((red + 1)); printf 'FAIL  post-asks-for-the-newest-commit-of-the-requests: %s\n' "$(grep pulls "$c/gh.log")"
fi
export STUB_PULLS="closed deadbeef"
post_case post-cancelled-closed-request-not-rerun DECIDE "$C_RES" "" "src/lib.rs" "$C_FAIL" "$C_RUNS" 0 error 0
export STUB_PULLS="open cafebabe
open deadbeef"
post_case post-cancelled-newest-of-one-of-two-rerun-once DECIDE "$C_RES" "" "src/lib.rs" "$C_FAIL" "$C_RUNS" 0 error 1
export STUB_PULLS_FAIL=1
post_case post-cancelled-head-unreadable-exit-1 DECIDE "$C_RES" "" "src/lib.rs" "$C_FAIL" "$C_RUNS" 1 error 0
unset STUB_PULLS STUB_PULLS_FAIL

# strict verdict enum: an empty or unknown verdict from gate-verdict.sh exits 1 and posts nothing
# mutation: `*) ... exit 1` -> `exit 0` (or restoring ${verdict:-INFRA}) must fail these cases
SV="$W/strict-verdict"; mkdir -p "$SV"
cp "$POST_SH" "$SV/gate-verdict-post.sh" # bashrs disable-line=SEC010
printf '#!/bin/sh\nprintf "%%s" "$STUB_VERDICT"\n' > "$SV/gate-verdict.sh"
for v in "" MAYBE WAIT "PASS PASS"; do
  n=$((n + 1)); c="$W/strict-$n"; mkdir -p "$c"; echo DECIDE > "$c/state"; : > "$c/gh.log"
  STUB_VERDICT="$v" RUNNER_TEMP="$c" REPO=paiml/forjar SHA=deadbeef PR_NUMBER=1 GH_LOG="$c/gh.log" \
    GITHUB_STEP_SUMMARY="$c/summary" GITHUB_OUTPUT="$c/output" sh "$SV/gate-verdict-post.sh" > "$c/out" 2>&1; rc=$?
  if [ "$rc" -eq 1 ] && ! grep -q 'statuses' "$c/gh.log"; then
    printf 'PASS  post-strict-verdict-rejects-%s (exit 1, posted -)\n' "${v:-empty}"
  else
    red=$((red + 1)); printf 'FAIL  post-strict-verdict-rejects-%s: exit %s\n' "${v:-empty}" "$rc"
  fi
done

# collect (gate-verdict-collect.sh) in a git checkout: a head with no PR, diffed against the default branch
COLLECT_SH=$(cd "$(dirname "$SCRIPT")" && pwd)/gate-verdict-collect.sh
RUNS_OK="CI	1	1	completed	success	1
PR Gate	2	2	completed	success	1"
CHECKS_OK="1	authorize	completed	success
2	no-pull-request-target	completed	success"
# collect_case NAME WANT_STATE EVENT_BASE RUNS_TSV CHECKS_TSV
collect_case() {
  n=$((n + 1))
  c="$W/collect-$n"; mkdir -p "$c"
  printf '%s\n' "$4" > "$c/runs.in"
  printf '%s\n' "$5" > "$c/checks.in"
  (cd "$G" || exit 1
    RUNNER_TEMP="$c" REPO=paiml/forjar SHA="$HEAD_SHA" BASE_REF="$3" \
    STUB_RUNS_TSV="$c/runs.in" STUB_CHECKS_TSV="$c/checks.in" \
    sh "$COLLECT_SH" > "$c/out" 2>&1); rc=$?
  got=$(cat "$c/state" 2>/dev/null)
  if [ "$rc" -eq 0 ] && [ "$got" = "$2" ]; then
    printf 'PASS  %s (state %s)\n' "$1" "$got"
  else
    red=$((red + 1)); printf 'FAIL  %s: want state %s exit 0, got state "%s" exit %s\n' "$1" "$2" "$got" "$rc"
  fi
}
export STUB_PULLS="" STUB_DEFAULT=main
collect_case collect-both-completed-DECIDE DECIDE main "$RUNS_OK" "$CHECKS_OK"
collect_case collect-pr-gate-running-WAIT WAIT main "CI	1	1	completed	success	1
PR Gate	2	2	in_progress	none	1" "$CHECKS_OK"
collect_case collect-headless-default-branch-DECIDE DECIDE "" "$RUNS_OK" "$CHECKS_OK"
export STUB_PULLS_FAIL=1
collect_case collect-base-read-failed-UNMEASURED UNMEASURED "" "$RUNS_OK" "$CHECKS_OK"
unset STUB_PULLS_FAIL
collect_case collect-unreadable-diff-UNMEASURED UNMEASURED no-such-branch "$RUNS_OK" "$CHECKS_OK"
# defect 3: a read gap is not measured, so UNMEASURED and never a DECIDE that would print INFRA
export STUB_RUNS_FAIL=1
collect_case collect-runs-read-failed-UNMEASURED UNMEASURED main "$RUNS_OK" "$CHECKS_OK"
unset STUB_RUNS_FAIL
export STUB_CHECKS_FAIL=1
collect_case collect-checks-read-failed-UNMEASURED UNMEASURED main "$RUNS_OK" "$CHECKS_OK"
unset STUB_CHECKS_FAIL
RUNS_CI_FAILED="CI	1	1	completed	failure	1
PR Gate	2	2	completed	success	1"
export STUB_LOGVIEW_FAIL=1
collect_case collect-failed-log-read-UNMEASURED UNMEASURED main "$RUNS_CI_FAILED" "$CHECKS_OK"
collect_case collect-success-run-log-not-read-DECIDE DECIDE main "$RUNS_OK" "$CHECKS_OK"
unset STUB_LOGVIEW_FAIL

# end to end: a failed base read leaves UNMEASURED in the state file, and the verdict step posts error on SHA and exits 0 (no main pollution)
n=$((n + 1))
c="$W/e2e"; mkdir -p "$c"; printf '%s\n' "$RUNS_OK" > "$c/runs.in"; printf '%s\n' "$CHECKS_OK" > "$c/checks.in"; : > "$c/gh.log"
(cd "$G" || exit 1
  RUNNER_TEMP="$c" REPO=paiml/forjar SHA="$HEAD_SHA" BASE_REF="" STUB_PULLS_FAIL=1 STUB_DEFAULT=main \
  STUB_RUNS_TSV="$c/runs.in" STUB_CHECKS_TSV="$c/checks.in" sh "$COLLECT_SH" > "$c/collect.out" 2>&1)
RUNNER_TEMP="$c" REPO=paiml/forjar SHA="$HEAD_SHA" PR_NUMBER=1 GH_LOG="$c/gh.log" \
  GITHUB_STEP_SUMMARY="$c/summary" GITHUB_OUTPUT="$c/output" sh "$POST_SH" > "$c/post.out" 2>&1; rc=$?
if [ "$rc" -eq 0 ] && grep -q 'statuses.* -f state=error ' "$c/gh.log"; then
  printf 'PASS  e2e-base-read-failed-posts-error-exit-0 (state %s)\n' "$(cat "$c/state")"
else
  red=$((red + 1)); printf 'FAIL  e2e-base-read-failed-posts-error-exit-0: exit %s, state "%s"\n' "$rc" "$(cat "$c/state" 2>/dev/null)"
fi

# the workflow file runs the helpers; the verdict step and its POST text live in the post script
wf_row gate-verdict-collect-step 'run: sh scripts/guards/gate-verdict-collect.sh'
wf_row gate-verdict-post-helper 'scripts/guards/gate-verdict-post.sh'
# defect 5: the header and the step name say four states, not three
wf_row header-says-four-states "the PR gate's one verdict, PASS, DEFECT, INFRA or UNMEASURED"
wf_row step-name-says-four-states 'verdict (PASS, DEFECT, INFRA or UNMEASURED)'

printf 'rows %s, red %s\n' "$n" "$red"
[ "$red" -eq 0 ] && exit 0
exit 1
