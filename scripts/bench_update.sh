#!/usr/bin/env bash
# #1414: read `forjar bench --json` on stdin, write benchmarks/RESULTS.md body
# to stdout. Replaces scripts/bench_update.py (python ban). Needs jq and awk.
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

# jq extracts the raw fields; awk formats them. awk's printf rounds from the
# exact binary value with round-half-even on exact ties, matching Python's
# f"{x:.1f}" (jq's round goes half away from zero and multiplies first, so it
# drifts on values such as 1.055).
# fmt_us: µs below 1000, ms below 1e6, else s, mirroring the Python original.
jq -r '.[] | [.name, .target, .avg_us, .p50_us, .p95_us, .status] | @tsv' |
  awk -F'\t' '
    function fmt(v) {
      if (v >= 1000000) return sprintf("%.2fs", v / 1000000)
      if (v >= 1000) return sprintf("%.1fms", v / 1000)
      return sprintf("%.1fµs", v)
    }
    {
      printf "| %s | %s | %s | %s | %s | %s |\n", $1, $2, fmt($3), fmt($4), fmt($5), $6
    }
  '

echo '<!-- BENCH-TABLE-END -->'
