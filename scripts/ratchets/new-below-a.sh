#!/usr/bin/env bash
# No new function below grade A (PMAT-2526).
#
#   scripts/ratchets/new-below-a.sh BASE
#
# Grades the tree at BASE and the checked-out tree with the same pmat and names
# every function that is below A now and was not below A at BASE. The total has a
# limit of its own (scripts/cb200-ratchet.sh); a total alone would let a pull
# request repair one function and add another.
#
# Functions are compared in groups of one name in one file. A group that has as
# many as before, where each one below A stands in the place of one that was, holds
# nothing new. In any other group each changed one below A counts as new, for
# nothing says which of its namesakes it was. One that only moved to another file is not new:
# a function of the same name, signature, complexity and length left there.
# So a function below A that takes the place of its only namesake passes.
#
# NOT SEEN: files that pmat does not list, here and in CB-200: everything under
# tests/, and names such as x_test.rs and x_tests.rs, whatever they hold.
#
# pmat leaves its index in .pmat/, which git ignores.
#
# UNMEASURED IS FAIL: no pmat, no base, or an answer without functions or grades exits 1.
set -euo pipefail
export LC_ALL=C
# The 60 seconds that pmat gives itself are too few on a busy machine.
export PMAT_QUERY_TIMEOUT_SECS=600

fail() {
  echo "GRADES FAIL $1"
  exit 1
}

base="${1:-}"
[ -n "$base" ] || fail "no base commit given: UNMEASURED"
base="$(git rev-parse --verify -q "${base}^{commit}")" || fail "the base commit is not in this checkout: UNMEASURED"
command -v pmat >/dev/null || fail "pmat is not installed here: UNMEASURED"
command -v jq >/dev/null || fail "jq is not installed here: UNMEASURED"

work="$(mktemp -d)"
cleanup() {
  git worktree remove --force "${work:?}/base" 2>/dev/null || echo "note: ${work}/base was not removed"
  rm -rf -- "${work:?}"
}
trap cleanup EXIT

# lost OUT WHY: the end of what pmat said, then the verdict. It says a lot when all is well.
lost() {
  tail -c 2000 "$1.err"
  fail "$2: UNMEASURED"
}

# grade TREE OUT: what pmat says about each function of TREE, in OUT.json.
grade() {
  local all
  (cd "$1" && pmat query resource --rebuild-index --limit 1 >/dev/null 2>"$2.err") || lost "$2" "pmat did not index $1"
  (cd "$1" && pmat query --regex . --limit 1000000 --format json) >"$2.json" 2>"$2.err" || lost "$2" "pmat did not list the functions of $1"
  all="$(jq -r 'length' "$2.json")" || fail "the answer of pmat for $1 is not JSON: UNMEASURED"
  [ "${all:-0}" -gt 0 ] || fail "pmat found no function in $1: UNMEASURED"
  jq '[sort_by(.start_line)[] | {file: .file_path, name: .function_name, shape: [.signature, .complexity, .loc],
              grade: (.tdg_grade // error("no grade"))}
       | .low = (.grade != "A" and .grade != "A+")]' "$2.json" >"$2" \
    || fail "the answer of pmat for $1 has no grades: UNMEASURED"
}

# The first line is "WAS NOW"; each other line names one new function.
# shellcheck disable=SC2016
COMPARE='
  # Equal ones get a number, so that `-` takes away one and not all of them.
  def numbered: group_by(.) | map(to_entries[] | .value + {nth: .key});
  def groups: group_by([.file, .name]) | map({key: ([.[0].file, .[0].name] | tojson), value: .}) | from_entries;
  def in_place($o; $c): ($o | length) == ($c | length) and all(range($c | length); ($c[.].low | not) or $o[.].low);
  def lows: map(select(.low));
  ($was[0] | groups) as $old | ($now[0] | groups) as $cur
  | [(($old + $cur) | keys[]) as $k | ($old[$k] // []) as $o | ($cur[$k] // []) as $c
     | {came: (($c | numbered) - ($o | numbered)), went: (($o | numbered) - ($c | numbered)), in_place: in_place($o; $c)}] as $changes
  # One changed in place has not left: a copy of it elsewhere is new.
  | [$changes[] | select(.in_place | not) | .went | lows[]] as $left
  | [$changes[] | select(.in_place | not) | .came | lows[]]
  | reduce .[] as $f ({left: $left, new: []};
      ([.left | to_entries[] | select(.value.name == $f.name and .value.shape == $f.shape and .value.file != $f.file) | .key][0]) as $moved
      | if $moved == null then .new += [$f] else del(.left[$moved]) end)
  | "\($was[0] | lows | length) \($now[0] | lows | length)", (.new[] | "\(.file)\t\(.name)")
'

git worktree add -q --detach "$work/base" "$base" || fail "the base commit can not be checked out: UNMEASURED"
grade "$work/base" "$work/was"
grade "$PWD" "$work/now"
jq -rn --slurpfile was "$work/was" --slurpfile now "$work/now" "$COMPARE" >"$work/said" || fail "the two answers can not be compared: UNMEASURED"

read -r was now <"$work/said"
new=$(($(wc -l <"$work/said") - 1))
sed -n '2,$s/^/below grade A and not so at the base: /p' "$work/said"
[ "$new" -eq 0 ] || fail "${new} new function(s) below grade A (${was} at the base, ${now} now). Split them: grade A allows a complexity of 7"
# Whatever the comparison took for an old one: more than before is never right.
[ "$now" -le "$was" ] || fail "${now} functions below grade A, ${was} at the base; which one is new can not be told: one old one was taken for two"
echo "GRADES PASS no new function below grade A (${was} at the base, ${now} now)"

# mutation: write `def lows: map(select(.low | not));`, and a new function below A passes.
