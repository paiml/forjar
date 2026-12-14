#!/usr/bin/env bash
# Checks the FJ-USF-001 arbiter fate summary (issue #1583) row by row: each total is read
# from its own row, row sums are recomputed, figure phrases match whole. Usage: check-arbiter-fate-1583.sh [file]
set -u
f="${1:-docs/specifications/FJ-USF-001-arbiter-fate.md}"
fail=0
bad() { echo "FAIL: $*"; fail=1; }
[ -f "$f" ] || { echo "FAIL: missing file: $f"; exit 1; }

# section HEADING: the lines under one "##" or "###" heading, up to the next heading.
section() {
  awk -v h="$1" '/^#{2,3} /{ on = ($0 == h); next } on' "$f"
}

# get LABEL COL: digits in column COL (3 = files, 4 = lines) of the single
# "Measured totals" row whose label cell is LABEL. Empty if absent or duplicated.
get() {
  section "### Measured totals" | awk -v lab="$1" -v col="$2" -F'|' '
    /^\|/ {
      l = $2; gsub(/^ +| +$/, "", l)
      if (l == lab) { n++; v = $(col); gsub(/[^0-9]/, "", v) }
    }
    END { if (n == 1) print v }'
}
# g LABEL COL: as get, but 0 when empty, so arithmetic stays safe.
g() { local v; v=$(get "$1" "$2"); echo "${v:-0}"; }

# need LABEL COL WANT: the row's cell must equal WANT.
need() {
  local got; got=$(get "$1" "$2")
  [ "$got" = "$3" ] || bad "'$1' column $2: want $3, got '${got:-none}'"
}

# whole PHRASE: PHRASE is in the file, not inside a longer number ("187" is not "87").
whole() {
  awk -v p="$1" '{ s = $0; st = 1
    while ((i = index(substr(s, st), p)) > 0) { a = st + i - 1
      if (substr(s, 1, a - 1) !~ /[0-9],?$/ && substr(s, a + length(p)) !~ /^,?[0-9]/) ok = 1
      st = a + 1 } }
    END { exit !ok }' "$f"
}

# once SECTION LINE: LINE is a whole line of SECTION and occurs exactly once in it.
once() {
  local n; n=$(section "$1" | grep -c -F -x -- "$2")
  [ "$n" -eq 1 ] || bad "'$2' occurs $n times in $1, want 1"
}

for h in "## Arbiter fate summary" "### Measured totals" "### Licence" \
         "### Move rule" "### Port order" "## Appendix A: per-file table"; do
  grep -q -x -F -- "$h" "$f" || bad "missing heading: $h"
done

need "Daemon and CLI crate" 3 223;   need "Daemon and CLI crate" 4 104738
need "Decision core crate" 3 18;    need "Decision core crate" 4 6850
need "Batch crate" 3 27;            need "Batch crate" 4 3732
need "Metrics crate" 3 1;           need "Metrics crate" 4 182
need "Monitor web crate" 3 4;       need "Monitor web crate" 4 932
need "All Rust" 3 273;              need "All Rust" 4 116434
need "Non-Rust that moves" 4 6192
need "Moves" 4 122626
need "Does not move" 4 13574
need "Total" 3 1133;                need "Total" 4 136200

# Row arithmetic, on the cells as they stand.
sum_files=0; sum_lines=0
for lab in "Daemon and CLI crate" "Decision core crate" "Batch crate" \
           "Metrics crate" "Monitor web crate"; do
  sum_files=$((sum_files + $(g "$lab" 3)))
  sum_lines=$((sum_lines + $(g "$lab" 4)))
done
[ "$sum_files" -eq "$(g "All Rust" 3)" ] || bad "slice files sum to $sum_files, All Rust row says $(g "All Rust" 3)"
[ "$sum_lines" -eq "$(g "All Rust" 4)" ] || bad "slice lines sum to $sum_lines, All Rust row says $(g "All Rust" 4)"
[ $(( $(g "All Rust" 4) + $(g "Non-Rust that moves" 4) )) -eq "$(g "Moves" 4)" ] \
  || bad "All Rust + Non-Rust lines != Moves ($(g "Moves" 4))"
