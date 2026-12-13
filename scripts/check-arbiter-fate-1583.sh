#!/usr/bin/env bash
# Checks the FJ-USF-001 arbiter fate summary (issue #1583): the file exists and
# carries the measured totals, the licence, the move rule and the port order.
set -u
f="docs/specifications/FJ-USF-001-arbiter-fate.md"
fail=0
[ -f "$f" ] || { echo "missing file: $f"; exit 1; }
for s in "## Arbiter fate summary" "## Appendix A" "MIT OR Apache-2.0" \
         "1,133" "136,200" "339" "273" "87" "122,626" "307" "467" "463" \
         "A00" "A01" "A02" "A03" "A04" "A05" "A06" "A07"; do
  grep -q -F -- "$s" "$f" || { echo "missing: $s"; fail=1; }
done
exit "$fail"
