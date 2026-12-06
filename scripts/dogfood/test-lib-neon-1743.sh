#!/usr/bin/env bash
# Falsifier for the Neon + Haiku defects on forjar#1743:
#   A. lib/store.sh must chain onto the caller's EXIT trap (plain, single-quoted,
#      and multiline) under `set -euo pipefail` for both exit 0 and non-zero
#      exits (`false`, `exit 7`, `exit 9`), preserve the exit code, AND remove
#      $_DF_STORE_JUDGE_ROOT on exit.
#   B. lib/store.sh must return a gate verdict ("no merge commit") on a real
#      HEAD commit with an empty merge ref rather than aborting with
#      `bad array subscript` or returning early on a fake SHA.
#   C. lib/window.sh must refuse a PR with empty number ("GitHub returned a PR
#      with no number") and a PR field with a NUL byte ("cannot unpack PR window
#      fields") with their specific refusal messages.
#   D. lib/window.sh must not treat an empty source as a cache hit (rc=0, n=0,
#      and no stale element).
#   E. lib/window.sh must accept a legitimate empty release window (raw='[]'
#      with 0 commits since lower) with rc=0 and DOGFOOD_PR_COUNT=0.
# Run: bash scripts/dogfood/test-lib-neon-1743.sh
# mutation: restore `return "$rc"` in `_dogfood_store_cleanup` in scripts/dogfood/lib/store.sh; cases A4-A6 then drop the caller EXIT trap under `set -euo pipefail`, turning this falsifier RED.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
lib="$here/lib"
pass=0
failn=0
ok()  { pass=$((pass + 1)); echo "PASS $1"; }
bad() { failn=$((failn + 1)); echo "FAIL $1: $2"; }

# A1: plain caller EXIT trap under set -euo pipefail (exit 0) runs AND deletes
# $_DF_STORE_JUDGE_ROOT.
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
if [ "$rc" -eq 0 ] && grep -q "CALLER_TRAP_RAN" <<<"$out" && [ ! -d "$jroot" ]; then
  ok "A1 store.sh keeps caller EXIT trap (set -euo pipefail, rc=0) and removes judge root"
else
  bad "A1 store.sh keeps caller EXIT trap (set -euo pipefail, rc=0) and removes judge root" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A2: single-quoted caller EXIT trap under set -euo pipefail (exit 0) runs
# cleanly AND removes $_DF_STORE_JUDGE_ROOT.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  trap "echo '\''SINGLE_QUOTE_TRAP_RAN'\''" EXIT
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && grep -q "SINGLE_QUOTE_TRAP_RAN" <<<"$out" && [ ! -d "$jroot" ]; then
  ok "A2 store.sh preserves single-quoted caller EXIT trap (set -euo pipefail, rc=0)"
else
  bad "A2 store.sh preserves single-quoted caller EXIT trap (set -euo pipefail, rc=0)" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A3: multiline caller EXIT trap (with single quotes) under set -euo pipefail
# (exit 0) runs all lines cleanly AND removes $_DF_STORE_JUDGE_ROOT.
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
  && grep -q "MULTILINE_LINE_1" <<<"$out" \
  && grep -q "MULTILINE_LINE_2" <<<"$out" \
  && [ ! -d "$jroot" ]; then
  ok "A3 store.sh preserves multiline caller EXIT trap (set -euo pipefail, rc=0)"
else
  bad "A3 store.sh preserves multiline caller EXIT trap (set -euo pipefail, rc=0)" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A4: plain caller EXIT trap under set -euo pipefail + `false` (rc=1) STILL
# runs BOTH cleanup and caller trap, and preserves rc=1.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  trap "echo CALLER_TRAP_ON_FALSE" EXIT
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
  false
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 1 ] && grep -q "CALLER_TRAP_ON_FALSE" <<<"$out" && [ ! -d "$jroot" ]; then
  ok "A4 store.sh chains caller EXIT trap on false under set -euo pipefail (rc=1)"
else
  bad "A4 store.sh chains caller EXIT trap on false under set -euo pipefail (rc=1)" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A5: single-quoted caller EXIT trap under set -euo pipefail + `exit 7` STILL
# runs BOTH cleanup and caller trap, and preserves rc=7.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  trap "echo '\''SINGLE_QUOTE_ON_EXIT7'\''" EXIT
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
  exit 7
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 7 ] && grep -q "SINGLE_QUOTE_ON_EXIT7" <<<"$out" && [ ! -d "$jroot" ]; then
  ok "A5 store.sh chains single-quoted caller EXIT trap on exit 7 under set -euo pipefail (rc=7)"
else
  bad "A5 store.sh chains single-quoted caller EXIT trap on exit 7 under set -euo pipefail (rc=7)" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A6: multiline caller EXIT trap (with single quotes) under set -euo pipefail +
# `exit 9` STILL runs cleanup and all lines of caller trap, and preserves rc=9.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  trap $'\''echo MULTILINE_NZ_1\necho '\''\'\'''\''MULTILINE_NZ_2'\''\'\'''\'''\'' EXIT
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
  exit 9
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 9 ] \
  && grep -q "MULTILINE_NZ_1" <<<"$out" \
  && grep -q "MULTILINE_NZ_2" <<<"$out" \
  && [ ! -d "$jroot" ]; then
  ok "A6 store.sh chains multiline caller EXIT trap on exit 9 under set -euo pipefail (rc=9)"
else
  bad "A6 store.sh chains multiline caller EXIT trap on exit 9 under set -euo pipefail (rc=9)" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# A7: no prior EXIT trap under set -euo pipefail + `exit 7` removes judge root
