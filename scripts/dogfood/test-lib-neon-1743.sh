#!/usr/bin/env bash
# Falsifier for the four defects Neon named on forjar#1743 (head 65ed2414):
#   A. lib/store.sh installs an unconditional EXIT trap that clobbers the
#      caller's EXIT trap.
#   B. lib/store.sh indexes _DF_STORE_PARENT[$merge] with an empty merge ref,
#      which aborts with `bad array subscript` instead of a gate verdict.
#   C. lib/window.sh drops a PR whose number is "" with `|| continue`
#      instead of refusing it UNMEASURED.
#   D. lib/window.sh treats an empty source as a cache hit when the window
#      JSON is also empty, so stale index arrays are returned.
# Each case must pass on the fixed tree. Run: bash scripts/dogfood/test-lib-neon-1743.sh
set -u
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
lib="$here/lib"
pass=0 failn=0
ok()   { pass=$((pass + 1)); echo "PASS $1"; }
bad()  { failn=$((failn + 1)); echo "FAIL $1: $2"; }

# A: a caller's EXIT trap must still run after the library arms its cleanup.
out="$(bash -c '
  source "'"$lib"'/store.sh"
  declare -F _dogfood_store_arm_cleanup >/dev/null || { echo NO_ARM_HELPER; exit 4; }
  trap "echo CALLER_TRAP_RAN" EXIT
  _DF_STORE_JUDGE_ROOT="$(mktemp -d)"
  _dogfood_store_arm_cleanup
' 2>&1)"
if printf '%s' "$out" | grep -q CALLER_TRAP_RAN; then
  ok "A store.sh keeps the caller EXIT trap"
else
  bad "A store.sh keeps the caller EXIT trap" "caller trap did not run: ${out:0:200}"
fi

# B: an empty merge ref is a verdict (DOGFOOD_STORE_WHY), not a shell abort.
out="$(bash -c '
  source "'"$lib"'/store.sh"
  DOGFOOD_STORE_WHY=""
  QUORUM_STORE=/nonexistent
  dogfood_store_check 1 0123456789abcdef0123456789abcdef01234567 "" ; echo "rc=$? WHY=$DOGFOOD_STORE_WHY"
' 2>&1)"
if printf '%s' "$out" | grep -q "bad array subscript"; then
  bad "B empty merge gives a verdict" "shell aborted: ${out:0:200}"
elif printf '%s' "$out" | grep -q "WHY=."; then
  ok "B empty merge gives a verdict"
else
  bad "B empty merge gives a verdict" "no DOGFOOD_STORE_WHY set: ${out:0:200}"
fi

# C: a PR whose number is "" must be refused UNMEASURED, not skipped.
out="$(bash -c '
  fail() { echo "UNMEASURED: $*"; exit 3; }
  source "'"$lib"'/window.sh"
  dogfood_pr_fetch() { DOGFOOD_PR_RAW="[{\"number\":\"\",\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"abc\"}}]"; }
  dogfood_prs_between 2026-12-01 2026-12-06; echo "rc=$?"
' 2>&1)"
if printf '%s' "$out" | grep -q UNMEASURED; then
  ok "C empty PR number is UNMEASURED"
else
  bad "C empty PR number is UNMEASURED" "silently skipped: ${out:0:200}"
fi

# D: an empty window JSON must not reuse stale index arrays.
out="$(bash -c '
  fail() { echo "UNMEASURED: $*"; exit 3; }
  source "'"$lib"'/window.sh"
  DOGFOOD_PR_JSON=""
  DOGFOOD_PR_COUNT=0
  _DOGFOOD_PR_IDX_SRC=""
  _DF_NUM=(STALE)
  _dogfood_pr_index
  echo "n=${#_DF_NUM[@]} first=${_DF_NUM[0]:-}"
' 2>&1)"
if printf '%s' "$out" | grep -q "first=STALE"; then
  bad "D empty source is not a cache hit" "stale index returned: ${out:0:200}"
else
  ok "D empty source is not a cache hit"
fi

echo "pass=$pass fail=$failn"
[ "$failn" -eq 0 ]
