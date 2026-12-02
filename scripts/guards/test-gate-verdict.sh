#!/bin/sh
# test-gate-verdict.sh -- GATE-TRUTH-001 A (ORDER 143): one planted fixture per verdict state.
# The gate verdict must print exactly PASS, DEFECT or INFRA. Red on any wrong verdict or exit code.
# usage: sh scripts/guards/test-gate-verdict.sh [VERDICT_SCRIPT]
SCRIPT=${1:-$(dirname "$0")/gate-verdict.sh}
W=$(mktemp -d "${TMPDIR:-/tmp}/gate-verdict.XXXXXX") || exit 2
trap 'rm -rf "$W"' EXIT
n=0; red=0

# check NAME WANT_VERDICT WANT_EXIT RESULTS_TEXT LOG_TEXT CHANGED_TEXT
check() {
  n=$((n + 1))
  printf '%s\n' "$4" > "$W/results"
  printf '%s\n' "$5" > "$W/log"
  printf '%s\n' "$6" > "$W/changed"
  got=$(sh "$SCRIPT" "$W/results" "$W/log" "$W/changed" 2>/dev/null); rc=$?
  if [ "$got" = "$2" ] && [ "$rc" -eq "$3" ]; then
    printf 'PASS  %s (%s, exit %s)\n' "$1" "$got" "$rc"
  else
    red=$((red + 1))
    printf 'FAIL  %s: want %s exit %s, got "%s" exit %s\n' "$1" "$2" "$3" "$got" "$rc"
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

n=$((n + 1))
sh "$SCRIPT" >/dev/null 2>&1; rc=$?
if [ "$rc" -ne 3 ]; then red=$((red + 1)); printf 'FAIL  usage-missing-args: exit %s, want 3\n' "$rc"; else printf 'PASS  usage-missing-args (exit 3)\n'; fi

printf 'rows %s, red %s\n' "$n" "$red"
[ "$red" -eq 0 ] && exit 0
exit 1
