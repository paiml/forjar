#!/bin/sh
# ORDER 146: PR checks run on the general pool (tier2); clean-room is kept for
# release, tag, publish and sign jobs. Fails red on any violation.
#   1. A pull_request-triggered workflow has an unconditional clean-room runner
#      (runs-on or matrix runner), except the spot-labels guard (kept by design).
#   2. The sovereign-ci caller in ci.yml must route pull_request runs to tier2
#      through `with: runs_on`, and keep clean-room for every other event.
#   3. release.yml keeps every clean-room runner it had on main (16 lines).
set -eu

W="${1:-.github/workflows}"
fail=0

for f in "$W"/*.yml; do
  if grep -q '^  pull_request:' "$f"; then
    bad=$(awk '
      /^jobs:/ { injobs = 1; next }
      injobs && /^  [A-Za-z0-9_-]+:$/ { job = $1; sub(/:$/, "", job) }
      /^[[:space:]]*#/ { next }
      (/runs-on: *\[self-hosted, clean-room/ || /runner: *\[self-hosted, clean-room/) && job != "spot-labels-guard" {
        print NR ": " job ": " $0
      }
    ' "$f")
    if [ -n "$bad" ]; then
      echo "FAIL pr-clean-room $f"
      echo "$bad"
      fail=1
    fi
  fi
done

ci="$W/ci.yml"
rl=$(grep -n '^ *runs_on:' "$ci" | head -n 1 || true)
case "$rl" in
  *'github.event_name'*pull_request*tier2*clean-room*) ;;
  *) echo "FAIL caller-runs_on $ci: want pull_request->tier2, else clean-room; got: $rl"; fail=1 ;;
esac

rel_count=$(grep -c 'clean-room' "$W/release.yml" || true)
if [ "$rel_count" -lt 16 ]; then
  echo "FAIL release-keeps-clean-room $W/release.yml: $rel_count clean-room lines, baseline 16"
  fail=1
fi

if [ "$fail" -eq 0 ]; then
  echo "PASS ci-pr-runner-routing"
fi
exit "$fail"
