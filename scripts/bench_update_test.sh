#!/usr/bin/env bash
# #1414: scripts/bench_update.sh renders the bench table with jq and no Python.
# Feeds a planted `forjar bench --json` fixture and checks the exact row and
# the table markers.
set -u
here=$(cd "$(dirname "$0")" && pwd) || exit 2
fail=0
out=$(printf '%s' '[{"name":"x","target":"< 1ms","avg_us":1500,"p50_us":2,"p95_us":2000000,"status":"PASS"}]' | bash "$here/bench_update.sh") || {
  echo "FAIL: bench_update.sh exited non-zero" >&2
  exit 1
}
want='| x | < 1ms | 1.5ms | 2.0µs | 2.00s | PASS |'
if ! printf '%s\n' "$out" | grep -qxF -- "$want"; then
  echo "FAIL: missing row: $want" >&2
  printf '%s\n' "$out" >&2
  fail=1
fi
for marker in '<!-- BENCH-TABLE-START -->' '<!-- BENCH-TABLE-END -->' '# Benchmark Results'; do
  printf '%s\n' "$out" | grep -qF -- "$marker" || {
    echo "FAIL: missing $marker" >&2
    fail=1
  }
done
[ "$fail" -eq 0 ] && echo "bench_update_test: ok"
exit "$fail"
