#!/usr/bin/env bash
# #1414: read `forjar bench --json` on stdin, write benchmarks/RESULTS.md body
# to stdout. Replaces scripts/bench_update.py (python ban). Needs jq.
set -euo pipefail

if ! command -v jq >/dev/null 2>&1; then
  echo "bench_update: jq is required" >&2
  exit 2
fi

now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
printf '# Benchmark Results\n\n'
printf 'Last updated: %s\n\n' "$now"
echo '<!-- BENCH-TABLE-START -->'
echo '| Operation | Target | Last Run | p50 | p95 | Status |'
echo '|-----------|--------|----------|-----|-----|--------|'

# fixed($d): render a number with exactly $d decimals (jq has no printf).
# fmt_us: µs below 1000, ms below 1e6, else s, mirroring the Python original.
jq -r '
  def fixed($d):
    (pow(10; $d)) as $p
    | (. * $p | round) as $n
    | ($n / $p | floor | tostring)
      + (if $d > 0
         then "." + ((($n % $p) | tostring) as $f
                     | ("0" * ($d - ($f | length))) + $f)
         else "" end);
  def fmt_us:
    if . >= 1000000 then (. / 1000000 | fixed(2)) + "s"
    elif . >= 1000 then (. / 1000 | fixed(1)) + "ms"
    else fixed(1) + "µs" end;
  .[] | "| \(.name) | \(.target) | \(.avg_us | fmt_us) | \(.p50_us | fmt_us) | \(.p95_us | fmt_us) | \(.status) |"
'

echo '<!-- BENCH-TABLE-END -->'
