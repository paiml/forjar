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
# A function is known by file and name, and by its place among those of one name
# in one file. One that was below A already and only
# moved to another file is not new: a function of the same name, signature,
# complexity and length left the list under its old file.
#
# NOT SEEN: files that pmat does not list, here and in CB-200: everything under
# tests/, and names such as x_test.rs and x_tests.rs, whatever they hold.
#
# pmat leaves its index in .pmat/, which git ignores.
#
# UNMEASURED IS FAIL: no pmat, no base, or an answer without functions or grades exits 1.
set -euo pipefail
export LC_ALL=C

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

# below TREE OUT: one "file<TAB>name" line for each function of TREE below A.
# OUT.raw has its signature, complexity and length as well.
below() {
  local all
  (cd "$1" && pmat query resource --rebuild-index --limit 1 >/dev/null 2>"$2.err") || lost "$2" "pmat did not index $1"
  (cd "$1" && pmat query --regex . --limit 1000000 --format json) >"$2.json" 2>"$2.err" || lost "$2" "pmat did not list the functions of $1"
  all="$(jq -r 'length' "$2.json")" || fail "the answer of pmat for $1 is not JSON: UNMEASURED"
  [ "$all" -gt 0 ] || fail "pmat found no function in $1: UNMEASURED"
  jq -r 'group_by([.file_path, .function_name])[] | sort_by(.start_line) | to_entries[]
    | (if .key > 0 then " (\(.key + 1))" else "" end) as $nth | .value
    | (.tdg_grade // error("no grade")) as $g | select($g != "A" and $g != "A+")
    | [.file_path, .function_name + $nth, .function_name, .signature, .complexity, .loc] | @tsv' "$2.json" >"$2.raw" \
    || fail "the answer of pmat for $1 has no grades: UNMEASURED"
  cut -f1,2 "$2.raw" | sort >"$2"
}

# shapes LIST RAW: name, signature, complexity and length of the functions in LIST.
shapes() {
  awk -F'\t' 'NR == FNR { want[$1 FS $2]; next } ($1 FS $2) in want { print $3 FS $4 FS $5 FS $6 }' "$1" "$2"
}

git worktree add -q --detach "$work/base" "$base" || fail "the base commit can not be checked out: UNMEASURED"
below "$work/base" "$work/was"
below "$PWD" "$work/now"

comm -13 "$work/was" "$work/now" >"$work/came"
comm -23 "$work/was" "$work/now" >"$work/went"
shapes "$work/went" "$work/was.raw" >"$work/left"

new=0
while read -r pair; do
  printf '%s\n' "$pair" >"$work/one"
  shapes "$work/one" "$work/now.raw" >"$work/shape"
  line="$(grep -nxF -m 1 -f "$work/shape" "$work/left" | cut -d: -f1)" || line=""
  if [ -n "$line" ]; then
    sed -i "${line}d" "$work/left"
    continue
  fi
  echo "below grade A and not so at the base: ${pair}"
  new=$((new + 1))
done <"$work/came"

was="$(wc -l <"$work/was")"
now="$(wc -l <"$work/now")"
[ "$new" -eq 0 ] || fail "${new} new function(s) below grade A (${was} at the base, ${now} now). Split them: grade A allows a complexity of 7"
echo "GRADES PASS no new function below grade A (${was} at the base, ${now} now)"

# mutation: write `comm -23` for the first `comm -13`, and a new function below A passes.
