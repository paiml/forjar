#!/usr/bin/env bash
# Falsifier for the Neon + Haiku defects on forjar#1743:
#   A. lib/store.sh must chain onto the caller's EXIT trap (plain, single-quoted,
#      and multiline) AND actually remove $_DF_STORE_JUDGE_ROOT on exit.
#   B. lib/store.sh must return a gate verdict on an empty merge ref rather than
#      aborting with `bad array subscript`.
#   C. lib/window.sh must refuse a PR with empty number ("GitHub returned a PR
#      with no number") and a PR field with a NUL byte ("cannot unpack PR window
#      fields") with their specific refusal messages.
#   D. lib/window.sh must not treat an empty source as a cache hit (rc=0, n=0,
#      and no stale element).
#   E. lib/window.sh must accept a legitimate empty release window (raw='[]'
#      with 0 commits since lower) with rc=0 and DOGFOOD_PR_COUNT=0.
# Run: bash scripts/dogfood/test-lib-neon-1743.sh
set -u
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
lib="$here/lib"
pass=0 failn=0
ok()   { pass=$((pass + 1)); echo "PASS $1"; }
bad()  { failn=$((failn + 1)); echo "FAIL $1: $2"; }

# A1: caller's EXIT trap still runs AND $_DF_STORE_JUDGE_ROOT is deleted.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  declare -F _dogfood_store_arm_cleanup >/dev/null || { echo NO_ARM_HELPER; exit 4; }
  trap "echo CALLER_TRAP_RAN" EXIT
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -q "CALLER_TRAP_RAN" && [ ! -d "$jroot" ]; then
  ok "A1 store.sh keeps caller EXIT trap and removes judge root"
else
  bad "A1 store.sh keeps caller EXIT trap and removes judge root" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A2: caller's EXIT trap containing single quotes runs cleanly (no syntax error)
# AND removes $_DF_STORE_JUDGE_ROOT.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  trap "echo '\''SINGLE_QUOTE_TRAP_RAN'\''" EXIT
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -q "SINGLE_QUOTE_TRAP_RAN" && [ ! -d "$jroot" ]; then
  ok "A2 store.sh preserves single-quoted caller EXIT trap and removes judge root"
else
  bad "A2 store.sh preserves single-quoted caller EXIT trap and removes judge root" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A3: multiline caller EXIT trap (with single quotes) runs all lines cleanly
# AND removes $_DF_STORE_JUDGE_ROOT.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  trap $'\''echo MULTILINE_LINE_1\necho '\''\'\'''\''MULTILINE_LINE_2'\''\'\'''\'''\'' EXIT
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] \
  && printf '%s\n' "$out" | grep -q "MULTILINE_LINE_1" \
  && printf '%s\n' "$out" | grep -q "MULTILINE_LINE_2" \
  && [ ! -d "$jroot" ]; then
  ok "A3 store.sh preserves multiline caller EXIT trap and removes judge root"
else
  bad "A3 store.sh preserves multiline caller EXIT trap and removes judge root" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# B: an empty merge ref is a verdict (DOGFOOD_STORE_WHY), not a shell abort.
rc=0
# The head is a REAL commit so the check gets past the head checks and reaches
# the empty-merge guard; only then is the "no merge commit" verdict meaningful.
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  DOGFOOD_STORE_WHY=""
  QUORUM_STORE=/nonexistent
  cd "$2"
  dogfood_store_check 1 "$(git rev-parse HEAD)" ""
  echo "rc=$? WHY=$DOGFOOD_STORE_WHY"
' _ "$lib" "$here/../.." 2>&1)" || rc=$?
if printf '%s\n' "$out" | grep -q "bad array subscript"; then
  bad "B empty merge gives a verdict" "shell aborted: ${out:0:200}"
elif [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -q "WHY=.*no merge commit"; then
  ok "B empty merge gives a verdict"
else
  bad "B empty merge gives a verdict" "rc=$rc no DOGFOOD_STORE_WHY set: ${out:0:200}"
fi

# C1: a PR whose number is "" must be refused with the specific no-number
# refusal message (fail() does not prepend UNMEASURED, so an unrelated git error
# cannot produce a vacuous pass).
rc=0
out="$(bash -c '
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  dogfood_pr_fetch() { DOGFOOD_PR_RAW="[{\"number\":\"\",\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"abc\"}}]"; }
  dogfood_prs_between HEAD HEAD
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 3 ] && printf '%s\n' "$out" | grep -q "GitHub returned a PR with no number"; then
  ok "C1 empty PR number emits specific no-number refusal"
