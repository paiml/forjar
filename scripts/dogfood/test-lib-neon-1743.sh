#!/usr/bin/env bash
# Falsifier for the Neon + Haiku defects on forjar#1743:
#   A. lib/store.sh must chain onto the caller's EXIT trap (plain, single-quoted,
#      and multiline), preserve original $? before running the caller's trap,
#      use portable mktemp -d (no GNU-only -p), AND remove $_DF_STORE_JUDGE_ROOT
#      on exit.
#   B. lib/store.sh must return a gate verdict on an empty merge ref rather than
#      aborting with `bad array subscript`.
#   C. lib/window.sh must refuse a PR with empty/null/absent number ("GitHub
#      returned a PR with no number"), reject control/framing chars (\0, \n,
#      \r, \x1f) in number / mergeCommit.oid as UNMEASURED, and refuse a PR
#      field with a NUL byte ("cannot unpack PR window fields").
#   D. lib/window.sh must not treat an empty source as a cache hit (rc=0, n=0,
#      and no stale element).
#   E. lib/window.sh must accept a legitimate empty release window (raw='[]'
#      with 0 commits since lower) with rc=0 and DOGFOOD_PR_COUNT=0.
# Run: bash scripts/dogfood/test-lib-neon-1743.sh
# mutation: in lib/store.sh _dogfood_store_cleanup, replace the `rm -rf -- "${_DF_STORE_JUDGE_ROOT:?}"` line with `:`; A1 then finds the judge root still present and this falsifier exits 1.
set -u
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
lib="$here/lib"
cd "$(git -C "$here" rev-parse --show-toplevel)" || exit 1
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

# A4: caller installs `trap 'rc=$?; echo "saw=$rc"; exit "$rc"' EXIT`, calls
# dogfood_store_check, and exits 1: caller's trap MUST observe saw=1, exit 1,
# AND $_DF_STORE_JUDGE_ROOT must be removed.
rc=0
out="$(bash -c '
  set -euo pipefail
  source "$1/store.sh"
  REPO="paiml/forjar"
  QUORUM_STORE=/nonexistent
  trap '\''rc=$?; echo "saw=$rc"; exit "$rc"'\'' EXIT
  h="$(git rev-parse HEAD)"
  dogfood_store_check 1 "$h" "$h"
  echo "JROOT=${_DF_STORE_JUDGE_ROOT}"
  exit 1
' _ "$lib" 2>&1)" || rc=$?
a4_jroot="$(printf '%s\n' "$out" | sed -n 's/^JROOT=//p')"
if [ "$rc" -eq 1 ] && [ -n "$a4_jroot" ] && [ ! -d "$a4_jroot" ] && printf '%s\n' "$out" | grep -q "^saw=1$"; then
  ok "A4 store.sh preserves \$?=1 across dogfood_store_check and cleans judge root"
else
  bad "A4 store.sh preserves \$?=1 across dogfood_store_check and cleans judge root" "rc=$rc jroot=${a4_jroot:-none} exists=$([ -n "$a4_jroot" ] && [ -d "$a4_jroot" ] && echo yes || echo no) out=${out:0:240}"
  [ -n "$a4_jroot" ] && rm -rf "${a4_jroot:?}"
fi

# A5: caller's EXIT trap also observes non-1 exit codes (42) and errexit (false)
# after dogfood_store_check arms cleanup.
for a5_case in "42:exit42" "1:false"; do
  a5_exp="${a5_case%%:*}"
  a5_cmd="${a5_case#*:}"
  rc=0
  out="$(bash -c '
    set -euo pipefail
    source "$1/store.sh"
    REPO="paiml/forjar"
    QUORUM_STORE=/nonexistent
    trap '\''rc=$?; echo "saw=$rc"; exit "$rc"'\'' EXIT
    h="$(git rev-parse HEAD)"
    dogfood_store_check 1 "$h" "$h"
    echo "JROOT=${_DF_STORE_JUDGE_ROOT}"
    case "$2" in
      exit42) exit 42 ;;
      false) false ;;
    esac
  ' _ "$lib" "$a5_cmd" 2>&1)" || rc=$?
  a5_jroot="$(printf '%s\n' "$out" | sed -n 's/^JROOT=//p')"
  if [ "$rc" -eq "$a5_exp" ] && [ -n "$a5_jroot" ] && [ ! -d "$a5_jroot" ] && printf '%s\n' "$out" | grep -q "^saw=${a5_exp}$"; then
    ok "A5 store.sh preserves \$?=${a5_exp} (${a5_cmd}) across chained EXIT trap"
  else
    bad "A5 store.sh preserves \$?=${a5_exp} (${a5_cmd}) across chained EXIT trap" "rc=$rc jroot=${a5_jroot:-none} out=${out:0:240}"
    [ -n "$a5_jroot" ] && rm -rf "${a5_jroot:?}"
  fi
done