# and preserves rc=7.
jroot="$(mktemp -d)"
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  _DF_STORE_JUDGE_ROOT="$2"
  _dogfood_store_arm_cleanup
  exit 7
' _ "$lib" "$jroot" 2>&1)" || rc=$?
if [ "$rc" -eq 7 ] && [ ! -d "$jroot" ]; then
  ok "A7 store.sh without prior EXIT trap removes judge root and preserves rc=7"
else
  bad "A7 store.sh without prior EXIT trap removes judge root and preserves rc=7" "rc=$rc jroot_exists=$([ -d "$jroot" ] && echo yes || echo no) out=${out:0:200}"
  rm -rf "${jroot:?}"
fi

# B: an empty merge ref with a REAL commit (HEAD in a temp git repo with no
# merge commit) must reach the empty-merge guard at store.sh and emit a gate
# verdict naming "no merge commit", never aborting with `bad array subscript`
# or returning early at `git cat-file -e`.
tmprepo="$(mktemp -d)"
git -C "$tmprepo" init -q -b main
git -C "$tmprepo" config core.hooksPath /dev/null
git -C "$tmprepo" config commit.gpgsign false
git -C "$tmprepo" config user.email "tester@example.com"
git -C "$tmprepo" config user.name "tester"
git -C "$tmprepo" commit --allow-empty -qm "initial commit"
head_sha="$(git -C "$tmprepo" rev-parse HEAD)"
rc=0
out="$(GIT_DIR="$tmprepo/.git" GIT_WORK_TREE="$tmprepo" bash -c '
  set -euo pipefail
  source "$1/store.sh"
  DOGFOOD_STORE_WHY=""
  QUORUM_STORE=/nonexistent
  dogfood_store_check 1 "$2" ""
  echo "rc=$? TOKEN=$DOGFOOD_STORE_TOKEN WHY=$DOGFOOD_STORE_WHY"
' _ "$lib" "$head_sha" 2>&1)" || rc=$?
rm -rf "${tmprepo:?}"
if grep -q "bad array subscript" <<<"$out"; then
  bad "B empty merge gives no-merge-commit verdict" "shell aborted: ${out:0:200}"
elif [ "$rc" -eq 0 ] \
  && grep -q "TOKEN=missing" <<<"$out" \
  && grep -q "no merge commit" <<<"$out"; then
  ok "B empty merge with real HEAD emits no-merge-commit verdict"
else
  bad "B empty merge gives no-merge-commit verdict" "rc=$rc out=${out:0:200}"
fi

# C1: a PR whose number is "" must be refused with the specific no-number
# refusal message (fail() does not prepend UNMEASURED, so an unrelated git error
# cannot produce a vacuous pass).
rc=0
out="$(bash -c '
  set -euo pipefail
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  dogfood_pr_fetch() { DOGFOOD_PR_RAW="[{\"number\":\"\",\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"abc\"}}]"; }
  dogfood_prs_between HEAD HEAD
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 3 ] && grep -q "GitHub returned a PR with no number" <<<"$out"; then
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
  set -euo pipefail
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  DOGFOOD_PR_JSON="[{\"number\":1,\"headRefName\":\"x\",\"title\":\"t\",\"body\":\"x\\u0000AAAA\\u0000BBBB\",\"mergeCommit\":{\"oid\":\"HEADOID\"},\"headRefOid\":\"HEADOID\"}]"
  DOGFOOD_PR_COUNT=1
  _dogfood_pr_index
  echo "moid=${_DF_MOID[0]:-}"
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 3 ] && grep -q "cannot unpack PR window fields" <<<"$out" && ! grep -q "AAAA" <<<"$out"; then
  ok "C2 NUL byte in PR field emits specific unpack refusal"
else
  bad "C2 NUL byte in PR field emits specific unpack refusal" "rc=$rc out=${out:0:200}"
fi

# D: an empty window JSON must exit 0, clear stale index arrays (n=0), and
# never return first=STALE.
rc=0
out="$(bash -c '
  set -euo pipefail
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  DOGFOOD_PR_JSON=""
  DOGFOOD_PR_COUNT=0
  _DOGFOOD_PR_IDX_SRC=""
  _DF_NUM=(STALE)
  _dogfood_pr_index
  echo "n=${#_DF_NUM[@]} first=${_DF_NUM[0]:-}"
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && grep -q "^n=0 " <<<"$out" && ! grep -q "first=STALE" <<<"$out"; then
  ok "D empty source clears stale index (rc=0, n=0)"
else
  bad "D empty source clears stale index (rc=0, n=0)" "rc=$rc out=${out:0:200}"
fi

# E: a legitimate empty release window (raw='[]' with 0 commits between HEAD
# and HEAD) must succeed with rc=0 and DOGFOOD_PR_COUNT=0, NOT fail UNMEASURED.
rc=0
out="$(bash -c '
  set -euo pipefail
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  dogfood_pr_fetch() { DOGFOOD_PR_RAW="[]"; }
  dogfood_prs_between HEAD HEAD
  echo "count=${DOGFOOD_PR_COUNT} json=${DOGFOOD_PR_JSON}"
' _ "$lib" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && grep -q "^count=0 json=\[\]$" <<<"$out" && ! grep -q "UNMEASURED" <<<"$out"; then
  ok "E legitimate empty release window succeeds (rc=0, count=0)"
else
  bad "E legitimate empty release window succeeds (rc=0, count=0)" "rc=$rc out=${out:0:200}"
fi

echo "pass=$pass fail=$failn"
[ "$failn" -eq 0 ]