else
  bad "C1 empty PR number emits specific no-number refusal" "rc=$rc out=${out:0:200}"
fi

# C1b: a PR whose number is JSON null or absent must ALSO be refused UNMEASURED
# (never turned into "-" by `.number // "-"`).
for c1_case in 'null:{"number":null,"mergedAt":"2026-12-05T00:00:00Z","mergeCommit":{"oid":"abc"}}' 'absent:{"mergedAt":"2026-12-05T00:00:00Z","mergeCommit":{"oid":"abc"}}'; do
  c1_name="${c1_case%%:*}"
  c1_item="${c1_case#*:}"
  rc=0
  out="$(bash -c '
    set -euo pipefail
    fail() { echo "FAIL_CALLED: $*"; exit 3; }
    source "$1/window.sh"
    _c1_item="$2"
    dogfood_pr_fetch() { DOGFOOD_PR_RAW="[$_c1_item]"; }
    dogfood_prs_between HEAD HEAD
  ' _ "$lib" "$c1_item" 2>&1)" || rc=$?
  if [ "$rc" -eq 3 ] && grep -q "GitHub returned a PR with no number" <<<"$out"; then
    ok "C1b $c1_name PR number emits specific no-number refusal"
  else
    bad "C1b $c1_name PR number emits specific no-number refusal" "rc=$rc out=${out:0:200}"
  fi
done

# C2: a PR field carrying a NUL byte must be refused with the specific unpack
# refusal message rather than shifting fields across columns.
rc=0
out="$(bash -c '
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  DOGFOOD_PR_JSON="[{\"number\":1,\"headRefName\":\"x\",\"title\":\"t\",\"body\":\"x\\u0000AAAA\\u0000BBBB\",\"mergeCommit\":{\"oid\":\"HEADOID\"},\"headRefOid\":\"HEADOID\"}]"
  DOGFOOD_PR_COUNT=1
  _dogfood_pr_index
  echo "moid=${_DF_MOID[0]:-}"
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 3 ] && printf '%s\n' "$out" | grep -q "cannot unpack PR window fields" && ! printf '%s\n' "$out" | grep -q "AAAA"; then
  ok "C2 NUL byte in PR field emits specific unpack refusal"
else
  bad "C2 NUL byte in PR field emits specific unpack refusal" "rc=$rc out=${out:0:200}"
fi

# D: an empty window JSON must exit 0, clear stale index arrays (n=0), and
# never return first=STALE.
rc=0
out="$(bash -c '
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  DOGFOOD_PR_JSON=""
  DOGFOOD_PR_COUNT=0
  _DOGFOOD_PR_IDX_SRC=""
  _DF_NUM=(STALE)
  _dogfood_pr_index
  echo "n=${#_DF_NUM[@]} first=${_DF_NUM[0]:-}"
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -q "^n=0 " && ! printf '%s\n' "$out" | grep -q "first=STALE"; then
  ok "D empty source clears stale index (rc=0, n=0)"
else
  bad "D empty source clears stale index (rc=0, n=0)" "rc=$rc out=${out:0:200}"
fi

# E: a legitimate empty release window (raw='[]' with 0 commits between HEAD
# and HEAD) must succeed with rc=0 and DOGFOOD_PR_COUNT=0, NOT fail UNMEASURED.
rc=0
out="$(bash -c '
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  dogfood_pr_fetch() { DOGFOOD_PR_RAW="[]"; }
  dogfood_prs_between HEAD HEAD
  echo "count=${DOGFOOD_PR_COUNT} json=${DOGFOOD_PR_JSON}"
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -q "^count=0 json=\[\]$" && ! printf '%s\n' "$out" | grep -q "UNMEASURED"; then
  ok "E legitimate empty release window succeeds (rc=0, count=0)"
else
  bad "E legitimate empty release window succeeds (rc=0, count=0)" "rc=$rc out=${out:0:200}"
fi

echo "pass=$pass fail=$failn"
[ "$failn" -eq 0 ]