# A6: portable mktemp -d (no GNU-only -p flag). A BSD-strict mktemp shim in PATH
# rejects -p so any regression back to `mktemp -d -p` fails immediately.
shim_dir="$(mktemp -d)"
real_mktemp="$(command -v mktemp)"
cat >"$shim_dir/mktemp" <<EOF
#!/usr/bin/env bash
for arg in "\$@"; do
  if [ "\$arg" = "-p" ]; then
    echo "mktemp: illegal option -- p" >&2
    exit 64
  fi
done
exec "$real_mktemp" "\$@"
EOF
chmod +x "$shim_dir/mktemp"
rc=0
out="$(PATH="$shim_dir:$PATH" bash -c '
  set -euo pipefail
  source "$1/store.sh"
  REPO="paiml/forjar"
  QUORUM_STORE=/nonexistent
  h="$(git rev-parse HEAD)"
  dogfood_store_check 1 "$h" "$h"
  echo "JROOT=${_DF_STORE_JUDGE_ROOT} WHY=${DOGFOOD_STORE_WHY}"
' _ "$lib" 2>&1)" || rc=$?
rm -rf "${shim_dir:?}"
a6_jroot="$(printf '%s\n' "$out" | sed -n 's/^JROOT=\([^ ]*\) .*/\1/p')"
if [ "$rc" -eq 0 ] && [ -n "$a6_jroot" ] && [ ! -d "$a6_jroot" ] && ! printf '%s\n' "$out" | grep -q "illegal option"; then
  ok "A6 store.sh creates judge dir with portable mktemp -d (no -p)"
else
  bad "A6 store.sh creates judge dir with portable mktemp -d (no -p)" "rc=$rc jroot=${a6_jroot:-none} out=${out:0:240}"
  [ -n "$a6_jroot" ] && rm -rf "${a6_jroot:?}"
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
  dogfood_store_check 1 "$(git rev-parse HEAD)" ""
  echo "rc=$? WHY=$DOGFOOD_STORE_WHY"
' _ "$lib" 2>&1)" || rc=$?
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

# C3: dogfood_prs_between must fail closed as UNMEASURED (never silently drop
# rows) when number or mergeCommit.oid carries framing/control chars (\x1f, \n,
# \r, \0), including trailing \x1f on a real commit OID and embedded \n+\x1f.
head_oid="$(git rev-parse HEAD)"
for c3_case in \
  "trailing-us-oid:[{\"number\":1,\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\\u001f\"}}]" \
  "trailing-us-oid-with-valid:[{\"number\":1,\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\"}},{\"number\":2,\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\\u001f\"}}]" \
  "nl-us-oid:[{\"number\":1,\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\\n2\\u001f${head_oid}\"}}]" \
  "nl-us-number:[{\"number\":\"1\\n2\\u001f${head_oid}\",\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\"}}]" \
  "cr-oid:[{\"number\":1,\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\\r\"}}]" \
  "nul-oid:[{\"number\":1,\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\\u0000\"}}]" \
  "nul-number:[{\"number\":\"1\\u00002\",\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"${head_oid}\"}}]"; do
  c3_name="${c3_case%%:*}"
  c3_json="${c3_case#*:}"
  rc=0
  out="$(bash -c '
    set -euo pipefail
    fail() { echo "FAIL_CALLED: $*"; exit 3; }
    source "$1/window.sh"
    _c3_json="$2"
    dogfood_pr_fetch() { DOGFOOD_PR_RAW="$_c3_json"; }
    dogfood_prs_between HEAD~1 HEAD
    echo "UNEXPECTED_PASS count=${DOGFOOD_PR_COUNT}"
  ' _ "$lib" "$c3_json" 2>&1)" || rc=$?
  if [ "$rc" -eq 3 ] && printf '%s\n' "$out" | grep -q "UNMEASURED" && ! printf '%s\n' "$out" | grep -q "UNEXPECTED_PASS"; then
    ok "C3 $c3_name fails closed as UNMEASURED"
  else
    bad "C3 $c3_name fails closed as UNMEASURED" "rc=$rc out=${out:0:240}"
  fi
done

# C3-pos: positive control — a clean PR in HEAD~1..HEAD passes with count=1.
rc=0
out="$(bash -c '
  set -euo pipefail
  fail() { echo "FAIL_CALLED: $*"; exit 3; }
  source "$1/window.sh"
  _c3_oid="$2"
  dogfood_pr_fetch() { DOGFOOD_PR_RAW="[{\"number\":1,\"mergedAt\":\"2026-12-05T00:00:00Z\",\"mergeCommit\":{\"oid\":\"$_c3_oid\"}}]"; }
  dogfood_prs_between HEAD~1 HEAD
  echo "count=${DOGFOOD_PR_COUNT}"
' _ "$lib" "$head_oid" 2>&1)" || rc=$?
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -q "^count=1$"; then
  ok "C3-pos clean PR in HEAD~1..HEAD succeeds (rc=0, count=1)"
else
  bad "C3-pos clean PR in HEAD~1..HEAD succeeds (rc=0, count=1)" "rc=$rc out=${out:0:240}"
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
