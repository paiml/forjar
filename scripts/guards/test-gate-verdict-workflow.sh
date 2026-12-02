#!/bin/sh
# test-gate-verdict-workflow.sh -- GATE-TRUTH-001 A defects (forjar#1548, ORDER 141).
# Two defects in .github/workflows/gate-verdict.yml, each a red row here:
#   D1  the verdict is a workflow_run check on main, not a commit status on the PR head SHA;
#   D2  the WAIT branch exits 0 with no status: a third state that blocks nothing.
# usage: sh scripts/guards/test-gate-verdict-workflow.sh [WORKFLOW]
WF=${1:-$(dirname "$0")/../../.github/workflows/gate-verdict.yml}
n=0; red=0

# check NAME PATTERN : PASS when the workflow contains a line matching the extended regex PATTERN
check() {
  n=$((n + 1))
  if grep -Eq "$2" "$WF"; then
    printf 'PASS  %s\n' "$1"
  else
    red=$((red + 1))
    printf 'FAIL  %s: no line matches /%s/ in %s\n' "$1" "$2" "$WF"
  fi
}

# absent NAME PATTERN : PASS when NO line matches PATTERN
absent() {
  n=$((n + 1))
  if grep -Eq "$2" "$WF"; then
    red=$((red + 1))
    printf 'FAIL  %s: a line matches /%s/ in %s\n' "$1" "$2" "$WF"
  else
    printf 'PASS  %s\n' "$1"
  fi
}

[ -f "$WF" ] || { echo "FAIL  workflow missing: $WF"; exit 2; }

# D1: the verdict is posted as a commit status on the PR head SHA, with statuses: write
check d1-statuses-write-permission 'statuses:[[:space:]]*write'
check d1-posts-status-on-head-sha 'repos/\$REPO/statuses/\$SHA'
check d1-status-context-named 'context=gate-verdict'

# D2: WAIT posts state=pending and does not silently exit 0
check d2-wait-posts-pending 'state=pending'
# the line after the WAIT marker must not be a bare `exit 0` (the third state)
n=$((n + 1))
if awk '/> "\$RUNNER_TEMP\/state"/ && /WAIT/ { w = NR } w && NR == w + 1 && /exit 0/ { bad = 1 } END { exit !bad }' "$WF"; then
  red=$((red + 1))
  echo "FAIL  d2-wait-no-silent-exit-zero: WAIT branch exits 0 without a status in $WF"
else
  echo "PASS  d2-wait-no-silent-exit-zero"
fi

printf '%s: %d rows, %d red\n' "$(basename "$0")" "$n" "$red"
[ "$red" -eq 0 ]