[ $(( $(g "Moves" 4) + $(g "Does not move" 4) )) -eq "$(g "Total" 4)" ] \
  || bad "Moves + Does not move lines != Total ($(g "Total" 4))"

# Floors: ceil(Moves / 400) and ceil(Moves / 1500), matched in their sentences.
moves=$(g "Moves" 4)
whole "floor $(( (moves + 399) / 400 )) by lines" || bad "400-line floor not stated"
whole "floor is $(( (moves + 1499) / 1500 )) (122,626" || bad "1,500-line floor not stated"

# Sentences that carry figures outside the table.
whole "87 Rust files are over 500 lines" || bad "over-500 sentence missing"
whole "(76,838 lines)" || bad "over-500 line total missing"
whole "467 listed" || bad "port-table count 467 missing"
whole "The spec counts 339 rows" || bad "row count sentence (339) missing"
whole "Test files are 91 (35,817 lines)" || bad "test-file count sentence changed"
whole "64 of those (30,524 lines" || bad "fixture count sentence changed"
whole "section 1.3 (463)" || bad "file count (463) sentence changed"

# Licence: forjar side stated, arbiter side marked as not checked.
lic=$(section "### Licence")
printf '%s\n' "$lic" | grep -q -F -- "MIT OR Apache-2.0" || bad "licence text missing from Licence section"
printf '%s\n' "$lic" | grep -q -F -- "Arbiter source: not checked." || bad "arbiter licence not marked unchecked"
printf '%s\n' "$lic" | grep -q -F -- 'Forjar side: `Cargo.toml` line 25 and `crates/forjar-arbiter/Cargo.toml` line 5' || bad "licence line numbers changed"

# Move rule: every line of the six items, each exactly once in the section.
for line in \
  '1. Every arbiter crate moves to forjar. The engine is public. Site configuration' \
  '   is not moved.' \
  '2. Layout (5.1): `forjar-arbiter-core`, `forjar-arbiter-batch`,' \
  '   `forjar-arbiter-metrics`, `forjar-arbiter` (daemon and CLI, split under 500' \
  '   lines), `forjar-arbiter-web`.' \
  '3. Dependency direction: `forjar-arbiter*` may depend on `forjar-agent`, never the' \
  '   reverse (5.1). Spec says a `cargo metadata` test asserts this. Not checked here:' \
  '   no such test exists in this tree.' \
  '4. Fixtures with internal names are replaced by neutral ones written by hand in the' \
  '   PR that moves each test (5.3). Fixtures with internal names never move.' \
  '5. Each file over 500 lines is split in the PR that moves it (5.2).' \
  '6. Verified-move PRs of up to 1,500 lines are allowed for the arbiter port only (5.2).'
do once "### Move rule" "$line"; done

# Port order: one row per series, A00 to A07.
for s in A00 A01 A02 A03 A04 A05 A06 A07; do
  n=$(section "### Port order" | grep -c -E "^\| $s \|")
  [ "$n" -eq 1 ] || bad "port order row $s found $n times"
done

# Port order: each of the eight rows is the doc's whole line, exactly once.
for row in \
  '| A00 | Empty crates, `VENDORED.md`, token-pattern test, dependency-direction test | Track V complete (section 13.2) |' \
  '| A01 | Core | A00 and a review verdict on the spec |' \
  '| A02 | Batch | A01 |' \
  '| A03 | Metrics | A00 |' \
  '| A04 | Daemon and CLI, in dependency order | A01 to A03, and the matching forjar-agent PR for each dedup row |' \
  '| A05 | Web view and its end-to-end tests | A04 |' \
  '| A06 | Manifests, verb files, small neutral fixtures | The code they serve |' \
  '| A07 | Shadow and cutover, handled separately | All of the above |'
do once "### Port order" "$row"; done

# Appendix A: the row-count line is kept exactly.
once "## Appendix A: per-file table" "- Row count: not checked (no row list was available to this change)."

# A00 "Waits for" cell: Track V complete, not the old section 3.5 reference.
a00=$(section "### Port order" | awk -F'|' '/^\| A00 \|/ { c = $4; gsub(/^ +| +$/, "", c); print c }')
[ "$a00" = "Track V complete (section 13.2)" ] || bad "A00 'Waits for' is '$a00'"

[ "$fail" -eq 0 ] && echo "OK: $f"
exit "$fail"
